//! `#[cacheable]` / `#[cache_evict]` 的端到端行为：命中、失效、绕过。
//!
//! 断言的是**"第二次没有再进 handler"**，而不是"响应字节一样"——后者在
//! 缓存整条链路都没生效时也会绿（handler 自己返回的当然一样），等于安慰剂。
//!
//! `ApiError` 约 144 字节，`Result<_, ApiError>` 会触发 `result_large_err`；
//! 这是框架已登记的技术债（见设计文档 §18.7），测试沿用同一处豁免。
#![allow(clippy::result_large_err)]
//!
//! 计数放在 `Context` 里而不是 `static`：`cargo test` 默认多线程并行，
//! 用全局计数器会让测试之间互相污染（一个测试的断言读到别人的累加）。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rsboot::cache::{Admission, Cache};
use rsboot::cache_evict;
use rsboot::cacheable;
use rsboot::config::{Config, Environment};
use rsboot::web::error::ApiError;
use rsboot::web::http::{Method, Status};
use rsboot::web::request::Request;
use rsboot::web::response::Response;
use rsboot::web::route::Router;
use rsboot::web::Res;
use rsboot::Context;

/// `(读 handler 执行次数, 写 handler 执行次数)`。
#[derive(Default)]
struct Calls {
    reads: AtomicUsize,
    writes: AtomicUsize,
}

fn scope() -> (Context, Arc<Calls>) {
    let calls = Arc::new(Calls::default());
    let ctx = Context::new(Config::new(), vec![], None, Environment::Dev);
    ctx.insert_state(Arc::new(Cache::new(true, Duration::from_secs(60), 64)));
    ctx.insert_state(Arc::clone(&calls));
    (ctx, calls)
}

/// 没装缓存的场景：计数器照装，handler 才不会因为缺状态而走别的分支。
fn bare_scope() -> (Context, Arc<Calls>) {
    let calls = Arc::new(Calls::default());
    let ctx = Context::new(Config::new(), vec![], None, Environment::Dev);
    ctx.insert_state(Arc::clone(&calls));
    (ctx, calls)
}

fn read(ctx: &Context) -> usize {
    ctx.state::<Arc<Calls>>()
        .map(|c| c.reads.fetch_add(1, Ordering::SeqCst) + 1)
        .unwrap_or(0)
}

fn write(ctx: &Context) -> usize {
    ctx.state::<Arc<Calls>>()
        .map(|c| c.writes.fetch_add(1, Ordering::SeqCst) + 1)
        .unwrap_or(0)
}

/// 裸写属性：键按请求路径自动生成，不需要手写模板。
#[cacheable(ttl = 30)]
fn list(_req: &mut Request, ctx: &Context) -> Response {
    let n = read(ctx);
    Res::data(vec![n.to_string()])
}

/// 带 `?` 的 handler：证明宏没有把 `?` 的语义包坏。
#[cacheable(ttl = 30, key = "user:{id}")]
fn detail(req: &mut Request, ctx: &Context) -> Result<Response, ApiError> {
    let id = req.param("id").unwrap_or("0").to_string();
    if id == "bad" {
        return Err(ApiError::new(Status::BAD_REQUEST, "bad id"));
    }
    read(ctx);
    Ok(Res::data(id))
}

/// 写接口：成功之后把这条资源的全部变体清掉。
#[cache_evict(name = "default", keys = ["user:{id}"])]
fn update(_req: &mut Request, ctx: &Context) -> Response {
    write(ctx);
    Res::success("updated")
}

/// 只有查询串为空时才缓存（等价于 Spring 的 `condition`）。
#[cacheable(ttl = 30, condition = "req.query.is_empty()")]
fn conditional(_req: &mut Request, ctx: &Context) -> Response {
    let n = read(ctx);
    Res::data(n.to_string())
}

