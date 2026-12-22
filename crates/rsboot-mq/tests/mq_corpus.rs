//! 消息队列语料对照 ✓（Q01~Q20 ✓）。
//!
//! 与 Go / Java / PHP / Python 跑**同一份语料** ✓。

use rsboot_mq::{
    can_transit, message_type_level, normalize_batch_size, normalize_message_type, truncate_delay,
    validate, validate_message_id, Memory, Message, CODES, MAX_ATTRS, MAX_BATCH_SIZE,
    MAX_DELAY_MILLS, MAX_RETRY, TYPE_RAPID, TYPE_RELIANT,
};
use serde_json::Value;

const CORPUS_PATH: &str = "testdata/mq_corpus/mq_corpus.json";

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

/// 逐条核对**投递等级** ✓（Q02 ✓）。
#[test]
fn corpus_type() {
    for item in corpus()["type_cases"].as_array().expect("type_cases") {
        let id = str(item, "id");
        let message_type = str(item, "message_type");
        if let Some(expected) = item.get("expect_type").and_then(|v| v.as_str()) {
            assert_eq!(normalize_message_type(&message_type), expected, "{id} 等级");
            continue;
        }
        if item.get("expect_code").is_some() {
            assert_eq!(message_type_level(&message_type), -1, "{id} 应非法");
            continue;
        }
        if let Some(expected) = item.get("expect_level").and_then(|v| v.as_i64()) {
            assert_eq!(
                message_type_level(normalize_message_type(&message_type)),
                expected as i32,
                "{id} 等级序数"
            );
        }
    }
}

/// 逐条核对**消息校验** ✓（Q04/Q05/Q06/Q07 ✓）。
#[test]
fn corpus_validate() {
    for item in corpus()["validate_cases"].as_array().expect("validate_cases") {
        let mut message = Message::new(&str(item, "topic"));
        message.routing_key = str(item, "routing_key");
        message.tag = str(item, "tag");
        if let Some(attrs) = item.get("attrs").and_then(|v| v.as_object()) {
            for (key, value) in attrs {
                message
                    .attrs
                    .insert(key.clone(), value.as_str().unwrap_or_default().to_string());
            }
        }
        assert_eq!(
            validate(Some(&message)),
            str(item, "expect_code"),
            "{} 校验码",
            str(item, "id")
        );
    }
}

/// 逐条核对**延迟归一化** ✓（Q08 ✓）。
#[test]
fn corpus_delay() {
    for item in corpus()["delay_cases"].as_array().expect("delay_cases") {
        let delay = item.get("delay_mills").and_then(|v| v.as_i64()).unwrap_or(0);
        assert_eq!(
            truncate_delay(delay),
            item.get("expect_truncated").and_then(|v| v.as_i64()).unwrap_or(0),
            "{} 延迟",
            str(item, "id")
        );
    }
}

/// 逐条核对**消息 ID** ✓（Q03 ✓）。
#[test]
fn corpus_id() {
    for item in corpus()["id_cases"].as_array().expect("id_cases") {
        let id = str(item, "id");
        let message_id = str(item, "message_id");
        if let Some(expected) = item.get("expect_valid").and_then(|v| v.as_bool()) {
            assert_eq!(validate_message_id(&message_id), expected, "{id} ID 合法性");
            continue;
        }
        if flag(item, "expect_generated") {
            let mut memory = Memory::new(0);
            let (success, _, generated) = memory.send(Some(&Message::new("order.created")));
            assert!(success);
            assert!(!generated.is_empty(), "{id} 应自动生成 ID");
        }
    }
}

/// 逐条核对**批量发送** ✓（Q11 ✓）。
#[test]
fn corpus_batch() {
    for item in corpus()["batch_cases"].as_array().expect("batch_cases") {
        let count = item.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let messages: Vec<Message> = (0..count).map(|_| Message::new("order.created")).collect();
        let mut memory = Memory::new(0);
        let (_, code, ids, _) = memory.send_batch(&messages);
        assert_eq!(code, str(item, "expect_code"), "{} 批量码", str(item, "id"));
        if str(item, "expect_code") == "OK" {
            assert_eq!(ids.len(), count, "{} 消息数", str(item, "id"));
        }
    }
}

