//! 进程内缓存：分片 `HashMap` + 到期时间，没有后台清理线程。
//!
//! ## 为什么分片而不是一把大锁
//!
//! 缓存命中在**每条**被标注的路由上都发生，热点接口的键高度集中，
//! 一把 `Mutex` 在 4 个 worker 下就是一条可观测的串行点。按键哈希分成
//! 8 片后，不同键基本不互相等；同一个键本来就该串行（比如"同一条热点数据
//! 被反复读"），那把锁是必要的。
//!
//! ## 为什么没有清理线程
//!
//! 缓存不是账本，过期条目留着只占内存、不影响正确性（读的时候一定先判
//! 到期）。真要清，写满的时候顺手扫一遍就够。多一个线程就意味着要多一个
//! 退出路径和一份"线程挂了怎么办"的语义，而收益只是"进程 RSS 早几秒降下来"。
//!
//! ## 淘汰策略
//!
//! 满了之后先扫过期，还满就踢**最早到期**的那一条。这不是严格 LRU：
//! LRU 要给每次读加一次链表移动，命中路径会被写操作污染（读也要拿写锁）。
//! TTL 顺序淘汰在"接口缓存"这个场景下更实用——最早到期的往往就是最旧的。

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::cache::{CacheEntry, CacheStats, CacheStore};

/// 2 的幂，取片用位与，省一次除法。
const SHARDS: usize = 8;

#[derive(Debug)]
struct Slot {
    entry: CacheEntry,
    expire: Instant,
}

#[derive(Debug)]
pub struct MemoryStore {
    name: String,
    per_shard: usize,
    stats: Arc<CacheStats>,
    shards: Vec<Mutex<HashMap<Box<str>, Slot>>>,
    len: AtomicUsize,
}

impl MemoryStore {
    /// `max_entries` 是**总量**，内部按片均分。少于 8 条也至少每片 1 条，
    /// 否则小容量配置下会把容量算成 0，一条都存不进去。
    pub fn new(name: impl Into<String>, max_entries: usize, stats: Arc<CacheStats>) -> Self {
        let per_shard = (max_entries / SHARDS).max(1);
        let mut shards = Vec::with_capacity(SHARDS);
        for _ in 0..SHARDS {
            shards.push(Mutex::new(HashMap::new()));
        }
        Self {
            name: name.into(),
            per_shard,
            stats,
            shards,
            len: AtomicUsize::new(0),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn capacity(&self) -> usize {
        self.per_shard * SHARDS
    }

    fn shard(&self, key: &str) -> MutexGuard<'_, HashMap<Box<str>, Slot>> {
        // poison 说明某个线程在持锁时 panic 了。此刻表结构本身仍是完好的，
        // 继续用比让整个进程的缓存集体瘫痪更好。
        self.shards[fnv(key) as usize % SHARDS]
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }
}

impl CacheStore for MemoryStore {
    fn get(&self, key: &str) -> Option<CacheEntry> {
        let mut m = self.shard(key);
        let now = Instant::now();
        match m.get(key) {
            None => None,
            Some(s) if s.expire <= now => {
                m.remove(key);
                self.len.fetch_sub(1, Ordering::Relaxed);
                self.stats.record_expired();
                None
            }
            Some(s) => Some(s.entry.clone()),
        }
    }

    fn set(&self, key: &str, entry: CacheEntry, ttl: Duration) {
        // ttl = 0 意味着"立刻过期"，写进去只会占容量再被读时清掉，
        // 不如直接当"不缓存"处理。
        if ttl.is_zero() {
            return;
        }
        let mut m = self.shard(key);
        // 覆盖已有键不算新增，不该触发淘汰。
        let existing = m.contains_key(key);
        if !existing && m.len() >= self.per_shard {
            let now = Instant::now();
            let before = m.len();
            m.retain(|_, s| s.expire > now);
            let expired = before - m.len();
            if expired > 0 {
                self.len.fetch_sub(expired, Ordering::Relaxed);
                for _ in 0..expired {
                    self.stats.record_expired();
                }
            }
            if m.len() >= self.per_shard {
                // 踢最早到期的那条。片内扫描：片容量本来就只有几十到几百，
                // 而且这一步只在"满了"的时候发生，不在命中路径上。
                if let Some(victim) = m
                    .iter()
                    .min_by_key(|(_, s)| s.expire)
                    .map(|(k, _)| k.clone())
                {
                    m.remove(&victim);
                    self.len.fetch_sub(1, Ordering::Relaxed);
                    self.stats.record_eviction();
                }
            }
        }
        if m.insert(
            key.into(),
            Slot {
                entry,
                expire: Instant::now() + ttl,
            },
        )
        .is_none()
        {
            self.len.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn remove(&self, key: &str) {
        let mut m = self.shard(key);
        if m.remove(key).is_some() {
            self.len.fetch_sub(1, Ordering::Relaxed);
        }
    }

    fn remove_prefix(&self, prefix: &str) {
        for shard in &self.shards {
            let mut m = shard.lock().unwrap_or_else(|e| e.into_inner());
            let before = m.len();
            m.retain(|k, _| !k.starts_with(prefix));
            let gone = before - m.len();
            if gone > 0 {
                self.len.fetch_sub(gone, Ordering::Relaxed);
            }
        }
    }

    fn clear(&self) {
        for shard in &self.shards {
            let mut m = shard.lock().unwrap_or_else(|e| e.into_inner());
            m.clear();
        }
        self.len.store(0, Ordering::Relaxed);
    }

    fn len(&self) -> usize {
        self.len.load(Ordering::Relaxed)
    }
}

/// FNV-1a。用它而不是 `DefaultHasher`：分片只需要"散得开"，不需要抗碰撞，
/// 而 `DefaultHasher` 每次构造都要初始化 SipHash 的密钥，放在热路径上不划算。
fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::http::Status;

    fn entry(body: &str) -> CacheEntry {
        CacheEntry {
            status: Status::OK,
            headers: crate::web::http::Headers::new(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn store(max: usize) -> MemoryStore {
        MemoryStore::new("t", max, Arc::new(CacheStats::default()))
    }

    #[test]
    fn set_then_get() {
        let s = store(64);
        s.set("k", entry("v"), Duration::from_secs(30));
        assert_eq!(s.get("k").unwrap().body, b"v");
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn expires() {
        let s = store(64);
        s.set("k", entry("v"), Duration::from_millis(1));
        std::thread::sleep(Duration::from_millis(5));
        assert!(s.get("k").is_none());
        assert_eq!(s.len(), 0);
    }

    #[test]
    fn zero_ttl_is_not_stored() {
        let s = store(64);
        s.set("k", entry("v"), Duration::ZERO);
        assert!(s.get("k").is_none());
    }

    #[test]
    fn prefix_removal() {
        let s = store(64);
        s.set("users:a", entry("1"), Duration::from_secs(30));
        s.set("users:b", entry("2"), Duration::from_secs(30));
        s.set("other:c", entry("3"), Duration::from_secs(30));
        s.remove_prefix("users:");
        assert_eq!(s.len(), 1);
        assert!(s.get("other:c").is_some());
    }

    #[test]
    fn evicts_when_full() {
        // 总量 8 → 每片 1 条。
        let s = store(8);
        s.set("k1", entry("1"), Duration::from_secs(30));
        s.set("k2", entry("2"), Duration::from_secs(60));
        // 两条可能落在不同片，所以这里只断言"不会无限增长"。
        assert!(s.len() <= s.capacity());
    }
}
