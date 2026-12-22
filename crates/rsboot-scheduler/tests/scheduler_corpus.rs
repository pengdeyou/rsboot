//! **SCHEDULER 语料对照** ✓（H01~H20 ✓）。

use rsboot_scheduler::{
    is_sensitive_key, normalize_concurrency, normalize_misfire, normalize_retries,
    normalize_shard_count, normalize_status, normalize_timeout, render_params,
    validate_idempotent_key, validate_shard_index, validate_task_id, Code, Cron, Registry, Task,
    CODE_INTERNAL, CODE_INVALID_CRON, CODE_INVALID_SHARD, CODE_INVALID_TASK_ID,
    CODE_IDEMPOTENT_KEY_TOO_LONG, CODE_NO_NEXT_FIRE, CODE_OK, CODE_TASK_ID_TOO_LONG,
    CODE_TASK_NOT_FOUND, CONCURRENCY_POLICIES, MAX_CRON_YEARS, MAX_IDEMPOTENT_KEY_LENGTH,
    MAX_RETRIES, MAX_SHARD_COUNT, MAX_TASK_ID_LENGTH, MAX_TIMEOUT_MS, MISFIRE_POLICIES,
    SENSITIVE_KEYS, TASK_STATUSES,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = fs::read_to_string("testdata/scheduler_corpus/scheduler_corpus.json")
        .expect("读不到语料 scheduler_corpus.json");
    serde_json::from_str(&raw).expect("语料不是合法 JSON")
}

/// 取段落 ✓。
fn items(data: &Value, section: &str) -> Vec<Value> {
    data.get(section)
        .and_then(|node| node.as_array())
        .cloned()
        .unwrap_or_default()
}

/// 取字符串 ✓。
fn str(item: &Value, key: &str) -> String {
    item.get(key).and_then(|node| node.as_str()).unwrap_or("").to_string()
}

/// 取布尔 ✓。
fn flag(item: &Value, key: &str) -> bool {
    item.get(key).and_then(|node| node.as_bool()).unwrap_or(false)
}

/// 取数字 ✓。
fn number(item: &Value, key: &str) -> i64 {
    item.get(key).and_then(|node| node.as_i64()).unwrap_or(0)
}

/// 核对 **cron 解析** ✓（H01~H03 ✓）。
#[test]
fn corpus_cron_parse() {
    let data = corpus();
    for item in items(&data, "cron_parse_cases") {
        let (_, code) = Cron::parse(&str(&item, "cron"));
        assert_eq!(code, str(&item, "expect_code"), "{} 码", str(&item, "id"));
    }
}

/// 核对 **cron 单段展开** ✓（H03 ✓）。
#[test]
fn corpus_cron_field() {
    let data = corpus();
    for item in items(&data, "cron_field_cases") {
        let id = str(&item, "id");
        let (values, code) = Cron::parse_field_value(&str(&item, "field"), &str(&item, "expr"));
        assert_eq!(code, CODE_OK, "{} 码", id);
        let values = values.expect("取值应存在");
        if let Some(expected) = item.get("expect_values").and_then(|node| node.as_array()) {
            assert_eq!(expected.len(), values.len(), "{} 数量", id);
            for (index, value) in expected.iter().enumerate() {
                assert_eq!(
                    value.as_i64().unwrap_or(0) as usize,
                    values[index],
                    "{} 第 {} 项",
                    id,
                    index
                );
            }
        }
        if item.get("expect_count").is_some() {
            assert_eq!(
                number(&item, "expect_count") as usize,
                values.len(),
                "{} 数量",
                id
            );
        }
    }
}

/// 核对 **cron 下一次触发** ✓（H04 ✓）。
#[test]
fn corpus_cron_next() {
    let data = corpus();
    for item in items(&data, "cron_next_cases") {
        let id = str(&item, "id");
        let (cron, code) = Cron::parse(&str(&item, "cron"));
        assert_eq!(code, CODE_OK, "{} 解析", id);
        let cron = cron.expect("cron 应存在");
        let next = cron.next(number(&item, "now"));
        if flag(&item, "expect_no_fire") {
            assert_eq!(next, 0, "{} 应无触发点", id);
            continue;
        }
        assert_eq!(next, number(&item, "expect_next"), "{} 下次触发", id);
    }
}

/// 核对 **cron 命中判定** ✓（H05 ✓）。
#[test]
fn corpus_cron_match() {
    let data = corpus();
    for item in items(&data, "cron_match_cases") {
        let id = str(&item, "id");
        let (cron, code) = Cron::parse(&str(&item, "cron"));
        assert_eq!(code, CODE_OK, "{} 解析", id);
        let cron = cron.expect("cron 应存在");
        assert_eq!(
            cron.matches(number(&item, "now")),
            flag(&item, "expect_match"),
            "{} 命中",
            id
        );
    }
}

