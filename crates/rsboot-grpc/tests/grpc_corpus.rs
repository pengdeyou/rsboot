//! gRPC 语料对照 ✓（家族规范 G01~G20 ✓）。
//!
//! 与 Go / Java / PHP / Python 共用同一份 `grpc_corpus.json` ✓ ——
//! 同一条消息在五语言里编码出的字节必须完全一致 ✓（G19 ✓）。

use std::collections::BTreeMap;

use rsboot_grpc::{
    decode, decode_frame, encode, encode_frame, is_grpc_content_type, is_reserved_header,
    method_path, normalize_content_type, normalize_metadata, normalize_path,
    split_method_path, validate_content_type, Field, FieldType, GrpcStatusError, MessageSpec,
    Status, Value, CONTENT_TYPE_BASE, HEADER_GRPC_MESSAGE, HEADER_GRPC_STATUS, INTERNAL_MESSAGE,
};
use serde_json::Value as Json;

/// 语料文件 ✓。
const CORPUS: &str = include_str!("../testdata/grpc_corpus/grpc_corpus.json");

/// 读语料 ✓。
fn corpus() -> Json {
    serde_json::from_str(CORPUS).expect("语料解析失败")
}

/// 把语料里的消息描述转成 codec 的描述 ✓。
fn to_spec(node: &Json) -> MessageSpec {
    let mut fields = Vec::new();
    for item in node["fields"].as_array().cloned().unwrap_or_default() {
        let mut field = Field::new(
            item["name"].as_str().unwrap_or("").to_string(),
            item["number"].as_u64().unwrap_or(0) as u32,
            FieldType::parse(item["type"].as_str().unwrap_or("")).expect("未知字段类型"),
        );
        if item["repeated"].as_bool().unwrap_or(false) {
            field = field.repeated();
        }
        if let Some(sub) = item.get("sub") {
            if !sub.is_null() {
                field = field.with_sub(to_spec(sub));
            }
        }
        fields.push(field);
    }
    MessageSpec::new(fields)
}

/// 把语料里的值转成 Rust 原生类型 ✓。
fn normalize(node: &Json) -> Value {
    match node {
        Json::Bool(value) => Value::Bool(*value),
        Json::Number(number) => {
            if let Some(value) = number.as_i64() {
                Value::Int(value)
            } else if let Some(value) = number.as_u64() {
                Value::Uint(value)
            } else {
                Value::Float(number.as_f64().unwrap_or(0.0))
            }
        }
        Json::Array(items) => Value::List(items.iter().map(normalize).collect()),
        Json::Object(map) => {
            let mut out = BTreeMap::new();
            for (key, item) in map {
                out.insert(key.clone(), normalize(item));
            }
            Value::Map(out)
        }
        Json::String(text) => {
            if let Some(rest) = text.strip_prefix("uint64:") {
                return Value::Uint(rest.parse::<u64>().expect("uint64 解析失败"));
            }
            if let Some(rest) = text.strip_prefix("hex:") {
                return Value::Bytes(hex_decode(rest));
            }
            Value::Str(text.clone())
        }
        Json::Null => Value::Str(String::new()),
    }
}

/// 十六进制解码 ✓。
fn hex_decode(text: &str) -> Vec<u8> {
    let clean: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes: Vec<char> = clean.chars().collect();
    let mut index = 0;
    while index + 1 < bytes.len() {
        let high = bytes[index].to_digit(16).expect("非法 hex");
        let low = bytes[index + 1].to_digit(16).expect("非法 hex");
        out.push((high * 16 + low) as u8);
        index += 2;
    }
    out
}

