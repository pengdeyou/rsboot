//! 接口缓存：用 `#[cacheable]` / `#[cache_evict]` 标注路由，不用在 handler 里写查表。
//!
//! ## 和 Spring Boot 的对应关系
//!
//! | Spring | 这里 | 说明 |
//! | --- | --- | --- |
//! | `@Cacheable(value="users", key="#id")` | `#[cacheable(name = "users", key = "user:{id}")]` | `{id}` 先查路径参数、再查同名查询参数 |
//! | `@Cacheable(unless="#result == null")` | `#[cacheable(unless = "resp.body.is_empty()")]` | Rust 表达式，`resp` 是 `Response` |
//! | `@Cacheable(condition="#id > 0")` | `#[cacheable(condition = "req.query.is_empty()")]` | 只在 `req` / `ctx` 上求值，执行前判一次 |
//! | `@CacheEvict(value="users", allEntries=true)` | `#[cache_evict(name = "users", all = true)]` | 整命名空间清空 |
//! | `@CacheEvict(key="#id")` | `#[cache_evict(keys = ["user:{id}"])]` | 支持多个键，2xx 之后才删 |
//! | `@CacheEvict(beforeInvocation=true)` | `#[cache_evict(keys = [...], before = true)]` | 执行前删 |
//! | `spring.cache.type=redis` | `Cache::with_store("users", redis_store)` | 后端是 trait，换实现不改 handler |
//!
//! 差别只有一处，是刻意的：Spring 缓存**方法返回值**，这里缓存**整条响应**
//! （状态 + 头 + body）。理由见 [`CacheEntry`]。
//!
//! ## 最简用法
//!
//! ```ignore
//! use rsboot::cache::cacheable;
//!
//! #[cacheable(ttl = 30, key = "user:{id}")]
//! fn detail(req: &mut Request, ctx: &Context) -> Response {
//!     let id = req.param("id").unwrap();
//!     Res::data(ctx.with_db(|db| db.query::<User>(...)).unwrap())
//! }
//! ```
//!
//! 展开后是"算键 → 命中即返回 → 否则跑原函数 → 按规则写回"，原函数的
//! 签名、文档、可见性都不变。**没装缓存也安全**：`App` 没启用缓存时
//! 宏里的查表直接短路，行为与没标注完全一致。
//!
//! ## 默认就拒绝的东西
//!
//! - 非 2xx、流式 body、带 `set-cookie`、`cache-control: no-store`（见 [`CacheEntry::of`]）
//! - 非 GET（要缓 POST 就写 `methods = ["post"]`）
//! - 带 `authorization` / `cookie` 的请求：除非显式标 `private = true`，
//!   此时凭证哈希会编进键里，不同人不会互相串号（见 [`Cache::key`]）
//!
//! ## 明确不做
//!
//! **并发回源合并（single-flight）**。同一毫秒内一百个请求同时未命中，
//! 就会同时打一百次数据库。真要做需要"首个请求占坑、其余等待"的状态机，
//! 那是另一个量级的复杂度；在那之前，先靠 TTL 长度把窗口压小。

use std::sync::Arc;

use crate::runtime::Context;
use crate::web::response::{IntoResponse, Response};

#[path = "Admission.rs"]
pub mod admission;
pub use admission::Admission;

#[path = "Cache.rs"]
pub mod registry;
pub use registry::Cache;

#[path = "CacheEntry.rs"]
pub mod entry;
pub use entry::CacheEntry;

#[path = "CacheStats.rs"]
pub mod stats;
pub use stats::CacheStats;

#[path = "CacheStore.rs"]
pub mod store;
pub use store::CacheStore;

#[path = "Flights.rs"]
pub mod flights;
pub use flights::Flights;

#[path = "FlightGuard.rs"]
pub mod flight_guard;
pub use flight_guard::FlightGuard;

#[path = "FlightWaiter.rs"]
pub mod flight_waiter;
pub use flight_waiter::FlightWaiter;

#[path = "MemoryStore.rs"]
pub mod memory;
pub use memory::MemoryStore;

pub use rsboot_macros::cache_evict;
pub use rsboot_macros::cacheable;

/// 取出当前 worker 的缓存句柄。**没装就返回 `None`**，宏据此短路。
///
/// 返回 `Arc` 的克隆而不是 `Ref`：`Context::state` 的借用是请求级的，
/// 而缓存操作后面还要调用 handler（可能再借一次 `state`）。
/// 把借用横跨 handler 执行期，等于给"handler 里访问共享状态"埋了个 panic。
pub fn handle(ctx: &Context) -> Option<Arc<Cache>> {
    ctx.state::<Arc<Cache>>().ok().map(|r| Arc::clone(&r))
}

/// 宏展开用：把 handler 的返回值收成 [`Response`]。
pub fn into_response<R: IntoResponse>(r: R) -> Response {
    r.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_is_none_without_install() {
        let ctx = Context::new(
            crate::config::Config::new(),
            vec![],
            None,
            crate::config::Environment::Dev,
        );
        assert!(handle(&ctx).is_none());
    }

    #[test]
    fn handle_is_some_after_install() {
        let ctx = Context::new(
            crate::config::Config::new(),
            vec![],
            None,
            crate::config::Environment::Dev,
        );
        ctx.insert_state(Arc::new(Cache::new(
            true,
            std::time::Duration::from_secs(1),
            8,
        )));
        assert!(handle(&ctx).is_some());
        // 同类型只能有一个：后装的覆盖先装的，这是 insert_state 的既有语义。
        ctx.insert_state(Arc::new(Cache::disabled()));
        assert!(!handle(&ctx).unwrap().is_enabled());
    }
}