/// 造一个**默认任务** ✓。
fn default_task(task_id: &str) -> Task {
    Task {
        task_id: task_id.to_string(),
        cron: "0 * * * *".to_string(),
        ..Default::default()
    }
}

/// 核对**任务注册与生命周期** ✓（H06/H07/H10~H13 ✓）。
#[test]
fn corpus_task() {
    let data = corpus();
    for item in items(&data, "task_cases") {
        let id = str(&item, "id");
        let task_id = str(&item, "task_id");
        let mut registry = Registry::new();
        match str(&item, "action").as_str() {
            "register" => {
                assert_eq!(
                    registry.register(default_task(&task_id)),
                    str(&item, "expect_code"),
                    "{} 注册码",
                    id
                );
            }
            "register_twice" => {
                let mut first = default_task(&task_id);
                first.misfire = "skip".to_string();
                registry.register(first);
                let mut second = default_task(&task_id);
                second.cron = "*/5 * * * *".to_string();
                second.misfire = "fire_all".to_string();
                assert_eq!(
                    registry.register(second),
                    str(&item, "expect_code"),
                    "{} 重复注册码",
                    id
                );
                let stored = registry.get(&task_id).expect("任务应存在");
                assert_eq!(stored.cron, "*/5 * * * *", "{} 应覆盖旧定义", id);
                assert_eq!(stored.misfire, "FIRE_ALL", "{} 应覆盖策略", id);
            }
            "pause" => {
                assert_eq!(
                    registry.pause(&task_id),
                    str(&item, "expect_code"),
                    "{} 暂停码",
                    id
                );
            }
            "resume" => {
                assert_eq!(
                    registry.resume(&task_id),
                    str(&item, "expect_code"),
                    "{} 恢复码",
                    id
                );
            }
            "pause_resume" => {
                registry.register(default_task(&task_id));
                registry.pause(&task_id);
                registry.resume(&task_id);
                let stored = registry.get(&task_id).expect("任务应存在");
                assert_eq!(stored.status, str(&item, "expect_status"), "{} 恢复后状态", id);
            }
            "pause_only" => {
                registry.register(default_task(&task_id));
                assert_eq!(
                    registry.pause(&task_id),
                    str(&item, "expect_code"),
                    "{} 暂停码",
                    id
                );
                let stored = registry.get(&task_id).expect("任务应存在");
                assert_eq!(stored.status, str(&item, "expect_status"), "{} 暂停后状态", id);
            }
            "manual" => {
                registry.register(default_task(&task_id));
                let execution = registry.trigger(&task_id, Some(|| Ok(())));
                let execution = execution.expect("应返回执行结果");
                assert_eq!(execution.error, "", "{} 不应有错误", id);
            }
            "manual_paused" => {
                registry.register(default_task(&task_id));
                registry.pause(&task_id);
                assert!(
                    registry.trigger(&task_id, Some(|| Ok(()))).is_some(),
                    "{} 暂停中仍应执行",
                    id
                );
            }
            _ => {}
        }
    }
}

/// 核对**策略归一** ✓（H08/H09/H10 ✓）。
#[test]
fn corpus_policy() {
    let data = corpus();
    for item in items(&data, "policy_cases") {
        let id = str(&item, "id");
        let got = match str(&item, "kind").as_str() {
            "misfire" => normalize_misfire(&str(&item, "value")),
            "concurrency" => normalize_concurrency(&str(&item, "value")),
            _ => normalize_status(&str(&item, "value")),
        };
        assert_eq!(got, str(&item, "expect"), "{} 策略", id);
    }
}

/// 核对**分片** ✓（H16 ✓）。
#[test]
fn corpus_shard() {
    let data = corpus();
    for item in items(&data, "shard_cases") {
        let id = str(&item, "id");
        if str(&item, "action") == "count" {
            assert_eq!(
                normalize_shard_count(number(&item, "shard_count")),
                number(&item, "expect_count"),
                "{} 分片数",
                id
            );
            continue;
        }
        assert_eq!(
            validate_shard_index(
                number(&item, "shard_index"),
                number(&item, "shard_count")
            ),
            str(&item, "expect_code"),
            "{} 分片下标码",
            id
        );
    }
}

/// 核对**重试与超时** ✓（H14/H15 ✓）。
#[test]
fn corpus_retry_timeout() {
    let data = corpus();
    for item in items(&data, "retry_cases") {
        assert_eq!(
            normalize_retries(number(&item, "retries")),
            number(&item, "expect_retries"),
            "{} 重试",
            str(&item, "id")
        );
    }
    for item in items(&data, "timeout_cases") {
        assert_eq!(
            normalize_timeout(number(&item, "timeout")),
            number(&item, "expect_timeout"),
            "{} 超时",
            str(&item, "id")
        );
    }
}

/// 核对**幂等键** ✓（H18 ✓）。
#[test]
fn corpus_idempotent() {
    let data = corpus();
    for item in items(&data, "idempotent_cases") {
        assert_eq!(
            validate_idempotent_key(&str(&item, "key")),
            str(&item, "expect_code"),
            "{} 幂等键码",
            str(&item, "id")
        );
    }
}

