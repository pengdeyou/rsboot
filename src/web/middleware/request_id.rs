//! 请求 ID。
//!
//! 给每个请求打一个 ID：入站带了 `X-Request-Id` 就沿用 ✓ 没带就生成一个 ✓，
//! 然后写回响应头 ✓ —— 客户端拿着这个 ID 报障，服务端在日志里能对上 ✓。
//!
//! ## 为什么放在 `extensions` 里
//!
//! 中间件自己的字段是**所有请求共享**的 ✓ 并发下会互相覆盖 ✗；
//! `extensions` 是**请求级**的 ✓ —— 和 `log.rs` 里放 `Instant` 是同一个道理 ✓。
//!
//! ## ID 从哪来
//!
//! 默认用「时间戳 + 计数器 + 随机数」的十六进制串 ✓：
//! - 不引第三方 crate ✓（rsboot 的规矩是零运行时依赖 ✓）；
//! - 单进程内不重复 ✓（计数器 ✓）；
//! - 跨进程几乎不重复 ✓（随机数 ✓）；
//! - 可读 ✓（十六进制 ✓ 便于日志里肉眼比对 ✓）。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::runtime::context::Context;
use crate::web::middleware::Middleware;
use crate::web::request::Request;
use crate::web::response::Response;

/// 响应头名。
pub const HEADER: &str = "X-Request-Id";

/// 请求级存放请求 ID 的键（私有类型 ✓ 避免和业务的键撞 TypeId ✓）。
struct RequestIdKey(String);

/// 全局计数器（保证同一进程内不重复 ✓）。
static COUNTER: AtomicU64 = AtomicU64::new(1);

/// 生成一个请求 ID。
fn generate() -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    // 混入地址低位的熵（单进程多实例时也不至于完全一致 ✓）
    let entropy = &COUNTER as *const _ as u64;
    let mut x = ts ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ entropy;
    let mut out = String::with_capacity(32);
    for _ in 0..4 {
        // xorshift64*：够用的伪随机 ✓（ID 唯一性不依赖密码学强度 ✓）
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let v = x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32;
        out.push_str(&format!("{:08x}", v));
    }
    out
}

/// 请求 ID 中间件。
pub struct RequestId {
    /// 响应头名（默认 `X-Request-Id` ✓）。
    header: &'static str,
    /// 是否生成新的 ID（false = 只沿用入站的 ✓）。
    generate: bool,
}

impl RequestId {
    /// 新的请求 ID 中间件。
    pub fn new() -> Self {
        Self {
            header: HEADER,
            generate: true,
        }
    }

    /// 只沿用入站头里的 ID（不生成新的 ✓）。
    ///
    /// 适合「上游网关已经打了 ID ✓ 服务端只做透传 ✓」的场景 ✓。
    pub fn passthrough() -> Self {
        Self {
            header: HEADER,
            generate: false,
        }
    }

    /// 改响应头名。
    pub fn with_header(mut self, header: &'static str) -> Self {
        self.header = header;
        self
    }
}

impl Default for RequestId {
    fn default() -> Self {
        Self::new()
    }
}

impl Middleware for RequestId {
    fn name(&self) -> &'static str {
        "request-id"
    }

    fn before(&self, req: &mut Request, _ctx: &Context) -> Option<Response> {
        let id = match req.header(self.header) {
            Some(existing) if !existing.is_empty() => existing.to_string(),
            _ => {
                if !self.generate {
                    return None;
                }
                generate()
            }
        };
        req.extensions.insert(RequestIdKey(id));
        None
    }

    fn after(&self, req: &Request, _ctx: &Context, mut resp: Response) -> Response {
        if let Some(RequestIdKey(id)) = req.extensions.get::<RequestIdKey>() {
            resp.headers.insert(self.header, id);
        }
        resp
    }
}

/// 取当前请求的 ID（业务代码里用 ✓）。
pub fn request_id<'a>(req: &'a Request) -> Option<&'a str> {
    req.extensions.get::<RequestIdKey>().map(|r| r.0.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Environment};

    fn ctx() -> Context {
        Context::new(Config::new(), vec![], None, Environment::Dev)
    }

    #[test]
    fn generates_and_writes_back() {
        let mut req = Request::new(crate::web::http::Method::Get, "/x");
        let mw = RequestId::new();
        assert!(mw.before(&mut req, &ctx()).is_none());
        let id = request_id(&req).expect("应有请求 ID");
        assert_eq!(id.len(), 32);

        let mut resp = Response::text("ok");
        resp = mw.after(&req, &ctx(), resp);
        assert_eq!(resp.headers.get(HEADER), Some(id));
    }

    #[test]
    fn reuses_incoming_id() {
        let mut req = Request::new(crate::web::http::Method::Get, "/x");
        req.headers.insert(HEADER, "from-upstream");
        let mw = RequestId::new();
        mw.before(&mut req, &ctx());
        assert_eq!(request_id(&req), Some("from-upstream"));
    }

    #[test]
    fn passthrough_does_not_generate() {
        let mut req = Request::new(crate::web::http::Method::Get, "/x");
        let mw = RequestId::passthrough();
        mw.before(&mut req, &ctx());
        assert_eq!(request_id(&req), None);
    }

    #[test]
    fn ids_are_unique() {
        let mut a = Request::new(crate::web::http::Method::Get, "/x");
        let mut b = Request::new(crate::web::http::Method::Get, "/x");
        RequestId::new().before(&mut a, &ctx());
        RequestId::new().before(&mut b, &ctx());
        assert_ne!(request_id(&a), request_id(&b));
    }
}
