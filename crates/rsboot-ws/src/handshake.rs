//! 握手校验与 `Sec-WebSocket-Accept`（RFC 6455 §4.2）。
//!
//! 四项必须逐个查（`Upgrade`、`Connection`、`Sec-WebSocket-Key`、
//! `Sec-WebSocket-Version`），少一项就等于把"谁都能把一条 TCP 连接变成
//! 永久的半开连接"这件事交给调用方自己兜。

use rsboot::web::http::{Method, Status};
use rsboot::web::{ApiError, Request};

use crate::{base64, sha1};

/// 握手用的固定 GUID：key + 它，SHA-1，base64，就是 `Sec-WebSocket-Accept`。
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// 已校验通过的握手。
///
/// 拿到它就说明这一层 HTTP 已经可以升级了。需要自己写响应（比如想加日志、
/// 想要自定义状态）时，用 `Ws::handshake` 取它，再拿 `accept_key()` 拼头。
#[derive(Debug, Clone)]
pub struct Handshake {
    key: String,
    protocol: Option<String>,
    path: String,
    query: String,
}

impl Handshake {
    /// 校验并产出握手信息。
    pub(crate) fn negotiate(req: &Request<'_>, protocols: &[String]) -> Result<Self, ApiError> {
        if req.method != Method::Get {
            return Err(ApiError::new(
                Status::BAD_REQUEST,
                "WebSocket 握手必须是 GET",
            ));
        }
        if !has_token(req, "upgrade", "websocket") {
            return Err(ApiError::new(
                Status::BAD_REQUEST,
                "缺少 `Upgrade: websocket`",
            ));
        }
        if !has_token(req, "connection", "upgrade") {
            return Err(ApiError::new(
                Status::BAD_REQUEST,
                "`Connection` 头里没有 `upgrade`（反向代理常见：需要显式转发）",
            ));
        }

        let key = req
            .header("sec-websocket-key")
            .ok_or_else(|| ApiError::new(Status::BAD_REQUEST, "缺少 `Sec-WebSocket-Key`"))?;
        // key 必须是 16 字节的 base64：只查"非空"会让随便一串字符也能升级
        match base64::decode(key) {
            Some(raw) if raw.len() == 16 => {}
            _ => {
                return Err(ApiError::new(
                    Status::BAD_REQUEST,
                    "`Sec-WebSocket-Key` 必须是 16 字节的 base64",
                ))
            }
        }

        match req.header("sec-websocket-version") {
            Some("13") => {}
            _ => {
                return Err(ApiError::new(
                    Status::UPGRADE_REQUIRED,
                    "只支持 WebSocket 协议版本 13（RFC 6455）",
                ))
            }
        }

        let protocol = negotiate_protocol(req, protocols)?;

        Ok(Self {
            key: key.to_string(),
            protocol,
            path: req.path.to_string(),
            query: req.query.to_string(),
        })
    }

    /// 客户端给的原始 `Sec-WebSocket-Key`。
    pub fn key(&self) -> &str {
        &self.key
    }

    /// 协商出来的子协议（服务端没声明、或客户端没提就是 `None`）。
    pub fn protocol(&self) -> Option<&str> {
        self.protocol.as_deref()
    }

    /// 握手请求的路径（业务常拿它当房间名）。
    pub fn path(&self) -> &str {
        &self.path
    }

    /// 握手请求的查询串（`?token=…` 这类，鉴权后要用的通常在这里）。
    pub fn query(&self) -> &str {
        &self.query
    }

    /// `Sec-WebSocket-Accept` 的值。
    pub fn accept_key(&self) -> String {
        let mut data = String::with_capacity(self.key.len() + GUID.len());
        data.push_str(&self.key);
        data.push_str(GUID);
        base64::encode(&sha1::digest(data.as_bytes()))
    }
}