/// 核对**敏感信息脱敏** ✓（H19 ✓）。
#[test]
fn corpus_render() {
    let data = corpus();
    for item in items(&data, "render_cases") {
        let mut params: BTreeMap<String, String> = BTreeMap::new();
        if let Some(object) = item.get("params").and_then(|node| node.as_object()) {
            for (key, value) in object {
                params.insert(
                    key.clone(),
                    value.as_str().unwrap_or("").to_string(),
                );
            }
        }
        assert_eq!(
            render_params(&params),
            str(&item, "expect_render"),
            "{} 渲染",
            str(&item, "id")
        );
    }
}

/// 核对**执行异常隔离** ✓（H13 ✓）。
#[test]
fn corpus_execute() {
    let data = corpus();
    for item in items(&data, "execute_cases") {
        let id = str(&item, "id");
        let mut registry = Registry::new();
        registry.register(default_task("t1"));
        let expect_error = flag(&item, "expect_error");
        let execution = registry
            .trigger("t1", Some(move || if expect_error { Err("boom".to_string()) } else { Ok(()) }))
            .expect("应返回执行结果");
        assert_eq!(!execution.error.is_empty(), expect_error, "{} 错误标记", id);
        assert!(execution.duration_ms >= 0, "{} 耗时应非负", id);
    }
}

/// 核对**执行历史** ✓（H17 ✓）。
#[test]
fn corpus_history() {
    let data = corpus();
    for item in items(&data, "history_cases") {
        let id = str(&item, "id");
        let mut registry = Registry::new();
        registry.register(default_task("t1"));
        if str(&item, "action") == "after_run" {
            registry.trigger("t1", Some(|| Ok(())));
            let stored = registry.get("t1").expect("任务应存在");
            if flag(&item, "expect_has_last") {
                assert!(stored.last_fire != 0, "{} 应有上次执行时刻", id);
            }
            if flag(&item, "expect_has_next") {
                assert!(
                    registry.next_fire_of("t1", 1773576000) != 0,
                    "{} 应有下次执行时刻",
                    id
                );
            }
            if flag(&item, "expect_duration_non_negative") {
                assert!(stored.duration_ms >= 0, "{} 耗时应非负", id);
            }
            continue;
        }
        let stored = registry.get("t1").expect("任务应存在");
        if !flag(&item, "expect_has_last") {
            assert_eq!(stored.last_fire, 0, "{} 未执行过不应有上次执行时刻", id);
        }
    }
}

/// 核对**默认值与常量** ✓（H01/H06/H08~H20 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let node = data.get("defaults_case").expect("语料缺 defaults_case");
    assert_eq!(number(node, "max_task_id_length"), MAX_TASK_ID_LENGTH as i64, "任务 ID 上限");
    assert_eq!(
        number(node, "max_idempotent_key_length"),
        MAX_IDEMPOTENT_KEY_LENGTH as i64,
        "幂等键上限"
    );
    assert_eq!(number(node, "max_retries"), MAX_RETRIES, "重试上限");
    assert_eq!(number(node, "max_timeout_ms"), MAX_TIMEOUT_MS, "超时上限");
    assert_eq!(number(node, "max_shard_count"), MAX_SHARD_COUNT, "分片上限");
    assert_eq!(number(node, "max_cron_years"), MAX_CRON_YEARS, "cron 搜索年限");
    assert_eq!(
        node.get("misfire_policies").and_then(|node| node.as_array()).map(|list| list.len()),
        Some(MISFIRE_POLICIES.len()),
        "misfire 集合"
    );
    assert_eq!(
        node.get("concurrency_policies").and_then(|node| node.as_array()).map(|list| list.len()),
        Some(CONCURRENCY_POLICIES.len()),
        "并发集合"
    );
    assert_eq!(
        node.get("task_statuses").and_then(|node| node.as_array()).map(|list| list.len()),
        Some(TASK_STATUSES.len()),
        "状态集合"
    );
    if let Some(list) = node.get("sensitive_keys").and_then(|node| node.as_array()) {
        for key in list {
            assert!(is_sensitive_key(key.as_str().unwrap_or("")), "应判为敏感");
        }
    }
    let codes: Vec<Code> = vec![
        CODE_OK,
        CODE_INVALID_CRON,
        CODE_NO_NEXT_FIRE,
        CODE_INVALID_TASK_ID,
        CODE_TASK_ID_TOO_LONG,
        CODE_TASK_NOT_FOUND,
        CODE_INVALID_SHARD,
        CODE_IDEMPOTENT_KEY_TOO_LONG,
        CODE_INTERNAL,
    ];
    if let Some(list) = node.get("expect_codes").and_then(|node| node.as_array()) {
        for code in list {
            let name = code.as_str().unwrap_or("");
            assert!(codes.contains(&name), "缺错误码");
        }
    }
}
