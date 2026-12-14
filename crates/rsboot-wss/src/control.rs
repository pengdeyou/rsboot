//! 处理器对一条连接的去留做的决定。

use rsboot_ws::CloseCode;

/// 处理完一个事件之后，这条连接接下来怎么办。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// 继续收下一条。
    Continue,
    /// 主动关掉这条连接：先发一个带 `code` 的关闭帧，再把协程收掉。
    ///
    /// `reason` 会写进关闭帧（`rsboot-ws` 那边保证截断在 123 字节且不切断
    /// 多字节字符）。
    Close(CloseCode, &'static str),
}
