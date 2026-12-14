//! 响应：状态 + 头部 + 字节体。
//!
//! 只有一个结构体，没有 builder 链的重载。原因是响应对象会被中间件反复
//! 改造（加头、改状态），`&mut` 比 chain 更直接，也省一次 move。
//!
//! ## 204 / 304 不带 body
//!
//! 由 `into_response` 之外的写出口负责（`server` 层）。这里**不**偷偷清空 body，
//! 否则调用方写了 body 却收不到，会很困惑。改由写出口按 RFC 丢弃并记 warn。

use crate::web::error::ApiError;
use crate::web::http::Headers;
use crate::web::http::Status;

pub mod chunk_sink;
pub use chunk_sink::ChunkSink;
pub mod duplex;
pub use duplex::Duplex;
pub mod stream_body;
pub use stream_body::StreamBody;
pub mod into_response;
pub use into_response::IntoResponse;
pub mod upgrade_body;
pub use upgrade_body::UpgradeBody;

#[derive(Debug, Clone)]
pub struct Response {
    pub status: Status,
    pub headers: Headers<'static>,
    pub body: Vec<u8>,
    /// 这条响应"本来是哪个错误"。
    ///
    /// `IntoResponse for Result<T, E>` 把 `E` 转成响应后，**统一响应体开关**
    /// 还需要原始 `ApiError` 才能换成包装形状（`code`/`message`/`data`）。
    /// 所以这里留一份原件：包装只是在出口处换皮，诊断信息一点不丢。
    /// 关掉包装时这个字段被忽略，形状与裸 `detail` 完全一致。
    pub api_error: Option<ApiError>,
    /// 流式 body。为 `Some` 时 `body` 被忽略，写出口改用
    /// `transfer-encoding: chunked` 边算边发（HTTP/1.0 客户端则靠关闭连接界定）。
    ///
    /// 平时是 `None`：判空只是一次位测试，热路径几乎零成本。
    pub stream: Option<StreamBody>,
    /// 协议升级处理器。为 `Some` 时服务端写完头（**必须是 `101`**）就把这条
    /// 连接交给闭包，之后不再走 HTTP 循环，连接在闭包返回后关闭。
    ///
    /// 平时是 `None`：同样是位测试。WebSocket 走的就是这条通道
    /// （`rsboot-ws` 负责握手与帧），核心只负责"把头写出去、把字节流递过去"。
    pub upgrade: Option<UpgradeBody>,
}

impl Response {
    pub fn new(status: Status) -> Self {
        Self {
            status,
            headers: Headers::new(),
            body: Vec::new(),
            api_error: None,
            stream: None,
            upgrade: None,
        }
    }

    pub fn ok() -> Self {
        Self::new(Status::OK)
    }

    /// 已是序列化好的字节，避免再套一层 `Value`。
    pub fn json_with(bytes: &[u8], status: Status) -> Self {
        let mut r = Self {
            status,
            headers: Headers::new(),
            body: bytes.to_vec(),
            api_error: None,
            stream: None,
            upgrade: None,
        };
        r.headers
            .insert_static("content-type", "application/json; charset=utf-8");
        r
    }

    /// 直接接管调用方已拼好的字节，**零拷贝**。
    ///
    /// `json_with` 末尾有一次 `to_vec()`：调用方刚分配好 buffer 又被拷一遍，
    /// 在统一响应体这种"本来就要逐段拼字节"的路径上纯属白拷。
    pub fn json_owned(body: Vec<u8>, status: Status) -> Self {
        let mut r = Self {
            status,
            headers: Headers::new(),
            body,
            api_error: None,
            stream: None,
            upgrade: None,
        };
        r.headers
            .insert_static("content-type", "application/json; charset=utf-8");
        r
    }

    pub fn json(bytes: &[u8]) -> Self {
        Self::json_with(bytes, Status::OK)
    }

    pub fn text(body: impl Into<String>) -> Self {
        let s = body.into();
        let mut r = Self {
            status: Status::OK,
            headers: Headers::new(),
            body: s.into_bytes(),
            api_error: None,
            stream: None,
            upgrade: None,
        };
        r.headers
            .insert_static("content-type", "text/plain; charset=utf-8");
        r
    }

    /// HTML 响应。`/docs` 这类内置页面用；业务要回 HTML 也走它。
    ///
    /// 不设 `content-security-policy`：文档页要在浏览器里 fetch 自己的
    /// `/openapi.json` 并执行内联脚本，任何严格 CSP 都会把它锁死。
    pub fn html(body: impl Into<String>) -> Self {
        let s = body.into();
        let mut r = Self {
            status: Status::OK,
            headers: Headers::new(),
            body: s.into_bytes(),
            api_error: None,
            stream: None,
            upgrade: None,
        };
        r.headers
            .insert_static("content-type", "text/html; charset=utf-8");
        r
    }

