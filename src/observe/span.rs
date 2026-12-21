//! 链路追踪的一段 ✓ —— 行为规范 T11~T15 ✓ T20 ✓。
//!
//! 生命周期 ✓：创建 → 写属性 → **结束** → 导出 ✓
//! 结束后**不可再写属性** ✓（T14 ✓）。

use std::collections::BTreeMap;

/// 未标记 ✓。
pub const STATUS_UNSET: &str = "unset";
/// 成功 ✓。
pub const STATUS_OK: &str = "ok";
/// 错误 ✓（T15 ✓）。
pub const STATUS_ERROR: &str = "error";

/// 链路追踪的一段 ✓。
#[derive(Debug, Clone)]
pub struct Span {
    /// 链路 ID ✓（T13 ✓）。
    pub trace_id: String,
    /// 本段 ID ✓（T12 ✓）。
    pub span_id: String,
    /// 段名 ✓。
    pub name: String,
    /// 父段 ID ✓（`None` = 根 ✓）。
    pub parent_id: Option<String>,
    /// 服务名 ✓。
    pub service: String,
    /// 状态 ✓（T15 ✓）。
    pub status: String,
    /// 属性 ✓（T20 ✓）。
    pub attributes: BTreeMap<String, String>,
    /// 事件 ✓。
    pub events: Vec<(String, u64)>,
    /// 结束时刻 ✓（`None` = 未结束 ✓ T14 ✓）。
    pub end_time: Option<u64>,
    /// 本次是否**采样** ✓（T16 ✓ —— 不采样的段**不导出** ✓ 但上下文仍在 ✓）。
    pub sampled: bool,
}

impl Span {
    /// 新建一段 ✓。
    pub fn new(
        trace_id: impl Into<String>,
        span_id: impl Into<String>,
        name: impl Into<String>,
        parent_id: Option<String>,
        service: impl Into<String>,
    ) -> Self {
        Span {
            trace_id: trace_id.into(),
            span_id: span_id.into(),
            name: name.into(),
            parent_id,
            service: service.into(),
            status: STATUS_UNSET.to_string(),
            attributes: BTreeMap::new(),
            events: Vec::new(),
            end_time: None,
            sampled: true,
        }
    }

    /// 是否已结束 ✓（T14 ✓）。
    pub fn finished(&self) -> bool {
        self.end_time.is_some()
    }

    /// 设置属性 ✓（T20 ✓）。
    ///
    /// 重复设置**覆盖**旧值 ✓ · 空键忽略 ✓ · **已结束的段不能再写** ✓（T14 ✓）。
    pub fn attribute(&mut self, key: &str, value: &str) -> &mut Self {
        if key.is_empty() || self.finished() {
            return self;
        }
        self.attributes.insert(key.to_string(), value.to_string());
        self
    }

    /// 记一个事件 ✓。
    pub fn event(&mut self, name: &str) -> &mut Self {
        if self.finished() {
            return self;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        self.events.push((name.to_string(), now));
        self
    }

    /// 标记为错误 ✓（T15 ✓）。
    pub fn mark_error(&mut self, key: &str, message: &str) -> &mut Self {
        self.status = STATUS_ERROR.to_string();
        self.attribute(key, message)
    }

    /// 结束这段 ✓（T14 ✓ —— **恰好一次** ✓）。
    pub fn finish(&mut self) -> &mut Self {
        if self.end_time.is_none() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            self.end_time = Some(now);
        }
        self
    }
}
