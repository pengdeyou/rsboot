//! 缓存后端接口。
//!
//! ## 为什么是 trait 而不是"全家都塞进内存实现"
//!
//! 单机内存缓存够用，但"接口缓存"这个词在真实部署里几乎必然长成两种东西：
//! 单机进程内（现在这个 `MemoryStore`），和多实例共享（Redis / Memcached）。
//! 提前留一层 trait，换后端时不用改任何一行 handler，也不用改宏展开出来的代码。
//!
//! 接口刻意只到"键 → 整条响应"，**不做** `get_or_insert(闭包)`：
//! 那个签名看起来更方便，但它要求把 `&mut Request` 传进闭包，跟宏展开里
//! "先查、再执行 handler、再写"的三段式对不上，而且极易写出持锁跑 handler
//! 的死锁。三段式留在 [`super::Cache`] 里，这里只认读写。

use std::time::Duration;

use crate::cache::CacheEntry;

pub trait CacheStore: Send + Sync + std::fmt::Debug {
    /// 取一条。**过期的必须返回 `None`**，调用方不需要自己判过期。
    fn get(&self, key: &str) -> Option<CacheEntry>;

    /// 写一条，`ttl` 从写入时刻算起。
    fn set(&self, key: &str, entry: CacheEntry, ttl: Duration);

    fn remove(&self, key: &str);

    /// 删掉所有以 `prefix` 开头的键。用于"改了一条记录，整组列表都失效"。
    fn remove_prefix(&self, prefix: &str);

    fn clear(&self);

    fn len(&self) -> usize;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
