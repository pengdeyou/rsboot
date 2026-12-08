use super::*;

/// 队列里的一个待抓任务。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub url: Url,
    /// 距种子几跳。深度限制靠它，不做"路径深度"猜测。
    pub depth: u32,
    /// 从哪个页面发现它
    pub referer: Option<String>,
    /// 站内优先级，大的先抓（同分按入队顺序，FIFO）。
    /// 跨站不比较——按 host 轮转是礼貌的一部分，抢占会饿死慢站。
    pub priority: i32,
}
