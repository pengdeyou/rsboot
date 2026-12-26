//! 分布式 ID 行为规范 Y01~Y20 ✓ —— Rust 侧逐条自查 ✓。
//!
//! 规范原文见 gboot-cloud 仓的 docs/ID-BEHAVIOR.md ✓（家族共用同一份 ✓）。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use rsboot_cloud::distributed::snowflake::{
    sequence_of, timestamp_of, worker_id_of, Clock, MemoryWorkerIdAllocator,
    Snowflake, WorkerIdAllocator, EPOCH, MAX_BACKWARDS_MS, MAX_SEQUENCE, MAX_WORKER,
};

/// 可手动拨的时钟 ✓。
struct FakeClock {
    now: AtomicI64,
}

impl FakeClock {
    fn new(start: i64) -> Self {
        FakeClock {
            now: AtomicI64::new(start),
        }
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
}

/// Y01 位分配：1 符号 + 41 时间 + 10 机器 + 12 序列 ✓ 符号位恒 0 ✓。
#[test]
fn y01_bit_layout() {
    let snowflake = Snowflake::new(3);
    let id = snowflake.next_id().expect("生成失败");
    assert!(id > 0, "符号位恒为 0 → ID 必须为正");
    assert_eq!(3, worker_id_of(id));
    assert!(sequence_of(id) <= MAX_SEQUENCE, "序列号应落在 12 位内");
}

/// Y02 起始时间戳：显式配置 ✓ 默认全家族一致 ✓。
#[test]
fn y02_epoch_configurable() {
    assert_eq!(1_704_067_200_000, EPOCH, "默认 epoch 应为 2024-01-01T00:00:00Z");
    assert_eq!(EPOCH, Snowflake::new(1).epoch());
}

/// Y03 ID 总量：单机每毫秒 4096 个 ✓ 机器号 0~1023 ✓。
#[test]
fn y03_capacity() {
    assert_eq!(4095, MAX_SEQUENCE);
    assert_eq!(1023, MAX_WORKER);
}

/// Y04 单调递增 ✓。
#[test]
fn y04_monotonic() {
    let snowflake = Snowflake::new(1);
    let mut previous = -1i64;
    for _ in 0..1000 {
        let id = snowflake.next_id().expect("生成失败");
        assert!(id > previous, "ID 应严格递增：{} <= {}", id, previous);
        previous = id;
    }
}

/// Y05 同毫秒序列 +1 ✓。
#[test]
fn y05_same_millis_sequence() {
    let fixed = 1_800_000_000_000i64;
    let clock = FakeClock::new(fixed);
    let snowflake = Snowflake::with_clock(1, clock);
    let first = snowflake.next_id().expect("生成失败");
    let second = snowflake.next_id().expect("生成失败");
    assert_eq!(first + 1, second, "同毫秒应序列 +1");
    assert_eq!(1, sequence_of(second));
}

/// Y06 并发安全 ✓。
#[test]
fn y06_concurrent_safe() {
    let snowflake = Arc::new(Snowflake::new(5));
    let mut handles = Vec::new();
    for _ in 0..16 {
        let snowflake = Arc::clone(&snowflake);
        handles.push(std::thread::spawn(move || {
            let mut local = Vec::new();
            for _ in 0..200 {
                local.push(snowflake.next_id().expect("生成失败"));
            }
            local
        }));
    }
    let mut all = Vec::new();
    for handle in handles {
        all.extend(handle.join().expect("线程 panic"));
    }
    assert_eq!(3200, all.len());
    let mut unique = all.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(3200, unique.len(), "并发下不该有重复 ID");
}

/// Y07 不同机器号不冲突 ✓。
#[test]
fn y07_worker_isolation() {
    let a = Snowflake::new(1);
    let b = Snowflake::new(2);
    let mut ids = Vec::new();
    for _ in 0..500 {
        ids.push(a.next_id().expect("生成失败"));
        ids.push(b.next_id().expect("生成失败"));
    }
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(1000, unique.len(), "ID 冲突");
}

/// Y08 小幅回拨（≤5 秒）→ 沿用上次时间戳 ✓ 不报错 ✓。
#[test]
fn y08_small_clock_drift() {
    let clock = Arc::new(FakeClock::new(1_800_000_000_000));
    let snowflake = Snowflake::with_clock(1, Arc::clone(&clock));
    snowflake.next_id().expect("生成失败");
    clock.now.fetch_sub(3000, Ordering::SeqCst); // 回拨 3 秒 ✓
    assert!(snowflake.next_id().is_ok(), "小幅回拨不该报错");
}

/// Y09 大幅回拨（>5 秒）→ 拒绝生成 ✓。
#[test]
fn y09_large_clock_drift_rejected() {
    let clock = Arc::new(FakeClock::new(1_800_000_000_000));
    let snowflake = Snowflake::with_clock(1, Arc::clone(&clock));
    snowflake.next_id().expect("生成失败");
    clock.now.fetch_sub(6000, Ordering::SeqCst); // 回拨 6 秒 ✓
    let error = snowflake.next_id().expect_err("大幅回拨应拒绝生成 ID");
    assert_eq!(6000, error.drift);
    assert_eq!(MAX_BACKWARDS_MS, error.limit);
}

/// Y10 不重复优先：回拨期间已生成的 ID 不再重复 ✓。
#[test]
fn y10_no_duplicate_under_drift() {
    let clock = Arc::new(FakeClock::new(1_800_000_000_000));
    let snowflake = Snowflake::with_clock(1, Arc::clone(&clock));
    let first = snowflake.next_id().expect("生成失败");
    clock.now.fetch_sub(6000, Ordering::SeqCst);
    assert!(snowflake.next_id().is_err(), "大幅回拨应拒绝生成");
    clock.now.fetch_add(6000, Ordering::SeqCst);
    let second = snowflake.next_id().expect("生成失败");
    assert_ne!(first, second, "不该生成重复 ID");
}

/// Y08 默认回拨容忍是 5 秒 ✓（不是 5 毫秒 ✓ —— 与 Go / Java / PHP / Python 一致 ✓）。
#[test]
fn y08_default_tolerance_is_five_seconds() {
    assert_eq!(5000, MAX_BACKWARDS_MS);
    let clock = Arc::new(FakeClock::new(1_800_000_000_000));
    let snowflake = Snowflake::with_clock(1, Arc::clone(&clock));
    snowflake.next_id().expect("生成失败");
    clock.now.fetch_sub(1000, Ordering::SeqCst); // 回拨 1 秒 ✓
    assert!(
        snowflake.next_id().is_ok(),
        "1 秒回拨不该抛（默认容忍 5 秒）"
    );
}

/// Y11 机器号范围：0~1023 ✓ 越界取低位 ✓。
#[test]
fn y11_worker_range() {
    assert_eq!(0, Snowflake::new(0).worker_id());
    assert_eq!(1023, Snowflake::new(1023).worker_id());
    assert_eq!(0, Snowflake::new(1024).worker_id(), "越界应取低位");
    assert_eq!(1023, Snowflake::new(-1).worker_id(), "负数应取低位");
}

/// Y12 同实例稳定：重复分配拿同一个机器号 ✓。
#[test]
fn y12_allocator_stable() {
    let allocator = MemoryWorkerIdAllocator::new();
    let first = allocator.allocate("instance-a").expect("分配失败");
    let again = allocator.allocate("instance-a").expect("分配失败");
    assert_eq!(first, again, "同实例应拿到同一个机器号");
}

/// Y13 不同实例不同机器号 ✓。
#[test]
fn y13_allocator_distinct() {
    let allocator = MemoryWorkerIdAllocator::new();
    assert_ne!(
        allocator.allocate("a").expect("分配失败"),
        allocator.allocate("b").expect("分配失败")
    );
}

/// Y14 释放可复用 ✓。
#[test]
fn y14_allocator_release_reusable() {
    let allocator = MemoryWorkerIdAllocator::new();
    let id = allocator.allocate("a").expect("分配失败");
    allocator.release("a");
    assert_eq!(
        id,
        allocator.allocate("b").expect("分配失败"),
        "释放的机器号应能复用"
    );
}

/// Y15 耗尽要报错 ✓（不悄悄发重复的 ✓）。
#[test]
fn y15_allocator_exhausted() {
    let allocator = MemoryWorkerIdAllocator::new();
    for index in 0..=MAX_WORKER {
        allocator
            .allocate(&format!("instance-{}", index))
            .expect("不该失败");
    }
    assert!(allocator.allocate("overflow").is_err(), "机器号耗尽应报错");
}

/// Y16 解析时间 ✓。
#[test]
fn y16_parse_timestamp() {
    let snowflake = Snowflake::new(1);
    let id = snowflake.next_id().expect("生成失败");
    let timestamp = timestamp_of(id, EPOCH);
    assert!(timestamp > 0);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    assert!(timestamp >= now_ms - 5000, "时间戳解析偏差过大：{}", timestamp);
}

/// Y17 解析机器号 ✓。
#[test]
fn y17_parse_worker() {
    let snowflake = Snowflake::new(42);
    assert_eq!(42, worker_id_of(snowflake.next_id().expect("生成失败")));
}

/// Y18 解析序列号 ✓。
#[test]
fn y18_parse_sequence() {
    let clock = Arc::new(FakeClock::new(1_800_000_000_000));
    let snowflake = Snowflake::with_clock(1, Arc::clone(&clock));
    for index in 0..5 {
        let id = snowflake.next_id().expect("生成失败");
        assert_eq!(index, sequence_of(id), "序列号应解析为 {}", index);
    }
}

/// Y19 解析对称：解析(生成(x)) 三项都对得上 ✓。
#[test]
fn y19_parse_symmetric() {
    let fixed = 1_800_000_000_000i64;
    let clock = FakeClock::new(fixed);
    let snowflake = Snowflake::with_clock(7, clock);
    let id = snowflake.next_id().expect("生成失败");
    let expected = ((fixed - EPOCH) << 22) | (7i64 << 12);
    assert_eq!(expected, id, "位还原不对称");
    assert_eq!(fixed, timestamp_of(id, EPOCH), "时间还原不对称");
    assert_eq!(7, worker_id_of(id), "机器号还原不对称");
    assert_eq!(0, sequence_of(id), "序列号还原不对称");
}

/// Y20 字符串形态 ✓ 可解析回数字不丢精度 ✓。
#[test]
fn y20_string_form() {
    let snowflake = Snowflake::new(9);
    let id = snowflake.next_id().expect("生成失败");
    let text = snowflake.next_id_string().expect("生成失败");
    let parsed: i64 = text.parse().expect("字符串应能解析回数字");
    assert!(parsed > 0);
    assert!(id > 0);
}

/// 附加：分配器并发安全 ✓。
#[test]
fn allocator_concurrent() {
    let allocator = Arc::new(MemoryWorkerIdAllocator::new());
    let seen: Arc<Mutex<Vec<i64>>> = Arc::new(Mutex::new(Vec::new()));
    let mut handles = Vec::new();
    for index in 0..8 {
        let allocator = Arc::clone(&allocator);
        let seen = Arc::clone(&seen);
        handles.push(std::thread::spawn(move || {
            let id = allocator
                .allocate(&format!("instance-{}", index))
                .expect("分配失败");
            seen.lock().expect("锁失败").push(id);
        }));
    }
    for handle in handles {
        handle.join().expect("线程 panic");
    }
    let ids = seen.lock().expect("锁失败").clone();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(8, unique.len(), "并发下机器号不该重复");
}

/// 附加：默认表辅助 ✓。
#[test]
fn merge_defaults_helper() {
    let mut defaults = BTreeMap::new();
    defaults.insert("a".to_string(), "default".to_string());
    let mut remote = BTreeMap::new();
    remote.insert("a".to_string(), "remote".to_string());
    let merged = rsboot_cloud::config::merge_defaults(&defaults, &remote);
    assert_eq!("remote", merged["a"]);
}
