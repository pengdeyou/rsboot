//! 日志审计语料对照 ✓（F01~F20 ✓）。
//!
//! 与 Go / Java / PHP / Python 跑**同一份语料** ✓。

use rsboot_log::{
    level_order, mask_value, truncate_exception_name, truncate_stack, Entry, Filter, Memory,
    CODES, DEFAULT_LEVEL, DEFAULT_LIMIT, DEFAULT_THRESHOLD, MASK_PLACEHOLDER,
    MAX_EXCEPTION_NAME_LENGTH, MAX_LIMIT, MAX_STACK_LENGTH, TYPE_ERROR,
};
use serde_json::Value;

const CORPUS_PATH: &str = "testdata/log_corpus/log_corpus.json";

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

/// 造**三条测试记录** ✓。
fn seed_records(memory: &mut Memory) {
    let mut first = Entry::default();
    first.log_type = "USUAL".to_string();
    first.log_level = "INFO".to_string();
    first.message = "order created".to_string();
    first.title = "订单".to_string();
    first.tenant_id = "t1".to_string();
    first.trace_id = "tr-1".to_string();
    first.timestamp = 1000;
    memory.record(Some(&first));

    let mut second = Entry::default();
    second.log_type = "USUAL".to_string();
    second.log_level = "WARN".to_string();
    second.message = "order slow".to_string();
    second.title = "订单".to_string();
    second.tenant_id = "t2".to_string();
    second.trace_id = "tr-2".to_string();
    second.timestamp = 2000;
    memory.record(Some(&second));

    let mut third = Entry::default();
    third.log_type = "ERROR".to_string();
    third.log_level = "ERROR".to_string();
    third.message = "order failed".to_string();
    third.title = "错误".to_string();
    third.exception_name = "java.lang.RuntimeException".to_string();
    third.tenant_id = "t1".to_string();
    third.trace_id = "tr-1".to_string();
    third.timestamp = 3000;
    memory.record(Some(&third));
}

/// 逐条核对**日志级别** ✓（F07 ✓）。
#[test]
fn corpus_level() {
    for item in corpus()["level_cases"].as_array().expect("level_cases") {
        assert_eq!(
            level_order(&str(item, "level")),
            item["expect_level"].as_i64().unwrap() as i32,
            "{} 级别序数",
            str(item, "id")
        );
    }
}

/// 逐条核对**日志类别** ✓（F02/F04/F05/F06 ✓）。
#[test]
fn corpus_type() {
    for item in corpus()["type_cases"].as_array().expect("type_cases") {
        let mut memory = Memory::new(0, "");
        let mut entry = Entry::default();
        entry.log_type = str(item, "log_type");
        entry.message = "x".to_string();
        if entry.log_type == TYPE_ERROR {
            entry.exception_name = "java.lang.RuntimeException".to_string();
        }
        memory.record(Some(&entry));
        let page = memory.query(&Filter::default());
        assert_eq!(page.items.len(), 1, "{} 条数", str(item, "id"));
        assert_eq!(
            level_order(&page.items[0].log_level),
            item["expect_level"].as_i64().unwrap() as i32,
            "{} 类别对应级别",
            str(item, "id")
        );
    }
}

/// 逐条核对**记录** ✓（F04/F05/F06/F13 ✓）。
#[test]
fn corpus_record() {
    for item in corpus()["record_cases"].as_array().expect("record_cases") {
        let id = str(item, "id");
        let mut memory = Memory::new(0, "");
        let mut entry = Entry::default();
        entry.log_type = str(item, "log_type");
        entry.message = str(item, "message");
        entry.exception_name = str(item, "exception_name");
        entry.log_id = str(item, "log_id");
        let method = str(item, "method");
        if !method.is_empty() {
            entry.title = format!("{method} {}", str(item, "path"));
            entry.message = str(item, "path");
        }
        let code = memory.record(Some(&entry));
        assert_eq!(code, str(item, "expect_code").as_str(), "{id} 记录码");
        if !entry.log_id.is_empty() {
            // **相同 log_id 重复记录 → 两条都留下** ✓（F13 ✓）
            memory.record(Some(&entry));
        }
        if flag(item, "expect_log_id_not_empty") {
            let page = memory.query(&Filter::default());
            assert_eq!(page.items.len(), 1, "{id} 条数");
            assert!(!page.items[0].log_id.is_empty(), "{id} 日志 ID 应非空");
        }
        if let Some(expected) = item.get("expect_total_after").and_then(|v| v.as_i64()) {
            assert_eq!(memory.total() as i64, expected, "{id} 总数");
        }
    }
}

