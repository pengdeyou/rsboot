//! 配置中心与分布式 ID 语料对照 ✓ —— 五语言共用同一份 ✓。
//!
//! 语料本体：`testdata/config_id_corpus/config_id_corpus.json` ✓（基准在 gboot-cloud 仓 ✓）
//! 语义基准：家族规范 `CONFIG-BEHAVIOR.md`（X01~X20 ✓）与 `ID-BEHAVIOR.md`（Y01~Y20 ✓）。
//!
//! 同一操作序列在五语言里必须产生**同样的行为** ✓。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rsboot_cloud::config::{
    ConfigClient, ConfigEvent, ConfigEventType, ConfigSource, MappingConfigSource,
};
use rsboot_cloud::distributed::snowflake::{
    sequence_of, worker_id_of, Clock, MemoryWorkerIdAllocator, Snowflake, WorkerIdAllocator,
    EPOCH,
};
use serde_json::Value;

// ------------------------------------------------------------------ 语料读取

fn corpus() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/testdata/config_id_corpus/config_id_corpus.json"
    );
    let raw = std::fs::read_to_string(path).expect("语料文件缺失");
    serde_json::from_str(&raw).expect("解析语料失败")
}

fn string_map(value: Option<&Value>) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    if let Some(Value::Object(map)) = value {
        for (key, item) in map {
            let text = match item {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            result.insert(key.clone(), text);
        }
    }
    result
}

fn strings(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().unwrap_or_default().to_string())
            .collect(),
        _ => Vec::new(),
    }
}

/// 把事件渲染成可比对的文本 ✓（五语言统一格式 ✓）。
fn event_text(event: &ConfigEvent) -> String {
    match event.event_type {
        ConfigEventType::Added => format!("{}:added:{}", event.key, event.value),
        ConfigEventType::Updated => format!(
            "{}:updated:{}->{}",
            event.key, event.old_value, event.value
        ),
        ConfigEventType::Removed => format!("{}:removed:{}", event.key, event.old_value),
    }
}

// ------------------------------------------------------------------ 配置语料

#[test]
fn corpus_config() {
    let file = corpus();
    let cases = file["config_cases"].as_array().expect("配置语料缺失");
    assert!(!cases.is_empty(), "配置语料为空");
    for item in cases {
        let id = item["id"].as_str().unwrap_or_default();
        let defaults = string_map(item.get("defaults"));
        let remote = string_map(item.get("remote"));
        let overrides = string_map(item.get("overrides"));
        let watch_keys = strings(item.get("watch_keys"));
        let expected_events = strings(item.get("expect_events"));

        let source = Arc::new(MappingConfigSource::new(remote));
        let client = ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), defaults);
        let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let keys = if watch_keys.is_empty() {
            None
        } else {
            Some(watch_keys.clone())
        };
        client.watch(keys, move |event| {
            sink.lock().expect("锁失败").push(event_text(&event));
        });
        // 初始覆盖要在**首次 refresh 之前**设 ✓（X01 ✓）
        for (key, value) in &overrides {
            client.override_key_with_notify(key, value, false);
        }

        let steps = item
            .get("steps")
            .and_then(|value| value.as_array())
            .cloned()
            .unwrap_or_default();
        if steps.is_empty() {
            client.refresh().expect("拉取失败");
        } else {
            for step in &steps {
                let op = step["op"].as_str().unwrap_or_default();
                let key = step["key"].as_str().unwrap_or_default();
                let value = step["value"].as_str().unwrap_or_default();
                match op {
                    "refresh" => {
                        client.refresh().expect("拉取失败");
                    }
                    "set" => source.set(key, value),
                    "remove" => source.remove(key),
                    "override" => client.override_key(key, value),
                    "clear_override" => client.clear_override(key),
                    "apply" => {
                        let mut snapshot = client.all();
                        snapshot.insert(key.to_string(), value.to_string());
                        client.apply(snapshot);
                    }
                    other => panic!("{} 未知操作：{}", id, other),
                }
            }
        }

        for (key, expected) in string_map(item.get("expect_values")) {
            let actual = client.get(&key).unwrap_or_else(|| panic!("{} 键 {} 不该缺失", id, key));
            assert_eq!(expected, actual, "{} 键 {}", id, key);
        }
        for key in strings(item.get("expect_absent")) {
            assert!(client.get(&key).is_none(), "{} 键 {} 应缺失", id, key);
        }
        for (key, expected) in string_map(item.get("expect_remote_unchanged")) {
            let snapshot = source.fetch().expect("拉取失败");
            assert_eq!(
                Some(&expected),
                snapshot.get(&key),
                "{} 远端键 {} 不该被改",
                id,
                key
            );
        }
        if !expected_events.is_empty() {
            let actual = events.lock().expect("锁失败").clone();
            assert_eq!(
                expected_events.len(),
                actual.len(),
                "{} 事件数不对：{:?}",
                id,
                actual
            );
            for (index, expected) in expected_events.iter().enumerate() {
                assert_eq!(expected, &actual[index], "{} 第 {} 个事件不对", id, index);
            }
        }
    }
}

// ------------------------------------------------------------------ ID 语料

