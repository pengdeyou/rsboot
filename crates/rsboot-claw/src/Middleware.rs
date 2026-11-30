//! Downloader Middleware：请求发出去之前、响应回来之后、出错时的三个钩子。
//!
//! Scrapy 的分层里，这一层管"怎么发"——UA 轮换、加头、按状态码/错误决定重试。
//! 它和 Sink 的区别：
//!
//! - `Sink`（[`crate::pipeline`]）管**结果往哪写**，拿不到请求，也改不了请求
//! - `Middleware`（这里）管**请求怎么发**，改的是要发出去的东西，不碰落盘
//!
//! 每个钩子返回 [`Action`]：
//!
//! | 返回 | 含义 |
//! | --- | --- |
//! | `Continue` | 走下一层，最终照常发/照常收 |
//! | `Skip` | 这一页不要了（不发，或收到了也丢） |
//! | `Retry` | 重发（由调用方退避后重试；有硬上限护住，不会被中间件拖成死循环） |
//!
//! 多个中间件按注册顺序串起来：任一 `Skip` 就短路，任一 `Retry` 就重试。
//!
//! 明确不做**代理**：HTTP 代理要 `CONNECT` 隧道或把请求行改成绝对 URI，
//! 还要处理 `407` 认证，是另一套东西；零依赖下先不做，需要时自己实现一个
//! `Middleware` 也做不到（它只能改头，改不了连接目标），得在 `Client` 外面套。

#[path = "Action.rs"]
pub mod action;
pub use action::Action;
#[path = "RetryPolicy.rs"]
pub mod retry_policy;
pub use retry_policy::RetryPolicy;
#[path = "RotateUserAgent.rs"]
pub mod rotate_user_agent;
pub use rotate_user_agent::RotateUserAgent;
#[path = "StaticHeaders.rs"]
pub mod static_headers;
pub use static_headers::StaticHeaders;

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::http::Error;

use crate::url::Url;

/// 一个中间件。三个方法都有默认实现（`Continue`），实现时只覆盖需要的那个。
pub trait Middleware: Send + Sync {
    /// 请求发出前。`headers` 是本次请求的额外头，可以直接 push。
    /// `attempt` 从 0 开始，重试时递增。
    fn before(&self, url: &Url, headers: &mut Vec<(String, String)>, attempt: usize) -> Action {
        let _ = (url, headers, attempt);
        Action::Continue
    }

    /// 响应回来了（还没交给 handler）。
    fn after(&self, url: &Url, status: u16, attempt: usize) -> Action {
        let _ = (url, status, attempt);
        Action::Continue
    }

    /// 请求失败（连接错误、协议错误、body 超限……）。
    fn on_error(&self, url: &Url, error: &Error, attempt: usize) -> Action {
        let _ = (url, error, attempt);
        Action::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u() -> Url {
        Url::parse("http://a.com/x").unwrap()
    }

    #[test]
    fn retry_policy_counts_attempts() {
        let p = RetryPolicy::new().retries(2);
        assert_eq!(p.after(&u(), 503, 0), Action::Retry);
        assert_eq!(p.after(&u(), 503, 1), Action::Retry);
        assert_eq!(p.after(&u(), 503, 2), Action::Continue, "第 3 次不再重试");
        assert_eq!(p.after(&u(), 404, 0), Action::Continue, "404 不重试");
        assert_eq!(p.after(&u(), 429, 0), Action::Retry);
        assert_eq!(p.after(&u(), 200, 0), Action::Continue);
    }

    #[test]
    fn retry_policy_retries_errors_then_gives_up() {
        let p = RetryPolicy::new().retries(1);
        let e = Error::Connect("x".into());
        assert_eq!(p.on_error(&u(), &e, 0), Action::Retry);
        assert_eq!(p.on_error(&u(), &e, 1), Action::Continue);
    }

    #[test]
    fn ua_rotates_deterministically() {
        let r = RotateUserAgent::new(["a", "b", "c"]);
        let mut seen = Vec::new();
        for _ in 0..4 {
            let mut hs = Vec::new();
            r.before(&u(), &mut hs, 0);
            assert_eq!(hs.len(), 1);
            seen.push(hs[0].1.clone());
        }
        assert_eq!(seen, vec!["a", "b", "c", "a"], "轮转必须是确定的");
        assert_eq!(r.issued(), 4);
    }

    #[test]
    fn static_headers_are_appended() {
        let s = StaticHeaders::new([("Accept-Language", "zh-CN"), ("X-A", "1")]);
        let mut hs = Vec::new();
        s.before(&u(), &mut hs, 0);
        assert_eq!(hs.len(), 2);
        assert_eq!(hs[0].0, "Accept-Language");
    }
}
