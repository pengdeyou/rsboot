//! 熔断器（三态：CLOSED / OPEN / HALF_OPEN）—— 行为规范 M01~M07 ✓。
//!
//! 判定口径是**失败率 + 最小调用数** ✓（M02 ✓）—— 不是连续失败计数 ✓
//! （连续计数会被"成功一次就清零"骗过去 ✓）。
//!
//! **没有后台定时线程** ✓ —— 状态在每次调用前**惰性推进** ✓（M04 ✓）。
//!
//! 熔断的目的不是「快速失败」本身，而是**不让已经坏掉的下游继续被压** ✓。

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 熔断状态 ✓。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakerState {
    /// 正常放行 ✓。
    Closed,
    /// 快速失败 ✓。
    Open,
    /// 试探恢复 ✓。
    HalfOpen,
}

impl BreakerState {
    /// 小写状态名 ✓（跨语言一致 ✓）。
    pub fn as_str(self) -> &'static str {
        match self {
            BreakerState::Closed => "closed",
            BreakerState::Open => "open",
            BreakerState::HalfOpen => "half-open",
        }
    }
}

/// 熔断打开时抛出的错误 ✓（M07 ✓）。
#[derive(Debug, Clone)]
pub struct BreakerOpenError {
    /// 熔断器名 ✓（便于定位 ✓）。
    pub name: String,
    /// 被拒绝时的状态 ✓。
    pub state: &'static str,
}

impl std::fmt::Display for BreakerOpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "熔断器已打开：{}（状态 {}）", self.name, self.state)
    }
}

impl std::error::Error for BreakerOpenError {}

struct Inner {
    state: BreakerState,
    calls: u64,
    failures: u64,
    opened_at: Option<Instant>,
    probes: u32,
}

/// 熔断器 ✓（M01~M07 ✓）。
pub struct Breaker {
    /// 失败率阈值（百分比 1~100 ✓ M02 ✓）。
    pub failure_rate_threshold: u32,
    /// 判定前的最小调用数 ✓（M02 ✓）。
    pub minimum_calls: u32,
    /// 打开持续时间 ✓（M03 ✓）。
    pub cooldown: Duration,
    /// 半开状态最多试探调用数 ✓（M05 ✓）。
    pub half_open_max_calls: u32,
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for Breaker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Breaker")
            .field("failure_rate_threshold", &self.failure_rate_threshold)
            .field("minimum_calls", &self.minimum_calls)
            .field("cooldown", &self.cooldown)
            .field("half_open_max_calls", &self.half_open_max_calls)
            .finish()
    }
}

impl Default for Breaker {
    /// 默认参数 ✓（M03 ✓：50% / 20 次 / 10 秒 / 3 个探针 ✓）。
    fn default() -> Self {
        Self::new()
    }
}

impl Breaker {
    /// 默认熔断器 ✓（M03 ✓）。
    pub fn new() -> Self {
        Self::with_config(50, 20, Duration::from_secs(10), 3)
    }

    /// 按参数新建 ✓。
    pub fn with_config(
        failure_rate_threshold: u32,
        minimum_calls: u32,
        cooldown: Duration,
        half_open_max_calls: u32,
    ) -> Self {
        Self {
            failure_rate_threshold: if failure_rate_threshold == 0 {
                50
            } else {
                failure_rate_threshold
            },
            minimum_calls: if minimum_calls == 0 { 20 } else { minimum_calls },
            cooldown: if cooldown.is_zero() {
                Duration::from_secs(10)
            } else {
                cooldown
            },
            half_open_max_calls: if half_open_max_calls == 0 {
                3
            } else {
                half_open_max_calls
            },
            inner: Mutex::new(Inner {
                state: BreakerState::Closed,
                calls: 0,
                failures: 0,
                opened_at: None,
                probes: 0,
            }),
        }
    }

    /// 判断这次调用是否放行 ✓（M01 ✓ M04 ✓ M05 ✓ M07 ✓）。
    ///
    /// 打开时返回 false ✓ —— **调用方不要打下游** ✓。
    pub fn allow(&self) -> bool {
        let mut inner = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.advance(&mut inner);
        match inner.state {
            BreakerState::Closed => true,
            BreakerState::Open => false,
            BreakerState::HalfOpen => {
                if inner.probes >= self.half_open_max_calls {
                    false
                } else {
                    inner.probes += 1;
                    true
                }
            }
        }
    }

    /// 记一次成功 ✓（M05 ✓ M06 ✓）。
    pub fn record_success(&self) {
        // M04：记结果前也**惰性推进** ✓（否则冷却期到了但状态还是 open ✗）
        let mut inner = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.advance(&mut inner);
        if inner.state == BreakerState::HalfOpen {
            self.reset(&mut inner);
            inner.state = BreakerState::Closed;
            return;
        }
        if inner.state == BreakerState::Closed {
            inner.calls += 1;
            // M02：失败率要**持续评估** ✓ —— 成功也可能是"最后一次触发" ✓
            if inner.calls >= self.minimum_calls as u64
                && inner.failures * 100 / inner.calls >= self.failure_rate_threshold as u64
            {
                self.trip(&mut inner);
            }
        }
    }

    /// 记一次失败 ✓（M02 ✓）。
    pub fn record_failure(&self) {
        // M04：记结果前也**惰性推进** ✓
        let mut inner = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.advance(&mut inner);
        if inner.state == BreakerState::HalfOpen {
            self.trip(&mut inner);
            return;
        }
        inner.calls += 1;
        inner.failures += 1;
        if inner.calls >= self.minimum_calls as u64
            && inner.failures * 100 / inner.calls >= self.failure_rate_threshold as u64
        {
            self.trip(&mut inner);
        }
    }

    /// 当前状态 ✓（读取时也**惰性推进** ✓ M04 ✓）。
    pub fn state(&self) -> BreakerState {
        let mut inner = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.advance(&mut inner);
        inner.state
    }

    /// 累计调用数 ✓。
    pub fn calls(&self) -> u64 {
        match self.inner.lock() {
            Ok(inner) => inner.calls,
            Err(poisoned) => poisoned.into_inner().calls,
        }
    }

    /// 累计失败数 ✓。
    pub fn failures(&self) -> u64 {
        match self.inner.lock() {
            Ok(inner) => inner.failures,
            Err(poisoned) => poisoned.into_inner().failures,
        }
    }

    /// 强制重置为 closed ✓（运维/测试用 ✓ M06 ✓）。
    pub fn reset_state(&self) {
        let mut inner = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.reset(&mut inner);
        inner.state = BreakerState::Closed;
    }

    /// 惰性推进 ✓（M04 ✓ 调用方持锁 ✓）。
    fn advance(&self, inner: &mut Inner) {
        if inner.state == BreakerState::Open {
            if let Some(opened_at) = inner.opened_at {
                if opened_at.elapsed() >= self.cooldown {
                    inner.state = BreakerState::HalfOpen;
                    inner.probes = 0;
                }
            }
        }
    }

    /// 打开熔断 ✓（调用方持锁 ✓）。
    fn trip(&self, inner: &mut Inner) {
        inner.state = BreakerState::Open;
        inner.opened_at = Some(Instant::now());
        inner.probes = 0;
    }

    /// 清空统计 ✓（M06 ✓ 调用方持锁 ✓）。
    fn reset(&self, inner: &mut Inner) {
        inner.calls = 0;
        inner.failures = 0;
        inner.probes = 0;
    }
}
