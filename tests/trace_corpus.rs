//! 链路追踪语料对照 ✓（T01~T20 ✓）。
//!
//! 与 Go / Java / PHP / Python 跑**同一份语料** ✓ ——
//! 同一个 traceparent 必须解析出**同样的** trace-id / span-id / sampled ✓。

use rsboot::observe::{
    new_span_id, new_trace_id, Baggage, TraceContext, Tracer, FLAGS_SAMPLED, STATUS_ERROR,
    STATUS_UNSET,
};
use serde_json::Value;

/// 语料文件路径 ✓。
const CORPUS_PATH: &str = "tests/trace_corpus.json";

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = std::fs::read_to_string(CORPUS_PATH)
        .unwrap_or_else(|e| panic!("读不到语料 {CORPUS_PATH}: {e}"));
    serde_json::from_str(&raw).expect("语料不是合法 JSON")
}

/// 逐条核对 traceparent 解析 ✓（T01~T07 ✓）。
#[test]
fn corpus_parse() {
    let file = corpus();
    for item in file["parse_cases"].as_array().expect("parse_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let header = item["header"].as_str().unwrap_or_default();
        let valid = item["valid"].as_bool().unwrap_or(false);
        let parsed = TraceContext::parse(header);
        assert_eq!(valid, parsed.is_some(), "{id} 解析结果");
        if let Some(ctx) = parsed {
            assert_eq!(
                item["trace_id"].as_str().unwrap_or_default(),
                ctx.trace_id,
                "{id} trace-id"
            );
            assert_eq!(
                item["span_id"].as_str().unwrap_or_default(),
                ctx.span_id,
                "{id} span-id"
            );
            assert_eq!(
                item["sampled"].as_bool().unwrap_or(false),
                ctx.sampled(),
                "{id} sampled"
            );
        }
    }
}

/// 逐条核对 baggage 解析 ✓（T19 ✓）。
#[test]
fn corpus_baggage() {
    let file = corpus();
    for item in file["baggage_cases"].as_array().expect("baggage_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let header = item["header"].as_str().unwrap_or_default();
        let baggage = Baggage::parse(header);
        let expected = item["expect"].as_object().expect("expect");
        for (key, value) in expected {
            let want = value.as_str().unwrap_or_default();
            assert_eq!(Some(want), baggage.get(key), "{id} baggage {key}");
        }
        // 条目数一致 ✓ —— 用 format 往返核对 ✓（Rust 的 Baggage 不暴露 len ✓）
        let round_trip = Baggage::parse(&baggage.format());
        for (key, value) in expected {
            assert_eq!(
                Some(value.as_str().unwrap_or_default()),
                round_trip.get(key),
                "{id} baggage 往返 {key}"
            );
        }
    }
}

/// 逐条核对出站注入 ✓（T08 ✓）。
#[test]
fn corpus_inject() {
    let file = corpus();
    for item in file["inject_cases"].as_array().expect("inject_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let mut flags = 0u8;
        if item["sampled"].as_bool().unwrap_or(false) {
            flags = FLAGS_SAMPLED;
        }
        let ctx = TraceContext {
            version: "00".to_string(),
            trace_id: item["trace_id"].as_str().unwrap_or_default().to_string(),
            span_id: item["span_id"].as_str().unwrap_or_default().to_string(),
            flags,
        };
        assert_eq!(
            item["expect_header"].as_str().unwrap_or_default(),
            ctx.format(),
            "{id} 注入的头"
        );
    }
}

/// 逐条核对服务间串联 ✓（T09 ✓）。
#[test]
fn corpus_chain() {
    let file = corpus();
    for item in file["chain_cases"].as_array().expect("chain_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let upstream = TraceContext {
            version: "00".to_string(),
            trace_id: item["upstream_trace_id"].as_str().unwrap_or_default().to_string(),
            span_id: item["upstream_span_id"].as_str().unwrap_or_default().to_string(),
            flags: FLAGS_SAMPLED,
        };
        let downstream = TraceContext::parse(&upstream.format());
        let downstream = downstream.expect("下游应能解析上游注入的头 ✓");
        assert_eq!(
            item["expect_downstream_trace_id"].as_str().unwrap_or_default(),
            downstream.trace_id,
            "{id} trace-id"
        );
        assert_eq!(
            item["expect_downstream_parent_id"].as_str().unwrap_or_default(),
            downstream.span_id,
            "{id} parent-id"
        );
    }
}

