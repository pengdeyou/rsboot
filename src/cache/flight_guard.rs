//! 领头方的收尾凭据。**靠 Drop 收尾**，不靠显式调用。
//!
//! 原因很实际：handler 可能 `return` 在任意一行、也可能 panic。任何"记得调
//! `finish()`"的约定都会在这些路径上漏掉，而漏掉的后果不是少一次统计，是
//! 跟随方一直等到超时、期间每次请求都自己去查库——单飞静默失效。
//!
//! Drop 在栈展开时同样会跑，所以 panic 路径也是安全的。

use std::sync::Arc;

use crate::cache::flights::Flight;
use crate::cache::Flights;

pub struct FlightGuard {
    flights: Arc<Flights>,
    key: Box<str>,
    flight: Arc<Flight>,
    finished: bool,
}

impl FlightGuard {
    pub(crate) fn new(flights: Arc<Flights>, key: &str, flight: Arc<Flight>) -> Self {
        Self {
            flights,
            key: key.into(),
            flight,
            finished: false,
        }
    }

    /// 提前收尾（等同 `drop`，只是说起来更明确）。之后 `Drop` 不再重复通知。
    pub fn finish(mut self) {
        self.retire();
    }

    fn retire(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        // 先标 done 再摘登记：跟随方看到 done 时会再查一次缓存，
        // 此时领头方写的值已经在里面了（写发生在 drop 之前）。
        self.flight.mark_done();
        self.flights.retire(&self.key, &self.flight);
    }
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        self.retire();
    }
}

impl std::fmt::Debug for FlightGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlightGuard")
            .field("key", &self.key)
            .field("finished", &self.finished)
            .finish()
    }
}
