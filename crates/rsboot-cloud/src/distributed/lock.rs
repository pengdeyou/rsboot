//! 分布式锁（零依赖，进程内实现）✓ —— 对齐家族规范 D01~D06 ✓。
//!
//! 语义要点 ✓：
//! - **不可重入** ✓（D04 ✓）—— 同一个 key 再拿一次直接失败 ✓
//! - **租约自动过期** ✓（D03 ✓）—— 持有者崩溃不留死锁 ✓
//! - **释放恰好一次** ✓（D02 ✓）—— 重复释放无副作用 ✓
//! - **只释放自己持有的** ✓（D02 ✓）—— 不能误删别人的锁 ✓
//! - **可见性查询** ✓（D06 ✓）

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 锁句柄 ✓（释放后再次释放无副作用 ✓）。
pub struct LockHandle {
    inner: Arc<MemoryLock>,
    key: String,
    token: String,
    released: std::cell::Cell<bool>,
}

impl LockHandle {
    /// 锁的键 ✓。
    pub fn key(&self) -> &str {
        &self.key
    }

    /// 释放锁 ✓（D02 ✓ —— **恰好一次** ✓ 重复释放无操作 ✓）。
    pub fn unlock(&self) {
        let mut inner = match self.inner.held.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if self.released.get() {
            // D02：重复释放**无操作** ✓ 不报错 ✓
            return;
        }
        if let Some(entry) = inner.get(&self.key) {
            if entry.token == self.token {
                inner.remove(&self.key);
            }
            // D02：释放别人的锁 → **拒绝** ✓（不能误删 ✓）
        }
        self.released.set(true);
    }
}

impl Drop for LockHandle {
    fn drop(&mut self) {
        if !self.released.get() {
            self.unlock();
        }
    }
}

/// 内存分布式锁 ✓（进程内实现 ✓ 语义与 Redis / 数据库版一致 ✓）。
pub struct MemoryLock {
    held: Mutex<HashMap<String, LockEntry>>,
    ttl: Duration,
}

struct LockEntry {
    at: Instant,
    token: String,
}

impl MemoryLock {
    /// 新建内存锁 ✓。
    ///
    /// 参数
    /// - ttl：租约时长 ✓（到期自动释放 ✓ D03 ✓）
    pub fn new(ttl: Duration) -> Self {
        Self {
            held: Mutex::new(HashMap::new()),
            ttl,
        }
    }

    /// 尝试加锁 ✓（不阻塞 ✓）。
    ///
    /// 返回
    /// - `Some(句柄)`：拿到锁 ✓
    /// - `None`：拿不到 ✓（已被别人持有 ✓ D01 ✓）
    pub fn try_lock(self: &Arc<Self>, key: &str) -> Option<LockHandle> {
        let mut held = match self.held.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.evict_expired(&mut held, key);
        if held.contains_key(key) {
            // D04：**不可重入** ✓ —— 同一个 key 再拿一次 → 失败 ✓
            return None;
        }
        let token = format!("{:x}", unique_token());
        held.insert(
            key.to_string(),
            LockEntry {
                at: Instant::now(),
                token: token.clone(),
            },
        );
        Some(LockHandle {
            inner: Arc::clone(self),
            key: key.to_string(),
            token,
            released: std::cell::Cell::new(false),
        })
    }

    /// 该键是否被锁着 ✓（D06 ✓ —— 可见性 ✓）。
    pub fn locked(&self, key: &str) -> bool {
        let mut held = match self.held.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.evict_expired(&mut held, key);
        held.contains_key(key)
    }

    /// 手动推进租约到**已过期** ✓（D03 ✓ —— 模拟持有者崩溃 ✓ 不用真等 ✓）。
    ///
    /// 参数
    /// - key：锁的键 ✓
    pub fn expire(&self, key: &str) {
        let mut held = match self.held.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(entry) = held.get_mut(key) {
            // 把持有时间推到过去 ✓ → 下次检查判定为已过期 ✓
            entry.at = Instant::now() - self.ttl - Duration::from_secs(1);
        }
    }

    /// 清理过期锁 ✓（D03 ✓）。
    fn evict_expired(&self, held: &mut HashMap<String, LockEntry>, key: &str) {
        if self.ttl.is_zero() {
            return;
        }
        if let Some(entry) = held.get(key) {
            if entry.at.elapsed() >= self.ttl {
                held.remove(key);
            }
        }
    }
}

/// 生成一个进程内唯一的 token ✓。
fn unique_token() -> u128 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::SeqCst);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u128)
        .unwrap_or(0);
    now.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(seq as u128)
}
