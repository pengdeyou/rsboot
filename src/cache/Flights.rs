//! 回源登记处（single-flight）：同一个键只放一个请求去查库，其余等它的结果。
//!
//! ## 为什么需要它
//!
//! 缓存没命中时，一百个并发请求会同时打一百次数据库。TTL 越长窗口越小，
//! 但"冷启动/刚失效"那一刻的冲击始终存在，且恰好发生在最不该出事的时刻
//! （写热门数据之后、服务刚重启）。
//!
//! ## 为什么不是"首请求占坑、其余在锁上等"
//!
//! 这个进程里 handler 跑在**协程**上，worker 线程只有几条。在 `Mutex`/`Condvar`
//! 上等会焊死整条 worker 线程——等 50ms 的跟随请求能把一台机器打成"所有人都慢"。
//! 所以等待方走的是"睡 1ms 再看一眼"：`rsboot::sleep` 在协程里只让出执行权，
//! 线程继续处理别的连接。代价是 1ms 粒度，收益是不会因为一个慢查询带崩吞吐。
//!
//! ## 记账
//!
//! 只登记"正在算"这一个事实，不登记"算到哪一步"。跟随方醒来先看缓存：
//! - 缓存里有 → 直接返回（`coalesced` +1）
//! - 缓存里没有且领头方已结束 → 说明那条响应本身不该缓存（非 2xx、带
//!   `set-cookie` 等），跟随方自己算（`abandoned` +1）
//!
//! 这条分支保证了"领头方算出来的是错误响应"时，跟随方不会集体拿到 500 ——
//! 它们会各自去查，至少有人能拿到正确结果。

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[derive(Debug)]
pub(crate) struct Flight {
    done: AtomicBool,
}

impl Flight {
    fn new() -> Self {
        Self {
            done: AtomicBool::new(false),
        }
    }

    pub(crate) fn is_done(&self) -> bool {
        self.done.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn mark_done(&self) {
        self.done.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// 登记结果。`Led` 拿到的飞行自己负责收尾。
pub(crate) enum Entry {
    Led(Arc<Flight>),
    Joined(Arc<Flight>),
}

#[derive(Debug)]
pub struct Flights {
    map: Mutex<HashMap<Box<str>, Arc<Flight>>>,
}

impl Flights {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            map: Mutex::new(HashMap::new()),
        })
    }

    /// 抢占或加入。**判断和登记在同一把锁里**，否则两个请求会同时认为自己是
    /// 领头方（先查空、再各自 insert），单飞就失效了。
    pub(crate) fn enter(self: &Arc<Self>, key: &str) -> Entry {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        match m.get(key) {
            Some(f) => Entry::Joined(Arc::clone(f)),
            None => {
                let f = Arc::new(Flight::new());
                m.insert(key.into(), Arc::clone(&f));
                Entry::Led(f)
            }
        }
    }

    /// 领头方收尾。只删"自己那一个"：同键可能已经被下一轮请求重新登记了，
    /// 按 key 无脑删会把别人的飞行抹掉，那些跟随方就会一直等到超时。
    pub(crate) fn retire(&self, key: &str, flight: &Arc<Flight>) {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let mine = matches!(m.get(key), Some(f) if Arc::ptr_eq(f, flight));
        if mine {
            m.remove(key);
        }
    }

    /// 正在飞的键数（运维看板用：一直不为 0 说明有慢查询在堆积）。
    pub fn in_flight(&self) -> usize {
        self.map.lock().map(|m| m.len()).unwrap_or(0)
    }
}
