//! `Response::on_upgrade` 的载荷：把连接交出去的那个闭包。
//!
//! 和 `StreamBody` 同一套理由用 `Fn` 而不是 `FnOnce`：`Response` 是 `Clone`
//! （中间件到处在克隆），`FnOnce` 会让它编不过。区别是这条路径**真的只跑一次**
//! ——头写完连接就归闭包了，第二次调用根本不存在。
//!
//! 闭包拿到的是 `&mut dyn Duplex`，活到它返回为止；返回之后连接由服务端关闭。
//! 所以闭包里可以放心地写 `loop { … }` 做一条长连接，协程让出机制照常生效。

use super::duplex::Duplex;
use std::io;
use std::sync::Arc;

type UpgradeFn = dyn Fn(&mut dyn Duplex) -> io::Result<()> + Send + Sync;

/// 升级处理器。
#[derive(Clone)]
pub struct UpgradeBody(Arc<UpgradeFn>);

impl std::fmt::Debug for UpgradeBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UpgradeBody")
    }
}

impl UpgradeBody {
    /// 包一个升级处理器。
    pub fn new<F>(f: F) -> Self
    where
        F: Fn(&mut dyn Duplex) -> io::Result<()> + Send + Sync + 'static,
    {
        Self(Arc::new(f))
    }

    /// 调用处理器。只有服务端写出 `101` 之后才会走到这里。
    pub fn call(&self, io: &mut dyn Duplex) -> io::Result<()> {
        (self.0)(io)
    }
}
