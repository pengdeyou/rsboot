use super::*;

/// `pop` 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pop {
    Ready(Item),
    /// 还轮不到你：要么所有站都在冷却，要么队列空了但还有别的 worker 在路上。
    /// `Ready` 之后必须 `release`，否则这条会一直算"在路上"。
    Wait(Duration),
    /// 真的空了：队列没活，也没有任何 worker 在飞。这时候退出是安全的。
    Empty,
}
