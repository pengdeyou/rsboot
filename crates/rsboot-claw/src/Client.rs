use super::*;

/// 一个线程一个 `Client`，内含 per-host 的 keep-alive 连接。
pub struct Client {
    pub(crate) user_agent: String,
    pub(crate) timeout: Duration,
    pub(crate) max_redirects: usize,
    pub(crate) max_body: usize,
    pub(crate) pool: HashMap<String, BufReader<Conn>>,
    /// 累计建立的连接数，用来确认 keep-alive 真的生效了
    pub(crate) connects: usize,
    pub(crate) proxy: Option<Proxy>,
    /// 会话 cookie。`None` = 无状态（`cookie_jar(false)`）
    pub(crate) jar: Option<Jar>,
    /// 信任根。`None` = 首次 https 时从系统 bundle 加载并缓存。
    pub(crate) roots: Option<Vec<crate::tls::x509::Cert>>,
}

impl Client {
    pub fn new() -> Self {
        Self {
            user_agent: format!("rsboot-claw/{}", env!("CARGO_PKG_VERSION")),
            timeout: Duration::from_secs(10),
            max_redirects: 5,
            max_body: 8 * 1024 * 1024,
            pool: HashMap::new(),
            connects: 0,
            proxy: None,
            jar: Some(Jar::new()),
            roots: None,
        }
    }

    /// 显式指定信任根（测试或私有 CA 用）。
    pub fn trust_roots(mut self, roots: Vec<crate::tls::x509::Cert>) -> Self {
        self.roots = Some(roots);
        self
    }

    /// 走代理。传 `None` 等于直连。
    pub fn proxy(mut self, p: Option<Proxy>) -> Self {
        self.proxy = p;
        self.pool.clear(); // 旧池里的连接是直连的，换目标就作废
        self
    }

    pub fn user_agent(mut self, ua: impl Into<String>) -> Self {
        self.user_agent = ua.into();
        self
    }

    pub fn timeout(mut self, d: Duration) -> Self {
        self.timeout = d;
        self
    }

    pub fn max_body_bytes(mut self, n: usize) -> Self {
        self.max_body = n;
        self
    }

    /// 开/关会话 cookie（默认开）。关掉会清空已有 cookie。
    ///
    /// 关掉的场景：目标站对 cookie 敏感、或者你就是要一个每个请求都等价于
    /// "第一次访问"的爬虫。想要固定登录态就别用这个，直接
    /// `StaticHeaders` 带一个 `Cookie: …` 更直接。
    pub fn cookie_jar(mut self, on: bool) -> Self {
        self.jar = if on { Some(Jar::new()) } else { None };
        self
    }

    pub fn jar(&self) -> Option<&Jar> {
        self.jar.as_ref()
    }

    pub fn connects(&self) -> usize {
        self.connects
    }

    /// GET 一个地址，自动跟随 3xx。
    pub fn get(&mut self, url: &Url) -> Result<Response> {
        self.get_with(url, &[])
    }

    /// 同 [`Client::get`]，但额外带一组请求头。
    ///
    /// `user-agent` 会**覆盖** Client 自己的 UA（不是追加，否则一次请求里
    /// 出现两个 UA，服务端怎么取都算我们错）；`host` / `connection` /
    /// `accept-encoding` 会被忽略——这三个由连接和协议层决定，让中间件改
    /// 只会改出协议错误。其余头原样拼进请求。
    pub fn get_with(&mut self, url: &Url, extra: &[(String, String)]) -> Result<Response> {
        let mut cur = url.clone();
        for _ in 0..=self.max_redirects {
            let resp = self.get_once(&cur, extra)?;
            if (300..400).contains(&resp.status) {
                if let Some(loc) = resp.header("location") {
                    // 3xx 的 body 没用，也不再复用这条连接（不少服务端在 3xx 后关连接）
                    self.drop_pool(&cur);
                    let next = Url::resolve(&cur, loc)
                        .ok_or_else(|| Error::Protocol(format!("bad location: {loc}")))?;
                    cur = next;
                    continue;
                }
            }
            return Ok(Response { url: cur, ..resp });
        }
        Err(Error::TooManyRedirects(self.max_redirects))
    }

