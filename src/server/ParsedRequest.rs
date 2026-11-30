use super::*;

#[derive(Debug)]
pub struct ParsedRequest<'a> {
    pub method: Method,
    pub target: Target<'a>,
    pub version: u8,
    pub headers: Headers<'a>,
    pub body_len: BodyLen,
    /// `Connection: close` 或 HTTP/1.0 未要求 keep-alive
    pub close: bool,
}
