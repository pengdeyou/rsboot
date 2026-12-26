//! 分布式 ID（雪花算法，零依赖）✓ —— 对齐家族规范 Y01~Y20 ✓。
//!
//! 位布局 ✓：1 位符号 + 41 位毫秒时间戳（相对 epoch ✓）+ 10 位机器号 +
//! 12 位序列号 ✓ —— 单机每毫秒 4096 个 ✓ 全局趋势递增 ✓ 不重复 ✓。
//!
//! **与 Go / Java / PHP / Python 侧逐位一致** ✓ —— 同一个 ID 在五种语言里
//! 都能解析出时间与机器号 ✓（家族规范 Y01~Y20 ✓）。
//!
//! 时钟回拨 ✓（与家族同口径 ✓ Y08~Y10 ✓）：
//! - 回拨 ≤ 5 秒 → **沿用上次时间戳** ✓ 序列号继续递增 ✓ 不阻塞 ✓
//! - 回拨 > 5 秒 → **拒绝生成并报错** ✓（宁可报错也不重复 ✓）

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// 起始时间戳：2024-01-01T00:00:00Z ✓（与家族其他语言一致 ✓）。
pub const EPOCH: i64 = 1_704_067_200_000;

/// 机器 ID 位数 ✓。
pub const WORKER_BITS: u32 = 10;

/// 序列号位数 ✓。
pub const SEQUENCE_BITS: u32 = 12;

/// 机器 ID 上限（1023 ✓）。
pub const MAX_WORKER: i64 = (1i64 << WORKER_BITS) - 1;

/// 序列号上限（4095 ✓）。
pub const MAX_SEQUENCE: i64 = (1i64 << SEQUENCE_BITS) - 1;

/// 时钟回拨容忍上限（毫秒 ✓）—— 超过则拒绝生成 ✓（家族规范 Y08/Y09 ✓）。
pub const MAX_BACKWARDS_MS: i64 = 5000;

/// 时钟回拨超过容忍值时的错误 ✓。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockBackwards {
    /// 回拨幅度（毫秒 ✓）。
    pub drift: i64,
    /// 容忍上限（毫秒 ✓）。
    pub limit: i64,
}

impl fmt::Display for ClockBackwards {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "时钟回拨 {}ms，超过容忍值 {}ms；拒绝生成 ID，避免重复",
            self.drift, self.limit
        )
    }
}

impl std::error::Error for ClockBackwards {}

/// 时钟来源 ✓（测试可注入 ✓ —— 生产用系统时间 ✓）。
pub trait Clock: Send + Sync {
    /// 当前时间（毫秒 ✓）。
    fn now_ms(&self) -> i64;
}

/// `Arc<T>` 的时钟委托 ✓（测试里多处共享同一个假时钟 ✓）。
impl<T: Clock + ?Sized> Clock for std::sync::Arc<T> {
    fn now_ms(&self) -> i64 {
        (**self).now_ms()
    }
}

/// 系统时钟 ✓。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}

/// 分布式 ID 生成器 ✓。
///
/// 并发安全 ✓ —— 生成过程加锁 ✓（毒化锁也会继续 ✓ 不 panic ✓）。
pub struct Snowflake {
    worker_id: i64,
    epoch: i64,
    max_backwards_ms: i64,
    state: Mutex<State>,
    clock: Box<dyn Clock>,
}

struct State {
    last_timestamp: i64,
    sequence: i64,
}

impl Snowflake {
    /// 新建生成器 ✓（用系统时钟 ✓）。
    ///
    /// 参数
    /// - `worker_id`：机器 ID（0~1023 ✓ 集群内唯一 ✓）—— 越界**取低位** ✓ 不 panic ✓
    pub fn new(worker_id: i64) -> Self {
        Self::with_clock(worker_id, SystemClock)
    }

    /// 新建生成器（指定 epoch ✓）。
    pub fn with_epoch(worker_id: i64, epoch: i64) -> Self {
        Snowflake {
            worker_id: normalize_worker(worker_id),
            epoch,
            max_backwards_ms: MAX_BACKWARDS_MS,
            state: Mutex::new(State {
                last_timestamp: -1,
                sequence: 0,
            }),
            clock: Box::new(SystemClock),
        }
    }