    pub(crate) fn get_once(&mut self, url: &Url, extra: &[(String, String)]) -> Result<Response> {
        if url.scheme != "http" && url.scheme != "https" {
            return Err(Error::UnsupportedScheme(url.scheme.clone()));
        }
        let key = self.pool_key(url);
        let pooled = self.pool.remove(&key);
        let reused = pooled.is_some();
        let mut reader = match pooled {
            Some(r) => r,
            None => self.connect(url)?,
        };
        match self.exchange(&mut reader, url, extra) {
            Ok((status, headers, body, keep)) => {
                if keep {
                    self.pool.insert(key, reader);
                }
                self.capture_cookies(url, &headers);
                Ok(Response {
                    status,
                    headers,
                    body,
                    url: url.clone(),
                })
            }
            Err(e) if reused && e.is_stale_connection() => {
                // 复用到的连接可能已被对端悄悄关掉：重来一次，用新连接
                let mut fresh = self.connect(url)?;
                let (status, headers, body, keep) = self.exchange(&mut fresh, url, extra)?;
                if keep {
                    self.pool.insert(key, fresh);
                }
                self.capture_cookies(url, &headers);
                Ok(Response {
                    status,
                    headers,
                    body,
                    url: url.clone(),
                })
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn capture_cookies(&mut self, url: &Url, headers: &[(String, String)]) {
        if let Some(jar) = self.jar.as_mut() {
            jar.store_headers(&url.host, headers, SystemTime::now());
        }
    }

    pub(crate) fn drop_pool(&mut self, url: &Url) {
        let key = self.pool_key(url);
        self.pool.remove(&key);
    }

    /// 池的键：有代理时还要带上代理地址——不然换了代理会复用旧连接。
    pub(crate) fn pool_key(&self, url: &Url) -> String {
        // scheme 入键：`http://a.com` 与 `https://a.com:443` 将来是两条不同
        // 的连接，共用一个槽位会把明文连接复用给 https 请求
        match &self.proxy {
            Some(p) => format!("{}|{}|{}", p.addr(), url.scheme, url.host_header()),
            None => format!("{}|{}", url.scheme, url.host_header()),
        }
    }

    pub(crate) fn connect(&mut self, url: &Url) -> Result<BufReader<Conn>> {
        // 明文代理承载不了 https：那需要 CONNECT 隧道，claw 不做
        if url.scheme == "https" && self.proxy.is_some() {
            return Err(Error::Protocol(
                "https over a plain http proxy needs CONNECT, which claw does not do".into(),
            ));
        }
        let addr = match &self.proxy {
            Some(p) => p.addr(),
            None => format!("{}:{}", url.host, url.real_port()),
        };
        let addrs: Vec<_> = addr
            .to_socket_addrs()
            .map_err(|e| Error::Connect(format!("{addr}: {e}")))?
            .collect();
        let mut last = None;
        for a in addrs {
            match TcpStream::connect_timeout(&a, self.timeout) {
                Ok(s) => {
                    s.set_read_timeout(Some(self.timeout))?;
                    s.set_write_timeout(Some(self.timeout))?;
                    let _ = s.set_nodelay(true);
                    self.connects += 1;
                    return self.upgrade(s, url);
                }
                Err(e) => last = Some(e),
            }
        }
        Err(Error::Connect(match last {
            Some(e) => format!("{addr}: {e}"),
            None => format!("{addr}: no address"),
        }))
    }

    /// 明文直接用，https 现场握手。TLS 代码全部在本 crate 的 `tls::` 里，
    /// 不引任何第三方 crate。
    pub(crate) fn upgrade(&mut self, s: TcpStream, url: &Url) -> Result<BufReader<Conn>> {
        if url.scheme == "https" {
            if self.roots.is_none() {
                let r = crate::tls::x509::system_roots().map_err(|e| Error::Tls(e.to_string()))?;
                self.roots = Some(r);
            }
            // 借用冲突：先把根取出来，握手完放回（失败时也放回）
            let roots = self.roots.take().unwrap_or_default();
            let res = crate::tls::handshake::TlsStream::handshake(s, &url.host, Some(&roots))
                .map_err(|e| Error::Tls(e.to_string()));
            self.roots = Some(roots);
            return Ok(BufReader::new(Box::new(res?)));
        }
        Ok(BufReader::new(Box::new(s)))
    }

    /// 发请求、读响应。返回 `(状态, 头, body, 连接是否可复用)`。
    pub(crate) fn exchange(
        &mut self,
        reader: &mut BufReader<Conn>,
        url: &Url,
        extra: &[(String, String)],
    ) -> Result<Exchange> {
        let ua: String = extra
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| self.user_agent.clone());
        let mut extra_lines = String::new();
        for (k, v) in extra {
            // 名字里带 CR/LF 的头会把请求切开（请求头注入），直接丢
            if k.contains(['\r', '\n']) || v.contains(['\r', '\n']) {
                continue;
            }
            if ["user-agent", "host", "connection", "accept-encoding"]
                .iter()
                .any(|h| k.eq_ignore_ascii_case(h))
            {
                continue;
            }
            extra_lines.push_str(k);
            extra_lines.push_str(": ");
            extra_lines.push_str(v);
            extra_lines.push_str("\r\n");
        }
        // 直连用 origin-form（`/path`），走代理用 absolute-form（`http://host/path`）
        let target = match &self.proxy {
            Some(_) => url.to_string(),
            None => url.request_target(),
        };
        let proxy_auth = self
            .proxy
            .as_ref()
            .and_then(|p| p.auth.as_ref())
            .map(|a| format!("Proxy-Authorization: {a}\r\n"))
            .unwrap_or_default();
        // 显式给了 `Cookie` 头就以调用方为准（那是"固定身份"的用法），
        // 否则用 jar 里匹配到的。两条 cookie 头同时发出去没有意义。
        let cookie_line = if extra.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie")) {
            String::new()
        } else {
            match &self.jar {
                Some(j) => j
                    .header_for(
                        &url.host,
                        &url.path,
                        url.scheme == "https",
                        SystemTime::now(),
                    )
                    .map(|c| format!("Cookie: {c}\r\n"))
                    .unwrap_or_default(),
                None => String::new(),
            }
        };
        let req = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8\r\nAccept-Encoding: identity\r\n{}{}{}Connection: keep-alive\r\n\r\n",
            target,
            url.host_header(),
            ua,
            proxy_auth,
            cookie_line,
            extra_lines
        );
        {
            let s = reader.get_mut();
            s.write_all(req.as_bytes())?;
            s.flush()?;
        }

        let (status, headers) = read_head(reader)?;
        let keep = {
            let conn = header_of(&headers, "connection").unwrap_or("");
            let conn = conn.to_ascii_lowercase();
            if conn.contains("close") {
                false
            } else if conn.contains("keep-alive") {
                true
            } else {
                // HTTP/1.1 默认长连接
                status >= 200
            }
        };

        let chunked = header_of(&headers, "transfer-encoding")
            .map(|v| v.to_ascii_lowercase().contains("chunked"))
            .unwrap_or(false);
        let len =
            header_of(&headers, "content-length").and_then(|v| v.trim().parse::<usize>().ok());

        let body = if chunked {
            read_chunked(reader, self.max_body)?
        } else if let Some(n) = len {
            if n > self.max_body {
                return Err(Error::BodyTooLarge {
                    limit: self.max_body,
                });
            }
            let mut buf = Vec::with_capacity(n.min(64 * 1024));
            let got = (&mut *reader).take(n as u64).read_to_end(&mut buf)?;
            if got < n {
                // 短读：连接已经不可用
                return Ok((status, headers, buf, false));
            }
            buf
        } else {
            // 既没长度也不是 chunked：读到 EOF，之后必须关连接
            let mut buf = Vec::new();
            let got = (&mut *reader)
                .take(self.max_body as u64 + 1)
                .read_to_end(&mut buf)?;
            if got > self.max_body {
                return Err(Error::BodyTooLarge {
                    limit: self.max_body,
                });
            }
            return Ok((status, headers, buf, false));
        };

        // 204 / 304 没有 body
        Ok((status, headers, body, keep))
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}
