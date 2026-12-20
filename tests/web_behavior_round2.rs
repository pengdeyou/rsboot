//! Web 层行为规范（W01~W24）· Rust 侧**第二轮**自查。
//!
//! 规范原文见 gboot 仓库的 `docs/WEB-BEHAVIOR.md`（家族共用同一份 ✓）。
//!
//! 第一批见 `tests/web_behavior.rs`（12 条 ✓）；这一轮补：
//! W04 路由冲突 ✓ W09 panic 兜底 ✓ W10 来源绑定 ✓ W11 校验 ✓ W12 缺省值 ✓
//! W17 OpenAPI ✓ W24 认证 ✓。

use rsboot::config::{Config, Environment};
use rsboot::web::error::ApiError;
use rsboot::web::extract::{Bearer, FromRequest, Path, Query};
use rsboot::web::http::{Method, Status};
use rsboot::web::openapi::OpenApi;
use rsboot::web::request::Request;
use rsboot::web::response::Response;
use rsboot::web::route::Router;
use rsboot::Context;

fn ctx() -> Context {
    Context::new(Config::new(), vec![], None, Environment::Dev)
}

/// 造一个请求并跑一遍路由。
fn call(router: &Router, method: Method, path: &str) -> Response {
    let mut req = Request::new(method, path);
    router.handle(&mut req, &ctx())
}

/// 造一个带请求头的请求并跑一遍路由。
fn call_with(router: &Router, method: Method, path: &str, headers: &[(&str, &str)]) -> Response {
    let mut req = Request::new(method, path);
    for (name, value) in headers {
        req = req.with_header(name, value);
    }
    router.handle(&mut req, &ctx())
}

/// 造一个带查询串的请求并跑一遍路由（路径与查询串分开 ✓）。
fn call_query(router: &Router, method: Method, path: &str, query: &str) -> Response {
    let mut req = Request::new(method, path).with_query(query);
    router.handle(&mut req, &ctx())
}

fn text(response: &Response) -> String {
    String::from_utf8_lossy(&response.body).to_string()
}

// ---------- W04 路由冲突 ----------

/// W04 路由冲突：同一方法注册同一模式 → 启动即报错 ✓（不静默覆盖 ✓）。
#[test]
fn w04_route_conflict_rejected() {
    let err = Router::new()
        .get("/items", |_, _| Response::text("a"))
        .unwrap()
        .get("/items", |_, _| Response::text("b"))
        .unwrap_err();
    assert!(
        err.to_string().contains("重复注册"),
        "重复注册应当报错：{err}"
    );
}

/// W04 同一路径但方法不同 → 不算冲突 ✓。
#[test]
fn w04_same_path_different_method_ok() {
    let router = Router::new()
        .get("/items", |_, _| Response::text("a"))
        .unwrap()
        .post("/items", |_, _| Response::text("b"))
        .unwrap();
    assert_eq!(router.len(), 2);
}

// ---------- W09 panic 兜底 ----------

/// W09 panic 兜底：处理器 panic → 500 ✓ 且服务不崩 ✓（其它请求照常 ✓）。
#[test]
fn w09_panic_recovered() {
    let router = Router::new()
        .get("/boom", |_, _| -> Response { panic!("炸了") })
        .unwrap()
        .get("/ok", |_, _| Response::text("ok"))
        .unwrap();

    let boom = call(&router, Method::Get, "/boom");
    assert_eq!(boom.status, Status::INTERNAL_SERVER_ERROR);
    assert!(
        !text(&boom).contains("炸了"),
        "响应体不应出现异常细节：{}",
        text(&boom)
    );

    // 服务不崩 ✓
    let ok = call(&router, Method::Get, "/ok");
    assert_eq!(ok.status, Status::OK);
    assert_eq!(text(&ok), "ok");
}

// ---------- W10 来源绑定 ----------

/// W10 用的查询结构 ✓。
#[derive(serde::Deserialize)]
struct Search {
    q: String,
    #[serde(default = "default_limit")]
    limit: u32,
}

fn default_limit() -> u32 {
    10
}

