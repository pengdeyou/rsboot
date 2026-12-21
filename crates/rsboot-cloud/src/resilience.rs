//! 韧性三件套：令牌桶限流 / 并发隔离舱 / 重试（对齐 gboot-cloud 的 resilience.go）。
//!
//! 顺序：先限流 → 再隔离 → 最后重试。舱满直接拒，不排队等（保护下游）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// 令牌桶限流（按 key 隔离，如 IP / 用户）。
pub struct Limiter {
    rate: f64,
    burst: f64,
    buckets: Mutex<HashMap<String, (f64, Instant)>>,
}

impl Limiter {
    /// permits_per_second ≤ 0 视为 1；burst ≤ 0 视为 ceil(rate)。
    pub fn new(permits_per_second: f64, burst: usize) -> Self {
        let rate = if permits_per_second <= 0.0 {
            1.0
        } else {
            permits_per_second
        };
        let burst = if burst == 0 {
            rate.ceil() as usize
        } else {
            burst
        };
        Self {
            rate,
            burst: burst as f64,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// 取一个令牌（不阻塞）。
    pub fn try_acquire(&self, key: &str) -> bool {
        self.try_acquire_n(key, 1)
    }

    /// 取 n 个令牌。
    pub fn try_acquire_n(&self, key: &str, permits: usize) -> bool {
        let permits = if permits == 0 { 1 } else { permits } as f64;
        let mut buckets = self.buckets.lock().unwrap();
        let now = Instant::now();
        let entry = buckets
            .entry(key.to_string())
            .or_insert((self.burst, now));
        let elapsed = now.duration_since(entry.1).as_secs_f64();
        if elapsed > 0.0 {
            entry.0 = (self.burst).min(entry.0 + elapsed * self.rate);
            entry.1 = now;
        }
        if entry.0 >= permits {
            entry.0 -= permits;
            true
        } else {
            false
        }
    }

    /// 当前可用令牌。
    pub fn available(&self, key: &str) -> f64 {
        let buckets = self.buckets.lock().unwrap();
        buckets.get(key).map(|e| e.0).unwrap_or(self.burst)
    }
}

/// 并发隔离舱：满了直接拒，不排队。
pub struct Bulkhead {
    limit: usize,
    in_use: Mutex<usize>,
}

impl Bulkhead {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: if limit == 0 { 1 } else { limit },
            in_use: Mutex::new(0),
        }
    }

    /// 占一个位。
    pub fn acquire(&self) -> bool {
        let mut n = self.in_use.lock().unwrap();
        if *n >= self.limit {
            false
        } else {
            *n += 1;
            true
        }
    }

    /// 归还一个位。
    pub fn release(&self) {
        let mut n = self.in_use.lock().unwrap();
        if *n > 0 {
            *n -= 1;
        }
    }

    pub fn in_use(&self) -> usize {
        *self.in_use.lock().unwrap()
    }
}

/// 重试策略（指数退避）。
pub struct Retry {
    /// **总尝试次数**（含首次 ✓ M14 ✓）—— times=1 表示不重试 ✓
    pub times: u32,
    /// 初始退避。
    pub backoff: Duration,
    /// 只对幂等操作重试 ✓（M16 ✓ 默认 true ✓ 生产上更安全 ✓）。
    pub idempotent_only: bool,
}

impl Retry {
    pub fn new(times: u32, backoff: Duration) -> Self {
        Self {
            times,
            backoff,
            idempotent_only: true,
        }
    }

    /// 只对幂等操作重试 ✓（M16 ✓）。
    pub fn idempotent_only(mut self, value: bool) -> Self {
        self.idempotent_only = value;
        self
    }

    /// 按策略执行；`attempt(n)` 返回 Ok 即停。全失败返回最后一次的 Err。
    /// 注意：Rust 没有 context 取消，退避用 `thread::sleep`（调用方控制总超时）。
    pub fn do_call<T, E, F>(&self, attempt: F) -> Result<T, E>
    where
        F: FnMut(u32) -> Result<T, E>,
    {
        self.do_call_idempotent(attempt, true)
    }

    /// 按策略执行；可指定本次操作是否幂等 ✓（M16 ✓）。
    ///
    /// 非幂等操作（写操作 ✓）**不重试** ✓ —— 重试可能重复扣款 ✓。
    pub fn do_call_idempotent<T, E, F>(&self, mut attempt: F, idempotent: bool) -> Result<T, E>
    where
        F: FnMut(u32) -> Result<T, E>,
    {
        let mut last = None;
        // M14：times 是总尝试次数（含首次 ✓）→ 循环 times 次 ✓
        let mut attempts = if self.times == 0 { 1 } else { self.times };
        // M16：只重试幂等操作 ✓（非幂等 → 只跑一次 ✓）
        if self.idempotent_only && !idempotent {
            attempts = 1;
        }
        for i in 0..attempts {
            if i > 0 {
                let shift = (i - 1).min(20);
                thread::sleep(self.backoff * (1u32 << shift));
            }
            match attempt(i) {
                Ok(v) => return Ok(v),
                Err(e) => last = Some(e),
            }
        }
        Err(last.expect("至少执行一次"))
    }
}

