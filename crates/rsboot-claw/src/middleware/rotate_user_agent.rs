use super::*;

/// 每个请求换一个 UA。
///
/// 用 `AtomicUsize` 轮转而不是随机：并发下也要确定——"第 N 个请求用第
/// N % k 个 UA"能在测试里断言出来，随机不行。
pub struct RotateUserAgent {
    pub(crate) agents: Vec<String>,
    pub(crate) cursor: AtomicUsize,
}

impl RotateUserAgent {
    pub fn new(agents: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let agents: Vec<String> = agents.into_iter().map(Into::into).collect();
        assert!(!agents.is_empty(), "RotateUserAgent 至少要一个 UA");
        Self {
            agents,
            cursor: AtomicUsize::new(0),
        }
    }

    /// 已经发出过多少个请求（用于断言轮转真的转起来了）。
    pub fn issued(&self) -> usize {
        self.cursor.load(Ordering::Relaxed)
    }
}

impl Middleware for RotateUserAgent {
    fn before(&self, _url: &Url, headers: &mut Vec<(String, String)>, _attempt: usize) -> Action {
        let i = self.cursor.fetch_add(1, Ordering::Relaxed);
        headers.push((
            "user-agent".to_string(),
            self.agents[i % self.agents.len()].clone(),
        ));
        Action::Continue
    }
}
