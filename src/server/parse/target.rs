/// 请求行里的目标：`/path?query`。
///
/// 两个字段都是**原始请求头缓冲里的区间**，解析不做任何分配；`Request`
/// 也直接借用它们，所以一次请求从头到尾只有 body 会分配。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target<'a> {
    pub path: &'a str,
    pub query: &'a str,
}
