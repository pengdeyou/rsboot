//! 帧类型（RFC 6455 §5.2 的低 4 位）。

/// 帧的操作码。`0x3–0x7` 与 `0xB–0xF` 是保留值，收到就按协议错误处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpCode {
    /// 分片消息的后续片
    Continue,
    /// UTF-8 文本
    Text,
    /// 二进制
    Binary,
    /// 关闭握手
    Close,
    /// 心跳请求，对端必须回 `Pong`
    Ping,
    /// 心跳应答
    Pong,
}

impl OpCode {
    pub(crate) fn as_u8(self) -> u8 {
        match self {
            OpCode::Continue => 0x0,
            OpCode::Text => 0x1,
            OpCode::Binary => 0x2,
            OpCode::Close => 0x8,
            OpCode::Ping => 0x9,
            OpCode::Pong => 0xA,
        }
    }

    /// 保留位返回 `None`——不能"当成未知类型的普通帧"放过去，
    /// 那等于把扩展协商的语义丢了，后面解出来的字节全是错的。
    pub(crate) fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x0 => Some(OpCode::Continue),
            0x1 => Some(OpCode::Text),
            0x2 => Some(OpCode::Binary),
            0x8 => Some(OpCode::Close),
            0x9 => Some(OpCode::Ping),
            0xA => Some(OpCode::Pong),
            _ => None,
        }
    }

    /// 控制帧：必须 FIN、载荷 ≤ 125 字节、可以插在分片消息中间。
    pub(crate) fn is_control(self) -> bool {
        (self.as_u8() & 0x8) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::OpCode;

    #[test]
    fn round_trips() {
        for op in [
            OpCode::Continue,
            OpCode::Text,
            OpCode::Binary,
            OpCode::Close,
            OpCode::Ping,
            OpCode::Pong,
        ] {
            assert_eq!(OpCode::from_u8(op.as_u8()), Some(op));
        }
    }

    #[test]
    fn reserved_opcodes_are_rejected() {
        for v in [0x3u8, 0x7, 0xB, 0xF] {
            assert_eq!(OpCode::from_u8(v), None, "{v:#x}");
        }
    }

    #[test]
    fn control_frames_carry_the_high_bit() {
        assert!(OpCode::Close.is_control());
        assert!(OpCode::Ping.is_control());
        assert!(OpCode::Pong.is_control());
        assert!(!OpCode::Text.is_control());
        assert!(!OpCode::Continue.is_control());
    }
}
