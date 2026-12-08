/// 处理完一个请求之后的去向。
#[derive(Debug, PartialEq, Eq)]
pub enum ConnOutcome {
    /// 还能继续接请求，把它放回队列让别人也有机会
    KeepAlive,
    /// 这条连接暂时没数据（空闲），协程可以退出，连接交回队列
    ///
    /// 与 `Closed` 的区别：连接还活着，`poll` 一有事件就该重新服务它。
    Idle,
    /// 该关了（对端要求 close、出错、或达到 `max_requests`）
    Closed,
}
