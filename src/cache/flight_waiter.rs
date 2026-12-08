//! 跟随方：等领头方把值放进缓存，然后直接拿。
//!
//! 等待方式见 [`super::Flights`] 的模块文档：**睡 1ms 再看一眼**，
//! 不在锁上等——这个进程的 handler 跑在协程上，线程只有几条，
//! 阻塞等待会连带把别人的请求一起拖住。
//!
//! 醒来（或被超时叫醒）时一定**先看缓存，再看 done 标记**：领头方的写入
//! 发生在标 done 之前，所以这个顺序不会漏掉刚到手的值。

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::cache::flights::Flight;
use crate::cache::{CacheEntry, CacheStats, CacheStore};

/// 轮询间隔。1ms 是"协程让出一次"的量级：再短就是空转，再长会让
/// 一组并发请求的完成时间拉出可见的阶梯。
const POLL: Duration = Duration::from_millis(1);

pub struct FlightWaiter {
    flight: Arc<Flight>,
    store: Arc<dyn CacheStore>,
    key: Box<str>,
    stats: Arc<CacheStats>,
    max_wait: Duration,
}

impl FlightWaiter {
    pub(crate) fn new(
        flight: Arc<Flight>,
        key: &str,
        store: Arc<dyn CacheStore>,
        stats: Arc<CacheStats>,
        max_wait: Duration,
    ) -> Self {
        Self {
            flight,
            store,
            key: key.into(),
            stats,
            max_wait,
        }
    }

    /// 等到值或等到放弃。返回 `None` 表示"该自己算了"。
    pub(crate) fn wait(self) -> Option<CacheEntry> {
        let deadline = Instant::now() + self.max_wait;
        loop {
            if let Some(e) = self.store.get(&self.key) {
                self.stats.record_coalesced();
                return Some(e);
            }
            if self.flight.is_done() {
                // 领头方结束了但缓存里没有：那条响应本身不该缓存
                // （非 2xx / 带 set-cookie / no-store）。别把它的失败
                // 复制给一批人，各自去算。
                self.stats.record_abandoned();
                return None;
            }
            if Instant::now() >= deadline {
                // 慢查询兜底：宁可重复算一次，也不让请求无限挂着。
                self.stats.record_abandoned();
                return None;
            }
            // 超时前睡的时间不超过剩余额度，避免"最后一次 sleep 又睡过头"。
            let left = deadline.saturating_duration_since(Instant::now());
            crate::sleep(POLL.min(left));
        }
    }
}

impl std::fmt::Debug for FlightWaiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlightWaiter")
            .field("key", &self.key)
            .field("max_wait", &self.max_wait)
            .finish()
    }
}
