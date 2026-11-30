use super::*;

/// `*mut Task` 的裸载体。协程本身不跨线程，跨线程传递的只有"唤醒"这件事，

/// 而唤醒走的是带锁队列，因此可以断言 Send + Sync。

#[derive(Clone, Copy)]

pub struct TaskPtr(pub *mut Task);

impl TaskPtr {

    /// 取任务引用。

    ///

    /// # Safety

    ///

    /// 指针必须指向一个仍然存活的任务，且调用者所在线程是它的属主 worker。

    pub unsafe fn get<'a>(self) -> &'a Task {

        unsafe { &*self.0 }

    }

}
