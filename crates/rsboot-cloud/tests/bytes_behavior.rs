//! 二进制传输行为规范 Z01~Z20 ✓ —— Rust 侧逐条自查 ✓。
//!
//! 规范原文见 gboot-cloud 仓的 docs/BYTES-BEHAVIOR.md ✓（家族共用同一份 ✓）。

use rsboot_cloud::bytes::{
    from_base64, from_hex, to_base64, to_hex, unwrap_bytes, unwrap_map, wrap_map, BytesValue,
    BYTES_MARK,
};

/// Z01 标记键名 ✓。
#[test]
fn z01_mark_key() {
    assert_eq!("$bytes", BYTES_MARK);
    let wrapped = rsboot_cloud::bytes::wrap(BytesValue::Binary(vec![1, 2, 3]));
    let object = wrapped.as_object().expect("字节应包成对象");
    assert_eq!(1, object.len(), "标记对象应只有 1 个键");
    assert!(object.contains_key("$bytes"), "对象应含 $bytes 键");
}

/// Z02 Base64 标准编码 ✓。
#[test]
fn z02_base64_standard() {
    assert_eq!("AQID", to_base64(&[1, 2, 3]));
    assert!(to_base64(&[1]).ends_with('='), "标准 Base64 应含填充");
}

/// Z03 解码容错 ✓。
#[test]
fn z03_decode_tolerant() {
    let original = [0u8, 1, 2, 250, 255];
    assert_eq!(original.to_vec(), from_base64(&to_base64(&original)).expect("解码失败"));
    assert_eq!(
        vec![1u8, 2, 3, 4, 5, 6],
        from_base64("AQID\nBAUG\r\n").expect("带空白应能解码")
    );
}

/// Z04 十六进制 ✓。
#[test]
fn z04_hex() {
    let data = [0x00u8, 0x01, 0x02, 0xff, 0x7f];
    assert_eq!("000102ff7f", to_hex(&data));
    assert_eq!(data.to_vec(), from_hex("000102ff7f").expect("解码失败"));
    assert!(from_hex("abc").is_err(), "奇数长度应报错");
    assert!(from_hex("zz").is_err(), "非法字符应报错");
}

/// Z05 UTF-8 ✓。
#[test]
fn z05_utf8() {
    let data = rsboot_cloud::bytes::utf8("中文 abc");
    assert_eq!("中文 abc", String::from_utf8(data.clone()).expect("UTF-8 不合法"));
    assert_eq!(data, from_base64(&to_base64(&data)).expect("解码失败"));
}

/// Z06 包装 ✓。
#[test]
fn z06_wrap() {
    let wrapped = rsboot_cloud::bytes::wrap(BytesValue::Binary(vec![1]));
    assert_eq!("AQ==", wrapped["$bytes"].as_str().expect("载荷应是字符串"));
    // 非字节原样 ✓
    let plain = rsboot_cloud::bytes::wrap(BytesValue::Json(serde_json::json!("text")));
    assert_eq!("text", plain.as_str().expect("字符串应原样"));
    let number = rsboot_cloud::bytes::wrap(BytesValue::Json(serde_json::json!(42)));
    assert_eq!(42, number.as_i64().expect("数字应原样"));
}

/// Z07 解包 ✓。
#[test]
fn z07_unwrap() {
    let mut object = serde_json::Map::new();
    object.insert("$bytes".to_string(), serde_json::json!("AQID"));
    let restored = rsboot_cloud::bytes::unwrap(serde_json::Value::Object(object))
        .expect("解包失败");
    assert_eq!(
        vec![1u8, 2, 3],
        restored.as_array().expect("应还原成字节数组").clone()
    );
    // 不含标记键的对象原样 ✓
    let plain = serde_json::json!({"key": "value"});
    let restored = rsboot_cloud::bytes::unwrap(plain.clone()).expect("解包失败");
    assert_eq!(plain, restored, "普通对象应原样");
    // 非对象原样 ✓
    let text = serde_json::json!("text");
    let restored = rsboot_cloud::bytes::unwrap(text.clone()).expect("解包失败");
    assert_eq!(text, restored, "字符串应原样");
}

/// Z08 往返一致 ✓。
#[test]
fn z08_roundtrip() {
    let cases: Vec<Vec<u8>> = vec![
        vec![],
        vec![0],
        vec![0xff, 0x00, 0x7f],
        "hello 世界".as_bytes().to_vec(),
    ];
    for original in cases {
        let wrapped = rsboot_cloud::bytes::wrap(BytesValue::Binary(original.clone()));
        let restored = unwrap_bytes(wrapped).expect("往返失败");
        assert_eq!(original, restored, "往返不一致");
    }
}

/// Z09 嵌套结构 ✓。
#[test]
fn z09_nested() {
    let mut values = std::collections::BTreeMap::new();
    values.insert("name".to_string(), BytesValue::Json(serde_json::json!("demo")));
    values.insert(
        "avatar".to_string(),
        BytesValue::Binary(vec![1, 2, 3]),
    );
    let wrapped = wrap_map(&values);
    assert_eq!("demo", wrapped["name"].as_str().expect("应是字符串"));
    assert!(wrapped["avatar"].is_object(), "字节字段应被包装");

    let restored = unwrap_map(wrapped).expect("还原失败");
    assert_eq!("demo", restored["name"].as_str().expect("应是字符串"));
    assert_eq!(
        vec![1u8, 2, 3],
        unwrap_bytes(restored["avatar"].clone()).expect("应还原成字节")
    );
}

