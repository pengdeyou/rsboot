//! 负载均衡：轮询 / 随机 / 加权 / 最少连接 / 一致性哈希 / 灰度（对齐 gboot-cloud 的 balancer.go）。
//!
//! 零外部依赖：随机数用线程内 xorshift（够均衡用），一致性哈希用 FNV-1a。

use crate::instance::Instance;
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::Mutex;

/// 均衡策略。调用方保证候选非空且都健康。
pub trait Balancer: Send + Sync {
    fn pick(&self, instances: &[Arc<Instance>]) -> Option<Arc<Instance>>;
}

// ---- 线程内伪随机（xorshift64*，种子带线程标识避免各线程同序列）----
thread_local! {
    static RNG: Cell<u64> = Cell::new({
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15);
        // ThreadId 的 as_u64() 还是 unstable（thread_id_value）→ 用地址当熵源。
        let tid = &std::thread::current() as *const _ as usize as u64;
        let s = seed ^ tid.wrapping_mul(0x9E3779B97F4A7C15);
        if s == 0 { 1 } else { s }
    });
}

fn next_rand() -> u64 {
    RNG.with(|c| {
        let mut x = c.get();
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        c.set(x);
        x.wrapping_mul(0x2545F4914F6CDD1D)
    })
}

fn rand_below(n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    (next_rand() % n as u64) as usize
}

/// 轮询。
#[derive(Default)]
pub struct RoundRobin {
    counter: AtomicU64,
}

impl Balancer for RoundRobin {
    fn pick(&self, instances: &[Arc<Instance>]) -> Option<Arc<Instance>> {
        if instances.is_empty() {
            return None;
        }
        let idx = self.counter.fetch_add(1, Ordering::Relaxed);
        Some(instances[idx as usize % instances.len()].clone())
    }
}

/// 随机（等权）。
#[derive(Default)]
pub struct Random;

impl Balancer for Random {
    fn pick(&self, instances: &[Arc<Instance>]) -> Option<Arc<Instance>> {
        if instances.is_empty() {
            None
        } else {
            Some(instances[rand_below(instances.len())].clone())
        }
    }
}

/// 按权重随机（权重和为 0 时退化为等权）。
#[derive(Default)]
pub struct Weighted;

impl Balancer for Weighted {
    fn pick(&self, instances: &[Arc<Instance>]) -> Option<Arc<Instance>> {
        if instances.is_empty() {
            return None;
        }
        let total: u64 = instances.iter().map(|i| i.weight as u64).sum();
        if total == 0 {
            return Some(instances[rand_below(instances.len())].clone());
        }
        let mut roll = next_rand() % total;
        for instance in instances {
            if roll < instance.weight as u64 {
                return Some(instance.clone());
            }
            roll -= instance.weight as u64;
        }
        Some(instances.last().unwrap().clone())
    }
}

/// 最少连接（挑在途最少的）。
#[derive(Default)]
pub struct LeastConn {
    conns: Mutex<std::collections::HashMap<String, i32>>,
}

impl LeastConn {
    pub fn new() -> Self {
        Self::default()
    }

    /// 调用结束后归还一次在途（配合 `Cloud` 使用；直接用 balancer 时手动调）。
    pub fn inc(&self, instance: &Instance) {
        let mut m = self.conns.lock().unwrap();
        *m.entry(instance.id.clone()).or_insert(0) += 1;
    }

    pub fn done(&self, instance: &Instance) {
        let mut m = self.conns.lock().unwrap();
        if let Some(v) = m.get_mut(&instance.id) {
            if *v > 0 {
                *v -= 1;
            }
        }
    }
}

impl Balancer for LeastConn {
    fn pick(&self, instances: &[Arc<Instance>]) -> Option<Arc<Instance>> {
        if instances.is_empty() {
            return None;
        }
        let m = self.conns.lock().unwrap();
        let mut best = &instances[0];
        let mut best_count = *m.get(&best.id).unwrap_or(&0);
        for instance in &instances[1..] {
            let count = *m.get(&instance.id).unwrap_or(&0);
            if count < best_count {
                best = instance;
                best_count = count;
            }
        }
        Some(best.clone())
    }
}

/// FNV-1a 32 位（与 Go 的 hash/fnv 一致）。
fn fnv1a_32(s: &str) -> u32 {
    let mut h: u32 = 0x811C9DC5;
    for b in s.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h
}

