/// 为什么要重试。决定"能不能重试"和"要不要算进熔断"。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryReason {
    /// 连不上：请求肯定没送达
    NotSent,
    /// 送达了但没回来（超时 / 断连）：不确定下游有没有执行
    Ambiguous,
    /// 下游明确返回 5xx
    ServerError,
    /// 不该重试（4xx、熔断中、非幂等）
    No,
}
