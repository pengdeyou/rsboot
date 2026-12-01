//! 有栈协程：自研上下文切换，零第三方依赖。
//!
//! 只解决一件事：让一段**普通同步代码**在中途让出 CPU，之后再从原处继续。
//! 用户签名不变，没有 `async`、没有 `Send + 'static`、可以跨让出点借用 `&mut`——
//! 这些约束的根源是"状态机由编译器生成、必须跨 await 存活"，有栈协程没有这个前提。
//!
//! 切换语义（x86_64 SysV）：
//!   rsw_save_switch(from: *mut *mut u8, to: *const u8)
//!   保存当前 rsp 到 *from，跳到 to 指向的栈继续跑。
//!   保存/恢复 callee-saved：rbp rbx r12 r13 r14 r15。

use std::alloc::{alloc, dealloc, Layout};
use std::arch::global_asm;
use std::cell::{Cell, RefCell};
use std::time::Instant;

#[path = "TaskState.rs"]
pub mod task_state;
pub use task_state::TaskState;
#[path = "Task.rs"]
pub mod task;
pub use task::Task;
#[path = "TaskPtr.rs"]
pub mod task_ptr;
pub use task_ptr::TaskPtr;

/// 单条协程栈。固定大小便于验证；生产要按 Go 的做法做按需增长。
pub const STACK_SIZE: usize = 64 * 1024;
/// 每个 worker 线程缓存的空闲栈上限。协程数 ≈ 同时在跑的请求数，
/// 峰值过去后保留一部分复用，避免每次 `alloc/dealloc` 都打到全局分配器。
const POOL_MAX: usize = 256;

#[cfg(all(target_arch = "x86_64", not(target_os = "macos")))]
global_asm!(
    r#"
.globl rsw_save_switch
rsw_save_switch:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov [rdi], rsp
    mov rsp, rsi
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret

.globl rsw_entry_stub
rsw_entry_stub:
    mov rdi, r12
    call rsw_on_entry
    ud2
"#
);

// Mach-O 的符号带前导下划线：`extern "C" fn rsw_save_switch` 在 macOS 上解析成
// `_rsw_save_switch`，而 `.globl rsw_save_switch` 定义的是不带下划线的名字——
// 两边对不上，链接期就是 undefined symbol。
//
// 这段同样只在 macOS 编译，Linux 上被 cfg 排除，因此一直没暴露。
#[cfg(all(target_arch = "x86_64", target_os = "macos"))]
global_asm!(
    r#"
.globl _rsw_save_switch
_rsw_save_switch:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov [rdi], rsp
    mov rsp, rsi
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret

.globl _rsw_entry_stub
_rsw_entry_stub:
    mov rdi, r12
    call _rsw_on_entry
    ud2
"#
);

extern "C" {
    fn rsw_save_switch(from: *mut *mut u8, to: *const u8);
    fn rsw_entry_stub();
}

pub(crate) struct StackSlot {
    pub(crate) ptr: *mut u8,
    layout: Layout,
}

thread_local! {
    static POOL: RefCell<Vec<StackSlot>> = const { RefCell::new(Vec::new()) };
}

fn take_stack() -> StackSlot {
    if let Some(s) = POOL.with(|p| p.borrow_mut().pop()) {
        return s;
    }
    let layout = Layout::from_size_align(STACK_SIZE, 16).expect("栈布局");
    let ptr = unsafe { alloc(layout) };
    assert!(!ptr.is_null(), "协程栈分配失败");
    StackSlot { ptr, layout }
}

fn give_stack(s: StackSlot) {
    let (ptr, layout) = (s.ptr, s.layout);
    let kept = POOL.with(|p| {
        let mut p = p.borrow_mut();
        if p.len() < POOL_MAX {
            p.push(StackSlot { ptr, layout });
            true
        } else {
            false
        }
    });
    if !kept {
        unsafe { dealloc(ptr, layout) };
    }
}

unsafe impl Send for TaskPtr {}
unsafe impl Sync for TaskPtr {}

/// 回收协程：栈回池子。
///
/// # Safety
/// 只在 owner worker 里、确认 `Done` 之后调用；调用后指针立即失效。
pub unsafe fn destroy(task: TaskPtr) {
    let t = unsafe { Box::from_raw(task.0) };
    if let Some(slot) = t.stack.take() {
        give_stack(slot);
    }
}

/// 协程入口：由 `rsw_entry_stub` 调用，**永不返回**。
/// # Safety
/// 只允许由 `rsw_entry_stub` 以正确的栈现场调用，`task` 必须是活着的协程指针。
#[no_mangle]
pub unsafe extern "C" fn rsw_on_entry(task: *mut Task) {
    let t = unsafe { &*task };
    if let Some(f) = t.entry.take() {
        // panic 必须在协程栈内被吃掉：我们的帧是伪造的，
        // 一旦展开跨出这里，unwind 会沿错误的 rbp 链走下去直接炸掉进程。
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    }
    t.state.set(TaskState::Done);
    crate::server::mn::sched::finish_current_and_park()
}
