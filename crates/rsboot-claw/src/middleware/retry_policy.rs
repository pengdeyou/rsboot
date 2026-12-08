use super::*;

/// 按状态码 + 网络错误重试。
///
/// 默认重试 2 次。**只决定要不要重试**，退避节奏由
/// [`Crawler::retry_backoff`](crate::Crawler) 统一控制——两处都配会打架。
///
/// 重试的状态码是 `408` / `429` / `5xx`——这三个是"对面让我等一下再试"的信号；
/// `404` / `403` 重试多少次都是同一个答案。
pub struct RetryPolicy {
    pub(crate) retries: usize,
}

impl RetryPolicy {
    pub fn new() -> Self {
        Self { retries: 2 }
    }

    pub fn retries(mut self, n: usize) -> Self {
        self.retries = n;
        self
    }

    pub fn limit(&self) -> usize {
        self.retries
    }

    pub(crate) fn worth_retrying(status: u16) -> bool {
        status == 408 || status == 429 || status >= 500
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl Middleware for RetryPolicy {
    fn after(&self, _url: &Url, status: u16, attempt: usize) -> Action {
        if Self::worth_retrying(status) && attempt < self.retries {
            Action::Retry
        } else {
            Action::Continue
        }
    }

    fn on_error(&self, _url: &Url, _error: &Error, attempt: usize) -> Action {
        if attempt < self.retries {
            Action::Retry
        } else {
            Action::Continue
        }
    }
}