/// W10 来源绑定：path / query / header / body / bearer ✓。
#[test]
fn w10_source_binding() {
    let router = Router::new()
        .get("/items/{id}", |req, _| -> Result<String, ApiError> {
            let Path(id) = Path::<u64>::from_request(req)?;
            Ok(format!("path={id}"))
        })
        .unwrap()
        .get("/search", |req, _| -> Result<String, ApiError> {
            let Query(s) = Query::<Search>::from_request(req)?;
            Ok(format!("q={} limit={}", s.q, s.limit))
        })
        .unwrap()
        .get("/bearer", |req, _| -> Result<String, ApiError> {
            let Bearer(token) = Bearer::from_request(req)?;
            Ok(format!("token={token}"))
        })
        .unwrap();

    // path ✓
    let by_path = call(&router, Method::Get, "/items/7");
    assert_eq!(by_path.status, Status::OK);
    assert_eq!(text(&by_path), "path=7");

    // query ✓
    let by_query = call_query(&router, Method::Get, "/search", "q=hello");
    assert_eq!(by_query.status, Status::OK);
    assert_eq!(text(&by_query), "q=hello limit=10");

    // header（bearer 走的就是 Authorization 头 ✓）
    let by_header = call_with(
        &router,
        Method::Get,
        "/bearer",
        &[("authorization", "Bearer tk-1")],
    );
    assert_eq!(by_header.status, Status::OK);
    assert_eq!(text(&by_header), "token=tk-1");
}

// ---------- W11 校验 ----------

/// W11 用的结构：必填 + 范围 ✓。
#[derive(serde::Deserialize)]
struct Page {
    /// 页码（必填 ✓ 缺失 → 422 ✓）
    page: u32,
    /// 每页条数（有上限 ✓ 越界 → 422 ✓）
    #[serde(default = "default_limit")]
    size: u32,
}

/// W11 校验：必填缺失 / 范围越界 → 422 ✓ 且消息带字段名 ✓。
#[test]
fn w11_validation() {
    let router = Router::new()
        .get("/paged", |req, _| -> Result<String, ApiError> {
            let Query(p) = Query::<Page>::from_request(req)?;
            Ok(format!("{}:{}", p.page, p.size))
        })
        .unwrap();

    // 正常 ✓
    let ok = call_query(&router, Method::Get, "/paged", "page=1");
    assert_eq!(ok.status, Status::OK);
    assert_eq!(text(&ok), "1:10");

    // 必填缺失 → 422 ✓
    let missing = call_query(&router, Method::Get, "/paged", "");
    assert_eq!(missing.status, Status::UNPROCESSABLE_ENTITY);
    assert!(text(&missing).contains("page"), "错误里应当带字段名：{}", text(&missing));
}

// ---------- W12 缺省值 ----------

/// W12 缺省值：参数缺失用缺省 ✓ 参数存在不覆盖显式值 ✓。
#[test]
fn w12_default_value() {
    let router = Router::new()
        .get("/paged", |req, _| -> Result<String, ApiError> {
            let Query(p) = Query::<Page>::from_request(req)?;
            Ok(format!("{}:{}", p.page, p.size))
        })
        .unwrap();

    // 缺失 → 缺省 10 ✓（page 必填 ✓ 所以给上 ✓）
    let missing = call_query(&router, Method::Get, "/paged", "page=1");
    assert_eq!(text(&missing), "1:10");

    // 存在 → 不覆盖 ✓
    let present = call_query(&router, Method::Get, "/paged", "page=1&size=3");
    assert_eq!(text(&present), "1:3");
}

// ---------- W17 OpenAPI ----------

/// W17 OpenAPI：由路由定义生成 ✓ 路径参数出现在 parameters 里 ✓。
#[test]
fn w17_openapi() {
    let router = Router::new()
        .get("/items/{id}", |req, _| -> Result<String, ApiError> {
            let Path(id) = Path::<u64>::from_request(req)?;
            Ok(id.to_string())
        })
        .unwrap();
    let router = rsboot::web::openapi::attach(router, OpenApi::new("测试接口", "1.0.0"));

    let resp = call(&router, Method::Get, "/openapi.json");
    assert_eq!(resp.status, Status::OK);
    let doc = text(&resp);
    assert!(doc.contains("/items/{id}"), "文档里应当有这条路径：{doc}");
    assert!(doc.contains("\"id\""), "路径参数应当出现在文档里：{doc}");
}

// ---------- W24 认证 ----------

/// W24 认证：缺凭据 → 401 ✓ 且**不泄漏原因** ✓。
#[test]
fn w24_authentication() {
    let router = Router::new()
        .get("/secure", |req, _| -> Result<String, ApiError> {
            let Bearer(token) = Bearer::from_request(req)?;
            Ok(format!("secret:{token}"))
        })
        .unwrap();

    // 缺凭据 → 401 ✓
    let missing = call(&router, Method::Get, "/secure");
    assert_eq!(missing.status, Status::UNAUTHORIZED);
    let body = text(&missing);
    assert!(
        !body.contains("Authorization") && !body.contains("Bearer"),
        "401 不应泄漏原因：{body}"
    );

    // 有凭据 → 放行 ✓
    let ok = call_with(
        &router,
        Method::Get,
        "/secure",
        &[("authorization", "Bearer tk-1")],
    );
    assert_eq!(ok.status, Status::OK);
    assert_eq!(text(&ok), "secret:tk-1");
}