/// 韧性套件：按服务名挂规则（限流 / 隔离 / 重试）。
pub struct Resilience {
    policies: Mutex<HashMap<String, Arc<Policy>>>,
    defaults: Option<Arc<Policy>>,
}

/// 一组韧性规则。
pub struct Policy {
    pub limiter: Option<Arc<Limiter>>,
    pub bulkhead: Option<Arc<Bulkhead>>,
    pub retry: Option<Arc<Retry>>,
    /// 限流的客户端维度（默认用服务名）。
    pub key: String,
}

impl Policy {
    pub fn new() -> Self {
        Self {
            limiter: None,
            bulkhead: None,
            retry: None,
            key: String::new(),
        }
    }
    pub fn limiter(mut self, l: Arc<Limiter>) -> Self {
        self.limiter = Some(l);
        self
    }
    pub fn bulkhead(mut self, b: Arc<Bulkhead>) -> Self {
        self.bulkhead = Some(b);
        self
    }
    pub fn retry(mut self, r: Arc<Retry>) -> Self {
        self.retry = Some(r);
        self
    }
    pub fn key(mut self, k: impl Into<String>) -> Self {
        self.key = k.into();
        self
    }
}

impl Default for Policy {
    fn default() -> Self {
        Self::new()
    }
}

impl Resilience {
    pub fn new() -> Self {
        Self {
            policies: Mutex::new(HashMap::new()),
            defaults: None,
        }
    }

    /// 给某服务设规则（consuming builder，最后自己 `Arc::new`）。
    pub fn policy(mut self, service: impl Into<String>, p: Policy) -> Self {
        self.policies
            .get_mut()
            .unwrap()
            .insert(service.into(), Arc::new(p));
        self
    }

    /// 设默认规则（consuming builder）。
    pub fn defaults(mut self, p: Policy) -> Self {
        self.defaults = Some(Arc::new(p));
        self
    }

    fn policy_for(&self, service: &str) -> Option<Arc<Policy>> {
        let policies = self.policies.lock().unwrap();
        policies
            .get(service)
            .cloned()
            .or_else(|| self.defaults.clone())
    }

    /// 该服务是否配了策略 ✓（与 Go / Java 的 `Enabled` 同口径 ✓）。
    pub fn enabled(&self, service: &str) -> bool {
        self.policy_for(service).is_some()
    }

    /// 简化入口：按服务取规则，依次套限流 / 隔离 / 重试，给 Cloud 门面用。
    /// 被限流 / 舱满时返回调用方给的错误 `E`（由 `rejected` 提供）。
    pub fn call_simple<T, E, F>(
        &self,
        service: &str,
        mut action: F,
        rejected: impl Fn(&str) -> E,
    ) -> Result<T, E>
    where
        F: FnMut() -> Result<T, E>,
    {
        let policy = match self.policy_for(service) {
            Some(p) => p,
            None => return action(),
        };
        let key = if policy.key.is_empty() {
            service
        } else {
            &policy.key
        };
        if let Some(limiter) = &policy.limiter {
            if !limiter.try_acquire(key) {
                return Err(rejected("限流"));
            }
        }
        if let Some(bulkhead) = &policy.bulkhead {
            if !bulkhead.acquire() {
                return Err(rejected("隔离舱已满"));
            }
            let result = if let Some(retry) = &policy.retry {
                retry.do_call(|_| action())
            } else {
                action()
            };
            bulkhead.release();
            return result;
        }
        if let Some(retry) = &policy.retry {
            return retry.do_call(|_| action());
        }
        action()
    }
}

impl Default for Resilience {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_burst_then_refill() {
        let l = Limiter::new(10.0, 2);
        assert!(l.try_acquire("c"));
        assert!(l.try_acquire("c"));
        assert!(!l.try_acquire("c"));
        assert!(l.available("c") < 0.001);
        // 10/s → 补 1 个令牌约 100ms
        thread::sleep(Duration::from_millis(120));
        assert!(l.try_acquire("c"));
    }

    #[test]
    fn limiter_isolated_by_key() {
        let l = Limiter::new(1.0, 1);
        assert!(l.try_acquire("a"));
        assert!(l.try_acquire("b"));
    }

    #[test]
    fn bulkhead_rejects_when_full() {
        let b = Bulkhead::new(1);
        assert!(b.acquire());
        assert!(!b.acquire());
        assert_eq!(b.in_use(), 1);
        b.release();
        assert!(b.acquire());
    }

    #[test]
    fn retry_stops_on_success() {
        let r = Retry::new(3, Duration::from_millis(1));
        let mut calls = 0;
        let v: Result<i32, ()> = r.do_call(|_| {
            calls += 1;
            if calls < 3 {
                Err(())
            } else {
                Ok(42)
            }
        });
        assert_eq!(v, Ok(42));
        assert_eq!(calls, 3);
    }
}
