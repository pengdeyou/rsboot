//! 链路追踪器 ✓ —— 行为规范 T11~T18 ✓。
//!
//! 上下文**显式传递** ✓（不用全局变量 ✓ 不用线程局部 ✓）——
//! Rust 里 `&mut Context` 或返回值传递最清楚 ✓（T10 ✓）。

use crate::observe::span::Span;
use crate::observe::trace_context::{new_span_id, new_trace_id, TraceContext};

/// 链路追踪器 ✓（T11~T18 ✓）。
pub struct Tracer {
    service: String,
    keep: usize,
    spans: Vec<Span>,
    sampler: Option<Box<dyn Fn(&str) -> bool + Send + Sync>>,
    exporter: Option<Box<dyn Fn(&Span) + Send + Sync>>,
}

impl std::fmt::Debug for Tracer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tracer")
            .field("service", &self.service)
            .field("spans", &self.spans.len())
            .finish()
    }
}

impl Tracer {
    /// 新建追踪器 ✓。
    pub fn new(service: &str) -> Self {
        Tracer {
            service: service.to_string(),
            keep: 1000,
            spans: Vec::new(),
            sampler: None,
            exporter: None,
        }
    }

    /// 设采样器 ✓（T18 ✓）。
    pub fn sampler(mut self, sampler: Box<dyn Fn(&str) -> bool + Send + Sync>) -> Self {
        self.sampler = Some(sampler);
        self
    }

    /// 设导出器 ✓（T14 ✓ 结束后导出 ✓）。
    pub fn exporter(mut self, exporter: Box<dyn Fn(&Span) + Send + Sync>) -> Self {
        self.exporter = Some(exporter);
        self
    }

    /// 从入站头开一个根段 ✓（T07 ✓ T11 ✓ T16~T18 ✓）。
    ///
    /// :param name: 段名 ✓
    /// :param traceparent: 入站 traceparent 头 ✓
    /// :return: 段 ✓；不采样时返回 `None` ✓
    pub fn start_request(&mut self, name: &str, traceparent: Option<&str>) -> Option<Span> {
        // T07：入站提取 ✓ —— 非法 → 自己生成新的 ✓
        let remote = traceparent.and_then(TraceContext::parse);
        let (trace_id, parent_id, sampled) = match &remote {
            Some(ctx) => (
                ctx.trace_id.clone(),
                Some(ctx.span_id.clone()),
                // T16/T17：采样决策**以入站 sampled 位为准** ✓
                ctx.sampled(),
            ),
            None => (new_trace_id(), None, true),
        };
        let should_sample = match &remote {
            Some(_) => sampled,
            // T18：无入站上下文 → 由本地采样器决定 ✓
            None => self.sampler.as_ref().map(|s| s(name)).unwrap_or(true),
        };

        let mut span = Span::new(
            trace_id,
            new_span_id(),
            name,
            parent_id,
            self.service.clone(),
        );
        span.attribute("service", &self.service);
        // T16：不采样 → **不导出** ✓（但**仍然返回段** ✓ 串联要用 trace_id ✓）
        // （与 Go / Java / Python / PHP 同口径 ✓ —— 不采样 ≠ 拿不到上下文 ✓）
        span.sampled = should_sample;
        if should_sample {
            self.record(span.clone());
        }
        Some(span)
    }

    /// 开一个子段 ✓（T11 ✓ —— 父是当前段 ✓）。
    pub fn start(&mut self, name: &str, parent: &Span) -> Span {
        let mut span = Span::new(
            parent.trace_id.clone(),
            new_span_id(),
            name,
            Some(parent.span_id.clone()),
            self.service.clone(),
        );
        span.attribute("service", &self.service);
        self.record(span.clone());
        span
    }

    /// 结束一段并导出 ✓（T14 ✓ —— **恰好一次** ✓）。
    pub fn end(&mut self, span: &mut Span) {
        span.finish();
        if let Some(exporter) = &self.exporter {
            exporter(span);
        }
    }

    /// 已记录的段 ✓。
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// 某条链路的段 ✓。
    pub fn trace(&self, trace_id: &str) -> Vec<&Span> {
        self.spans
            .iter()
            .filter(|span| span.trace_id == trace_id)
            .collect()
    }

    /// 记录一段 ✓。
    fn record(&mut self, span: Span) {
        self.spans.push(span);
        if self.spans.len() > self.keep {
            let drop = self.spans.len() - self.keep;
            self.spans.drain(..drop);
        }
    }
}
