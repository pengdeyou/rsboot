//! 内置探针（行为规范 W16 ✓）。
//!
//! - `/health` —— **存活**探针（进程还在吗 ✓）
//! - `/ready` —— **就绪**探针（能接流量吗 ✓）→ **排水期回 503** ✓
//!   （让负载均衡先摘流量 ✓ 再真正停机 ✓）
//!
//! 与家族其它实现同口径 ✓（gboot / phpboot / jboot / pboot ✓）。

use crate::server::{ServeState, ServeStatus};
use crate::web::http::{Method, Status};
use crate::web::response::Response;
use crate::web::route::Router;
use crate::Context;

/// 把内置探针挂到路由上（使用者自己注册过同名路由就**尊重使用者的** ✓）。
pub fn attach(router: Router) -> Router {
    let mut router = router;

    if !router.contains(Method::Get, "/health") {
        router = router
            .get("/health", |_, _| {
                let mut resp = Response::new(Status::OK);
                resp.headers.insert("content-type", "application/json");
                resp.body = b"{\"status\":\"ok\"}".to_vec();
                resp
            })
            .expect("内置路由 /health 注册失败（路径是字面量，不应发生）");
    }

    if !router.contains(Method::Get, "/ready") {
        router = router
            .get("/ready", |_, ctx: &Context| {
                // 排水期 → 503 ✓（就绪探针的语义 ✓）
                let draining = ctx
                    .state::<ServeStatus>()
                    .map(|guard| guard.state() == ServeState::Draining)
                    .unwrap_or(false);
                let mut resp = Response::new(if draining {
                    Status::SERVICE_UNAVAILABLE
                } else {
                    Status::OK
                });
                resp.headers.insert("content-type", "application/json");
                resp.body = if draining {
                    b"{\"status\":\"draining\"}".to_vec()
                } else {
                    b"{\"status\":\"ready\"}".to_vec()
                };
                resp
            })
            .expect("内置路由 /ready 注册失败（路径是字面量，不应发生）");
    }

    router
}