/// 一致性哈希：同一个 key 总落到同一实例，扩容只迁移少部分流量。
pub struct HashRing {
    /// 每个实例的虚拟节点数（默认 160）。
    pub replicas: usize,
}

impl Default for HashRing {
    fn default() -> Self {
        Self { replicas: 160 }
    }
}

impl HashRing {
    pub fn pick_by(&self, instances: &[Arc<Instance>], key: &str) -> Option<Arc<Instance>> {
        if instances.is_empty() {
            return None;
        }
        let replicas = if self.replicas == 0 {
            160
        } else {
            self.replicas
        };
        let mut ring: Vec<(u32, usize)> = Vec::with_capacity(instances.len() * replicas);
        for (idx, instance) in instances.iter().enumerate() {
            for r in 0..replicas {
                ring.push((fnv1a_32(&format!("{}#{}", instance.id, r)), idx));
            }
        }
        ring.sort_by_key(|p| p.0);
        let hash = fnv1a_32(key);
        let pos = ring.partition_point(|p| p.0 < hash);
        let idx = ring[pos % ring.len()].1;
        Some(instances[idx].clone())
    }
}

impl Balancer for HashRing {
    /// 没给 key 时用第一个实例的 id 当 key（退化为「固定 key」）。
    fn pick(&self, instances: &[Arc<Instance>]) -> Option<Arc<Instance>> {
        let key = instances.first().map(|i| i.id.clone())?;
        self.pick_by(instances, &key)
    }
}

/// 灰度：metadata 里 `version` == 目标版本时按百分比分流，其余走委托策略。
pub struct Canary {
    version: String,
    percent: u32,
    delegate: Box<dyn Balancer>,
}

impl Canary {
    pub fn new(version: impl Into<String>, percent: u32) -> Self {
        Self {
            version: version.into(),
            percent,
            delegate: Box::new(RoundRobin::default()),
        }
    }

    pub fn with_delegate(mut self, delegate: impl Balancer + 'static) -> Self {
        self.delegate = Box::new(delegate);
        self
    }

    /// 按服务挑：先在**灰度版本**的实例里按百分比试，命中就返回，否则走委托。
    pub fn choose(&self, instances: &[Arc<Instance>]) -> Option<Arc<Instance>> {
        if instances.is_empty() {
            return None;
        }
        if self.percent > 0 {
            let canaries: Vec<Arc<Instance>> = instances
                .iter()
                .filter(|i| i.meta("version") == Some(self.version.as_str()))
                .cloned()
                .collect();
            if !canaries.is_empty() && next_rand() % 100 < self.percent as u64 {
                return Some(canaries[rand_below(canaries.len())].clone());
            }
        }
        self.delegate.pick(instances)
    }
}

impl Balancer for Canary {
    fn pick(&self, instances: &[Arc<Instance>]) -> Option<Arc<Instance>> {
        self.choose(instances)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool() -> Vec<Arc<Instance>> {
        vec![
            Instance::of("s", "h1", 1),
            Instance::of("s", "h2", 2),
            Instance::of("s", "h3", 3),
        ]
    }

    #[test]
    fn round_robin_cycles() {
        let b = RoundRobin::default();
        let p = pool();
        let picks: Vec<String> = (0..6)
            .map(|_| b.pick(&p).unwrap().host.clone())
            .collect();
        assert_eq!(picks, vec!["h1", "h2", "h3", "h1", "h2", "h3"]);
    }

    #[test]
    fn hash_ring_is_stable() {
        let b = HashRing::default();
        let p = pool();
        let a = b.pick_by(&p, "user-42").unwrap().id.clone();
        let c = b.pick_by(&p, "user-42").unwrap().id.clone();
        assert_eq!(a, c);
    }

    #[test]
    fn least_conn_picks_lowest() {
        let b = LeastConn::new();
        let p = pool();
        b.inc(&p[0]);
        b.inc(&p[0]);
        assert_eq!(b.pick(&p).unwrap().host, "h2");
        b.done(&p[0]);
    }

    #[test]
    fn canary_hundred_always_hits() {
        let mut p = pool();
        let mut meta = std::collections::HashMap::new();
        meta.insert("version".into(), "v2".into());
        p.push(Instance::new("s", "canary", 4, 1, meta));

        let b = Canary::new("v2", 100);
        let picked = b.choose(&p).unwrap();
        assert_eq!(picked.host, "canary");
    }

    #[test]
    fn empty_pool_returns_none() {
        assert!(RoundRobin::default().pick(&[]).is_none());
        assert!(Random.pick(&[]).is_none());
    }
}
