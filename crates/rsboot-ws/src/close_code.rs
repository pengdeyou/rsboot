//! 关闭状态码（RFC 6455 §7.4.1）。

/// 关闭帧里的两字节状态码。
///
/// `1005` / `1006` / `1015` 是**保留码**：它们只能出现在本地错误信息里，
/// 绝不能写进线上帧——所以 `Conn::close` 遇到这三个会换成 `1000`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseCode(pub u16);

impl CloseCode {
    /// 正常关闭。
    pub const NORMAL: CloseCode = CloseCode(1000);
    /// 服务端要下线 / 浏览器页面正在卸载。
    pub const GOING_AWAY: CloseCode = CloseCode(1001);
    /// 协议错误：帧格式、掩码、RSV、分片顺序……
    pub const PROTOCOL_ERROR: CloseCode = CloseCode(1002);
    /// 收到了本实现不支持的数据类型。
    pub const UNSUPPORTED: CloseCode = CloseCode(1003);
    /// 对端没带状态码就关了（**只用于本地报告**）。
    pub const NO_STATUS: CloseCode = CloseCode(1005);
    /// 连接异常断开，没有关闭帧（**只用于本地报告**）。
    pub const ABNORMAL: CloseCode = CloseCode(1006);
    /// 文本帧不是合法 UTF-8。
    pub const INVALID_PAYLOAD: CloseCode = CloseCode(1007);
    /// 业务层拒绝（鉴权、权限、配额）。
    pub const POLICY_VIOLATION: CloseCode = CloseCode(1008);
    /// 消息太大。
    pub const TOO_BIG: CloseCode = CloseCode(1009);
    /// 服务端内部错误。
    pub const INTERNAL_ERROR: CloseCode = CloseCode(1011);

    /// 这个码能不能写进线上帧。
    pub(crate) fn is_sendable(self) -> bool {
        !matches!(self.0, 1005 | 1006 | 1015) && (1000..=4999).contains(&self.0)
    }
}

impl std::fmt::Display for CloseCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::CloseCode;

    #[test]
    fn reserved_codes_are_not_sendable() {
        assert!(!CloseCode::NO_STATUS.is_sendable());
        assert!(!CloseCode::ABNORMAL.is_sendable());
        assert!(CloseCode::NORMAL.is_sendable());
        assert!(CloseCode(4000).is_sendable(), "应用自定义段 4000–4999");
    }
}
