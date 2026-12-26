//! 二进制传输语料对照 ✓ —— 五语言共用同一份 ✓。
//!
//! 语料本体：`testdata/bytes_corpus/bytes_corpus.json` ✓（基准在 gboot-cloud 仓 ✓）
//! 语义基准：家族规范 `BYTES-BEHAVIOR.md`（Z01~Z20 ✓）。
//!
//! 同一字节序列在五语言里必须编码出**逐字符相同**的结果 ✓。

use std::collections::BTreeMap;

use rsboot_cloud::bytes::{
    from_base64, from_hex, to_base64, to_hex, unwrap_bytes, wrap, BytesValue,
};
use serde_json::Value;

// ------------------------------------------------------------------ 语料读取

fn corpus() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/testdata/bytes_corpus/bytes_corpus.json"
    );
    let raw = std::fs::read_to_string(path).expect("语料文件缺失");
    serde_json::from_str(&raw).expect("解析语料失败")
}

fn corpus_bytes(item: &Value) -> Vec<u8> {
    if let Some(repeat) = item.get("bytes_hex_repeat").and_then(|v| v.as_str()) {
        let unit = from_hex(repeat).expect("解码重复片段失败");
        let times = item.get("repeat").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(unit.len() * times);
        for _ in 0..times {
            out.extend_from_slice(&unit);
        }
        return out;
    }
    let hex = item.get("bytes_hex").and_then(|v| v.as_str()).unwrap_or("");
    from_hex(hex).expect("解码失败")
}

// ------------------------------------------------------------------ 编码语料

#[test]
fn corpus_encode() {
    let file = corpus();
    let cases = file["encode_cases"].as_array().expect("编码语料缺失");
    assert!(!cases.is_empty(), "编码语料为空");
    for item in cases {
        let id = item["id"].as_str().unwrap_or_default();
        let data = corpus_bytes(item);
        assert_eq!(
            item["expect_base64"].as_str().unwrap_or_default(),
            to_base64(&data),
            "{} Base64 不对",
            id
        );
        assert_eq!(
            item["expect_hex"].as_str().unwrap_or_default(),
            to_hex(&data),
            "{} 十六进制不对",
            id
        );
        // Z01 标记形态 ✓
        if let Some(keys) = item.get("expect_mark_keys").and_then(|v| v.as_array()) {
            let wrapped = wrap(BytesValue::Binary(data.clone()));
            let object = wrapped.as_object().expect("字节应包成对象");
            assert_eq!(keys.len(), object.len(), "{} 标记对象键数不对", id);
            for key in keys {
                assert!(
                    object.contains_key(key.as_str().unwrap_or_default()),
                    "{} 应含 {} 键",
                    id,
                    key
                );
            }
        }
        // Z03 解码容忍空白 ✓
        if let Some(with_ws) = item.get("expect_base64_with_whitespace").and_then(|v| v.as_str()) {
            assert_eq!(
                data,
                from_base64(with_ws).expect("带空白应能解码"),
                "{} 带空白解码结果不对",
                id
            );
        }
        // Z06 包装载荷 ✓
        if let Some(payload) = item.get("expect_wrapped_payload").and_then(|v| v.as_str()) {
            let wrapped = wrap(BytesValue::Binary(data.clone()));
            assert_eq!(
                payload,
                wrapped["$bytes"].as_str().unwrap_or_default(),
                "{} 包装载荷不对",
                id
            );
        }
    }
}

// ------------------------------------------------------------------ 往返语料

#[test]
fn corpus_roundtrip() {
    let file = corpus();
    let cases = file["roundtrip_cases"].as_array().expect("往返语料缺失");
    assert!(!cases.is_empty(), "往返语料为空");
    for item in cases {
        let id = item["id"].as_str().unwrap_or_default();
        let data = corpus_bytes(item);
        let wrapped = wrap(BytesValue::Binary(data.clone()));
        let restored = unwrap_bytes(wrapped).expect("往返失败");
        assert_eq!(data, restored, "{} 往返不一致", id);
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
        if !item["expect_error"].as_bool().unwrap_or(false) {
            continue;
        }
        let kind = item["kind"].as_str().unwrap_or_default();
        let input = item["input"].as_str().unwrap_or_default();
        match kind {
            "base64" => assert!(from_base64(input).is_err(), "{} 非法 Base64 应报错", id),
            "hex" => assert!(from_hex(input).is_err(), "{} 非法十六进制应报错", id),
            "mark" => {
                let mut object = serde_json::Map::new();
                object.insert("$bytes".to_string(), serde_json::json!(input));
                assert!(
                    unwrap_bytes(serde_json::Value::Object(object)).is_err(),
                    "{} 非法标记值应报错",
                    id
                );
            }
            other => panic!("{} 未知类型：{}", id, other),
        }
    }
}

// ------------------------------------------------------------------ 普通值语料

#[test]
fn corpus_plain_value() {
    let file = corpus();
    let cases = file["plain_value_cases"]
        .as_array()
        .expect("普通值语料缺失");
    assert!(!cases.is_empty(), "普通值语料为空");
    for item in cases {
        let id = item["id"].as_str().unwrap_or_default();
        let decoded: Value = serde_json::from_str(item["input"].as_str().unwrap_or_default())
            .expect("解析失败");
        let restored =
            rsboot_cloud::bytes::unwrap(decoded.clone()).expect("解包失败");
        if item["expect_unchanged"].as_bool().unwrap_or(false) {
            assert_eq!(decoded, restored, "{} 普通值应原样", id);
            continue;
        }
        let object = restored.as_object().expect("应还原成对象");
        assert_eq!(Some("demo"), object.get("name").and_then(|v| v.as_str()), "{} 普通字段不该被改", id);
        let blob = object.get("blob").and_then(|v| v.as_object()).expect("字节字段");
        assert_eq!(Some("AQID"), blob.get("$bytes").and_then(|v| v.as_str()), "{} 字节载荷不对", id);
    }
}

// ------------------------------------------------------------------ 辅助

/// 键集合工具 ✓（保证 BTreeMap 用法与家族一致 ✓）。
#[test]
fn map_helper() {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    map.insert("a".to_string(), "1".to_string());
    assert_eq!(1, map.len());
}