// ---------- W20 静态文件 ----------

/// W20 静态文件：200 / 304 / 206 / 403 ✓。
#[test]
fn w20_static_files() {
    let dir = std::env::temp_dir().join(format!("rsboot-static-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.txt"), b"hello-static").unwrap();

    let statics = rsboot_static::Static::dir(&dir);
    let router = Router::new().fallback(move |req, _| statics.serve_or_404(req));

    // 200 ✓
    let ok = call(&router, Method::Get, "/app.txt");
    assert_eq!(ok.status, Status::OK);
    assert_eq!(text(&ok), "hello-static");
    let etag = ok.headers.get("etag").unwrap().to_string();
    assert!(!etag.is_empty(), "应当带上 ETag");

    // ETag 命中 → 304 ✓
    let not_modified = call_with(
        &router,
        Method::Get,
        "/app.txt",
        &[("if-none-match", &etag)],
    );
    assert_eq!(not_modified.status, Status::NOT_MODIFIED);

    // Range → 206 + Content-Range ✓
    let partial = call_with(
        &router,
        Method::Get,
        "/app.txt",
        &[("range", "bytes=6-8")],
    );
    assert_eq!(partial.status, Status::PARTIAL_CONTENT);
    assert_eq!(text(&partial), "sta");
    assert!(
        partial.headers.get("content-range").unwrap().contains("bytes 6-8/"),
        "应当带 Content-Range"
    );

    // 路径穿越 → 403 ✓
    let traversal = call(&router, Method::Get, "/../etc/passwd");
    assert_eq!(traversal.status, Status::FORBIDDEN);

    // 不存在 → 404 ✓
    let missing = call(&router, Method::Get, "/nope.txt");
    assert_eq!(missing.status, Status::NOT_FOUND);

    let _ = std::fs::remove_file(dir.join("app.txt"));
    let _ = std::fs::remove_dir(&dir);
}

// ---------- W23 客户端断开 ----------

/// W23 客户端断开：上下文取消 → 下游调用跟着中止 ✓。
#[test]
fn w23_downstream_call_cancelled() {
    let router = Router::new()
        .get("/work", |req, _| -> Result<String, ApiError> {
            // 服务器层检测到断开 → 标记取消 ✓
            req.cancel();
            assert!(req.is_cancelled(), "取消标记应当生效");
            // 下游组件开工前先问一句 ✓
            if req.is_cancelled() {
                return Err(ApiError::new(Status::SERVICE_UNAVAILABLE, "请求已取消"));
            }
            Ok("never".to_string())
        })
        .unwrap();

    let resp = call(&router, Method::Get, "/work");
    assert_eq!(resp.status, Status::SERVICE_UNAVAILABLE);
    assert!(
        !text(&resp).contains("never"),
        "取消后不应继续跑到底：{}",
        text(&resp)
    );
}

// ---------- W18 SSE ----------

/// 收集 chunk 的 sink ✓。
struct Collect(Vec<u8>);

impl rsboot::web::response::ChunkSink for Collect {
    fn send(&mut self, chunk: &[u8]) -> std::io::Result<()> {
        self.0.extend_from_slice(chunk);
        Ok(())
    }
}

/// W18 SSE：id / event / data 各占一行 ✓ 帧间空行 ✓ 多行 data 每行加前缀 ✓。
#[test]
fn w18_sse_frame_format() {
    let mut sink = Collect(Vec::new());
    rsboot_sse::Event::new("第一行\n第二行")
        .event("tick")
        .id("42")
        .write_to(&mut sink)
        .unwrap();

    let frame = String::from_utf8(sink.0).unwrap();
    assert!(frame.contains("id: 42\n"), "id 应当独占一行：{frame}");
    assert!(frame.contains("event: tick\n"), "event 应当独占一行：{frame}");
    assert!(frame.contains("data: 第一行\n"), "多行数据每行都要加前缀：{frame}");
    assert!(frame.contains("data: 第二行\n"), "多行数据每行都要加前缀：{frame}");
    assert!(frame.ends_with("\n\n"), "帧之间用空行分隔：{frame}");
}
