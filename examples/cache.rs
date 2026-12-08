//! 接口缓存示例：`#[cacheable]` / `#[cache_evict]` 挂到真实 HTTP 服务上。
//!
//! ```bash
//! cargo run -p rsboot --example Cache
//! curl -i http://127.0.0.1:8000/users/1     # 第一次：真读
//! curl -i http://127.0.0.1:8000/users/1     # 第二次：响应多一行 x-cache: HIT
//! curl -i "http://127.0.0.1:8000/stats"     # hits=1 misses=1 puts=1
//! # 单飞：十个并发冷请求，只查一次库
//! for i in $(seq 10); do curl -s "http://127.0.0.1:8000/users/1?slow=1" & done; wait
//! curl -i "http://127.0.0.1:8000/stats"     # coalesced=9
//!
//! curl -i -X POST http://127.0.0.1:8000/users/1/rename
//! curl -i http://127.0.0.1:8000/users/1     # 写完之后没命中，读到的是新一次查询
//! ```
//!
//! `cache.mark = true` 会让命中带一行 `x-cache: HIT`。线上默认关——
//! 响应头是接口契约的一部分，不该因为开了缓存就多出一个字段。
//!
//! `ApiError` 约 144 字节，`Result<_, ApiError>` 会触发 `result_large_err`；
//! 这是框架已登记的技术债（见设计文档 §18.7）。

#![allow(clippy::result_large_err)]

use std::sync::atomic::{AtomicU64, Ordering};

use rsboot::cache_evict;
use rsboot::cacheable;
use rsboot::{ApiError, App, Config, Context, Request, Res, Response, Router};

/// 假装是数据库的读次数。缓存命中时它不涨——这就是可观测的"省了一次查询"。
static DB_READS: AtomicU64 = AtomicU64::new(0);

#[cacheable(name = "users", ttl = 30, key = "user:{id}")]
fn detail(req: &mut Request, _ctx: &Context) -> Result<Response, ApiError> {
    let id = req.param("id").unwrap_or("0").to_string();
    // `?slow=1` 只是把查询放慢到 60ms，好让并发的几个请求落进同一个窗口里，
    // 肉眼确认单飞：十个并发只涨一次 `db_reads`。
    if req.query == "slow=1" {
        rsboot::sleep(std::time::Duration::from_millis(60));
    }
    let n = DB_READS.fetch_add(1, Ordering::Relaxed) + 1;
    // 真实项目这里换成 `ctx.with_db(|db| db.query(...))`。
    Ok(Res::data(format!(r#"{{"id":"{id}","db_reads":{n}}}"#)))
}

#[cacheable(name = "users", ttl = 30)]
fn list(_req: &mut Request, _ctx: &Context) -> Response {
    let n = DB_READS.fetch_add(1, Ordering::Relaxed) + 1;
    Res::data(format!(r#"{{"db_reads":{n}}}"#))
}

/// 写接口：成功之后把这条资源的**全部变体**一起清掉。
///
/// `keys = ["user:{id}"]` 清单条，`prefix = "users"` 清整个列表命名空间
/// （列表按查询串分了很多变体，写接口不可能知道它们各自带什么参数）。
#[cache_evict(name = "users", keys = ["user:{id}"], prefix = "users")]
fn rename(req: &mut Request, _ctx: &Context) -> Response {
    let id = req.param("id").unwrap_or("0");
    let _ = DB_READS.fetch_add(1, Ordering::Relaxed);
    Res::success(format!("renamed {id}"))
}

fn main() -> rsboot::Result<()> {
    let config = Config::new()
        .set("app.env", "dev")
        .set("http.bind", "127.0.0.1:8000")
        .set("cache.enabled", "true")
        .set("cache.ttl", "30")
        .set("cache.max_entries", "1024")
        // 示例要看得见命中，线上别开
        .set("cache.mark", "true");

    let mut app = App::builder().config(config).build()?;

    let router = Router::new()
        .get("/users", list)
        .unwrap()
        .get("/users/{id}", detail)
        .unwrap()
        .post("/users/{id}/rename", rename)
        .unwrap()
        .get("/stats", |_, ctx: &Context| {
            let Some(cache) = rsboot::cache::handle(ctx) else {
                return Response::text("cache not installed\n");
            };
            let s = cache.stats();
            Response::text(format!(
                "hits={} misses={} puts={} skips={} evictions={} expired={} coalesced={} abandoned={}\n",
                s.hits(),
                s.misses(),
                s.puts(),
                s.skips(),
                s.evictions(),
                s.expired(),
                s.coalesced(),
                s.abandoned()
            ))
        })
        .unwrap();

    println!("监听 http://127.0.0.1:8000，Ctrl+C / SIGTERM 优雅退出");
    app.serve(router)
}
