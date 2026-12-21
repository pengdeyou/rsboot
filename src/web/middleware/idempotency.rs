//! 幂等键。
//!
//! 客户端带 `Idempotency-Key` 头 → 同一个键**只执行一次** ✓
//! 重复请求**回放首次结果** ✓（状态码 + 响应体完全一致 ✓
//! 不重复下单 / 不重复扣款 ✓）。
//!
//! ## 语义细则（与家族规范 W25 一一对应 ✓）
//!
//! 1. 作用域 = (方法, 路径, 键) ✓ 同一个键打两个接口互不干扰 ✓
//! 2. 只对写方法生效 ✓（POST/PUT/PATCH/DELETE ✓ GET/HEAD 天然幂等 ✓ 直接忽略 ✓）
//! 3. 回放响应带 `Idempotency-Replayed: true` ✓
//! 4. 并发同键只执行一次 ✓ 其余等待首次结果后回放 ✓
//! 5. 失败（5xx）**不记录** ✓ 同键重试能真正重跑 ✓
//! 6. 记录有 TTL ✓ 过期后同键重新执行 ✓
//! 7. 没带键 → 行为与没装这个中间件完全一样 ✓
//! 8. 空白键视为没带 ✓
//!
//! ## 为什么用 before/after 两头
//!
//! rsboot 的中间件是**洋葱模型** ✓：`before` 在处理器之前 ✓ `after` 在响应成形后 ✓。
//! 幂等需要"先看有没有旧结果 ✓ 有就短路回放 ✓ 没有就跑处理器 ✓
//! 跑完把结果存下来" —— 这正好是 `before` + `after` 两头 ✓：
//!
//! - `before`：命中已有结果 → 直接短路返回 ✓（处理器根本不跑 ✓）
//! - `after`：把这次的响应存进记录表 ✓（供后来的同键请求回放 ✓）
//!
//! ## 并发同键怎么只跑一次
//!
//! `before` 拿锁把记录标成"执行中" ✓ 后到的同键请求看见"执行中"就**等** ✓
//! （`Condvar` ✓ 阻塞到首次出结果 ✓）→ 然后回放 ✓。
//! 用 `Mutex` + `Condvar` 而不是 `RwLock` ✓ —— 需要"等待完成"这个语义 ✓
//! `RwLock` 表达不了 ✓。
//!
//! **注意**：记录存在进程内存里 ✓ 多实例部署需要换成共享存储
//! （例如 Redis 的 SET NX + 过期）✓。

use std::collections::HashMap;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::runtime::context::Context;
use crate::web::http::Method;
use crate::web::middleware::Middleware;
use crate::web::request::Request;
use crate::web::response::Response;

/// 幂等键请求头名。
pub const HEADER_KEY: &str = "Idempotency-Key";

/// 回放标记头名。
pub const HEADER_REPLAYED: &str = "Idempotency-Replayed";

/// 请求级标记：本次请求抢到了执行权 ✓（after 靠它决定要不要存快照 ✓）。
struct FirstRun;

/// 记录表里的一条记录 ✓。
struct Entry {
    /// 首次执行的响应快照 ✓（`None` = 还在跑 ✓）。
    response: Option<Response>,
    /// 过期时刻 ✓。
    expire_at: Instant,
}

/// 幂等键中间件。
pub struct Idempotency {
    /// 记录保留时长 ✓。
    ttl: Duration,
    /// 记录条数上限 ✓（超过上限先清理过期项 ✓ 仍超则放行 ✓）。
    max_keys: usize,
    /// 记录表 ✓。
    records: Mutex<HashMap<String, Entry>>,
    /// "首次执行完成"的信号灯 ✓（并发同键的等待者靠它醒来 ✓）。
    cv: Condvar,
}

impl std::fmt::Debug for Idempotency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Idempotency")
            .field("ttl", &self.ttl)
            .field("max_keys", &self.max_keys)
            .field(
                "keys",
                &self.records.lock().map(|m| m.len()).unwrap_or(0),
            )
            .finish()
    }
}

impl Idempotency {
    /// 新的幂等键中间件 ✓（默认 24 小时 ✓）。
    pub fn new() -> Self {
        Self::with_ttl(Duration::from_secs(86400))
    }

    /// 指定保留时长的幂等键中间件 ✓。
    pub fn with_ttl(ttl: Duration) -> Self {
        Self {
            ttl,
            max_keys: 10000,
            records: Mutex::new(HashMap::new()),
            cv: Condvar::new(),
        }
    }

    /// 指定记录条数上限 ✓。
    pub fn with_max_keys(mut self, max_keys: usize) -> Self {
        self.max_keys = max_keys;
        self
    }

    /// 清空记录（测试或热重载用 ✓）。
    pub fn reset(&self) {
        if let Ok(mut map) = self.records.lock() {
            map.clear();
        }
    }
}

impl Default for Idempotency {
    fn default() -> Self {
        Self::new()
    }
}