#[test]
fn corpus_id() {
    let file = corpus();
    let cases = file["id_cases"].as_array().expect("ID 语料缺失");
    assert!(!cases.is_empty(), "ID 语料为空");
    for item in cases {
        let id = item["id"].as_str().unwrap_or_default();
        let expect = item["expect"].as_str().unwrap_or_default();
        let worker_id = item["worker_id"].as_i64().unwrap_or(0);
        let count = item["count"].as_u64().unwrap_or(0) as usize;

        if expect.is_empty() {
            let expected = item["expect_worker_id"].as_i64().unwrap_or(0);
            assert_eq!(
                expected,
                Snowflake::new(worker_id).worker_id(),
                "{} 机器号不对",
                id
            );
            continue;
        }
        match expect {
            "monotonic_unique" => {
                let snowflake = Snowflake::new(worker_id);
                let mut previous = -1i64;
                let mut seen = std::collections::HashSet::new();
                for _ in 0..count {
                    let value = snowflake.next_id().expect("生成失败");
                    assert!(value > previous, "{} ID 应递增", id);
                    assert!(seen.insert(value), "{} ID 重复：{}", id, value);
                    previous = value;
                }
            }
            "sequence_increments" => {
                let fixed = 1_800_000_000_000i64;
                let clock = Arc::new(FixedClock::new(fixed));
                let snowflake = Snowflake::with_clock(worker_id, Arc::clone(&clock));
                let mut previous = snowflake.next_id().expect("生成失败");
                for _ in 0..count {
                    let value = snowflake.next_id().expect("生成失败");
                    assert_eq!(previous + 1, value, "{} 同毫秒应 +1", id);
                    previous = value;
                }
            }
            "cross_worker_unique" => {
                let mut seen = std::collections::HashSet::new();
                let workers = item["worker_ids"].as_array().cloned().unwrap_or_default();
                for worker in workers {
                    let snowflake = Snowflake::new(worker.as_i64().unwrap_or(0));
                    for _ in 0..count {
                        let value = snowflake.next_id().expect("生成失败");
                        assert!(seen.insert(value), "{} 跨机器号撞号：{}", id, value);
                    }
                }
            }
            "worker_roundtrip" => {
                let snowflake = Snowflake::new(worker_id);
                for _ in 0..count {
                    assert_eq!(
                        worker_id,
                        worker_id_of(snowflake.next_id().expect("生成失败")),
                        "{} 机器号解析不对称",
                        id
                    );
                }
            }
            "sequence_roundtrip" => {
                let fixed = 1_800_000_000_000i64;
                let clock = Arc::new(FixedClock::new(fixed));
                let snowflake = Snowflake::with_clock(worker_id, Arc::clone(&clock));
                for index in 0..count {
                    assert_eq!(
                        index as i64,
                        sequence_of(snowflake.next_id().expect("生成失败")),
                        "{} 序列号解析不对称",
                        id
                    );
                }
            }
            "string_roundtrip" => {
                let snowflake = Snowflake::new(worker_id);
                for _ in 0..count {
                    let text = snowflake.next_id_string().expect("生成失败");
                    let parsed: i64 = text.parse().expect("字符串应可解析");
                    assert!(parsed > 0, "{} 字符串应可解析", id);
                }
            }
            "bit_layout" => {
                let snowflake = Snowflake::new(worker_id);
                for _ in 0..count {
                    let value = snowflake.next_id().expect("生成失败");
                    assert!(value > 0, "{} 符号位恒为 0 → ID 必须为正", id);
                    assert_eq!(
                        worker_id,
                        worker_id_of(value),
                        "{} 机器号解析不对称",
                        id
                    );
                    assert!(
                        sequence_of(value) <= rsboot_cloud::distributed::snowflake::MAX_SEQUENCE,
                        "{} 序列号应落在 12 位内",
                        id
                    );
                }
            }
            "epoch_matches_family" => {
                assert_eq!(
                    1_704_067_200_000,
                    EPOCH,
                    "{} epoch 应为 2024-01-01T00:00:00Z",
                    id
                );
            }
            "capacity" => {
                assert_eq!(
                    4095,
                    rsboot_cloud::distributed::snowflake::MAX_SEQUENCE,
                    "{} 序列上限不对",
                    id
                );
                assert_eq!(
                    1023,
                    rsboot_cloud::distributed::snowflake::MAX_WORKER,
                    "{} 机器号上限不对",
                    id
                );
            }
            "small_clock_drift" => {
                let base = 1_800_000_000_000i64;
                let clock = Arc::new(FixedClock::new(base));
                let snowflake = Snowflake::with_clock(worker_id, Arc::clone(&clock));
                snowflake.next_id().expect("生成失败");
                clock.set(base - 3000);
                assert!(
                    snowflake.next_id().is_ok(),
                    "{} 小幅回拨不该报错",
                    id
                );
            }
            "no_duplicate_under_drift" => {
                let base = 1_800_000_000_000i64;
                let clock = Arc::new(FixedClock::new(base));
                let snowflake = Snowflake::with_clock(worker_id, Arc::clone(&clock));
                let first = snowflake.next_id().expect("生成失败");
                clock.set(base - 6000);
                assert!(
                    snowflake.next_id().is_err(),
                    "{} 大幅回拨应拒绝生成",
                    id
                );
                clock.set(base);
                let second = snowflake.next_id().expect("生成失败");
                assert_ne!(first, second, "{} 不该生成重复 ID", id);
            }
            "timestamp_roundtrip" => {
                let snowflake = Snowflake::new(worker_id);
                for _ in 0..count {
                    let value = snowflake.next_id().expect("生成失败");
                    assert!(
                        rsboot_cloud::distributed::snowflake::timestamp_of(value, EPOCH) > 0,
                        "{} 时间戳应可解析",
                        id
                    );
                }
            }
            "allocator_stable" => {
                let allocator = MemoryWorkerIdAllocator::new();
                let first = allocator.allocate("instance-a").expect("分配失败");
                assert_eq!(
                    first,
                    allocator.allocate("instance-a").expect("分配失败"),
                    "{} 同实例应拿同一个机器号",
                    id
                );
            }
            "allocator_distinct" => {
                let allocator = MemoryWorkerIdAllocator::new();
                assert_ne!(
                    allocator.allocate("a").expect("分配失败"),
                    allocator.allocate("b").expect("分配失败"),
                    "{} 不同实例应拿不同机器号",
                    id
                );
            }
            "allocator_release_reusable" => {
                let allocator = MemoryWorkerIdAllocator::new();
                let worker = allocator.allocate("a").expect("分配失败");
                allocator.release("a");
                assert_eq!(
                    worker,
                    allocator.allocate("b").expect("分配失败"),
                    "{} 释放的机器号应能复用",
                    id
                );
            }
            "allocator_exhausted" => {
                let allocator = MemoryWorkerIdAllocator::new();
                for index in 0..=rsboot_cloud::distributed::snowflake::MAX_WORKER {
                    allocator
                        .allocate(&format!("instance-{}", index))
                        .expect("不该失败");
                }
                assert!(
                    allocator.allocate("overflow").is_err(),
                    "{} 机器号耗尽应报错",
                    id
                );
            }
            other => panic!("{} 未知断言类型：{}", id, other),
        }
    }
}

