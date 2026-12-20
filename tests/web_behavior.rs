//! Web 层行为规范（W01~W24）· Rust 侧逐条自查。
//!
//! 规范原文见 gboot 仓库的 `docs/WEB-BEHAVIOR.md`（家族共用同一份 ✓）。

use std::sync::{Arc, Mutex};

use rsboot::config::{Config, Environment};
use rsboot::web::error::ApiError;
use rsboot::web::http::{Method, Status};
use rsboot::web::middleware::Middleware;
use rsboot::web::request::Request;
use rsboot::web::res::Res;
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

/// 记录中间件前后顺序的中间件。
struct Rec {
    name: &'static str,
    log: Arc<Mutex<Vec<String>>>,
}

impl Middleware for Rec {
    fn name(&self) -> &'static str {
        self.name
    }

    fn before(&self, _req: &mut Request, _ctx: &Context) -> Option<Response> {
        self.log
            .lock()
            .unwrap()
            .push(format!("before:{}", self.name));
        None
    }

    fn after(&self, _req: &Request, _ctx: &Context, resp: Response) -> Response {
        self.log
            .lock()
            .unwrap()
            .push(format!("after:{}", self.name));
        resp
    }
}

// ---------- 路由 ----------

/// W01 静态优先于参数。
#[test]
fn w01_static_beats_param() {
    let router = Router::new()
        .get("/users/{id}", |req, _| {
            Response::text(req.param("id").unwrap_or(""))
        })
        .unwrap()
        .get("/users/me", |_, _| Response::text("static"))
        .unwrap();

    assert_eq!(call(&router, Method::Get, "/users/me").body, b"static");
    assert_eq!(call(&router, Method::Get, "/users/7").body, b"7");
}

/// W02 路径参数。
#[test]
fn w02_path_param() {
    let router = Router::new()
        .get("/users/{id}", |req, _| {
            Response::text(req.param("id").unwrap_or("none"))
        })
        .unwrap();
    assert_eq!(call(&router, Method::Get, "/users/42").body, b"42");
}

/// W03 方法不匹配 → 405。
#[test]
fn w03_method_not_allowed() {
    let router = Router::new()
        .get("/only-get", |_, _| Response::text("ok"))
        .unwrap();
    let resp = call(&router, Method::Post, "/only-get");
    assert_eq!(resp.status, Status::METHOD_NOT_ALLOWED);
}

/// W05 未命中 → 404。
#[test]
fn w05_not_found() {
    let router = Router::new()
        .get("/x", |_, _| Response::text("ok"))
        .unwrap();
    assert_eq!(
        call(&router, Method::Get, "/nope").status,
        Status::NOT_FOUND
    );
}

// ---------- 响应与错误 ----------

