//! 缓存计数。挂在共享句柄上，所有 worker 一起累加。
//!
//! 用 `AtomicU64` 而不是"worker 各自累加、退出时汇总"：缓存命中率是
//! **运维要随时能看**的数字，等到进程退出才算术就没有意义了。
//! 代价是每次命中两条原子指令——在"省掉一次数据库查询"面前可以忽略。

use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Default)]
pub struct CacheStats {
    hits: AtomicU64,
    misses: AtomicU64,
    puts: AtomicU64,
    /// 判定为"不该缓存"而跳过的次数：非 GET、带凭证、`no-store`、非 2xx、流式。
    skips: AtomicU64,
    /// 容量淘汰掉的条目数。
    evictions: AtomicU64,
    /// 到点自然过期的条目数（读时发现）。
    expired: AtomicU64,
    /// 赶上别人正在回源、于是决定等的次数。
    waited: AtomicU64,
    /// 等到了、直接拿走别人算出的结果——**这才是单飞真正省掉的查询数**。
    coalesced: AtomicU64,
    /// 等了但对方没产出可缓存的结果（或超时），只好自己算。
    abandoned: AtomicU64,
}

impl CacheStats {
    pub fn record_hit(&self) {
        self.hits.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_miss(&self) {
        self.misses.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_put(&self) {
        self.puts.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_skip(&self) {
        self.skips.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_eviction(&self) {
        self.evictions.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_expired(&self) {
        self.expired.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_waited(&self) {
        self.waited.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_coalesced(&self) {
        self.coalesced.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_abandoned(&self) {
        self.abandoned.fetch_add(1, Ordering::Relaxed);
    }

    pub fn hits(&self) -> u64 {
        self.hits.load(Ordering::Relaxed)
    }

    pub fn misses(&self) -> u64 {
        self.misses.load(Ordering::Relaxed)
    }

    pub fn puts(&self) -> u64 {
        self.puts.load(Ordering::Relaxed)
    }

    pub fn skips(&self) -> u64 {
        self.skips.load(Ordering::Relaxed)
    }

    pub fn evictions(&self) -> u64 {
        self.evictions.load(Ordering::Relaxed)
    }

    pub fn expired(&self) -> u64 {
        self.expired.load(Ordering::Relaxed)
    }

    pub fn waited(&self) -> u64 {
        self.waited.load(Ordering::Relaxed)
    }

    pub fn coalesced(&self) -> u64 {
        self.coalesced.load(Ordering::Relaxed)
    }

    pub fn abandoned(&self) -> u64 {
        self.abandoned.load(Ordering::Relaxed)
    }

    /// 命中率。一次都没查过时返回 `None`——"0%"和"还没有样本"是两件事，
    /// 混在一起会让看板在刚启动时报出吓人的 0%。
    pub fn hit_rate(&self) -> Option<f64> {
        let hits = self.hits();
        let total = hits + self.misses();
        if total == 0 {
            None
        } else {
            Some(hits as f64 / total as f64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_rate_needs_samples() {
        let s = CacheStats::default();
        assert!(s.hit_rate().is_none());
        s.record_hit();
        s.record_miss();
        assert_eq!(s.hit_rate(), Some(0.5));
        assert_eq!(s.hits(), 1);
        assert_eq!(s.misses(), 1);
    }
}
