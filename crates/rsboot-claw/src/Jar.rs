use super::*;

/// 一组 cookie。按 host 分桶只为遍历快；匹配仍然按 domain 规则做。
#[derive(Debug, Clone, Default)]
pub struct Jar {
    pub(crate) by_host: HashMap<String, Vec<Cookie>>,
}

impl Jar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.by_host.is_empty()
    }

    pub fn len(&self) -> usize {
        self.by_host.values().map(|v| v.len()).sum()
    }

    pub fn clear(&mut self) {
        self.by_host.clear();
    }

    /// 吃一条 `Set-Cookie` 头。`host` 是发这条响应的主机（小写）。
    ///
    /// 返回 true 表示 jar 发生了变化（新增/覆盖/删除）。
    pub fn store(&mut self, host: &str, raw: &str, now: SystemTime) -> bool {
        let raw = raw.trim();
        if raw.is_empty() {
            return false;
        }
        let mut parts = raw.split(';');
        let first = parts.next().unwrap_or("").trim();
        let Some((name, value)) = first.split_once('=') else {
            return false;
        };
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() {
            return false;
        }

        let mut domain: Option<String> = None;
        let mut path: Option<String> = None;
        let mut secure = false;
        let mut http_only = false;
        let mut max_age: Option<i64> = None;
        let mut expires: Option<SystemTime> = None;

        for attr in parts {
            let attr = attr.trim();
            if attr.is_empty() {
                continue;
            }
            let (k, v) = match attr.split_once('=') {
                Some((k, v)) => (k.trim(), Some(v.trim())),
                None => (attr, None),
            };
            match k.to_ascii_lowercase().as_str() {
                "domain" => {
                    if let Some(d) = v {
                        let d = d.trim_start_matches('.').to_ascii_lowercase();
                        if !d.is_empty() {
                            domain = Some(d);
                        }
                    }
                }
                "path" => {
                    if let Some(p) = v {
                        if p.starts_with('/') {
                            path = Some(p.to_string());
                        }
                    }
                }
                "secure" => secure = true,
                "httponly" => http_only = true,
                "max-age" => {
                    if let Some(secs) = v.and_then(|s| s.parse::<i64>().ok()) {
                        max_age = Some(secs);
                    }
                }
                "expires" => {
                    if let Some(t) = v.and_then(parse_http_date) {
                        expires = Some(t);
                    }
                }
                _ => {}
            }
        }

        // 域名校验：显式 Domain 必须是本机域名或它的子域，否则是"给别人的 cookie"
        if let Some(d) = &domain {
            if !(host == d || host.ends_with(&format!(".{d}"))) {
                return false;
            }
        }

        let host_only = domain.is_none();
        let domain = domain.unwrap_or_else(|| host.to_string());
        let path = path.unwrap_or_else(|| "/".to_string());

        // 过期判定：Max-Age 优先于 Expires（RFC 6265 §5.3）
        let dead = match max_age {
            Some(a) => a <= 0,
            None => expires.is_some_and(|e| e <= now),
        };

        let bucket = self.by_host.entry(host.to_string()).or_default();
        if dead {
            let before = bucket.len();
            bucket.retain(|c| !(c.name == name && c.domain == domain && c.path == path));
            return bucket.len() != before;
        }

        let cookie = Cookie {
            name: name.to_string(),
            value: value.to_string(),
            domain,
            host_only,
            path,
            secure,
            http_only,
            expires: match max_age {
                Some(a) if a > 0 => Some(now + Duration::from_secs(a as u64)),
                _ => expires,
            },
        };
        match bucket.iter_mut().find(|c| c.same_slot(&cookie)) {
            Some(slot) => {
                *slot = cookie;
            }
            None => bucket.push(cookie),
        }
        true
    }

    /// 吃一个响应的全部 `Set-Cookie` 头。
    pub fn store_headers(
        &mut self,
        host: &str,
        headers: &[(String, String)],
        now: SystemTime,
    ) -> usize {
        let mut n = 0;
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("set-cookie") && self.store(host, v, now) {
                n += 1;
            }
        }
        n
    }

    /// 给这个请求拼 `Cookie:` 头的值。没匹配到就是 `None`。
    ///
    /// 按 path 长度降序：更具体的 cookie 排在前面，服务端按"第一个同名"取时
    /// 拿到的是最具体那个（RFC 6265 §5.4 的建议顺序）。
    pub fn header_for(
        &self,
        host: &str,
        path: &str,
        secure: bool,
        now: SystemTime,
    ) -> Option<String> {
        let mut picked: Vec<&Cookie> = self
            .by_host
            .values()
            .flatten()
            .filter(|c| c.matches(host, path, secure, now))
            .collect();
        if picked.is_empty() {
            return None;
        }
        picked.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        let mut out = String::new();
        for c in picked {
            if !out.is_empty() {
                out.push_str("; ");
            }
            out.push_str(&c.name);
            out.push('=');
            out.push_str(&c.value);
        }
        Some(out)
    }

    /// 只读快照，给测试和调试看。
    pub fn cookies(&self) -> Vec<&Cookie> {
        self.by_host.values().flatten().collect()
    }
}