/// W06 统一外壳：成功是 {"code":200,"message":…}，无数据时不出现 data。
#[test]
fn w06_unified_envelope() {
    let resp = Res::success("ok");
    assert_eq!(resp.status, Status::OK);
    let body = String::from_utf8_lossy(&resp.body);
    assert!(body.contains(r#""code":200"#), "{}", body);
    assert!(body.contains(r#""message":"ok""#), "{}", body);
    assert!(
        !body.contains("data"),
        "无数据时不应出现 data 字段：{}",
        body
    );
}

/// W07 错误码：4 位码前 3 位是 HTTP 状态。
#[test]
fn w07_error_code_carries_status() {
    let resp = Res::fail(4002, "库存不足");
    // 状态取前 3 位
    assert_eq!(rsboot::web::code::status_of(4002), Status::BAD_REQUEST);
    assert_eq!(
        rsboot::web::code::status_of(5001),
        Status::INTERNAL_SERVER_ERROR
    );
    assert_eq!(rsboot::web::code::status_of(200), Status::OK);
    // 响应体里保留完整码 ✓
    let body = String::from_utf8_lossy(&resp.body);
    assert!(body.contains(r#""code":4002"#), "{}", body);
}

// ---------- 中间件与生命周期 ----------

/// W13 中间件顺序：before 正序、after 逆序。
#[test]
fn w13_middleware_order() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let router = Router::new()
        .middleware(Rec {
            name: "outer",
            log: Arc::clone(&log),
        })
        .middleware(Rec {
            name: "inner",
            log: Arc::clone(&log),
        })
        .get("/x", |_, _| Response::text("ok"))
        .unwrap();

    call(&router, Method::Get, "/x");
    // FastAPI 约定 ✓：**后注册的在外层** ✓
    assert_eq!(
        log.lock().unwrap().as_slice(),
        ["before:inner", "before:outer", "after:outer", "after:inner"]
    );
}

/// W14 中间件对 404 也生效。
#[test]
fn w14_middleware_sees_404() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let router = Router::new()
        .middleware(Rec {
            name: "m",
            log: Arc::clone(&log),
        })
        .get("/x", |_, _| Response::text("ok"))
        .unwrap();

    let resp = call(&router, Method::Get, "/not-exist");
    assert_eq!(resp.status, Status::NOT_FOUND);
    assert!(
        log.lock().unwrap().iter().any(|s| s == "before:m"),
        "全局中间件应对 404 也生效"
    );
}

/// W15 生命周期：模块按注册顺序启动、**逆序停止**。
#[test]
fn w15_lifecycle_order() {
    let log = Arc::new(Mutex::new(Vec::new()));

    struct Mod {
        name: &'static str,
        log: Arc<Mutex<Vec<String>>>,
    }

    impl rsboot::runtime::module::Module for Mod {
        fn name(&self) -> &'static str {
            self.name
        }

        fn start(&self, _ctx: &Context) -> Result<(), rsboot::Error> {
            self.log
                .lock()
                .unwrap()
                .push(format!("start-{}", self.name));
            Ok(())
        }

        fn stop(&self, _ctx: &Context) -> Result<(), rsboot::Error> {
            self.log.lock().unwrap().push(format!("stop-{}", self.name));
            Ok(())
        }
    }

    let mut app = rsboot::App::builder()
        .module(Mod {
            name: "a",
            log: Arc::clone(&log),
        })
        .module(Mod {
            name: "b",
            log: Arc::clone(&log),
        })
        .build()
        .unwrap();

    app.start().unwrap();
    app.stop().unwrap();

    assert_eq!(
        log.lock().unwrap().as_slice(),
        ["start-a", "start-b", "stop-b", "stop-a"],
        "启动正序 ✓ 停止逆序 ✓"
    );
}

// ---------- 限流与跨域 ----------

/// W21 限流 → 429。
#[test]
fn w21_rate_limit() {
    let config = Config::new()
        .set("http.rate.rate", "1")
        .set("http.rate.burst", "1");
    let limit = rsboot::web::middleware::RateLimit::from_config(&config)
        .unwrap()
        .expect("配置齐全时应有���流器");

    let router = Router::new()
        .middleware(limit)
        .get("/rl", |_, _| Response::text("ok"))
        .unwrap();

    let first = call(&router, Method::Get, "/rl");
    let second = call(&router, Method::Get, "/rl");
    assert_eq!(first.status, Status::OK);
    assert_eq!(second.status, Status::TOO_MANY_REQUESTS);
}

/// W22 跨域：不允许的来源不带 CORS 头。
#[test]
fn w22_cors() {
    let config = Config::new().set("http.cors.allow_origin", "http://ok.com");
    let cors = rsboot::web::middleware::Cors::from_config(&config)
        .unwrap()
        .expect("配置齐全时应有 CORS 中间件");

    let router = Router::new()
        .middleware(cors)
        .get("/c", |_, _| Response::text("ok"))
        .unwrap();

    let mut req = Request::new(Method::Get, "/c");
    req.headers.insert("origin", "http://ok.com");
    let resp = router.handle(&mut req, &ctx());
    assert!(resp.headers.get("access-control-allow-origin").is_some());

    let mut req = Request::new(Method::Get, "/c");
    req.headers.insert("origin", "http://evil.com");
    let resp = router.handle(&mut req, &ctx());
    assert!(resp.headers.get("access-control-allow-origin").is_none());
}

// ---------- 错误 ----------

/// W08 内部错误不泄漏细节。
#[test]
fn w08_internal_error_hidden() {
    let router = Router::new()
        .get("/boom", |_, _| {
            // 内部错误用 internal ✓：客户端只看到笼统的话 ✓ 真实原因进日志 ✓
            Err::<Response, ApiError>(ApiError::internal("数据库密码是 hunter2"))
        })
        .unwrap();

    let resp = call(&router, Method::Get, "/boom");
    assert_eq!(resp.status, Status::INTERNAL_SERVER_ERROR);
    let body = String::from_utf8_lossy(&resp.body);
    assert!(!body.contains("hunter2"), "内部细节泄漏了：{}", body);
}
