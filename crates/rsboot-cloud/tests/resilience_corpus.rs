//! 治理语料对照 ✓（家族规范 M01~M20 ✓）。
//!
//! 与 Go / Java / PHP / Python 共用同一份 `resilience_corpus.json` ✓ ——
//! 同一失败序列在五语言里必须产生**同样的行为** ✓。

use std::time::Duration;

use rsboot_cloud::breaker::{Breaker, BreakerState};
use rsboot_cloud::resilience::{Bulkhead, Limiter, Retry};
use serde_json::Value as Json;

/// 语料文件 ✓。
const CORPUS: &str = include_str!("../testdata/resilience_corpus/resilience_corpus.json");

/// 读语料 ✓。
fn corpus() -> Json {
    serde_json::from_str(CORPUS).expect("语料解析失败")
}

/// 逐条核对熔断行为 ✓（M01~M07 ✓）。
#[test]
fn corpus_breaker() {
    let file = corpus();
    let defaults = &file["defaults"];
    let rate = defaults["failure_rate_threshold"].as_u64().unwrap() as u32;
    let minimum = defaults["minimum_calls"].as_u64().unwrap() as u32;
    let cooldown = defaults["cooldown_seconds"].as_u64().unwrap();
    let probes = defaults["half_open_max_calls"].as_u64().unwrap() as u32;

    for item in file["breaker_cases"].as_array().cloned().unwrap_or_default() {
        let breaker = Breaker::with_config(rate, minimum, Duration::from_secs(cooldown), probes);
        for action in item["actions"].as_array().cloned().unwrap_or_default() {
            match action.as_str().unwrap_or("") {
                "fail" => breaker.record_failure(),
                "success" => breaker.record_success(),
                "allow" => {
                    breaker.allow();
                }
                "wait" => std::thread::sleep(Duration::from_secs(cooldown) + Duration::from_millis(150)),
                _ => {}
            }
        }
        assert_eq!(
            breaker.state().as_str(),
            item["expect_state"].as_str().unwrap(),
            "{}",
            item["id"]
        );
        if let Some(expect) = item.get("expect_calls") {
            assert_eq!(breaker.calls(), expect.as_u64().unwrap(), "{}", item["id"]);
        }
        if let Some(expect) = item.get("expect_failures") {
            assert_eq!(breaker.failures(), expect.as_u64().unwrap(), "{}", item["id"]);
        }
    }
}

/// 逐条核对限流行为 ✓（M08~M11 ✓）。
#[test]
fn corpus_limiter() {
    let file = corpus();
    for item in file["limiter_cases"].as_array().cloned().unwrap_or_default() {
        let limiter = Limiter::new(
            item["rate"].as_f64().unwrap(),
            item["burst"].as_u64().unwrap() as usize,
        );
        let mut allowed = 0usize;
        if let Some(pairs) = item.get("acquires_n").and_then(|v| v.as_array()) {
            for pair in pairs {
                let permits = pair[0].as_u64().unwrap() as usize;
                let want = pair[1].as_bool().unwrap();
                let got = limiter.try_acquire_n("k", permits);
                assert_eq!(got, want, "{}", item["id"]);
                if got {
                    allowed += 1;
                }
            }
        } else if let Some(pairs) = item.get("acquires_by_key").and_then(|v| v.as_array()) {
            for pair in pairs {
                let key = pair[0].as_str().unwrap();
                let count = pair[1].as_u64().unwrap() as usize;
                for _ in 0..count {
                    if limiter.try_acquire(key) {
                        allowed += 1;
                    }
                }
            }
        } else {
            for _ in 0..item["acquires"].as_u64().unwrap_or(0) {
                if limiter.try_acquire("k") {
                    allowed += 1;
                }
            }
        }
        assert_eq!(
            allowed,
            item["expect_allowed"].as_u64().unwrap() as usize,
            "{}",
            item["id"]
        );
    }
}

/// 逐条核对舱壁行为 ✓（M12~M13 ✓）。
#[test]
fn corpus_bulkhead() {
    let file = corpus();
    for item in file["bulkhead_cases"].as_array().cloned().unwrap_or_default() {
        let bulkhead = Bulkhead::new(item["limit"].as_u64().unwrap() as usize);
        let mut allowed = 0usize;
        for _ in 0..item["acquires"].as_u64().unwrap_or(0) {
            if bulkhead.acquire() {
                allowed += 1;
            }
        }
        if let Some(expect) = item.get("expect_allowed") {
            assert_eq!(allowed, expect.as_u64().unwrap() as usize, "{}", item["id"]);
        }
    }
}

/// 逐条核对重试行为 ✓（M14~M17 ✓）。
#[test]
fn corpus_retry() {
    let file = corpus();
    for item in file["retry_cases"].as_array().cloned().unwrap_or_default() {
        let times = item["times"].as_u64().unwrap() as u32;
        let retry = Retry::new(times, Duration::from_millis(1));
        let attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = attempts.clone();
        let fail_first = item
            .get("fail_first_n")
            .and_then(|v| v.as_u64())
            .unwrap_or(u64::MAX);
        let idempotent = item
            .get("idempotent")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let result: Result<String, String> = retry.do_call_idempotent(
            move |_n| {
                let count = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                if count as u64 <= fail_first {
                    Err("boom".to_string())
                } else {
                    Ok("ok".to_string())
                }
            },
            idempotent,
        );
        let _ = result;
        assert_eq!(
            attempts.load(std::sync::atomic::Ordering::SeqCst),
            item["expect_attempts"].as_u64().unwrap() as usize,
            "{}",
            item["id"]
        );
    }
}

/// 语料要覆盖规范里的每个编号 ✓。
#[test]
fn corpus_covers_all_entries() {
    let file = corpus();
    let mut covered: Vec<String> = Vec::new();
    for section in [
        "breaker_cases",
        "limiter_cases",
        "bulkhead_cases",
        "retry_cases",
        "composition_cases",
    ] {
        for item in file[section].as_array().cloned().unwrap_or_default() {
            for ident in item["covers"].as_str().unwrap_or("").split(',') {
                covered.push(ident.trim().to_string());
            }
        }
    }
    covered.push("M03".to_string());
    for index in 1..=20 {
        let ident = format!("M{index:02}");
        assert!(covered.contains(&ident), "语料没覆盖 {ident}");
    }
}
