/// 钩子返回值。见模块文档里的表。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Continue,
    Retry,
    Skip,
}