/// 逐条核对**落库与状态机** ✓（Q13/Q14/Q15/Q16 ✓）。
#[test]
fn corpus_state() {
    for item in corpus()["state_cases"].as_array().expect("state_cases") {
        let id = str(item, "id");
        if str(item, "action") == "send_twice_same_id" {
            let mut memory = Memory::new(0);
            let mut message = Message::new("order.created");
            message.message_id = "m1".to_string();
            memory.send(Some(&message));
            let (_, code, _) = memory.send(Some(&message));
            assert_eq!(code, str(item, "expect_code"), "{id} 码");
            assert_eq!(
                memory.queue_size(),
                item.get("expect_queue_size").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                "{id} 队列长度"
            );
            continue;
        }
        if let Some(from) = item.get("from").and_then(|v| v.as_str()) {
            assert_eq!(
                can_transit(from, &str(item, "to")),
                flag(item, "expect_valid"),
                "{id} 状态流转"
            );
            continue;
        }
        if let Some(expected) = item.get("expect_retry_allowed").and_then(|v| v.as_bool()) {
            let mut memory = Memory::new(0);
            let mut message = Message::new("order.created");
            message.message_id = "m1".to_string();
            message.message_type = TYPE_RELIANT.to_string();
            memory.send(Some(&message));
            let try_count = item.get("try_count").and_then(|v| v.as_u64()).unwrap_or(0);
            for _ in 0..try_count {
                memory.retry("m1");
            }
            assert_eq!(
                memory.retry("m1") == rsboot_mq::CODE_OK,
                expected,
                "{id} 可重试"
            );
            continue;
        }
        if let Some(expected) = item.get("expect_initial_status").and_then(|v| v.as_str()) {
            let mut memory = Memory::new(0);
            let mut message = Message::new("order.created");
            message.message_id = "m1".to_string();
            message.message_type = str(item, "message_type");
            memory.send(Some(&message));
            match memory.initial_status("m1") {
                Some(initial) => {
                    assert_eq!(initial, expected, "{id} 初始状态");
                    if let Some(after) = item.get("expect_after_send_status").and_then(|v| v.as_str())
                    {
                        assert_eq!(
                            memory.status("m1").unwrap_or(""),
                            after,
                            "{id} 投递后状态"
                        );
                    }
                }
                None => assert!(expected.is_empty(), "{id} 状态应不存在"),
            }
        }
    }
}

/// 逐条核对**消费与确认** ✓（Q12/Q19/Q20 ✓）。
#[test]
fn corpus_consume() {
    for item in corpus()["consume_cases"].as_array().expect("consume_cases") {
        let id = str(item, "id");
        match str(item, "action").as_str() {
            "consume_by_topic" => {
                let mut memory = Memory::new(0);
                let mut first = Message::new("order.created");
                first.message_id = "m1".to_string();
                let mut second = Message::new("order.paid");
                second.message_id = "m2".to_string();
                memory.send(Some(&first));
                memory.send(Some(&second));
                assert_count(&id, item, memory.consume("order.created", "", "").len());
            }
            "consume_by_tag" => {
                let mut memory = Memory::new(0);
                let mut first = Message::new("order.created");
                first.message_id = "m1".to_string();
                first.tag = "vip".to_string();
                let mut second = Message::new("order.created");
                second.message_id = "m2".to_string();
                second.tag = "normal".to_string();
                memory.send(Some(&first));
                memory.send(Some(&second));
                assert_count(&id, item, memory.consume("order.created", "", "vip").len());
            }
            "consume_empty" => {
                let mut memory = Memory::new(0);
                assert_count(&id, item, memory.consume("order.created", "", "").len());
            }
            "consume_twice" => {
                let mut memory = Memory::new(0);
                let mut message = Message::new("order.created");
                message.message_id = "m1".to_string();
                memory.send(Some(&message));
                memory.consume("order.created", "", "");
                assert_count(&id, item, memory.consume("order.created", "", "").len());
            }
            "confirm_twice" => {
                let mut memory = Memory::new(0);
                memory.ack("m1");
                assert_eq!(memory.ack("m1"), str(item, "expect_code"), "{id} 确认码");
            }
            "confirm_then_consume" => {
                let mut memory = Memory::new(0);
                let mut message = Message::new("order.created");
                message.message_id = "m1".to_string();
                memory.send(Some(&message));
                memory.ack("m1");
                assert_count(&id, item, memory.consume("order.created", "", "").len());
            }
            "capacity_exceeded" => {
                let mut memory = Memory::new(1);
                let mut first = Message::new("order.created");
                first.message_id = "m1".to_string();
                memory.send(Some(&first));
                let mut second = Message::new("order.created");
                second.message_id = "m2".to_string();
                let (_, code, _) = memory.send(Some(&second));
                assert_eq!(code, str(item, "expect_code"), "{id} 容量码");
            }
            "consume_then_send" => {
                let mut memory = Memory::new(1);
                let mut first = Message::new("order.created");
                first.message_id = "m1".to_string();
                memory.send(Some(&first));
                memory.consume("order.created", "", "");
                let mut second = Message::new("order.created");
                second.message_id = "m2".to_string();
                let (_, code, _) = memory.send(Some(&second));
                assert_eq!(code, str(item, "expect_code"), "{id} 码");
            }
            other => panic!("{id} 未知 action：{other}"),
        }
    }
}

/// 断言条数 ✓。
fn assert_count(id: &str, item: &Value, count: usize) {
    if let Some(expected) = item.get("expect_count").and_then(|v| v.as_u64()) {
        assert_eq!(count as u64, expected, "{id} 条数");
    }
}

/// 核对**默认值与错误码** ✓（Q01/Q02/Q04~Q11/Q17/Q18 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let def = &data["defaults_case"];
    assert_eq!(TYPE_RAPID, def["default_message_type"].as_str().unwrap());
    assert_eq!(MAX_DELAY_MILLS, def["max_delay_mills"].as_i64().unwrap());
    assert_eq!(MAX_BATCH_SIZE, def["max_batch_size"].as_u64().unwrap() as usize);
    assert_eq!(MAX_ATTRS, def["max_attrs"].as_u64().unwrap() as usize);
    assert_eq!(MAX_RETRY, def["max_retry"].as_u64().unwrap() as usize);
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
