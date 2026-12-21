//! Web 层行为规范 W25（幂等键）· Rust 侧逐条自查。
//!
//! 规范原文见 gboot 仓库的 `docs/WEB-BEHAVIOR.md`（家族共用同一份 ✓）。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use rsboot::config::{Config, Environment};
use rsboot::web::http::{Method, Status};
use rsboot::web::middleware::Idempotency;
use rsboot::web::request::Request;
use rsboot::web::response::Response;
use rsboot::web::route::Router;
use rsboot::Context;

fn ctx() -> Context {
    Context::new(Config::new(), vec![], None, Environment::Dev)
}

/// 发一个带幂等键的请求。
fn call_keyed(
    router: &Router,
    method: Method,
    path: &str,
    key: Option<&str>,
) -> Response {
    let mut req = Request::new(method, path);
    if let Some(k) = key {
        req.headers.insert("Idempotency-Key", k);
    }
    router.handle(&mut req, &ctx())
}

/// 造一个带幂等中间件的应用（返回 router 与执行计数）。
fn app() -> (Router, Arc<AtomicUsize>) {
    let executed = Arc::new(AtomicUsize::new(0));
    let counter = executed.clone();
    let counter2 = executed.clone();
    let counter3 = executed.clone();
    let counter4 = executed.clone();

    let router = Router::new()
        .middleware(Idempotency::new())
        .post("/order", move |_, _| {
            counter.fetch_add(1, Ordering::SeqCst);
            Response::json(b"{\"order_id\":1001}")
        })
        .unwrap()
        .post("/other", move |_, _| {
            counter2.fetch_add(1, Ordering::SeqCst);
            Response::json(b"{\"other\":true}")
        })
        .unwrap()
        .post("/fail", move |_, _| {
            counter3.fetch_add(1, Ordering::SeqCst);
            Response::text("boom").with_status(Status::INTERNAL_SERVER_ERROR)
        })
        .unwrap()
        .get("/list", move |_, _| {
            counter4.fetch_add(1, Ordering::SeqCst);
            Response::text("ok")
        })
        .unwrap();
    (router, executed)
}

/// W25 幂等键：同键只执行一次 ✓ 回放带标记 ✓。
#[test]
fn w25_idempotency_replay() {
    let (router, executed) = app();

    let first = call_keyed(&router, Method::Post, "/order", Some("k1"));
    assert_eq!(first.status.0, 200);
    assert_eq!(first.headers.get("Idempotency-Replayed"), None);

    let second = call_keyed(&router, Method::Post, "/order", Some("k1"));
    assert_eq!(second.status.0, first.status.0);
    assert_eq!(second.body, first.body);
    assert_eq!(second.headers.get("Idempotency-Replayed"), Some("true"));
    assert_eq!(
        executed.load(Ordering::SeqCst),
        1,
        "同键重复请求处理器只应执行一次"
    );
}

/// W25 细则 1：作用域按 (方法, 路径, 键) 隔离 ✓。
#[test]
fn w25_idempotency_scope_isolation() {
    let (router, executed) = app();

    call_keyed(&router, Method::Post, "/order", Some("k1"));
    let other = call_keyed(&router, Method::Post, "/other", Some("k1"));
    assert_eq!(other.status.0, 200);
    assert_eq!(other.headers.get("Idempotency-Replayed"), None);
    assert_eq!(executed.load(Ordering::SeqCst), 2, "不同路径应各执行一次");
}

/// W25 细则 2：GET 天然幂等 → 忽略幂等键 ✓。
#[test]
fn w25_idempotency_ignores_get() {
    let (router, executed) = app();

    for _ in 0..3 {
        let resp = call_keyed(&router, Method::Get, "/list", Some("same"));
        assert_eq!(resp.headers.get("Idempotency-Replayed"), None);
    }
    assert_eq!(executed.load(Ordering::SeqCst), 3, "GET 不该被幂等缓存");
}

/// W25 细则 5：失败（5xx）不缓存 ✓ 同键重试能真正重跑 ✓。
#[test]
fn w25_idempotency_failure_not_cached() {
    let (router, executed) = app();

    let first = call_keyed(&router, Method::Post, "/fail", Some("f1"));
    assert_eq!(first.status.0, 500);

    let retry = call_keyed(&router, Method::Post, "/fail", Some("f1"));
    assert_eq!(retry.status.0, 500);
    assert_eq!(retry.headers.get("Idempotency-Replayed"), None);
    assert_eq!(executed.load(Ordering::SeqCst), 2, "失败后应允许重跑");
}

/// W25 细则 7/8：无键放行 ✓ 空白键视为没带 ✓。
#[test]
fn w25_idempotency_no_key() {
    let (router, executed) = app();

    let no_key = call_keyed(&router, Method::Post, "/order", None);
    assert_eq!(no_key.status.0, 200);
    assert_eq!(no_key.headers.get("Idempotency-Replayed"), None);

    let blank = call_keyed(&router, Method::Post, "/order", Some("   "));
    assert_eq!(blank.status.0, 200);
    assert_eq!(blank.headers.get("Idempotency-Replayed"), None);
    assert_eq!(executed.load(Ordering::SeqCst), 2);
}