/// 头里有没有这个 token（大小写不敏感，逗号分隔，允许多余空白）。
fn has_token(req: &Request<'_>, name: &str, token: &str) -> bool {
    req.header(name)
        .map(|v| v.split(',').any(|p| p.trim().eq_ignore_ascii_case(token)))
        .unwrap_or(false)
}

/// 子协议协商：服务端声明了就必须选一个，一个都对不上直接拒。
///
/// 不选而不是"忽略"：客户端只有在收到自己提过的那个名字时才认为协商成功，
/// 服务端声明了却没选，等于双方对后续字节的格式各有一套理解。
fn negotiate_protocol(req: &Request<'_>, protocols: &[String]) -> Result<Option<String>, ApiError> {
    if protocols.is_empty() {
        return Ok(None);
    }
    let offered: Vec<&str> = req
        .header("sec-websocket-protocol")
        .map(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    for o in &offered {
        if let Some(p) = protocols.iter().find(|p| p.eq_ignore_ascii_case(o)) {
            return Ok(Some(p.clone()));
        }
    }
    Err(ApiError::new(
        Status::BAD_REQUEST,
        format!("子协议不匹配：客户端提供 {offered:?}，服务端只接受 {protocols:?}"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(headers: &[(&str, &str)]) -> Request<'static> {
        let mut r = Request::new(Method::Get, "/ws");
        for (k, v) in headers {
            r.headers.insert(k, v);
        }
        r
    }

    fn base_headers() -> Vec<(&'static str, &'static str)> {
        vec![
            ("upgrade", "websocket"),
            ("connection", "keep-alive, Upgrade"),
            ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
            ("sec-websocket-version", "13"),
        ]
    }

    #[test]
    fn accept_key_matches_the_rfc_example() {
        // RFC 6455 §1.3 的原例
        let hs = Handshake::negotiate(&req(&base_headers()), &[]).unwrap();
        assert_eq!(hs.accept_key(), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn connection_token_is_case_insensitive_and_comma_separated() {
        let hs = Handshake::negotiate(&req(&base_headers()), &[]).unwrap();
        assert_eq!(hs.path(), "/ws");
        assert_eq!(hs.protocol(), None);
    }

    #[test]
    fn missing_upgrade_header_is_rejected() {
        let mut h = base_headers();
        h.retain(|(k, _)| *k != "upgrade");
        assert_eq!(
            Handshake::negotiate(&req(&h), &[]).unwrap_err().status,
            Status::BAD_REQUEST
        );
    }

    #[test]
    fn bad_key_is_rejected() {
        let mut h = base_headers();
        h.iter_mut()
            .find(|(k, _)| *k == "sec-websocket-key")
            .unwrap()
            .1 = "short";
        assert_eq!(
            Handshake::negotiate(&req(&h), &[]).unwrap_err().status,
            Status::BAD_REQUEST
        );
    }

    #[test]
    fn wrong_version_asks_for_an_upgrade() {
        let mut h = base_headers();
        h.iter_mut()
            .find(|(k, _)| *k == "sec-websocket-version")
            .unwrap()
            .1 = "8";
        assert_eq!(
            Handshake::negotiate(&req(&h), &[]).unwrap_err().status,
            Status::UPGRADE_REQUIRED
        );
    }

    #[test]
    fn protocol_negotiation_picks_what_both_sides_know() {
        let mut h = base_headers();
        h.push(("sec-websocket-protocol", "superchat, chat"));
        let hs = Handshake::negotiate(&req(&h), &["chat".to_string()]).unwrap();
        assert_eq!(hs.protocol(), Some("chat"));
    }

    #[test]
    fn protocol_negotiation_fails_when_nothing_matches() {
        let mut h = base_headers();
        h.push(("sec-websocket-protocol", "v1"));
        assert!(Handshake::negotiate(&req(&h), &["v2".to_string()]).is_err());
    }

    #[test]
    fn non_get_is_rejected() {
        let mut r = req(&base_headers());
        r.method = Method::Post;
        assert!(Handshake::negotiate(&r, &[]).is_err());
    }
}
