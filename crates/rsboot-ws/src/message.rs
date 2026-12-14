//! 一条完整的应用消息（分片已经重组好）。

/// 收到的或要发送的一条消息。
///
/// 帧是传输细节，业务只该看到这个——分片重组、`ping`/`pong`、关闭握手
/// 都在 `Conn` 里消化掉了。所以一个 `Text` 可能来自若干帧，也可能只有一帧。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// UTF-8 文本。**已经校验过**：非 UTF-8 的文本帧在 `recv` 里就变成
    /// 协议错误（`1007`），不会把这个 `String` 交出来。
    Text(String),
    /// 二进制。
    Binary(Vec<u8>),
}

impl Message {
    /// 文本消息。
    pub fn text(s: impl Into<String>) -> Self {
        Message::Text(s.into())
    }

    /// 二进制消息。
    pub fn binary(b: impl Into<Vec<u8>>) -> Self {
        Message::Binary(b.into())
    }

    /// 文本视图：二进制返回 `None`。
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Message::Text(s) => Some(s),
            Message::Binary(_) => None,
        }
    }

    /// 字节视图：文本按 UTF-8 字节给。
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Message::Text(s) => s.as_bytes(),
            Message::Binary(b) => b,
        }
    }

    /// 是文本还是二进制。
    pub fn is_text(&self) -> bool {
        matches!(self, Message::Text(_))
    }
}

#[cfg(test)]
mod tests {
    use super::Message;

    #[test]
    fn views_agree() {
        let t = Message::text("hi");
        assert!(t.is_text());
        assert_eq!(t.as_text(), Some("hi"));
        assert_eq!(t.as_bytes(), b"hi");

        let b = Message::binary(vec![1u8, 2]);
        assert!(!b.is_text());
        assert_eq!(b.as_text(), None);
        assert_eq!(b.as_bytes(), &[1, 2]);
    }
}
