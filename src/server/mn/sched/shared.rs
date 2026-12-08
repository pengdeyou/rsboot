use super::*;

/// 一个 worker 的跨线程入口：别人往这里投"该醒了"。
pub struct Shared {
    pub(crate) queue: Mutex<VecDeque<TaskPtr>>,
    pub(crate) waker: Waker,
}

impl Shared {
    pub fn new(waker: Waker) -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(VecDeque::new()),
            waker,
        })
    }

    /// 跨线程投递：必须叫醒可能正睡在 `epoll_wait` 里的 worker。
    pub(crate) fn push(&self, t: TaskPtr) {
        self.queue.lock().unwrap().push_back(t);
        self.waker.notify();
    }

    /// 同线程投递：worker 此刻正在跑，队列自己在下一轮 `pump` 里就能取到，
    /// **不需要**叫醒自己。`notify()` 是一次 `write(eventfd)` 系统调用——
    /// 在这台 VM 上约 0.5 µs，而它本来发生在每请求的 spawn 路径上。
    pub(crate) fn push_quiet(&self, t: TaskPtr) {
        self.queue.lock().unwrap().push_back(t);
    }

    pub(crate) fn pop(&self) -> Option<TaskPtr> {
        self.queue.lock().unwrap().pop_front()
    }

    pub(crate) fn len(&self) -> usize {
        self.queue.lock().unwrap().len()
    }
}