/// 逐条核对**阈值过滤** ✓（F08 ✓）。
#[test]
fn corpus_threshold() {
    for item in corpus()["threshold_cases"]
        .as_array()
        .expect("threshold_cases")
    {
        let id = str(item, "id");
        let mut memory = Memory::new(0, &str(item, "threshold"));
        let mut entry = Entry::default();
        entry.log_type = str(item, "log_type");
        entry.message = str(item, "message");
        entry.log_level = str(item, "level");
        entry.timestamp = 1000;
        let code = memory.record(Some(&entry));
        assert_eq!(code, str(item, "expect_code").as_str(), "{id} 记录码");
        if let Some(expected) = item.get("expect_total_after").and_then(|v| v.as_i64()) {
            assert_eq!(memory.total() as i64, expected, "{id} 总数");
        }
    }
}

/// 逐条核对**脱敏** ✓（F11 ✓）。
#[test]
fn corpus_mask() {
    for item in corpus()["mask_cases"].as_array().expect("mask_cases") {
        assert_eq!(
            mask_value(&str(item, "key"), &str(item, "value")),
            str(item, "expect_masked").as_str(),
            "{} 脱敏",
            str(item, "id")
        );
    }
}

/// 逐条核对**异常摘要** ✓（F12 ✓）。
#[test]
fn corpus_truncate() {
    for item in corpus()["truncate_cases"]
        .as_array()
        .expect("truncate_cases")
    {
        let id = str(item, "id");
        if str(item, "action") == "no_plain_password" {
            // **明文口令不得出现在日志里** ✓（F18 ✓）
            let mut plain_memory = Memory::new(0, "");
            let mut plain = Entry::default();
            plain.log_type = "USUAL".to_string();
            plain.message = "登录".to_string();
            plain.data = "password=s3cret".to_string();
            plain.log_level = "INFO".to_string();
            plain_memory.record(Some(&plain));
            let page = plain_memory.query(&Filter::default());
            assert_eq!(page.items.len(), 1, "{id} 条数");
            assert!(
                !page.items[0].data.contains("s3cret"),
                "{id} 日志里不应出现明文口令"
            );
            continue;
        }
        if let Some(length) = item.get("length").and_then(|v| v.as_u64()) {
            let stack = "x".repeat(length as usize);
            assert_eq!(
                truncate_stack(&stack).chars().count(),
                item["expect_length"].as_u64().unwrap() as usize,
                "{id} 堆栈长度"
            );
            continue;
        }
        if let Some(length) = item.get("name_length").and_then(|v| v.as_u64()) {
            let name = "N".repeat(length as usize);
            assert_eq!(
                truncate_exception_name(&name).chars().count(),
                item["expect_name_length"].as_u64().unwrap() as usize,
                "{id} 异常名长度"
            );
        }
    }
}

