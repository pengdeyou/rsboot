//! 回源登记的入场结果：**要么你去算，要么你等别人算**。
//!
//! 这个枚举是宏展开里唯一需要"分支"的地方，所以它必须只表达这两件事。
//! 加第三种状态（比如"命中了"）会让宏里多一条永远走不到的分支；
//! 命中在调用 `enter` 之前就已经由 `Cache::get` 处理掉了。

use crate::cache::{FlightGuard, FlightWaiter};

#[derive(Debug)]
pub enum Admission {
    /// 你抢到了这个键：算完之后 `Cache::finish` 写回并唤醒等待者。
    /// 什么都不写也要 `finish`/drop —— 否则等待者会一直等到超时。
    Leader(FlightGuard),
    /// 别人正在算：等他，拿到就返回，拿不到（他放弃缓存或超时）就自己算。
    Follower(FlightWaiter),
}
