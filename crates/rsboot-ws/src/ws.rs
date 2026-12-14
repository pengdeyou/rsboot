//! `Ws` 构建器：握手 + 把处理器挂到升级后的连接上。

use std::time::Duration;

use rsboot::{ApiError, Request, Response, Status};

use crate::config::Config;
use crate::conn::Conn;
use crate::error::Error;
use crate::handshake::Handshake;

/// WebSocket 端点的构建器。
///
/// 一个实例代表**一组策略**（消息上限、心跳、子协议），可以放进 `Arc` 或
/// 每次请求新建——它没有内部状态，`serve` 只借用一下。真正的连接状态在
/// `Conn` 里。
///
/// ```ignore
/// let router = Router::new()
///     .get("/ws", |req, _| Ws::new().max_message(64 * 1024).serve(req, |conn| {
///         loop { conn.send(&conn.recv()?)?; }
///     }))
///     .unwrap();
/// ```
#[derive(Debug, Clone)]
pub struct Ws {
    max_message: usize,
    ping_interval: Duration,
    protocols: Vec<String>,
}

impl Default for Ws {
    fn default() -> Self {
        Self::new()
    }
}

impl Ws {
    /// 默认策略：单条消息 1 MiB、每 30 秒心跳、不协商子协议。
    ///
    /// 1 MiB 不是随手写的：浏览器端 `ws.send()` 的常见上限就在这个量级，
    /// 再大说明用错了协议（该走 HTTP 上传）。心跳 30 秒是给代理留的余量
    /// ——nginx / 云厂商 L7 的空闲阈值普遍 60 秒。
    pub fn new() -> Self {
        Self {
            max_message: 1024 * 1024,
            ping_interval: Duration::from_secs(30),
            protocols: Vec::new(),
        }
    }

    /// 单条消息上限（字节）。分片消息按**重组后**的大小算。
    ///
    /// 上限在解析帧头时就生效：超限的帧不会被分配内存，直接按 `1009` 拒。
    pub fn max_message(mut self, bytes: usize) -> Self {
        self.max_message = bytes;
        self
    }

    /// 空闲多久发一次 `ping`。传 `Duration::ZERO` 关掉心跳。
    ///
    /// 关掉之后连接只能靠 TCP 自己发现对端消失；移动网络下这可能是几十分钟。
    pub fn ping_interval(mut self, d: Duration) -> Self {
        self.ping_interval = d;
        self
    }

    /// 声明支持的子协议。客户端提了就必须命中一个，命不中就 400。
    pub fn protocol(mut self, protocol: impl Into<String>) -> Self {
        self.protocols.push(protocol.into());
        self
    }

    /// 只做握手校验，不做升级。
    ///
    /// 需要在升级前插自定义逻辑（记审计、从查询串取 token 再鉴权）时用它：
    /// 校验通过说明这条请求确实该升级，`Handshake::accept_key()` 就是回给
    /// 客户端的那个值。
    pub fn handshake(&self, req: &Request<'_>) -> Result<Handshake, ApiError> {
        Handshake::negotiate(req, &self.protocols)
    }

    /// 校验握手并返回 `101` 响应，连接交给 `handler`。
    ///
    /// `handler` 在一个协程里跑完整条连接：它的 `Ok(())` 表示"业务结束"，
    /// 此时会补一个正常关闭帧；返回 `Error::Closed` / `Error::Timeout`
    /// 视为正常收尾，其它错误会断开连接（此时头早就发出去了，没有别的信号）。
    ///
    /// 校验失败返回 `ApiError`：`400` 是请求本身不是 WebSocket 握手，
    /// `426` 是协议版本不对。
    pub fn serve<F>(self, req: &Request<'_>, handler: F) -> Result<Response, ApiError>
    where
        F: Fn(&mut Conn<'_>) -> Result<(), Error> + Send + Sync + 'static,
    {
        let hs = self.handshake(req)?;
        let accept = hs.accept_key();
        let mut resp = Response::new(Status::SWITCHING_PROTOCOLS)
            .with_header("upgrade", "websocket")
            .with_header("sec-websocket-accept", &accept);
        if let Some(p) = hs.protocol() {
            resp = resp.with_header("sec-websocket-protocol", p);
        }

        let cfg = Config {
            max_message: self.max_message,
            ping_interval: self.ping_interval,
        };
        let path = hs.path().to_string();
        let query = hs.query().to_string();
        let protocol = hs.protocol().map(str::to_string);

        Ok(resp.on_upgrade(move |io| {
            // `on_upgrade` 要的是 `Fn`（`Response` 可 Clone），所以这几个
            // 小字符串只能 clone 一份进连接——每条连接一次，不值得为它改签名。
            let mut conn = Conn::new(io, cfg, path.clone(), query.clone(), protocol.clone());
            match handler(&mut conn) {
                Ok(()) => {
                    conn.finish();
                    Ok(())
                }
                Err(Error::Closed(_)) | Err(Error::Timeout) => Ok(()),
                Err(e) => Err(e.into_io()),
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws_req() -> Request<'static> {
        let mut r = Request::new(rsboot::Method::Get, "/chat");
        r.headers.insert("upgrade", "websocket");
        r.headers.insert("connection", "Upgrade");
        r.headers
            .insert("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
        r.headers.insert("sec-websocket-version", "13");
        r
    }

    #[test]
    fn serve_builds_a_101_with_the_accept_key() {
        let resp = Ws::new()
            .serve(&ws_req(), |_conn| Ok(()))
            .expect("握手应该通过");
        assert_eq!(resp.status, Status::SWITCHING_PROTOCOLS);
        assert_eq!(
            resp.headers.get("sec-websocket-accept"),
            Some("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=")
        );
        assert_eq!(resp.headers.get("upgrade"), Some("websocket"));
        assert!(resp.is_upgrade());
        assert!(resp.body.is_empty(), "101 不能带 body");
    }

    #[test]
    fn not_a_handshake_is_rejected_before_upgrade() {
        let mut r = ws_req();
        r.headers = rsboot::web::Headers::new();
        let err = Ws::new().serve(&r, |_| Ok(())).unwrap_err();
        assert_eq!(err.status, Status::BAD_REQUEST);
    }

    #[test]
    fn negotiated_protocol_is_echoed() {
        let mut r = ws_req();
        r.headers.insert("sec-websocket-protocol", "chat");
        let resp = Ws::new().protocol("chat").serve(&r, |_| Ok(())).unwrap();
        assert_eq!(resp.headers.get("sec-websocket-protocol"), Some("chat"));
    }

    #[test]
    fn defaults_are_documented_values() {
        let w = Ws::new();
        assert_eq!(w.max_message, 1024 * 1024);
        assert_eq!(w.ping_interval, Duration::from_secs(30));
    }
}