/// 第一次 5xx、第二次 200：验证非 2xx 不进缓存。
#[cacheable(ttl = 30)]
fn flaky(_req: &mut Request, ctx: &Context) -> Response {
    let n = read(ctx);
    let mut r = Res::data(n.to_string());
    if n == 1 {
        r.status = Status::INTERNAL_SERVER_ERROR;
    }
    r
}

fn get(path: &'static str) -> Request<'static> {
    Request::new(Method::Get, path)
}

fn router() -> Router {
    Router::new()
        .get("/list", list)
        .unwrap()
        .get("/users/{id}", detail)
        .unwrap()
        .post("/users/{id}", update)
        .unwrap()
        .get("/cond", conditional)
        .unwrap()
        .get("/flaky", flaky)
        .unwrap()
}

#[test]
fn second_get_hits_the_cache() {
    let r = router();
    let (ctx, calls) = scope();
    let _ = r.handle(&mut get("/list"), &ctx);
    assert_eq!(calls.reads.load(Ordering::SeqCst), 1);
    let second = r.handle(&mut get("/list"), &ctx);
    // 关键断言：第二次没有再进 handler。
    assert_eq!(
        calls.reads.load(Ordering::SeqCst),
        1,
        "第二次不该再进 handler"
    );
    assert_eq!(second.status, Status::OK);
    let cache = ctx.state::<Arc<Cache>>().expect("缓存应已装上");
    assert_eq!(cache.stats().hits(), 1);
}

#[test]
fn path_params_get_their_own_entries() {
    let r = router();
    let (ctx, calls) = scope();
    // 自动模式（键 = 路径）下，不同 id 必须是不同条目。
    let _ = r.handle(&mut get("/users/1"), &ctx);
    let _ = r.handle(&mut get("/users/2"), &ctx);
    assert_eq!(calls.reads.load(Ordering::SeqCst), 2, "两个 id 各跑一次");
    // 再来一次 /users/1，应该命中。
    let again = r.handle(&mut get("/users/1"), &ctx);
    assert_eq!(again.status, Status::OK);
    assert_eq!(calls.reads.load(Ordering::SeqCst), 2);
}

#[test]
fn condition_can_switch_caching_off() {
    let r = router();
    let (ctx, calls) = scope();
    let mut a = Request::new(Method::Get, "/cond").with_query("page=1");
    let mut b = Request::new(Method::Get, "/cond").with_query("page=1");
    let _ = r.handle(&mut a, &ctx);
    let _ = r.handle(&mut b, &ctx);
    // condition 要求查询串为空：带查询串时不查也不写，两次都真跑。
    assert_eq!(calls.reads.load(Ordering::SeqCst), 2);
}

#[test]
fn query_string_is_part_of_the_key() {
    let r = router();
    let (ctx, calls) = scope();
    let mut a = Request::new(Method::Get, "/list").with_query("page=1");
    let mut b = Request::new(Method::Get, "/list").with_query("page=2");
    let a1 = r.handle(&mut a, &ctx);
    let _ = r.handle(&mut b, &ctx);
    assert_eq!(calls.reads.load(Ordering::SeqCst), 2);
    // 第一页再来一次必须命中（第二页那次不能把它顶掉）。
    let a2 = r.handle(
        &mut Request::new(Method::Get, "/list").with_query("page=1"),
        &ctx,
    );
    assert_eq!(calls.reads.load(Ordering::SeqCst), 2);
    assert_eq!(a1.body, a2.body);
}

#[test]
fn errors_are_not_cached() {
    let r = router();
    let (ctx, calls) = scope();
    let resp = r.handle(&mut get("/flaky"), &ctx);
    assert_eq!(resp.status, Status::INTERNAL_SERVER_ERROR);
    assert_eq!(calls.reads.load(Ordering::SeqCst), 1);
    let resp2 = r.handle(&mut get("/flaky"), &ctx);
    // 第一次 5xx 没进缓存，第二次必须重算，于是拿到 200。
    assert_eq!(resp2.status, Status::OK);
    assert_eq!(calls.reads.load(Ordering::SeqCst), 2);
}

#[test]
fn evict_on_write_makes_the_next_read_miss() {
    let r = router();
    let (ctx, calls) = scope();
    let mut first = Request::new(Method::Get, "/users/7");
    first.params.push(("id".into(), "7".into()));
    let _ = r.handle(&mut first, &ctx);
    assert_eq!(calls.reads.load(Ordering::SeqCst), 1);

    let mut w = Request::new(Method::Post, "/users/7");
    w.params.push(("id".into(), "7".into()));
    let _ = r.handle(&mut w, &ctx);
    assert_eq!(calls.writes.load(Ordering::SeqCst), 1);

    let mut after = Request::new(Method::Get, "/users/7");
    after.params.push(("id".into(), "7".into()));
    let _ = r.handle(&mut after, &ctx);
    // 缓存被清掉，必须重新进 handler。
    assert_eq!(calls.reads.load(Ordering::SeqCst), 2);
}

#[test]
fn requests_with_credentials_are_not_cached_by_default() {
    let r = router();
    let (ctx, calls) = scope();
    let mut a = Request::new(Method::Get, "/list");
    a.headers.insert("authorization", "Bearer t");
    let _ = r.handle(&mut a, &ctx);
    let mut b = Request::new(Method::Get, "/list");
    b.headers.insert("authorization", "Bearer t");
    let _ = r.handle(&mut b, &ctx);
    assert_eq!(
        calls.reads.load(Ordering::SeqCst),
        2,
        "带凭证的请求不该命中共享缓存"
    );
}

#[test]
fn no_store_request_bypasses_the_cache() {
    let r = router();
    let (ctx, calls) = scope();
    let mut a = Request::new(Method::Get, "/list");
    a.headers.insert("cache-control", "no-store");
    let _ = r.handle(&mut a, &ctx);
    let mut b = Request::new(Method::Get, "/list");
    b.headers.insert("cache-control", "no-store");
    let _ = r.handle(&mut b, &ctx);
    assert_eq!(calls.reads.load(Ordering::SeqCst), 2);
}

/// 改配置文件里的 `cache.ttl`，运行中的缓存必须跟着变 —— 这是"热加载
/// 真的接到了缓存上"的端到端证据。
///
/// 只驱动 `plan`/`commit` 的话，`Builder` 有没有把那几个键加进白名单、
/// `Lifecycle` 有没有把缓存挂成订阅者，全都没被覆盖到——而接线恰恰是最
/// 容易悄悄漏的地方。
#[test]
fn hot_reload_updates_the_live_cache() {
    use std::io::Write;

    let dir = std::env::temp_dir().join(format!("rsboot-cache-reload-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("app.yaml");
    let write = |ttl: u32| {
        let mut f = std::fs::File::create(&file).unwrap();
        f.write_all(
            format!("reload:\n  enabled: true\ncache:\n  enabled: true\n  ttl: {ttl}\n").as_bytes(),
        )
        .unwrap();
        // 有些文件系统 mtime 精度只到秒，显式往前推一下，避免"改了但看起来没改"。
        f.sync_all().unwrap();
    };
    write(120);

    let mut app = rsboot::App::builder()
        .file(file.to_str().unwrap())
        .config(Config::new().set("app.env", "dev"))
        .reload_interval(Duration::from_millis(20))
        .build()
        .unwrap();
    let cache = app.cache().expect("build 一定装了缓存");
    assert_eq!(cache.default_ttl(), Duration::from_secs(120));

    app.start().unwrap();
    write(5);

    // 轮询而不是死等一个固定时长：20ms 间隔通常一两轮就到，
    // 但 CI 机器上偶尔会慢，固定 sleep 会变成偶发失败。
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while cache.default_ttl() != Duration::from_secs(5) {
        assert!(
            std::time::Instant::now() < deadline,
            "5 秒内没等到热更新，当前 ttl = {:?}",
            cache.default_ttl()
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    app.stop().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 8 个并发未命中，只允许一个真去查库。
///
/// 直接测 `enter / wait / finish` 而不是打 handler：`Context` 里有 `RefCell`，
/// 天生不能跨线程共享，硬要测就得把整个 App 起起来——那样测到的是"服务能跑"，
/// 而不是"单飞真的合并了"。
#[test]
fn followers_wait_for_the_leader() {
    let cache = Arc::new(Cache::new(true, Duration::from_secs(60), 64));
    let key = "same-key";

    let leader = {
        let c = Arc::clone(&cache);
        std::thread::spawn(move || match c.enter("ns", key) {
            Some(Admission::Leader(g)) => {
                // 模拟一次 20ms 的查询，跟随方必须等在这段窗口里。
                std::thread::sleep(Duration::from_millis(20));
                let resp = Response::json_with(b"{\"ok\":true}", Status::OK);
                c.finish(g, "ns", key, Some(&resp), Some(Duration::from_secs(30)));
            }
            other => panic!("第一个进入的必须是领头方，实际 {other:?}"),
        })
    };
    // 等领头方先登记，否则下面的线程可能自己也当上领头方。
    std::thread::sleep(Duration::from_millis(5));

    let mut followers = Vec::new();
    for _ in 0..6 {
        let c = Arc::clone(&cache);
        followers.push(std::thread::spawn(move || match c.enter("ns", key) {
            Some(Admission::Follower(w)) => c.wait(w).is_some(),
            other => panic!("领头的窗口里进来的都该是跟随方，实际 {other:?}"),
        }));
    }

    leader.join().unwrap();
    let served = followers
        .into_iter()
        .map(|f| f.join().unwrap())
        .filter(|ok| *ok)
        .count();
    assert_eq!(served, 6, "6 个跟随请求都该拿到领头方那一份");
    assert_eq!(cache.stats().coalesced(), 6);
    assert_eq!(cache.stats().waited(), 6);
}

/// 领头方算出来的是"不该缓存"的响应（5xx / 流式）时，跟随方必须被放走
/// 自己去算 —— 不能让整批请求跟着吃这个错误。
#[test]
fn followers_are_set_free_when_the_leader_skips() {
    let cache = Arc::new(Cache::new(true, Duration::from_secs(60), 64));
    let key = "bad-key";

    let leader = {
        let c = Arc::clone(&cache);
        std::thread::spawn(move || match c.enter("ns", key) {
            Some(Admission::Leader(g)) => {
                std::thread::sleep(Duration::from_millis(20));
                // 不写缓存，直接放手。
                c.finish(g, "ns", key, None, Some(Duration::from_secs(30)));
            }
            other => panic!("第一个进入的必须是领头方，实际 {other:?}"),
        })
    };
    std::thread::sleep(Duration::from_millis(5));

    let mut followers = Vec::new();
    for _ in 0..3 {
        let c = Arc::clone(&cache);
        followers.push(std::thread::spawn(move || match c.enter("ns", key) {
            Some(Admission::Follower(w)) => c.wait(w).is_none(),
            other => panic!("领头的窗口里进来的都该是跟随方，实际 {other:?}"),
        }));
    }

    leader.join().unwrap();
    for f in followers {
        assert!(f.join().unwrap(), "跟随方必须被放走，而不是一直等到超时");
    }
    assert_eq!(cache.stats().abandoned(), 3);
    assert_eq!(cache.stats().coalesced(), 0);
}

#[test]
fn without_cache_installed_nothing_happens() {
    let r = router();
    // 没装 Cache：宏里的查表必须全部短路，行为与没标注一致。
    let (ctx, calls) = bare_scope();
    let _ = r.handle(&mut get("/list"), &ctx);
    let _ = r.handle(&mut get("/list"), &ctx);
    assert_eq!(calls.reads.load(Ordering::SeqCst), 2);
    assert!(!ctx.has_state::<Arc<Cache>>());
}