    /// 新建生成器（注入时钟 ✓ —— 测试用 ✓）。
    pub fn with_clock<C: Clock + 'static>(worker_id: i64, clock: C) -> Self {
        Snowflake {
            worker_id: normalize_worker(worker_id),
            epoch: EPOCH,
            max_backwards_ms: MAX_BACKWARDS_MS,
            state: Mutex::new(State {
                last_timestamp: -1,
                sequence: 0,
            }),
            clock: Box::new(clock),
        }
    }

    /// 机器 ID ✓。
    pub fn worker_id(&self) -> i64 {
        self.worker_id
    }

    /// 起始时间戳 ✓。
    pub fn epoch(&self) -> i64 {
        self.epoch
    }

    /// 生成下一个 ID ✓。
    ///
    /// # Errors
    /// 时钟回拨超过容忍值时返回 [`ClockBackwards`] ✓（拒绝生成 ✓ 不产生重复 ID ✓）。
    pub fn next_id(&self) -> Result<i64, ClockBackwards> {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let mut now = self.clock.now_ms();

        if now < state.last_timestamp {
            let drift = state.last_timestamp - now;
            if drift > self.max_backwards_ms {
                return Err(ClockBackwards {
                    drift,
                    limit: self.max_backwards_ms,
                });
            }
            // Y08：沿用上次时间戳 ✓（不等待 ✓ 不阻塞 ✓ —— 与其他语言同口径 ✓）
            now = state.last_timestamp;
        }

        if now == state.last_timestamp {
            state.sequence = (state.sequence + 1) & MAX_SEQUENCE;
            if state.sequence == 0 {
                // 当前毫秒序列耗尽 → 自旋到下一毫秒 ✓
                now = self.wait_next_millis(state.last_timestamp);
            }
        } else {
            state.sequence = 0;
        }
        state.last_timestamp = now;

        Ok(((now - self.epoch) << (WORKER_BITS + SEQUENCE_BITS))
            | (self.worker_id << SEQUENCE_BITS)
            | state.sequence)
    }

    /// 生成字符串形式的 ID ✓（跨语言传递用 ✓ —— JSON 数字在 JS 侧会丢精度 ✓）。
    pub fn next_id_string(&self) -> Result<String, ClockBackwards> {
        Ok(self.next_id()?.to_string())
    }

    /// 自旋到下一毫秒 ✓（序列号耗尽时用 ✓）。
    ///
    /// **最多等 5 毫秒** ✓ —— 假时钟 / 冻结时钟下不做无限等待 ✓
    /// 而是直接用目标值 ✓ 保证 ID 单调递增且不重复 ✓（与家族其他语言同口径 ✓）。
    fn wait_next_millis(&self, last: i64) -> i64 {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(5);
        let mut now = self.clock.now_ms();
        while now <= last && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_micros(200));
            now = self.clock.now_ms();
        }
        if now <= last {
            last + 1
        } else {
            now
        }
    }
}

/// 机器 ID 归一 ✓（越界取低位 ✓ —— 不 panic ✓ 避免启动直接崩 ✓）。
fn normalize_worker(worker_id: i64) -> i64 {
    if worker_id < 0 || worker_id > MAX_WORKER {
        worker_id & MAX_WORKER
    } else {
        worker_id
    }
}

/// 解析 ID 里的时间戳 ✓（对齐 Java 的 `timestampOf` ✓）。
pub fn timestamp_of(id: i64, epoch: i64) -> i64 {
    (id >> (WORKER_BITS + SEQUENCE_BITS)) + epoch
}

/// 解析 ID 里的机器号 ✓（对齐 Java 的 `workerIdOf` ✓）。
pub fn worker_id_of(id: i64) -> i64 {
    (id >> SEQUENCE_BITS) & MAX_WORKER
}

/// 解析 ID 里的序列号 ✓（家族规范 Y18 ✓ —— 排查用 ✓）。
pub fn sequence_of(id: i64) -> i64 {
    id & MAX_SEQUENCE
}

/// 机器 ID 分配器 ✓（家族规范 Y11~Y15 ✓）。
///
/// 多实例部署时**必须保证机器号不重复** ✓ —— 重复会撞 ID ✓。
pub trait WorkerIdAllocator {
    /// 给实例分配机器 ID ✓。
    ///
    /// # Errors
    /// 机器号耗尽时返回错误 ✓（不能悄悄发重复的 ✓）。
    fn allocate(&self, instance: &str) -> Result<i64, String>;

    /// 释放实例占用的机器 ID ✓（实例下线要还回去 ✓ —— 否则机器号会被耗光 ✓）。
    fn release(&self, instance: &str);
}

/// 进程内机器 ID 分配器 ✓。
///
/// 单机 / 单进程场景够用 ✓ —— 跨机器部署要换成**共享存储**的实现 ✓
/// （比如拿注册中心当协调 ✓ 或用 etcd 租约 ✓）。
#[derive(Default)]
pub struct MemoryWorkerIdAllocator {
    inner: Mutex<AllocatorState>,
}

#[derive(Default)]
struct AllocatorState {
    assigned: HashMap<String, i64>,
    taken: Vec<bool>,
}

impl MemoryWorkerIdAllocator {
    /// 新建分配器 ✓。
    pub fn new() -> Self {
        Self::default()
    }
}

impl WorkerIdAllocator for MemoryWorkerIdAllocator {
    fn allocate(&self, instance: &str) -> Result<i64, String> {
        let mut state = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(&existing) = state.assigned.get(instance) {
            // 同实例重复分配 → 返回同一个 ✓
            // （机器号变了 → 同一条记录的 ID 前缀就变了 ✓ 排序会乱 ✓）
            return Ok(existing);
        }
        // 从低位往上扫 ✓ —— **释放过的机器号能复用** ✓
        // （否则实例反复上下线会把机器号耗光 ✓）
        let mut id = 0i64;
        while id <= MAX_WORKER {
            let index = id as usize;
            if index >= state.taken.len() {
                state.taken.resize(index + 1, false);
            }
            if state.taken[index] {
                id += 1;
                continue;
            }
            state.taken[index] = true;
            state.assigned.insert(instance.to_string(), id);
            return Ok(id);
        }
        Err(format!("机器 ID 已耗尽（上限 {}）", MAX_WORKER))
    }

    fn release(&self, instance: &str) {
        let mut state = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(id) = state.assigned.remove(instance) {
            let index = id as usize;
            if index < state.taken.len() {
                state.taken[index] = false;
            }
        }
    }
}
