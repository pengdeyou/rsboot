//! 缓存语料对照 ✓（C01~C20 ✓）。
//!
//! 与 Go / Java / PHP / Python 跑**同一份语料** ✓。

use rsboot_cache::{
    build_key, format_cache_name, truncate_ttl, validate_cache_name, Counters, Memory, Result,
    CODES, DEFAULT_CACHE_NAME, MAX_CACHE_NAME_LENGTH, MAX_KEY_LENGTH, MAX_TTL,
};
use serde_json::Value;

const CORPUS_PATH: &str = "testdata/cache_corpus/cache_corpus.json";
const NOW: i64 = 1_700_000_000;

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = std::fs::read_to_string(CORPUS_PATH)
        .unwrap_or_else(|error| panic!("读不到语料 {CORPUS_PATH}: {error}"));
    serde_json::from_str(&raw).expect("语料不是合法 JSON")
}

/// 取字符串字段 ✓。
fn str(item: &Value, key: &str) -> String {
    item.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

/// 取布尔字段 ✓。
fn flag(item: &Value, key: &str) -> bool {
    item.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// 逐条核对**缓存名规范** ✓（C02 ✓）。
#[test]
fn corpus_cache_name() {
    for item in corpus()["cache_name_cases"]
        .as_array()
        .expect("cache_name_cases")
    {
        assert_eq!(
            validate_cache_name(&str(item, "cache_name")),
            flag(item, "expect_valid"),
            "{} 缓存名合法性",
            str(item, "id")
        );
    }
}

/// 逐条核对**租户缓存名** ✓（C03 ✓）。
#[test]
fn corpus_tenant_name() {
    for item in corpus()["tenant_name_cases"]
        .as_array()
        .expect("tenant_name_cases")
    {
        assert_eq!(
            format_cache_name(&str(item, "cache_name"), &str(item, "tenant_id")),
            str(item, "expect_name"),
            "{} 租户缓存名",
            str(item, "id")
        );
    }
}

/// 逐条核对**键组装** ✓（C04 ✓）。
#[test]
fn corpus_key() {
    for item in corpus()["key_cases"].as_array().expect("key_cases") {
        let key = build_key(&str(item, "key_prefix"), &str(item, "key"));
        if let Some(expected) = item.get("expect_valid").and_then(|v| v.as_bool()) {
            assert_eq!(
                !key.is_empty(),
                expected,
                "{} 键合法性",
                str(item, "id")
            );
            continue;
        }
        assert_eq!(key, str(item, "expect_key"), "{} 键", str(item, "id"));
    }
}

/// 逐条核对**有效期归一化** ✓（C05 ✓）。
#[test]
fn corpus_ttl() {
    for item in corpus()["ttl_cases"].as_array().expect("ttl_cases") {
        let ttl = item.get("ttl").and_then(|v| v.as_i64()).unwrap_or(0);
        assert_eq!(
            truncate_ttl(ttl),
            item.get("expect_truncated_ttl")
                .and_then(|v| v.as_i64())
                .unwrap_or(0),
            "{} TTL",
            str(item, "id")
        );
    }
}

/// 断言取结果 ✓。
fn assert_result(item_id: &str, item: &Value, result: &Result) {
    if let Some(expected) = item.get("expect_hit").and_then(|v| v.as_bool()) {
        assert_eq!(result.hit, expected, "{item_id} 命中");
    }
    if flag(item, "expect_value_null") {
        assert!(result.value.is_none(), "{item_id} 值应为 None");
    }
    if let Some(expected) = item.get("expect_value").and_then(|v| v.as_str()) {
        assert_eq!(
            result.value.as_deref().unwrap_or(""),
            expected,
            "{item_id} 值"
        );
    }
    if let Some(field) = item.get("expect_value_field").and_then(|v| v.as_str()) {
        // **对象往返** ✓（C12 ✓ —— 写什么读回什么 ✓）
        let raw = result.value.clone().unwrap_or_default();
        let parsed: Value =
            serde_json::from_str(&raw).unwrap_or_else(|_| panic!("{item_id} 值不是对象"));
        let actual = parsed.get(field).and_then(|v| v.as_str()).unwrap_or("");
        assert_eq!(
            actual,
            item.get("expect_value_field_value")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            "{item_id} 字段 {field}"
        );
    }
}

/// 逐条核对**缓存行为** ✓（C06~C13/C17/C20 ✓）。
#[test]
fn corpus_behavior() {
    for item in corpus()["behavior_cases"]
        .as_array()
        .expect("behavior_cases")
    {
        let item_id = str(item, "id");
        let mut memory = Memory::new();
        memory.set_clock(NOW);
        match str(item, "action").as_str() {
            "put_get" => {
                memory.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                assert_result(&item_id, item, &memory.get("j:biz", "", "k1"));
            }
            "get_missing" => {
                assert_result(&item_id, item, &memory.get("j:biz", "", "k1"));
            }
            "put_null_get" => {
                memory.put("j:biz", "", "k1", None, 0);
                assert_result(&item_id, item, &memory.get("j:biz", "", "k1"));
            }
            "put_evict_get" => {
                memory.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                memory.evict("j:biz", "", "k1");
                assert_result(&item_id, item, &memory.get("j:biz", "", "k1"));
            }
            "evict_missing" => {
                assert_eq!(memory.evict("j:biz", "", "nope"), "OK", "{item_id}");
                assert_result(&item_id, item, &memory.get("j:biz", "", "k1"));
            }
            "put_clear_get" => {
                memory.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                memory.clear("j:biz");
                assert_result(&item_id, item, &memory.get("j:biz", "", "k1"));
            }
            "clear_twice" => {
                memory.clear("j:biz");
                memory.clear("j:biz");
                assert_result(&item_id, item, &memory.get("j:biz", "", "k1"));
            }
            "loader_once" => {
                let calls = std::cell::Cell::new(0);
                let loader = || {
                    calls.set(calls.get() + 1);
                    Ok(Some("v1".to_string()))
                };
                let result = memory.get_or_load("j:biz", "", "k1", Some(&loader));
                assert_calls(&item_id, item, calls.get());
                assert_result(&item_id, item, &result);
            }
            "loader_not_called_on_hit" => {
                memory.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                let calls = std::cell::Cell::new(0);
                let loader = || {
                    calls.set(calls.get() + 1);
                    Ok(Some("v2".to_string()))
                };
                let result = memory.get_or_load("j:biz", "", "k1", Some(&loader));
                assert_calls(&item_id, item, calls.get());
                assert_result(&item_id, item, &result);
            }
            "loader_null" => {
                let calls = std::cell::Cell::new(0);
                let loader = || {
                    calls.set(calls.get() + 1);
                    Ok(None)
                };
                let result = memory.get_or_load("j:biz", "", "k1", Some(&loader));
                assert_calls(&item_id, item, calls.get());
                assert_result(&item_id, item, &result);
            }
            "loader_error" => {
                let calls = std::cell::Cell::new(0);
                let loader = || {
                    calls.set(calls.get() + 1);
                    Err(())
                };
                let result = memory.get_or_load("j:biz", "", "k1", Some(&loader));
                assert_calls(&item_id, item, calls.get());
                assert_eq!(
                    result.code,
                    item.get("expect_code").and_then(|v| v.as_str()).unwrap_or(""),
                    "{item_id} 错误码"
                );
            }
            "disabled_put_get" => {
                memory.set_disabled("j:biz", true);
                memory.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                assert_result(&item_id, item, &memory.get("j:biz", "", "k1"));
                let counters = memory.stats("j:biz");
                assert_counter(&item_id, item, "expect_hits", counters.hits);
                assert_counter(&item_id, item, "expect_misses", counters.misses);
            }
            "two_caches" => {
                memory.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                assert_result(&item_id, item, &memory.get("j:other", "", "k1"));
                assert_eq!(
                    memory.get("j:biz", "", "k1").hit,
                    flag(item, "expect_other_hit"),
                    "{item_id} 另一缓存命中"
                );
            }
            "prefix_evict" => {
                memory.put("j:biz", "user", "u1", Some("v1".to_string()), 0);
                memory.put("j:biz", "menu", "m1", Some("v2".to_string()), 0);
                memory.evict_by_prefix("j:biz", "user");
                assert_result(&item_id, item, &memory.get("j:biz", "user", "u1"));
                assert_eq!(
                    memory.get("j:biz", "menu", "m1").hit,
                    flag(item, "expect_other_hit"),
                    "{item_id} 其它前缀命中"
                );
            }
            "prefix_boundary_evict" => {
                memory.put("j:biz", "user", "u1", Some("v1".to_string()), 0);
                memory.put("j:biz", "username", "u1", Some("v2".to_string()), 0);
                memory.evict_by_prefix("j:biz", "user");
                assert_result(&item_id, item, &memory.get("j:biz", "user", "u1"));
                assert_eq!(
                    memory.get("j:biz", "username", "u1").hit,
                    flag(item, "expect_other_hit"),
                    "{item_id} 边界前缀命中"
                );
            }
            "object_roundtrip" => {
                let payload = serde_json::json!({"v": "v1"}).to_string();
                memory.put("j:biz", "", "k1", Some(payload), 0);
                assert_result(&item_id, item, &memory.get("j:biz", "", "k1"));
            }
            "stats_no_value" => {
                // **统计里不出现值本身** ✓（C19 ✓ —— 只给计数 ✓）
                memory.put("j:biz", "", "k1", Some("secret-value".to_string()), 0);
                memory.get("j:biz", "", "k1");
                let rendered = format!("{:?}", memory.stats("j:biz"));
                assert!(
                    !rendered.contains("secret-value"),
                    "{item_id} 统计里不应出现值本身"
                );
            }
            "capacity_evict" => {
                let mut capped = Memory::with_capacity(1);
                capped.set_clock(NOW);
                capped.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                capped.put("j:biz", "", "k2", Some("v2".to_string()), 0);
                assert_result(&item_id, item, &capped.get("j:biz", "", "k1"));
                assert_counter(
                    &item_id,
                    item,
                    "expect_size",
                    capped.stats("j:biz").size as i64,
                );
            }
            other => panic!("{item_id} 未知 action：{other}"),
        }
    }
}

/// 断言加载次数 ✓。
fn assert_calls(item_id: &str, item: &Value, calls: i64) {
    if let Some(expected) = item.get("expect_loader_calls").and_then(|v| v.as_i64()) {
        assert_eq!(calls, expected, "{item_id} 加载次数");
    }
}

/// 断言统计字段 ✓。
fn assert_counter(item_id: &str, item: &Value, field: &str, actual: i64) {
    if let Some(expected) = item.get(field).and_then(|v| v.as_i64()) {
        assert_eq!(actual, expected, "{item_id} {field}");
    }
}

/// 逐条核对**统计** ✓（C14/C18 ✓）。
#[test]
fn corpus_stats() {
    for item in corpus()["stats_cases"].as_array().expect("stats_cases") {
        let item_id = str(item, "id");
        let mut memory = Memory::new();
        memory.set_clock(NOW);
        match str(item, "action").as_str() {
            "hits_only" => {
                memory.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                memory.get("j:biz", "", "k1");
                memory.get("j:biz", "", "k1");
            }
            "mixed" => {
                memory.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                memory.get("j:biz", "", "k1");
                memory.get("j:biz", "", "missing");
            }
            "evict_keeps_stats" => {
                memory.put("j:biz", "", "k1", Some("v1".to_string()), 0);
                memory.get("j:biz", "", "k1");
                memory.evict("j:biz", "", "k1");
            }
            other => panic!("{item_id} 未知 action：{other}"),
        }
        let counters: Counters = memory.stats("j:biz");
        assert_counter(&item_id, item, "expect_hits", counters.hits);
        assert_counter(&item_id, item, "expect_misses", counters.misses);
        assert_counter(&item_id, item, "expect_size", counters.size as i64);
    }
}

/// 核对**默认值与错误码** ✓（C01/C02/C04/C05/C13/C14/C15/C16 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let def = &data["defaults_case"];
    assert_eq!(MAX_TTL, def["max_ttl_seconds"].as_i64().unwrap());
    assert_eq!(MAX_KEY_LENGTH, def["max_key_length"].as_u64().unwrap() as usize);
    assert_eq!(
        MAX_CACHE_NAME_LENGTH,
        def["max_cache_name_length"].as_u64().unwrap() as usize
    );
    assert_eq!(DEFAULT_CACHE_NAME, def["default_cache_name"].as_str().unwrap());
    let expect: Vec<&str> = def["expect_codes"]
        .as_array()
        .expect("expect_codes")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(expect.len(), CODES.len());
    for code in expect {
        assert!(CODES.contains(&code), "错误码集合缺 {code}");
    }
}
