use super::*;

/// 一趟扫描的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub title: String,
    pub description: String,
    /// `<link rel="canonical">`，站点用它声明"这一页的正式地址"
    pub canonical: Option<String>,
    /// `<base href>`——所有相对链接的真实基准
    pub base: Option<String>,
    pub links: Vec<Link>,
    /// 可见文本（跳过 script / style / 注释），连续空白压成一个空格
    pub text: String,
    /// `(层级, 文本)`，`h1`–`h6`
    pub headings: Vec<(u8, String)>,
}

impl Document {
    /// 只取 `h1`–`h6` 拼成一行，做摘要/分类够用了。
    pub fn headings_text(&self) -> String {
        self.headings
            .iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}
