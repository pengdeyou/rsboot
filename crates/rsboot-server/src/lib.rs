//! rsboot-server —— rsboot 的服务器运行时（对齐 gboot-server 的分层）。
//!
//! 核心 `rsboot::Server` 管监听 / worker / 排水 / 信号；这里在它上面加一层
//! **应用级运行时**：启动钩子 → 就绪 → 阻塞运行 → 排水（readyz 变 503）→
//! 停止钩子逆序执行。核心包不碰的「生命周期编排」在这里。
//!
//! ```ignore
//! use rsboot_server::Runtime;
//! use std::sync::Arc;
//! use std::sync::atomic::AtomicBool;
//!
//! let shutdown_flag = Arc::new(AtomicBool::new(false));
//! // let core_server = rsboot::Server::bind(...)?;  // 已经 bind 好的核心 server
//! // let mut rt = Runtime::new(shutdown_flag, core_server);
//! // rt.on_start(|| { println!("started"); Ok(()) });
//! // rt.on_stop(|| { println!("stopped"); Ok(()) });
//! // rt.run()?;  // 阻塞到 shutdown 置位
//! ```
//!
//! 钩子返回 `Result<(), String>` —— 启动钩子失败会阻止监听，停止钩子失败会上报。

use rsboot::{Server, ServeStatus, ServeState};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// 运行时错误。
#[derive(Debug)]
pub enum RuntimeError {
    /// 核心 server 启动失败。
    Serve(rsboot::Error),
    /// 钩子失败。
    Hook(String),
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RuntimeError::Serve(e) => write!(f, "server 运行失败: {e}"),
            RuntimeError::Hook(s) => write!(f, "生命周期钩子失败: {s}"),
        }
    }
}
impl std::error::Error for RuntimeError {}

type Hook = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

/// 服务器运行时。
pub struct Runtime {
    shutdown: Arc<AtomicBool>,
    server: Option<Server>,
    status: ServeStatus,
    start_hooks: Vec<Hook>,
    stop_hooks: Vec<Hook>,
    drain: Duration,
    readyz: Arc<AtomicBool>,
}

impl Runtime {
    /// 绑定关闭标志与核心 server。
    pub fn new(shutdown: Arc<AtomicBool>, server: Server) -> Self {
        Self {
            shutdown,
            server: Some(server),
            status: ServeStatus::new(),
            start_hooks: Vec::new(),
            stop_hooks: Vec::new(),
            drain: Duration::ZERO,
            readyz: Arc::new(AtomicBool::new(false)),
        }
    }

    /// 用给定的状态句柄构造（共享给 handler 做 readiness 探针）。
    pub fn with_status(mut self, status: ServeStatus) -> Self {
        self.status = status;
        self
    }

    /// 注册启动钩子（按注册顺序执行）。
    pub fn on_start<F>(&mut self, hook: F) -> &mut Self
    where
        F: Fn() -> Result<(), String> + Send + Sync + 'static,
    {
        self.start_hooks.push(Arc::new(hook));
        self
    }

    /// 注册停止钩子（关闭时**逆序**执行）。
    pub fn on_stop<F>(&mut self, hook: F) -> &mut Self
    where
        F: Fn() -> Result<(), String> + Send + Sync + 'static,
    {
        self.stop_hooks.push(Arc::new(hook));
        self
    }

    /// 排水期时长：先置 Draining（readyz 变 false），等这段时间再真正停。
    pub fn drain(mut self, d: Duration) -> Self {
        self.drain = d;
        self
    }

    /// readyz 句柄：handler 用它决定 /readyz 返回 200 还是 503。
    pub fn readyz(&self) -> Arc<AtomicBool> {
        self.readyz.clone()
    }

    /// 当前服务状态。
    pub fn state(&self) -> ServeState {
        self.status.state()
    }

    /// 启动并阻塞，直到 shutdown 置位。
    pub fn run(mut self) -> Result<(), RuntimeError> {
        // 1) 启动钩子（顺序）
        for hook in &self.start_hooks {
            hook().map_err(RuntimeError::Hook)?;
        }

        let server = self.server.take().expect("run 只能调用一次");
        // 把共享状态句柄接到核心 server，handler 从 Context 里能读到同一个状态
        let server = server.status(self.status.clone());

        // 2) 置就绪（先监听再就绪 —— 核心 Server::bind 已经监听好了）
        self.readyz.store(true, Ordering::Release);
        self.status.set(ServeState::Serving);

        // 3) 阻塞运行
        let result = server.run(self.shutdown.clone());

        // 4) 排水：readyz 变 false，状态 Draining，等 drain 预算
        self.readyz.store(false, Ordering::Release);
        self.status.set(ServeState::Draining);
        if !self.drain.is_zero() {
            std::thread::sleep(self.drain);
        }
        self.status.set(ServeState::Closing);

        // 5) 停止钩子逆序执行
        let mut first_err = None;
        for hook in self.stop_hooks.iter().rev() {
            if let Err(e) = hook() {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }

        match (result, first_err) {
            (Err(e), _) => Err(RuntimeError::Serve(e)),
            (Ok(()), Some(e)) => Err(RuntimeError::Hook(e)),
            (Ok(()), None) => Ok(()),
        }
    }

    /// 主动请求关闭（置位 shutdown 标志）。
    pub fn shutdown(flag: &AtomicBool) {
        flag.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_readyz_and_state() {
        let flag = Arc::new(AtomicBool::new(false));
        // 用一个不启动的 Runtime 测状态机（run 需要真的 Server，这里只测句柄）
        let rt = Runtime {
            shutdown: flag.clone(),
            server: None,
            status: ServeStatus::new(),
            start_hooks: Vec::new(),
            stop_hooks: Vec::new(),
            drain: Duration::ZERO,
            readyz: Arc::new(AtomicBool::new(false)),
        };
        assert_eq!(rt.state(), ServeState::Serving);
        assert!(!rt.readyz().load(Ordering::Relaxed));

        rt.readyz().store(true, Ordering::Release);
        rt.status.set(ServeState::Draining);
        assert!(rt.readyz().load(Ordering::Relaxed));
        assert_eq!(rt.state(), ServeState::Draining);
    }

    #[test]
    fn shutdown_sets_flag() {
        let flag = AtomicBool::new(false);
        Runtime::shutdown(&flag);
        assert!(flag.load(Ordering::Relaxed));
    }

    #[test]
    fn hooks_are_stored() {
        let flag = Arc::new(AtomicBool::new(false));
        let mut rt = Runtime {
            shutdown: flag,
            server: None,
            status: ServeStatus::new(),
            start_hooks: Vec::new(),
            stop_hooks: Vec::new(),
            drain: Duration::ZERO,
            readyz: Arc::new(AtomicBool::new(false)),
        };
        rt.on_start(|| Ok(())).on_stop(|| Ok(()));
        assert_eq!(rt.start_hooks.len(), 1);
        assert_eq!(rt.stop_hooks.len(), 1);
    }
}

/// 版本号。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
