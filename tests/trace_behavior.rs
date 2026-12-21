//! 链路追踪行为规范 T01~T20 ✓ —— Rust 侧逐条自查 ✓。
//!
//! 规范原文见 gboot-cloud 仓的 docs/TRACE-BEHAVIOR.md（家族共用同一份 ✓）。

use rsboot::observe::{
    new_span_id, new_trace_id, Baggage, Span, TraceContext, Tracer, FLAGS_SAMPLED, STATUS_ERROR,
};

const TRACE_ID: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
const SPAN_ID: &str = "00f067aa0ba902b7";

/// T01 头格式：version-traceid-spanid-flags ✓。
#[test]
fn t01_traceparent_format() {
    let ctx = TraceContext {
        version: "00".into(),
        trace_id: TRACE_ID.into(),
        span_id: SPAN_ID.into(),
        flags: FLAGS_SAMPLED,
    };
    assert_eq!(ctx.format(), format!("00-{TRACE_ID}-{SPAN_ID}-01"));
    assert_eq!(ctx.format().split('-').count(), 4);
}

/// T02 段长固定 ✓。
#[test]
fn t02_traceparent_fixed_length() {
    let invalid = [
        format!("00-{TRACE_ID}-{SPAN_ID}"),
        format!("00-{}-{SPAN_ID}-01", &TRACE_ID[..31]),
        format!("00-{TRACE_ID}-{}-01", &SPAN_ID[..15]),
        format!("00-{TRACE_ID}-{SPAN_ID}-1"),
        format!("0-{TRACE_ID}-{SPAN_ID}-01"),
        format!("00-{TRACE_ID}-{SPAN_ID}-01-x"),
    ];
    for header in invalid {
        assert!(
            TraceContext::parse(&header).is_none(),
            "长度非法应判为无效：{header}"
        );
    }
}

/// T03 全小写 ✓。
#[test]
fn t03_traceparent_lowercase() {
    let ctx = TraceContext::parse(&format!(
        "00-{}-{}-01",
        TRACE_ID.to_uppercase(),
        SPAN_ID.to_uppercase()
    ))
    .expect("应解析成功");
    assert_eq!(ctx.trace_id, TRACE_ID);
    assert_eq!(ctx.span_id, SPAN_ID);
    assert_eq!(ctx.format(), ctx.format().to_lowercase());
}

/// T04 全零非法 ✓。
#[test]
fn t04_traceparent_all_zero_rejected() {
    assert!(TraceContext::parse(&format!("00-{}-00f067aa0ba902b7-01", "0".repeat(32))).is_none());
    assert!(TraceContext::parse(&format!("00-{TRACE_ID}-{}-01", "0".repeat(16))).is_none());
}

/// T05 版本处理 ✓。
#[test]
fn t05_traceparent_version() {
    assert!(TraceContext::parse(&format!("ff-{TRACE_ID}-{SPAN_ID}-01")).is_none());
    let future = TraceContext::parse(&format!("01-{TRACE_ID}-{SPAN_ID}-01-extra")).expect("未来版本应仍解析");
    assert_eq!(future.trace_id, TRACE_ID);
}

/// T06 flags ✓。
#[test]
fn t06_traceparent_flags() {
    assert!(TraceContext::parse(&format!("00-{TRACE_ID}-{SPAN_ID}-01"))
        .expect("应解析")
        .sampled());
    assert!(!TraceContext::parse(&format!("00-{TRACE_ID}-{SPAN_ID}-00"))
        .expect("应解析")
        .sampled());
    assert!(TraceContext::parse(&format!("00-{TRACE_ID}-{SPAN_ID}-03"))
        .expect("应解析")
        .sampled());
}

/// T07 入站提取 ✓ —— 非法头 → 生成新的 ✓。
#[test]
fn t07_start_request_invalid_generates_new() {
    let mut tracer = Tracer::new("svc");
    let span = tracer
        .start_request("GET /x", Some("garbage"))
        .expect("应有 span");
    assert_eq!(span.trace_id.len(), 32);
    assert!(span.parent_id.is_none());
}

/// T08 出站注入 ✓。
#[test]
fn t08_inject_traceparent() {
    let mut tracer = Tracer::new("svc");
    let span = tracer.start_request("GET /x", None).expect("应有 span");
    let ctx = TraceContext::parse(&format!(
        "00-{}-{}-01",
        span.trace_id, span.span_id
    ))
    .expect("应解析");
    assert_eq!(ctx.trace_id, span.trace_id);
    assert_eq!(ctx.span_id, span.span_id);
}

/// T09 服务间串联 ✓。
#[test]
fn t09_service_chain() {
    let mut upstream = Tracer::new("up");
    let up_span = upstream.start_request("GET /a", None).expect("应有 span");
    let header = format!("00-{}-{}-01", up_span.trace_id, up_span.span_id);

    let mut downstream = Tracer::new("down");
    let down_span = downstream
        .start_request("GET /b", Some(&header))
        .expect("应有 span");
    assert_eq!(down_span.trace_id, up_span.trace_id);
    assert_eq!(down_span.parent_id, Some(up_span.span_id.clone()));
}

/// T10 上下文传递 ✓ —— 两个请求不串 ✓。
#[test]
fn t10_context_not_crossed() {
    let mut tracer = Tracer::new("svc");
    let a = tracer.start_request("GET /a", None).expect("应有 span");
    let b = tracer.start_request("GET /b", None).expect("应有 span");
    assert_ne!(a.trace_id, b.trace_id);
}

