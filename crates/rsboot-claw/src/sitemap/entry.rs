/// sitemap 里的一条。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entry {
    pub loc: String,
    pub lastmod: Option<String>,
    /// 站点给的优先级提示（0.0–1.0）。v0.2 只解析，不入队、不排序。
    pub priority: Option<String>,
}
