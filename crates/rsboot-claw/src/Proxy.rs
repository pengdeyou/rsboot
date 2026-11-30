use super::*;

/// HTTP 代理。
///
/// 只支持**明文 http 代理**（请求行用绝对 URI 的那种），这是最简单也最通用
/// 的形态：连到代理、把 `GET http://target/path HTTP/1.1` 发过去。不做
/// `CONNECT` 隧道——那是给 https 用的，而 claw 本来就不做 TLS。
///
/// 带凭据时直接在每个请求里带 `Proxy-Authorization: Basic …`，而不是
/// 先吃一个 `407` 再重试：多一次往返省不下什么，代码还多一条分支。
#[derive(Debug, Clone)]
pub struct Proxy {
    pub host: String,
    pub port: u16,
    /// `Basic base64(user:pass)`，没凭据是 `None`
    pub(crate) auth: Option<String>,
}

impl Proxy {
    /// 解析 `http://host:port` 或 `http://user:pass@host:port`。
    pub fn parse(spec: &str) -> Option<Self> {
        let spec = spec.trim();
        let rest = spec
            .strip_prefix("http://")
            .or_else(|| spec.strip_prefix("https://"))
            .unwrap_or(spec);
        let (userinfo, hostport) = match rest.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, rest),
        };
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().ok()?),
            None => (hostport.to_string(), 8080),
        };
        if host.is_empty() {
            return None;
        }
        let auth = userinfo.map(|u| format!("Basic {}", base64(u.as_bytes())));
        Some(Self {
            host,
            port,
            auth,
        })
    }

    pub fn addr(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}