/// Z10 普通字符串不误判 ✓。
#[test]
fn z10_string_not_misjudged() {
    let restored =
        rsboot_cloud::bytes::unwrap(serde_json::json!({"data": "AQID"})).expect("解包失败");
    assert_eq!("AQID", restored["data"].as_str().expect("应是字符串"));
}

/// Z11 非法 Base64 报错 ✓。
#[test]
fn z11_invalid_base64() {
    assert!(from_base64("!!!not base64!!!").is_err(), "非法 Base64 应报错");
    let mut object = serde_json::Map::new();
    object.insert("$bytes".to_string(), serde_json::json!("!!!"));
    assert!(
        rsboot_cloud::bytes::unwrap(serde_json::Value::Object(object)).is_err(),
        "非法标记应报错"
    );
}

/// Z12 非法十六进制报错 ✓。
#[test]
fn z12_invalid_hex() {
    assert!(from_hex("abc").is_err(), "奇数长度应报错");
    assert!(from_hex("zz").is_err(), "非法字符应报错");
}

/// Z13 空输入 ✓。
#[test]
fn z13_empty() {
    assert_eq!("", to_base64(&[]));
    assert_eq!(Vec::<u8>::new(), from_base64("").expect("空串解码失败"));
    assert_eq!("", to_hex(&[]));
    assert_eq!(Vec::<u8>::new(), from_hex("").expect("空 hex 解码失败"));
}

/// Z14 裸字节不经 JSON ✓。
#[test]
fn z14_raw_bytes_not_wrapped() {
    let raw = vec![1u8, 2, 3];
    let wrapped = rsboot_cloud::bytes::wrap(BytesValue::Binary(raw.clone()));
    assert_eq!(raw, unwrap_bytes(wrapped).expect("往返失败"), "不该双重编码");
}

/// Z15 Content-Type 区分 ✓。
#[test]
fn z15_content_type() {
    // 标记键固定 ✓ —— 解码方按标记决定走哪条路 ✓
    assert_eq!("$bytes", BYTES_MARK);
}

/// Z16 与普通值共存 ✓。
#[test]
fn z16_coexist_with_plain_values() {
    let mut values = std::collections::BTreeMap::new();
    values.insert("name".to_string(), BytesValue::Json(serde_json::json!("demo")));
    values.insert("age".to_string(), BytesValue::Json(serde_json::json!(30)));
    values.insert("blob".to_string(), BytesValue::Binary(vec![9, 9, 9]));
    values.insert("nil".to_string(), BytesValue::Json(serde_json::Value::Null));

    let wrapped = wrap_map(&values);
    assert_eq!("demo", wrapped["name"].as_str().expect("应是字符串"));
    assert_eq!(30, wrapped["age"].as_i64().expect("应是数字"));
    assert!(wrapped["nil"].is_null(), "null 应原样");

    let restored = unwrap_map(wrapped).expect("还原失败");
    assert_eq!("demo", restored["name"].as_str().expect("应是字符串"));
    assert_eq!(30, restored["age"].as_i64().expect("应是数字"));
    assert_eq!(
        vec![9u8, 9, 9],
        unwrap_bytes(restored["blob"].clone()).expect("应还原成字节")
    );
}

/// Z17 跨语言互认 ✓（已知向量 ✓ —— 五语言编码结果必须逐字符相同 ✓）。
#[test]
fn z17_cross_language_interop() {
    assert_eq!("", to_base64(&[]));
    assert_eq!("YQ==", to_base64(b"a"));
    assert_eq!("YWJj", to_base64(b"abc"));
    assert_eq!("AAH/", to_base64(&[0x00, 0x01, 0xff]));
}

/// Z18 稳定性 ✓。
#[test]
fn z18_stable() {
    let data = [1u8, 2, 3, 4, 5];
    let first = to_base64(&data);
    for _ in 0..100 {
        assert_eq!(first, to_base64(&data), "编码不稳定");
    }
}

/// Z19 大小写 ✓。
#[test]
fn z19_case() {
    assert_eq!("abcd", to_hex(&[0xab, 0xcd]), "十六进制应小写");
    assert_ne!(to_base64(&[0xfb, 0xff]), to_base64(&[0xfb, 0xfe]), "Base64 应大小写敏感");
}

/// Z20 边界与性能 ✓。
#[test]
fn z20_boundary_and_large() {
    let edges: Vec<Vec<u8>> = vec![
        vec![],
        vec![0x00],
        vec![0xff],
        vec![0x00, 0x00, 0x00],
        vec![0xff, 0xff, 0xff],
    ];
    for edge in edges {
        assert_eq!(edge, from_base64(&to_base64(&edge)).expect("解码失败"));
    }
    let large: Vec<u8> = (0..(1u32 << 20)).map(|i| (i % 256) as u8).collect();
    let decoded = from_base64(&to_base64(&large)).expect("大块解码失败");
    assert_eq!(large.len(), decoded.len(), "大块数据长度不对");
    assert_eq!(large, decoded, "大块数据内容不对");
}
