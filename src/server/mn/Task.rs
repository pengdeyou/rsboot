use super::*;

/// 一条协程。

#[repr(C)]

pub struct Task {

    /// 保存的栈指针。切换只认它。

    pub sp: Cell<*mut u8>,

    pub(crate) stack: Cell<Option<StackSlot>>,

    pub state: Cell<TaskState>,

    pub(crate) entry: Cell<Option<Box<dyn FnOnce()>>>,

    /// `sleep` 的到期时刻，由 worker 在协程完整让出后读取并登记定时器

    pub deadline: Cell<Option<Instant>>,

    /// 归属 worker。协程**绝不允许跨线程**：它可能正借用着 `!Send` 的 `Context`。

    pub owner: usize,

}

impl Task {

    pub fn new(f: impl FnOnce() + 'static, owner: usize) -> *mut Task {

        let slot = take_stack();

        let task = Box::into_raw(Box::new(Task {

            sp: Cell::new(std::ptr::null_mut()),

            stack: Cell::new(Some(slot)),

            state: Cell::new(TaskState::Runnable),

            entry: Cell::new(Some(Box::new(f))),

            deadline: Cell::new(None),

            owner,

        }));



        let slot_ptr = unsafe { (*task).stack.take().expect("栈已就位") };

        unsafe {

            let hi = slot_ptr.ptr.add(STACK_SIZE) as usize;

            let mut p = hi;

            p -= 8;

            *(p as *mut usize) = rsw_entry_stub as *const () as usize;

            p -= 8;

            *(p as *mut usize) = 0; // rbp

            p -= 8;

            *(p as *mut usize) = 0; // rbx

            p -= 8;

            *(p as *mut usize) = task as usize; // r12 = task

            p -= 8;

            *(p as *mut usize) = 0; // r13

            p -= 8;

            *(p as *mut usize) = 0; // r14

            p -= 8;

            *(p as *mut usize) = 0; // r15

            (*task).sp.set(p as *mut u8);

            (*task).stack.set(Some(slot_ptr));

        }

        task

    }



    /// # Safety

    /// `from` 必须是本线程上一个稳定存在的 `*mut u8` 槽位（切换会把当前 rsp 写进去）。

    pub unsafe fn resume(&self, from: *mut *mut u8) {

        unsafe { rsw_save_switch(from, self.sp.get()) };

    }



    /// 在协程内调用：保存现场、切到 `to`。

    ///

    /// 新 rsp 必须**由汇编直接写进 `self.sp`**。若先落到局部变量、等切回来再回填，

    /// worker 下次 resume 拿到的仍是旧值（初始栈顶），协程会永远从入口重跑。

    /// # Safety

    /// `to` 必须是某个已暂停协程（或本 worker）保存的合法栈指针。

    pub unsafe fn suspend(&self, to: *const u8) {

        unsafe { rsw_save_switch(self.sp.as_ptr(), to) };

    }



    pub fn is_done(&self) -> bool {

        self.state.get() == TaskState::Done

    }

}