    /// 分块输出：头先发出去，body 由闭包一块一块算出来。
    ///
    /// 为什么值得占一个字段：SSE、日志尾随、大 CSV 导出、AI 流式回复，
    /// 这些都没法在 handler 里先拼成 `Vec<u8>` 再返回——要么内存爆，要么
    /// 首字节等到算完才出。chunked 是 HTTP/1.1 给出的标准答案。
    ///
    /// 闭包里必须**自己处理错误**：头已经发出去了，状态码改不了了，
    /// 这里返回 `Err` 只会让连接被断开（客户端看到不完整的流）。
    pub fn stream<F>(status: Status, f: F) -> Self
    where
        F: Fn(&mut dyn ChunkSink) -> std::io::Result<()> + Send + Sync + 'static,
    {
        let mut r = Self::new(status);
        r.stream = Some(StreamBody::new(f));
        r
    }

    /// 有没有流式 body。
    pub fn is_stream(&self) -> bool {
        self.stream.is_some()
    }

    /// 把连接交给 `f`：写完头就切换到字节流模式。
    ///
    /// **状态码必须是 `101`**（或其它 RFC 允许切换协议的 `1xx`），否则写出口
    /// 会把它当成普通响应 + 一个没人调用的闭包，客户端只会看到"响应体不见了"。
    /// 这里不 panic 也不改状态码：状态码是调用方的声明，框架只负责别把 `101`
    /// 写成带 `content-length: 0` 的怪东西。
    ///
    /// 闭包拿到 `&mut dyn Duplex`，返回即关闭连接；因此它通常是一条长连接的
    /// 全部生命周期。读阻塞时协程会让出，与普通 handler 一样不占 worker。
    ///
    /// ```ignore
    /// Response::new(Status::SWITCHING_PROTOCOLS)
    ///     .with_header("upgrade", "websocket")
    ///     .with_header("sec-websocket-accept", accept)
    ///     .on_upgrade(move |io| {
    ///         let mut buf = [0u8; 1024];
    ///         let n = io.read(&mut buf)?;
    ///         io.write_all(&buf[..n])
    ///     })
    /// ```
    pub fn on_upgrade<F>(mut self, f: F) -> Self
    where
        F: Fn(&mut dyn Duplex) -> std::io::Result<()> + Send + Sync + 'static,
    {
        self.upgrade = Some(UpgradeBody::new(f));
        self
    }

    /// 这条响应是不是一次协议升级。
    pub fn is_upgrade(&self) -> bool {
        self.upgrade.is_some()
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        // 非法名/值静默丢弃是有意的：构造期的头来自代码而非用户输入，
        // 但值里可能拼进了用户数据，此时"不写入"比"panic"安全。
        self.headers.insert(name, value);
        self
    }

    pub fn with_status(mut self, status: Status) -> Self {
        self.status = status;
        self
    }
}

impl IntoResponse for Response {
    fn into_response(self) -> Response {
        self
    }
}

impl IntoResponse for Status {
    fn into_response(self) -> Response {
        Response::new(self)
    }
}

impl IntoResponse for String {
    fn into_response(self) -> Response {
        Response::text(self)
    }
}

impl IntoResponse for Vec<u8> {
    fn into_response(self) -> Response {
        let mut r = Response::new(Status::OK);
        r.headers.insert("content-type", "application/octet-stream");
        r.body = self;
        r
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        self.to_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_sets_content_type() {
        let r = Response::json(b"{\"a\":1}");
        assert_eq!(r.status, Status::OK);
        assert_eq!(
            r.headers.get("content-type"),
            Some("application/json; charset=utf-8")
        );
        assert_eq!(r.body, b"{\"a\":1}");
    }

    #[test]
    fn empty_body_gets_no_content() {
        assert_eq!(().into_response().status, Status::NO_CONTENT);
    }

    #[test]
    fn str_and_string_become_text() {
        let r = "hi".into_response();
        assert_eq!(
            r.headers.get("content-type"),
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(String::from("hi").into_response().body, b"hi");
    }

    #[test]
    fn header_with_crlf_is_dropped_not_panicked() {
        let r = Response::ok().with_header("x", "a\r\nb");
        assert!(r.headers.is_empty());
    }

    #[test]
    fn status_alone_is_a_valid_handler_return() {
        assert_eq!(Status::NOT_FOUND.into_response().status, Status::NOT_FOUND);
    }
}
