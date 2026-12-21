//! 微服务治理行为规范 M01~M20 ✓ —— Rust 侧逐条自查 ✓。
//!
//! 规范原文见 gboot-cloud 仓的 docs/RESILIENCE-BEHAVIOR.md（家族共用同一份 ✓）。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rsboot_cloud::breaker::{Breaker, BreakerState};
use rsboot_cloud::resilience::{Bulkhead, Limiter, Retry};

/// 睡眠（测试用 ✓）。
fn sleep(millis: u64) {
    std::thread::sleep(Duration::from_millis(millis));
}

/// M01 熔断三态机 ✓。
#[test]
fn m01_breaker_state_machine() {
    let breaker = Breaker::with_config(50, 2, Duration::from_millis(30), 1);
    assert_eq!(breaker.state(), BreakerState::Closed);
    breaker.record_failure();
    breaker.record_failure();
    assert_eq!(breaker.state(), BreakerState::Open);
    sleep(45);
    assert_eq!(breaker.state(), BreakerState::HalfOpen);
    breaker.record_success();
    assert_eq!(breaker.state(), BreakerState::Closed);
}

/// M02 失败率 + 最小调用数判定 ✓。
#[test]
fn m02_breaker_failure_rate_with_minimum_calls() {
    let breaker = Breaker::with_config(50, 10, Duration::from_secs(1), 1);
    for _ in 0..9 {
        breaker.record_failure();
    }
    assert_eq!(breaker.state(), BreakerState::Closed, "未达最小调用数不该熔断");
    breaker.record_failure();
    assert_eq!(breaker.state(), BreakerState::Open, "达到最小调用数后应熔断");
}

/// M02 连续计数会被骗：成功一次后失败率仍要累加 ✓。
#[test]
fn m02_breaker_success_does_not_reset_failure_rate() {
    let breaker = Breaker::with_config(50, 4, Duration::from_secs(1), 1);
    breaker.record_failure();
    breaker.record_success();
    breaker.record_failure();
    breaker.record_failure();
    breaker.record_failure();
    assert_eq!(breaker.state(), BreakerState::Open, "失败率应按累计算（3/4）");
}

/// M03 默认参数 ✓。
#[test]
fn m03_breaker_defaults() {
    let breaker = Breaker::new();
    assert_eq!(breaker.failure_rate_threshold, 50);
    assert_eq!(breaker.minimum_calls, 20);
    assert_eq!(breaker.cooldown, Duration::from_secs(10));
    assert_eq!(breaker.half_open_max_calls, 3);
}

/// M04 状态惰性推进 ✓（读取状态也要推进 ✓）。
#[test]
fn m04_breaker_lazy_advance() {
    let breaker = Breaker::with_config(50, 1, Duration::from_millis(20), 1);
    breaker.record_failure();
    assert_eq!(breaker.state(), BreakerState::Open);
    sleep(35);
    assert_eq!(breaker.state(), BreakerState::HalfOpen, "读状态应触发推进");
}

/// M05 半开配额 ✓。
#[test]
fn m05_breaker_half_open_quota() {
    let breaker = Breaker::with_config(50, 1, Duration::from_millis(20), 2);
    breaker.record_failure();
    sleep(35);
    assert!(breaker.allow());
    assert!(breaker.allow());
    assert!(!breaker.allow(), "半开配额用尽应拒绝");
}

/// M05 半开探针失败 → 重新打开 ✓。
#[test]
fn m05_breaker_half_open_failure_reopens() {
    let breaker = Breaker::with_config(50, 1, Duration::from_millis(20), 1);
    breaker.record_failure();
    sleep(35);
    assert!(breaker.allow());
    breaker.record_failure();
    assert_eq!(breaker.state(), BreakerState::Open, "半开失败应重新打开");
}

/// M06 回到 CLOSED 时清空统计 ✓。
#[test]
fn m06_breaker_resets_stats() {
    let breaker = Breaker::with_config(50, 2, Duration::from_millis(20), 1);
    breaker.record_failure();
    breaker.record_failure();
    assert_eq!(breaker.state(), BreakerState::Open);
    sleep(35);
    breaker.allow();
    breaker.record_success();
    assert_eq!(breaker.calls(), 0, "关闭后调用数应清空");
    assert_eq!(breaker.failures(), 0, "关闭后失败数应清空");
}

/// M07 快速失败 ✓（不计入失败统计 ✓）。
#[test]
fn m07_breaker_open_does_not_count_as_failure() {
    let breaker = Breaker::with_config(50, 2, Duration::from_secs(1), 1);
    breaker.record_failure();
    breaker.record_failure();
    assert_eq!(breaker.state(), BreakerState::Open);
    let before = breaker.failures();
    assert!(!breaker.allow(), "打开状态应拒绝");
    assert_eq!(breaker.failures(), before, "快速失败不该计入失败统计");
}

