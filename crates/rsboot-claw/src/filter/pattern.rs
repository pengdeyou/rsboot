use super::*;

/// 一条过滤规则。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    pub(crate) raw: String,
}

impl Pattern {
    pub fn new(raw: impl Into<String>) -> Self {
        Self { raw: raw.into() }
    }

    /// 匹配 `path?query`。
    pub fn matches(&self, target: &str) -> bool {
        glob_match(self.raw.as_bytes(), target.as_bytes())
    }

    pub fn as_str(&self) -> &str {
        &self.raw
    }
}
