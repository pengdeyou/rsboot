/// 请求体的长度声明。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyLen {
    /// 没有 body
    None,
    Length(usize),
}
