/// 热加载读到的变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadEvent {
    /// 已生效的键
    Applied(Vec<String>),
    /// 变了但需要重启才生效的键
    NeedsRestart(Vec<String>),
    /// 文件读不了/解析失败，旧配置仍在服务
    Failed(String),
}