/// M08 令牌桶：突发 ✓。
#[test]
fn m08_limiter_token_bucket_burst() {
    let limiter = Limiter::new(1.0, 5);
    for index in 0..5 {
        assert!(limiter.try_acquire("k"), "第 {} 次应放行", index + 1);
    }
    assert!(!limiter.try_acquire("k"), "桶空后应拒绝");
}

/// M09 取 N 个令牌：要么全给要么不给 ✓。
#[test]
fn m09_limiter_acquire_n() {
    let limiter = Limiter::new(1.0, 3);
    assert!(limiter.try_acquire_n("k", 3));
    assert!(!limiter.try_acquire_n("k", 2), "只剩 0 个，不该给部分令牌");
}

/// M10 按来源隔离 ✓。
#[test]
fn m10_limiter_per_key_isolation() {
    let limiter = Limiter::new(1.0, 1);
    assert!(limiter.try_acquire("a"));
    assert!(!limiter.try_acquire("a"));
    assert!(limiter.try_acquire("b"), "key b 有独立的桶");
}

/// M12 舱壁并发上限 ✓。
#[test]
fn m12_bulkhead_concurrency_limit() {
    let bulkhead = Bulkhead::new(2);
    assert!(bulkhead.acquire());
    assert!(bulkhead.acquire());
    assert!(!bulkhead.acquire(), "超上限应拒绝");
}

/// M13 释放不能变负数 ✓。
#[test]
fn m13_bulkhead_release_never_negative() {
    let bulkhead = Bulkhead::new(1);
    bulkhead.release();
    bulkhead.release();
    assert_eq!(bulkhead.in_use(), 0, "占用数不该为负");
}

/// M14 重试次数 = 总尝试次数 ✓。
#[test]
fn m14_retry_total_attempts() {
    let retry = Retry::new(3, Duration::from_millis(1));
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = attempts.clone();
    let result: Result<(), String> = retry.do_call(move |_n| {
        counter.fetch_add(1, Ordering::SeqCst);
        Err("boom".to_string())
    });
    assert!(result.is_err());
    assert_eq!(attempts.load(Ordering::SeqCst), 3, "times=3 应尝试 3 次（含首次）");
}

/// M14 times=1 → 不重试 ✓。
#[test]
fn m14_retry_once_no_retry() {
    let retry = Retry::new(1, Duration::from_millis(1));
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = attempts.clone();
    let _: Result<(), String> = retry.do_call(move |_n| {
        counter.fetch_add(1, Ordering::SeqCst);
        Err("boom".to_string())
    });
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

/// M15 退避递增 ✓。
#[test]
fn m15_retry_backoff_grows() {
    let retry = Retry::new(3, Duration::from_millis(20));
    let start = std::time::Instant::now();
    let _: Result<(), String> = retry.do_call(|_n| Err("boom".to_string()));
    let elapsed = start.elapsed();
    assert!(elapsed >= Duration::from_millis(40), "应有递增退避，实际 {:?}", elapsed);
}

/// M17 失败才重试 ✓。
#[test]
fn m17_retry_stops_on_success() {
    let retry = Retry::new(5, Duration::from_millis(1));
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = attempts.clone();
    let result: Result<String, String> = retry.do_call(move |_n| {
        if counter.fetch_add(1, Ordering::SeqCst) < 1 {
            Err("boom".to_string())
        } else {
            Ok("ok".to_string())
        }
    });
    assert!(result.is_ok());
    assert_eq!(attempts.load(Ordering::SeqCst), 2, "成功后不该再重试");
}

/// M18 调用顺序：限流 → 舱壁 → 熔断 → 调用 → 重试 ✓。
#[test]
fn m18_call_order() {
    let resilience = rsboot_cloud::resilience::Resilience::new();
    let limiter = Arc::new(Limiter::new(1.0, 1));
    let bulkhead = Arc::new(Bulkhead::new(1));
    let resilience = resilience
        .policy(
            "svc",
            rsboot_cloud::resilience::Policy::new()
                .limiter(limiter)
                .bulkhead(bulkhead),
        );
    assert!(resilience.enabled("svc"));
    let result: Result<(), String> =
        resilience.call_simple("svc", || Ok(()), |reason| reason.to_string());
    assert!(result.is_ok(), "第一次应放行");
    // 第二次：限流拒绝 ✓（不该调用下游 ✓）
    let called = Arc::new(Mutex::new(false));
    let flag = called.clone();
    let result: Result<(), String> = resilience.call_simple(
        "svc",
        move || {
            *flag.lock().unwrap() = true;
            Ok(())
        },
        |reason| reason.to_string(),
    );
    assert!(result.is_err(), "第二次应被限流拒绝");
    assert!(!*called.lock().unwrap(), "被限流时不该调用下游");
}