/// 逐条核对**查询与分页排序** ✓（F14/F15/F16/F17/F20 ✓）。
#[test]
fn corpus_query() {
    for item in corpus()["query_cases"].as_array().expect("query_cases") {
        let id = str(item, "id");
        let mut memory = Memory::new(0, "TRACE");
        seed_records(&mut memory);
        match str(item, "action").as_str() {
            "query_all" => {
                assert_total(id.as_str(), item, &memory.query(&Filter::default()));
            }
            "query_by_type" => {
                let filter = Filter {
                    log_type: str(item, "log_type"),
                    ..Filter::default()
                };
                assert_total(id.as_str(), item, &memory.query(&filter));
            }
            "query_by_trace" => {
                let filter = Filter {
                    trace_id: str(item, "trace_id"),
                    ..Filter::default()
                };
                assert_total(id.as_str(), item, &memory.query(&filter));
            }
            "query_by_level" => {
                let filter = Filter {
                    log_level: str(item, "level"),
                    ..Filter::default()
                };
                assert_total(id.as_str(), item, &memory.query(&filter));
            }
            "query_by_tenant" => {
                let filter = Filter {
                    tenant_id: str(item, "tenant_id"),
                    ..Filter::default()
                };
                assert_total(id.as_str(), item, &memory.query(&filter));
            }
            "query_by_keyword" => {
                let filter = Filter {
                    keyword: str(item, "keyword"),
                    ..Filter::default()
                };
                assert_total(id.as_str(), item, &memory.query(&filter));
            }
            "query_by_time" => {
                let filter = Filter {
                    time_from: item["time_from"].as_i64().unwrap_or(0),
                    time_to: item["time_to"].as_i64().unwrap_or(0),
                    ..Filter::default()
                };
                assert_total(id.as_str(), item, &memory.query(&filter));
            }
            "query_limit" => {
                let filter = Filter {
                    limit: item.get("limit").and_then(|v| v.as_i64()).unwrap_or(0),
                    offset: item.get("offset").and_then(|v| v.as_i64()).unwrap_or(0),
                    ..Filter::default()
                };
                let page = memory.query(&filter);
                if let Some(expected) = item.get("expect_limit").and_then(|v| v.as_i64()) {
                    assert_eq!(page.limit as i64, expected, "{id} 每页条数");
                }
                if let Some(expected) = item.get("expect_offset").and_then(|v| v.as_i64()) {
                    assert_eq!(page.offset as i64, expected, "{id} 偏移");
                }
            }
            "query_order" => {
                let page = memory.query(&Filter::default());
                assert!(!page.items.is_empty(), "{id} 应有结果");
                assert_eq!(
                    page.items[0].timestamp,
                    item["expect_first_timestamp"].as_i64().unwrap(),
                    "{id} 首条时间"
                );
            }
            "capacity_evict" => {
                let mut capped = Memory::new(
                    item["capacity"].as_u64().unwrap_or(0) as usize,
                    "TRACE",
                );
                for (text, timestamp) in [("a", 1000i64), ("b", 2000), ("c", 3000)] {
                    let mut entry = Entry::default();
                    entry.log_type = "USUAL".to_string();
                    entry.message = text.to_string();
                    entry.timestamp = timestamp;
                    capped.record(Some(&entry));
                }
                let page = capped.query(&Filter::default());
                assert_total(id.as_str(), item, &page);
                if !page.items.is_empty() {
                    assert_eq!(
                        page.items[0].timestamp,
                        item["expect_first_timestamp"].as_i64().unwrap(),
                        "{id} 首条时间"
                    );
                }
            }
            other => panic!("{id} 未知 action：{other}"),
        }
    }
}

/// 断言命中总数 ✓。
fn assert_total(id: &str, item: &Value, page: &rsboot_log::Page) {
    if let Some(expected) = item.get("expect_total").and_then(|v| v.as_i64()) {
        assert_eq!(page.total as i64, expected, "{id} 总数");
    }
    if flag(item, "expect_items_empty") {
        assert!(page.items.is_empty(), "{id} 无结果时 items 应为空列表");
    }
}

/// 核对**默认值与错误码** ✓（F01/F02/F03/F07/F08/F09/F11/F12/F15/F19/F20 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let def = &data["defaults_case"];
    assert_eq!(DEFAULT_LEVEL, def["default_level"].as_str().unwrap());
    assert_eq!(DEFAULT_THRESHOLD, def["default_threshold"].as_str().unwrap());
    assert_eq!(DEFAULT_LIMIT, def["default_limit"].as_u64().unwrap() as usize);
    assert_eq!(MAX_LIMIT, def["max_limit"].as_u64().unwrap() as usize);
    assert_eq!(MAX_STACK_LENGTH, def["max_stack_length"].as_u64().unwrap() as usize);
    assert_eq!(
        MAX_EXCEPTION_NAME_LENGTH,
        def["max_exception_name_length"].as_u64().unwrap() as usize
    );
    assert_eq!(MASK_PLACEHOLDER, def["mask_placeholder"].as_str().unwrap());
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