// ------------------------------------------------------------------ 错误语料

#[test]
fn corpus_error() {
    let file = corpus();
    let cases = file["error_cases"].as_array().expect("错误语料缺失");
    assert!(!cases.is_empty(), "错误语料为空");
    for item in cases {
        let id = item["id"].as_str().unwrap_or_default();
        let kind = item["kind"].as_str().unwrap_or_default();
        let expect_error = item["expect_error"].as_bool().unwrap_or(false);
        match kind {
            "config" => {
                let defaults = string_map(item.get("defaults"));
                let remote = string_map(item.get("remote"));
                let source = Arc::new(MappingConfigSource::new(remote));
                let client =
                    ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), defaults.clone());
                client.refresh().expect("拉取失败");
                let broken = ConfigClient::new(Some(Arc::new(BrokenSource)), defaults);
                if expect_error {
                    assert!(broken.refresh().is_err(), "{} 拉取失败应报错", id);
                }
                if let Some(count) = item.get("expect_value_count").and_then(|v| v.as_u64()) {
                    assert_eq!(
                        count as usize,
                        client.all().len(),
                        "{} 配置项数不对",
                        id
                    );
                }
                for (key, expected) in string_map(item.get("expect_values")) {
                    assert_eq!(
                        Some(expected.as_str()),
                        client.get(&key).as_deref(),
                        "{} 键 {}",
                        id,
                        key
                    );
                }
            }
            "id" => {
                let base = 1_800_000_000_000i64;
                let clock = Arc::new(FixedClock::new(base));
                let snowflake = Snowflake::with_clock(1, Arc::clone(&clock));
                snowflake.next_id().expect("生成失败");
                clock.set(base - 6000);
                if expect_error {
                    assert!(
                        snowflake.next_id().is_err(),
                        "{} 大幅回拨应拒绝生成",
                        id
                    );
                }
            }
            other => panic!("{} 未知类型：{}", id, other),
        }
    }
}

// ------------------------------------------------------------------ 辅助

/// 固定时钟 ✓（可拨 ✓）。
struct FixedClock {
    now: Mutex<i64>,
}

impl FixedClock {
    fn new(start: i64) -> Self {
        FixedClock {
            now: Mutex::new(start),
        }
    }

    fn set(&self, value: i64) {
        *self.now.lock().expect("锁失败") = value;
    }
}

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        *self.now.lock().expect("锁失败")
    }
}

/// 总是失败的配置源 ✓。
struct BrokenSource;

impl ConfigSource for BrokenSource {
    fn fetch(&self) -> Result<BTreeMap<String, String>, String> {
        Err("配置源不可用".to_string())
    }

    fn name(&self) -> &str {
        "broken"
    }
}

/// 断言 epoch 常量与家族一致 ✓（防止有人改了它 ✗）。
#[test]
fn epoch_matches_family() {
    assert_eq!(1_704_067_200_000, EPOCH, "epoch 应为 2024-01-01T00:00:00Z");
}