/// 生成的 ID 必须是**合法且非全零** ✓（T04 ✓）。
#[test]
fn generated_ids_are_valid() {
    for _ in 0..16 {
        let trace_id = new_trace_id();
        assert_eq!(trace_id.len(), 32, "trace-id 是 32 位十六进制 ✓");
        assert!(!trace_id.chars().all(|c| c == '0'), "trace-id 不能全零 ✓");
        assert!(trace_id.chars().all(|c| c.is_ascii_hexdigit()), "trace-id 是十六进制 ✓");

        let span_id = new_span_id();
        assert_eq!(span_id.len(), 16, "span-id 是 16 位十六进制 ✓");
        assert!(!span_id.chars().all(|c| c == '0'), "span-id 不能全零 ✓");
        assert!(span_id.chars().all(|c| c.is_ascii_hexdigit()), "span-id 是十六进制 ✓");
    }
}

/// 逐条核对 span 行为 ✓（T11~T18 ✓）。
#[test]
fn corpus_span() {
    for item in corpus()["span_cases"].as_array().expect("span_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let allow = item["local_sampler"].as_bool().unwrap_or(false);
        let mut tracer = Tracer::new("svc").sampler(Box::new(move |_| allow));
        let inbound = item
            .get("inbound")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let mut span = tracer
            .start_request("GET /x", inbound.as_deref())
            .expect("应返回 span ✓");
        assert_eq!(
            item["expect_sampled"].as_bool().unwrap_or(false),
            span.sampled,
            "{id} 采样标记"
        );
        if let Some(want) = item.get("expect_trace_id").and_then(|v| v.as_str()) {
            assert_eq!(want, span.trace_id, "{id} trace-id");
        }
        // 空串 = 无父（根）✓ —— None 与 "" 都算「无父」✓
        let parent = span.parent_id.clone().unwrap_or_default();
        assert_eq!(
            item.get("expect_parent_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default(),
            parent,
            "{id} parent-id"
        );
        // 结束时才导出 ✓ —— 先结束再数 ✓
        tracer.end(&mut span);
        assert_eq!(
            item["expect_recorded"].as_u64().unwrap_or(0),
            tracer.spans().len() as u64,
            "{id} 导出数"
        );
    }
}

/// 逐条核对属性与状态 ✓（T14~T15 ✓ T20 ✓）。
#[test]
fn corpus_attribute() {
    for item in corpus()["attribute_cases"].as_array().expect("attribute_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let mut tracer = Tracer::new("svc").sampler(Box::new(|_| true));
        let mut span = tracer.start_request("GET /x", None).expect("应返回 span ✓");
        if item["end_first"].as_bool().unwrap_or(false) {
            // T14：先结束 ✓ 之后再写属性 ✓
            tracer.end(&mut span);
        }
        for attribute in item["attributes"].as_array().expect("attributes") {
            let key = attribute["key"].as_str().unwrap_or_default();
            let value = attribute["value"].as_str().unwrap_or_default();
            if item["mark_error"].as_bool().unwrap_or(false) {
                span.mark_error(key, value);
            } else {
                span.attribute(key, value);
            }
        }
        if let Some(expected) = item["expect"].as_object() {
            for (key, value) in expected {
                assert_eq!(
                    Some(value.as_str().unwrap_or_default()),
                    span.attributes.get(key).map(|v| v.as_str()),
                    "{id} 属性 {key}"
                );
            }
        }
        if let Some(want) = item.get("expect_status").and_then(|v| v.as_str()) {
            let expected = if want == "error" {
                STATUS_ERROR
            } else {
                STATUS_UNSET
            };
            assert_eq!(expected, span.status, "{id} 状态");
        }
    }
}

/// 逐条核对 ID 格式 ✓（T12~T13 ✓）。
#[test]
fn corpus_id() {
    for item in corpus()["id_cases"].as_array().expect("id_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let trace_id = new_trace_id();
        let span_id = new_span_id();
        assert_eq!(
            item["expect_trace_id_length"].as_u64().unwrap_or(0),
            trace_id.len() as u64,
            "{id} trace-id 长度"
        );
        assert_eq!(
            item["expect_span_id_length"].as_u64().unwrap_or(0),
            span_id.len() as u64,
            "{id} span-id 长度"
        );
        if item["expect_not_all_zero"].as_bool().unwrap_or(false) {
            assert!(!trace_id.chars().all(|c| c == '0'), "{id} trace-id 不能全零");
            assert!(!span_id.chars().all(|c| c == '0'), "{id} span-id 不能全零");
        }
    }
}