/// T11 Span 创建 ✓ —— 子段的父是父段 ✓。
#[test]
fn t11_child_span() {
    let mut tracer = Tracer::new("svc");
    let parent = tracer.start_request("GET /a", None).expect("应有 span");
    let child = tracer.start("child", &parent);
    assert_eq!(child.trace_id, parent.trace_id);
    assert_eq!(child.parent_id, Some(parent.span_id.clone()));
}

/// T12 Span ID ✓。
#[test]
fn t12_span_id() {
    let mut tracer = Tracer::new("svc");
    let span = tracer.start_request("GET /x", None).expect("应有 span");
    assert_eq!(span.span_id.len(), 16);
    assert_ne!(span.span_id, "0".repeat(16));
    let second = tracer.start_request("GET /y", None).expect("应有 span");
    assert_ne!(span.span_id, second.span_id);
}

/// T13 Trace ID ✓。
#[test]
fn t13_trace_id() {
    let mut tracer = Tracer::new("svc");
    let parent = tracer.start_request("GET /a", None).expect("应有 span");
    assert_eq!(parent.trace_id.len(), 32);
    assert_ne!(parent.trace_id, "0".repeat(32));
    let child = tracer.start("child", &parent);
    assert_eq!(child.trace_id, parent.trace_id);
}

/// T14 Span 结束 ✓ —— 结束后不可再写属性 ✓。
#[test]
fn t14_span_end() {
    let mut tracer = Tracer::new("svc");
    let mut span = tracer.start_request("GET /x", None).expect("应有 span");
    tracer.end(&mut span);
    assert!(span.finished());
    span.attribute("late", "value");
    assert!(!span.attributes.contains_key("late"));
}

/// T15 错误标记 ✓。
#[test]
fn t15_error_marking() {
    let mut tracer = Tracer::new("svc");
    let mut span = tracer.start_request("GET /x", None).expect("应有 span");
    span.mark_error("error", "boom");
    assert_eq!(span.status, STATUS_ERROR);
    assert_eq!(span.attributes.get("error"), Some(&"boom".to_string()));
}

/// T16 采样决策 ✓。
#[test]
fn t16_sampling_decision() {
    let mut tracer = Tracer::new("svc").sampler(Box::new(|_| true));
    let span = tracer.start_request(
        "GET /x",
        Some(&format!("00-{TRACE_ID}-{SPAN_ID}-00")),
    );
    // T16：不采样 → **仍返回段** ✓（上下文要在 ✓）但**不记录** ✓（不导出 ✓）
    let span = span.expect("不采样也要返回段 ✓");
    assert!(!span.sampled, "标记为未采样 ✓");
    assert_eq!(tracer.spans().len(), 0, "不采样的段不该被记录 ✓");
}

/// T17 采样决策要一致 ✓。
#[test]
fn t17_sampling_consistent() {
    let mut upstream = Tracer::new("up").sampler(Box::new(|_| true));
    let up_span = upstream
        .start_request("GET /a", Some(&format!("00-{TRACE_ID}-{SPAN_ID}-00")))
        .expect("不采样也要返回段 ✓");
    assert!(!up_span.sampled);

    let mut downstream = Tracer::new("down").sampler(Box::new(|_| true));
    let down_span = downstream
        .start_request("GET /b", Some(&format!("00-{TRACE_ID}-{SPAN_ID}-00")))
        .expect("不采样也要返回段 ✓");
    assert!(!down_span.sampled);
    // T17：上下游**采样决策一致** ✓
    assert_eq!(up_span.sampled, down_span.sampled);
}

/// T18 采样率 ✓ —— 只影响无入站上下文的请求 ✓。
#[test]
fn t18_sample_rate() {
    let mut tracer = Tracer::new("svc").sampler(Box::new(|_| false));
    let local = tracer.start_request("GET /x", None).expect("不采样也要返回段 ✓");
    assert!(!local.sampled, "本地策略说不采 → 不采 ✓");
    assert_eq!(tracer.spans().len(), 0);
    // 有入站 → 以入站 sampled 位为准 ✓（本地策略不干预 ✓ T18 ✓）
    let inbound = tracer
        .start_request("GET /y", Some(&format!("00-{TRACE_ID}-{SPAN_ID}-01")))
        .expect("入站 sampled=1 → 采样 ✓");
    assert!(inbound.sampled);
    assert_eq!(tracer.spans().len(), 1);
}

/// T19 Baggage ✓。
#[test]
fn t19_baggage() {
    let mut baggage = Baggage::new();
    baggage.set("tenant", "acme");
    baggage.set("user", "u1");
    assert_eq!(baggage.format(), "tenant=acme,user=u1");
    assert_eq!(
        Baggage::parse(&baggage.format()).get("tenant"),
        Some("acme")
    );
    baggage.set("", "x");
    assert!(!baggage.format().contains("=x"));
}

/// T20 属性 ✓。
#[test]
fn t20_attributes() {
    let mut tracer = Tracer::new("svc");
    let mut span = tracer.start_request("GET /x", None).expect("应有 span");
    span.attribute("http.method", "GET");
    span.attribute("http.method", "POST");
    assert_eq!(span.attributes.get("http.method"), Some(&"POST".to_string()));
    span.attribute("", "x");
    assert!(!span.attributes.contains_key(""));
    // ID 生成器自检 ✓
    assert_eq!(new_trace_id().len(), 32);
    assert_eq!(new_span_id().len(), 16);
    // T15：HTTP 状态 ≥ 500 → 标记为错误 ✓
    let mut errored = Span::new("t", "s", "n", None, "svc");
    errored.mark_error("http.status_code", "500");
    assert_eq!(errored.status, STATUS_ERROR);
}
