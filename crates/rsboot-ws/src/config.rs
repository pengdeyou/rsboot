//! 每条连接共享的运行参数（由 `Ws` 构建器填一次）。

use std::time::Duration;

/// 一条 WebSocket 连接的行为参数。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Config {
    /// 单条消息的上限（分片重组后也算它）。
    pub(crate) max_message: usize,
    /// 空闲时多久发一次 `ping`；`ZERO` 表示关掉心跳。
    pub(crate) ping_interval: Duration,
}