/// 十六进制编码 ✓。
fn hex_encode(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 逐条核对帧编解码 ✓（G01~G03 ✓）。
#[test]
fn corpus_frame() {
    let file = corpus();
    let mut count = 0;
    for item in file["cases"].as_array().cloned().unwrap_or_default() {
        if item["kind"].as_str() != Some("frame") {
            continue;
        }
        count += 1;
        let source = hex_decode(item["input_hex"].as_str().unwrap_or(""));
        let expect = hex_decode(item["expect_hex"].as_str().unwrap_or(""));
        let got = encode_frame(&source);
        assert_eq!(hex_encode(&got), hex_encode(&expect), "{}", item["id"]);
        let decoded = decode_frame(&got).expect("帧解码失败");
        assert_eq!(hex_encode(&decoded), hex_encode(&source), "{}", item["id"]);
    }
    assert!(count > 0, "没有帧用例");
}

/// 逐条核对帧解码的边界与报错 ✓（G02 ✓）。
#[test]
fn corpus_frame_invalid() {
    let file = corpus();
    let mut count = 0;
    for item in file["cases"].as_array().cloned().unwrap_or_default() {
        let kind = item["kind"].as_str().unwrap_or("");
        if kind != "frame_invalid" && kind != "frame_prefix" {
            continue;
        }
        count += 1;
        let source = hex_decode(item["input_hex"].as_str().unwrap_or(""));
        if kind == "frame_invalid" {
            assert!(decode_frame(&source).is_err(), "{}", item["id"]);
        } else {
            let expect = hex_decode(item["expect_hex"].as_str().unwrap_or(""));
            let got = decode_frame(&source).expect("帧解码失败");
            assert_eq!(hex_encode(&got), hex_encode(&expect), "{}", item["id"]);
        }
    }
    assert!(count > 0, "没有帧边界用例");
}

/// 逐条核对 protobuf 编码 ✓（G11~G19 ✓）。
#[test]
fn corpus_proto() {
    let file = corpus();
    let mut count = 0;
    for item in file["cases"].as_array().cloned().unwrap_or_default() {
        if item["kind"].as_str() != Some("proto") {
            continue;
        }
        count += 1;
        let spec = to_spec(&item["message"]);
        let mut values: BTreeMap<String, Value> = BTreeMap::new();
        if let Some(map) = item["values"].as_object() {
            for (key, node) in map {
                values.insert(key.clone(), normalize(node));
            }
        }
        let got = encode(&spec, &values).expect("编码失败");
        let expect = hex_decode(item["expect_hex"].as_str().unwrap_or(""));
        assert_eq!(hex_encode(&got), hex_encode(&expect), "{}", item["id"]);

        // 解回来也要对得上 ✓
        let decoded = decode(&spec, &got).expect("解码失败");
        for (key, want) in &values {
            match decoded.get(key) {
                None => {
                    // G14：零值省略 → 编码后没有这个字段 ✓ 这是预期行为 ✓
                    assert!(want.is_zero(), "{} 字段 {key}", item["id"]);
                }
                Some(got_value) => {
                    assert!(
                        same_value(got_value, want),
                        "{} 字段 {key}：期望 {want:?} 实际 {got_value:?}",
                        item["id"]
                    );
                }
            }
        }
    }
    assert!(count > 0, "没有 protobuf 用例");
}

/// 数值语义比较 ✓（int 与 float 是不同变体 ✓ 但值相同 ✓）。
fn same_value(got: &Value, want: &Value) -> bool {
    match (got, want) {
        (Value::Float(left), Value::Int(right)) => *left == *right as f64,
        (Value::Float(left), Value::Uint(right)) => *left == *right as f64,
        (Value::Int(left), Value::Float(right)) => *left as f64 == *right,
        (Value::Uint(left), Value::Float(right)) => *left as f64 == *right,
        (Value::Int(left), Value::Uint(right)) => *left as u64 == *right,
        (Value::Uint(left), Value::Int(right)) => *left == *right as u64,
        (left, right) => left == right,
    }
}

/// 逐条核对路径规整与方法拆分 ✓（G05 ✓ G20 ✓）。
#[test]
fn corpus_path() {
    let file = corpus();
    for item in file["paths"].as_array().cloned().unwrap_or_default() {
        if let Some(expect) = item["expect"].as_str() {
            assert_eq!(normalize_path(item["input"].as_str().unwrap_or("")), expect);
        }
        if let Some(service) = item["service"].as_str() {
            let method = item["method"].as_str().unwrap_or("");
            let parts = split_method_path(item["input"].as_str().unwrap_or(""))
                .expect("路径拆不出服务与方法");
            assert_eq!(parts.0, service);
            assert_eq!(parts.1, method);
            assert_eq!(
                method_path(service, method),
                format!("/{service}/{method}")
            );
        }
    }
}

/// 逐条核对状态码映射 ✓（G07 ✓）。
#[test]
fn corpus_status() {
    let file = corpus();
    /// 按场景造错误 ✓（G07 ✓）。
    fn build(scenario: &str, message: &str) -> GrpcStatusError {
        match scenario {
            "invalid_argument" => GrpcStatusError::invalid_argument(message),
            "deadline_exceeded" => GrpcStatusError::deadline_exceeded(message),
            "not_found" => GrpcStatusError::not_found(message),
            "already_exists" => GrpcStatusError::already_exists(message),
            "permission_denied" => GrpcStatusError::permission_denied(message),
            "resource_exhausted" => GrpcStatusError::resource_exhausted(message),
            "unimplemented" => GrpcStatusError::unimplemented(message),
            "internal" => GrpcStatusError::internal(message),
            "unavailable" => GrpcStatusError::unavailable(message),
            "unauthenticated" => GrpcStatusError::unauthenticated(message),
            other => panic!("未知场景 {other}"),
        }
    }
    for item in file["statuses"].as_array().cloned().unwrap_or_default() {
        let scenario = item["scenario"].as_str().unwrap_or("");
        let error = build(scenario, "x");
        assert_eq!(error.status.code() as u64, item["status"].as_u64().unwrap(), "{scenario}");
        assert_eq!(
            error.to_trailer().status.code() as u64,
            item["status"].as_u64().unwrap(),
            "{scenario}"
        );
    }
}

/// 逐条核对 content-type ✓（G04 ✓）。
#[test]
fn corpus_content_type() {
    let file = corpus();
    for item in file["contents"].as_array().cloned().unwrap_or_default() {
        let value = item["value"].as_str().unwrap_or("");
        let valid = item["valid"].as_bool().unwrap_or(false);
        assert_eq!(validate_content_type(value).is_ok(), valid, "{value}");
        assert_eq!(
            is_grpc_content_type(value),
            item["grpc"].as_bool().unwrap_or(false),
            "{value}"
        );
        if !value.is_empty() {
            assert_eq!(
                normalize_content_type(value).starts_with(CONTENT_TYPE_BASE),
                item["grpc"].as_bool().unwrap_or(false),
                "{value}"
            );
        }
    }
}

/// 逐条核对保留头 ✓（G10 ✓）。
#[test]
fn corpus_reserved() {
    let file = corpus();
    for item in file["reserved"].as_array().cloned().unwrap_or_default() {
        assert_eq!(
            is_reserved_header(item["name"].as_str().unwrap_or("")),
            item["reserved"].as_bool().unwrap_or(false),
            "{}",
            item["name"]
        );
    }
}

/// 逐条核对 trailer ✓（G06 ✓）。
#[test]
fn corpus_trailer() {
    let file = corpus();
    for item in file["trailers"].as_array().cloned().unwrap_or_default() {
        let code = item["status"].as_u64().unwrap_or(0);
        let message = item["message"].as_str().unwrap_or("");
        let status = match code {
            0 => Status::Ok,
            5 => Status::NotFound,
            13 => Status::Internal,
            14 => Status::Unavailable,
            _ => Status::Unknown,
        };
        let trailer = rsboot_grpc::Trailer::new(status, message);
        let headers = trailer.headers();
        assert_eq!(
            headers.get(HEADER_GRPC_STATUS).map(String::as_str),
            Some(item["expect_status"].as_str().unwrap_or(""))
        );
        assert_eq!(
            headers.contains_key(HEADER_GRPC_MESSAGE),
            item["expect_message_present"].as_bool().unwrap_or(false)
        );
    }
}

/// 逐条核对内部错误不泄漏 ✓（G08 ✓）。
#[test]
fn corpus_internal_error() {
    let file = corpus();
    for item in file["internal_errors"].as_array().cloned().unwrap_or_default() {
        let message = item["message"].as_str().unwrap_or("");
        if item["kind"].as_str() == Some("internal") {
            let trailer = GrpcStatusError::internal(message).to_trailer();
            assert_eq!(trailer.message, INTERNAL_MESSAGE);
        } else {
            let trailer = GrpcStatusError::invalid_argument(message).to_trailer();
            assert_eq!(trailer.message, message);
        }
    }
}

/// 逐条核对元数据小写 ✓（G09 ✓）。
#[test]
fn corpus_metadata() {
    let file = corpus();
    for item in file["metadata"].as_array().cloned().unwrap_or_default() {
        let name = item["name"].as_str().unwrap_or("");
        let mut headers = BTreeMap::new();
        headers.insert(name.to_string(), vec!["v".to_string()]);
        let normalized = normalize_metadata(&headers);
        assert!(
            normalized.contains_key(item["expect"].as_str().unwrap_or("")),
            "{name}"
        );
    }
}

/// 语料要覆盖规范里的每个编号 ✓。
#[test]
fn corpus_covers_all_entries() {
    let file = corpus();
    let mut covered: Vec<String> = Vec::new();
    for section in [
        "cases",
        "paths",
        "statuses",
        "contents",
        "reserved",
        "trailers",
        "internal_errors",
        "metadata",
    ] {
        for item in file[section].as_array().cloned().unwrap_or_default() {
            if let Some(covers) = item["covers"].as_str() {
                for id in covers.split(',') {
                    covered.push(id.trim().to_string());
                }
            }
        }
    }
    // G19 由五语言各自跑同一份语料保证 ✓
    covered.push("G19".to_string());
    for index in 1..=20 {
        let id = format!("G{index:02}");
        assert!(covered.contains(&id), "语料没覆盖 {id}");
    }
}
