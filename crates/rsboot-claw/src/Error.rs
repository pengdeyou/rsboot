/// 出错种类。爬虫对错误的态度是"记一笔、跳过、继续"，所以这里只需要能分类。
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// 响应头/状态行不合语法
    Protocol(String),
    /// 不支持的 scheme（目前只剩 `ftp://` 之类）
    UnsupportedScheme(String),
    /// TLS 握手或记录层失败
    Tls(String),
    /// 响应体超过上限
    BodyTooLarge {
        limit: usize,
    },
    /// 重定向超过上限
    TooManyRedirects(usize),
    /// 连不上
    Connect(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Protocol(m) => write!(f, "protocol: {m}"),
            Error::UnsupportedScheme(s) => write!(f, "unsupported scheme: {s}"),
            Error::Tls(m) => write!(f, "tls: {m}"),
            Error::BodyTooLarge { limit } => write!(f, "body too large (> {limit} bytes)"),
            Error::TooManyRedirects(n) => write!(f, "too many redirects (> {n})"),
            Error::Connect(m) => write!(f, "connect: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// 复用的连接被对端悄悄关掉时会出现这几种错误。区分出来才能只对它们重试。
    pub(crate) fn is_stale_connection(&self) -> bool {
        match self {
            Error::Io(e) => matches!(
                e.kind(),
                std::io::ErrorKind::UnexpectedEof
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::BrokenPipe
            ),
            Error::Protocol(m) => m == "empty response" || m == "truncated headers",
            _ => false,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
