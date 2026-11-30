use super::*;

/// 给每个请求加固定的一组头（`Accept-Language`、`Cookie`、站点要求的 `Referer`）。
pub struct StaticHeaders {
    pub(crate) headers: Vec<(String, String)>,
}

impl StaticHeaders {
    pub fn new(pairs: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>) -> Self {
        Self {
            headers: pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        }
    }
}

impl Middleware for StaticHeaders {
    fn before(&self, _url: &Url, headers: &mut Vec<(String, String)>, _attempt: usize) -> Action {
        headers.extend(self.headers.iter().cloned());
        Action::Continue
    }
}