impl Middleware for Idempotency {
    fn name(&self) -> &'static str {
        "idempotency"
    }

    fn before(&self, req: &mut Request, _ctx: &Context) -> Option<Response> {
        // 细则 2：只对写方法生效 ✓（GET/HEAD 天然幂等 ✓ 不做无意义的缓存 ✓）
        if !is_write_method(req.method) {
            return None;
        }
        // 细则 8：空白键视为没带 ✓
        let raw = req.header(HEADER_KEY).unwrap_or("").trim();
        if raw.is_empty() {
            // 细则 7：没带键 → 放行 ✓
            return None;
        }
        // 细则 1：作用域 = (方法, 路径, 键) ✓
        let scope = format!("{:?} {}\u{0}{}", req.method, req.path, raw);
        let now = Instant::now();

        let mut map = match self.records.lock() {
            Ok(guard) => guard,
            // 锁坏了 → 放行 ✓（不能因为幂等把服务搞挂 ✓）
            Err(_) => return None,
        };

        loop {
            match map.get(&scope) {
                Some(entry) if now >= entry.expire_at => {
                    // 细则 6：过期 → 当作新请求 ✓
                    map.remove(&scope);
                    continue;
                }
                Some(entry) => {
                    if let Some(response) = &entry.response {
                        // 细则 3：已有结果 → 回放 ✓ 带标记头 ✓
                        let mut replay = response.clone();
                        replay.headers.insert(HEADER_REPLAYED, "true");
                        return Some(replay);
                    }
                    // 细则 4：正在执行 → 等首次结果 ✓（不是各跑一遍 ✓）
                    let (guard, _) = self
                        .cv
                        .wait_timeout(map, self.ttl)
                        .unwrap_or_else(|e| e.into_inner());
                    map = guard;
                    continue;
                }
                None => {
                    if map.len() >= self.max_keys {
                        // 先清理过期项 ✓
                        map.retain(|_, entry| now < entry.expire_at);
                        if map.len() >= self.max_keys {
                            // 超过上限 → 放行 ✓（宁可多执行一次 ✓ 不能变成拒绝服务 ✓）
                            return None;
                        }
                    }
                    map.insert(
                        scope.clone(),
                        Entry {
                            response: None,
                            expire_at: now + self.ttl,
                        },
                    );
                    // 抢到执行权 ✓
                    req.extensions.insert(FirstRun);
                    return None;
                }
            }
        }
    }

    fn after(&self, req: &Request, _ctx: &Context, resp: Response) -> Response {
        // 只有抢到执行权的那次请求才存快照 ✓（回放的不该覆盖 ✓）
        if req.extensions.get::<FirstRun>().is_none() {
            return resp;
        }
        let raw = req.header(HEADER_KEY).unwrap_or("").trim();
        if raw.is_empty() {
            return resp;
        }
        let scope = format!("{:?} {}\u{0}{}", req.method, req.path, raw);
        let now = Instant::now();

        let mut map = match self.records.lock() {
            Ok(guard) => guard,
            Err(_) => return resp,
        };
        let failed = resp.status.0 >= 500;
        if failed {
            // 细则 5：5xx 不记录 ✓（同键重试能真正重跑 ✓）
            map.remove(&scope);
        } else if let Some(entry) = map.get_mut(&scope) {
            entry.response = Some(resp.clone());
            entry.expire_at = now + self.ttl;
        }
        drop(map);
        // 唤醒并发同键的等待者 ✓
        self.cv.notify_all();
        resp
    }
}

/// 写方法判定 ✓（POST/PUT/PATCH/DELETE ✓）。
fn is_write_method(method: Method) -> bool {
    matches!(
        method,
        Method::Post | Method::Put | Method::Patch | Method::Delete
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Environment};
    use crate::web::http::Status;

    fn ctx() -> Context {
        Context::new(Config::new(), vec![], None, Environment::Dev)
    }

    #[test]
    fn ignores_get() {
        let mut req = Request::new(Method::Get, "/x");
        req.headers.insert(HEADER_KEY, "k");
        let mw = Idempotency::new();
        assert!(mw.before(&mut req, &ctx()).is_none());
        assert!(req.extensions.get::<FirstRun>().is_none());
    }

    #[test]
    fn blank_key_is_no_key() {
        let mut req = Request::new(Method::Post, "/x");
        req.headers.insert(HEADER_KEY, "   ");
        let mw = Idempotency::new();
        assert!(mw.before(&mut req, &ctx()).is_none());
        assert!(req.extensions.get::<FirstRun>().is_none());
    }

    #[test]
    fn post_claims_first_run() {
        let mut req = Request::new(Method::Post, "/x");
        req.headers.insert(HEADER_KEY, "k");
        let mw = Idempotency::new();
        assert!(mw.before(&mut req, &ctx()).is_none());
        assert!(req.extensions.get::<FirstRun>().is_some());
    }

    #[test]
    fn replay_after_first_completed() {
        let mw = Idempotency::new();
        let mut first = Request::new(Method::Post, "/x");
        first.headers.insert(HEADER_KEY, "k");
        mw.before(&mut first, &ctx());
        let resp = mw.after(&first, &ctx(), Response::text("ok"));

        let mut second = Request::new(Method::Post, "/x");
        second.headers.insert(HEADER_KEY, "k");
        let replay = mw.before(&mut second, &ctx()).expect("应回放");
        assert_eq!(replay.body, resp.body);
        assert_eq!(replay.headers.get(HEADER_REPLAYED), Some("true"));
    }

    #[test]
    fn scope_isolated_by_path() {
        let mw = Idempotency::new();
        let mut first = Request::new(Method::Post, "/a");
        first.headers.insert(HEADER_KEY, "k");
        mw.before(&mut first, &ctx());
        mw.after(&first, &ctx(), Response::text("ok"));

        let mut other = Request::new(Method::Post, "/b");
        other.headers.insert(HEADER_KEY, "k");
        assert!(mw.before(&mut other, &ctx()).is_none());
    }

    #[test]
    fn failure_is_not_cached() {
        let mw = Idempotency::new();
        let mut first = Request::new(Method::Post, "/x");
        first.headers.insert(HEADER_KEY, "k");
        mw.before(&mut first, &ctx());
        mw.after(
            &first,
            &ctx(),
            Response::text("boom").with_status(Status::INTERNAL_SERVER_ERROR),
        );

        let mut retry = Request::new(Method::Post, "/x");
        retry.headers.insert(HEADER_KEY, "k");
        assert!(mw.before(&mut retry, &ctx()).is_none());
    }
}
