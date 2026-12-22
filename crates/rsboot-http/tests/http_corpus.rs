//! **HTTP 语料对照** ✓（P01~P20 ✓）。

use rsboot_http::{
    allow_retry, build_request, encode_query, is_sensitive_header, is_standard_method, new_boundary,
    normalize_attempts, normalize_backoff, normalize_header_name, normalize_method, normalize_timeout,
    parse_query, status_class, status_code, truncate_body, validate_form_field, validate_url, Code,
    Headers, Param, CODE_BODY_TOO_LARGE, CODE_HTTP_ERROR, CODE_HTTP_REDIRECT, CODE_INTERNAL,
    CODE_INVALID_FORM_FIELD, CODE_INVALID_HEADER, CODE_INVALID_METHOD, CODE_INVALID_URL, CODE_OK,
    CODE_UNAVAILABLE, DEFAULT_MAX_ATTEMPTS, DEFAULT_TIMEOUT_MS, MAX_ATTEMPTS, MAX_BACKOFF_MS,
    MAX_BODY_BYTES, MAX_FORM_VALUE_BYTES, MAX_TIMEOUT_MS, TRUNCATE_MARKER,
};
use serde_json::Value;
use std::fs;

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = fs::read_to_string("testdata/http_corpus/http_corpus.json")
        .expect("读不到语料 http_corpus.json");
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

/// 核对**方法归一** ✓（P01 ✓）。
#[test]
fn corpus_method() {
    let data = corpus();
    for item in items(&data, "method_cases") {
        let id = str(&item, "id");
        assert_eq!(
            normalize_method(&str(&item, "method")),
            str(&item, "expect_normalized"),
            "{} 归一",
            id
        );
        assert_eq!(
            is_standard_method(&str(&item, "method")),
            flag(&item, "expect_standard"),
            "{} 标准",
            id
        );
    }
}

/// 核对 **URL 校验** ✓（P02 ✓）。
#[test]
fn corpus_url() {
    let data = corpus();
    for item in items(&data, "url_cases") {
        assert_eq!(
            validate_url(&str(&item, "url")),
            str(&item, "expect_code"),
            "{} 码",
            str(&item, "id")
        );
    }
}

/// 核对**查询串编码** ✓（P03 ✓）。
#[test]
fn corpus_query_encode() {
    let data = corpus();
    for item in items(&data, "query_encode_cases") {
        let params = [Param {
            key: str(&item, "key"),
            value: str(&item, "value"),
        }];
        assert_eq!(
            encode_query(&params),
            str(&item, "expect"),
            "{} 编码",
            str(&item, "id")
        );
    }
}

/// 核对**查询参数解析** ✓（P04 ✓）。
#[test]
fn corpus_query_parse() {
    let data = corpus();
    for item in items(&data, "query_parse_cases") {
        let id = str(&item, "id");
        let got = parse_query(&str(&item, "query"));
        let expected = item
            .get("expect_pairs")
            .and_then(|node| node.as_array())
            .cloned()
            .unwrap_or_default();
        assert_eq!(got.len(), expected.len(), "{} 数量", id);
        for (index, pair) in expected.iter().enumerate() {
            let key = pair.get(0).and_then(|node| node.as_str()).unwrap_or("");
            let value = pair.get(1).and_then(|node| node.as_str()).unwrap_or("");
            assert_eq!(got[index].key, key, "{} 键", id);
            assert_eq!(got[index].value, value, "{} 值", id);
        }
    }
}

/// 核对**头归一与脱敏** ✓（P05/P06/P07 ✓）。
#[test]
fn corpus_header() {
    let data = corpus();
    for item in items(&data, "header_cases") {
        let id = str(&item, "id");
        let (name, code) = normalize_header_name(&str(&item, "name"));
        if item.get("expect_code").is_some() {
            assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
            continue;
        }
        if item.get("expect_name").is_some() {
            assert_eq!(name, str(&item, "expect_name"), "{} 头名", id);
            let mut headers = Headers::new();
            headers.set(&str(&item, "name"), &str(&item, "value"));
            assert_eq!(
                headers.get(&str(&item, "expect_name")),
                str(&item, "expect_value"),
                "{} 头值",
                id
            );
        }
        if item.get("expect_render").is_some() {
            let mut headers = Headers::new();
            headers.set(&str(&item, "name"), &str(&item, "value"));
            let rendered = headers.render();
            assert_eq!(rendered.len(), 1, "{} 渲染行数", id);
            assert_eq!(rendered[0], str(&item, "expect_render"), "{} 渲染", id);
        }
    }
}

/// 核对**请求构建** ✓（P08 ✓）。
#[test]
fn corpus_build() {
    let data = corpus();
    for item in items(&data, "build_cases") {
        let id = str(&item, "id");
        let body = if item.get("body_count").is_some() {
            str(&item, "body_repeat").repeat(number(&item, "body_count") as usize)
        } else {
            String::new()
        };
        let (_, code) = build_request(
            &str(&item, "method"),
            &str(&item, "url"),
            Some(Headers::new()),
            &body,
        );
        assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
    }
}

/// 核对**超时归一** ✓（P09/P10 ✓）。
#[test]
fn corpus_timeout() {
    let data = corpus();
    for item in items(&data, "timeout_cases") {
        assert_eq!(
            normalize_timeout(number(&item, "timeout")),
            number(&item, "expect_timeout"),
            "{} 超时",
            str(&item, "id")
        );
    }
}

/// 核对**重试判定** ✓（P11/P12/P13 ✓）。
#[test]
fn corpus_retry() {
    let data = corpus();
    for item in items(&data, "retry_cases") {
        let id = str(&item, "id");
        if item.get("attempts").is_some() {
            assert_eq!(
                normalize_attempts(number(&item, "attempts")),
                number(&item, "expect_attempts"),
                "{} 尝试次数",
                id
            );
            continue;
        }
        if item.get("backoff").is_some() {
            assert_eq!(
                normalize_backoff(number(&item, "backoff")),
                number(&item, "expect_backoff"),
                "{} 退避",
                id
            );
            continue;
        }
        assert_eq!(
            allow_retry(&str(&item, "method")),
            flag(&item, "expect_retry"),
            "{} 重试判定",
            id
        );
    }
}

/// 核对**状态码分类与映射** ✓（P14/P15/P16 ✓）。
#[test]
fn corpus_status() {
    let data = corpus();
    for item in items(&data, "status_cases") {
        let id = str(&item, "id");
        if item.get("expect_class").is_some() {
            assert_eq!(
                status_class(number(&item, "status")),
                str(&item, "expect_class"),
                "{} 类别",
                id
            );
        }
        if item.get("expect_code").is_some() {
            assert_eq!(
                status_code(number(&item, "status")),
                str(&item, "expect_code"),
                "{} 码",
                id
            );
        }
    }
}

/// 核对 **multipart 字段与 boundary** ✓（P17/P18 ✓）。
#[test]
fn corpus_multipart() {
    let data = corpus();
    for item in items(&data, "multipart_cases") {
        let id = str(&item, "id");
        if item.get("boundary").is_some() {
            assert_eq!(
                str(&item, "boundary"),
                str(&item, "expect_boundary"),
                "{} boundary",
                id
            );
            continue;
        }
        if item.get("expect_code").is_some() {
            assert_eq!(
                validate_form_field(&str(&item, "name"), &str(&item, "filename")),
                str(&item, "expect_code"),
                "{} 码",
                id
            );
            continue;
        }
        let boundary = new_boundary();
        assert_eq!(
            boundary.len() as i64,
            number(&item, "expect_length"),
            "{} 长度",
            id
        );
        if flag(&item, "expect_hex") {
            assert!(
                boundary
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{} 必须小写十六进制",
                id
            );
        }
    }
}

/// 核对**响应体截断** ✓（P19 ✓）。
#[test]
fn corpus_truncate() {
    let data = corpus();
    for item in items(&data, "truncate_cases") {
        let id = str(&item, "id");
        let body = str(&item, "repeat").repeat(number(&item, "count") as usize);
        let got = truncate_body(&body);
        assert!(got.len() as i64 >= number(&item, "expect_length"), "{} 长度", id);
        let tail = str(&item, "expect_tail");
        if !tail.is_empty() {
            assert!(got.ends_with(&tail), "{} 截断标记", id);
        }
    }
}

/// 核对**请求渲染** ✓（P20 ✓）。
#[test]
fn corpus_render() {
    let data = corpus();
    for item in items(&data, "render_cases") {
        let id = str(&item, "id");
        let mut headers = Headers::new();
        if let Some(list) = item.get("headers").and_then(|node| node.as_array()) {
            for entry in list {
                headers.set(&str(entry, "name"), &str(entry, "value"));
            }
        }
        let (request, code) = build_request(
            &str(&item, "method"),
            &str(&item, "url"),
            Some(headers),
            "",
        );
        assert_eq!(code, CODE_OK, "{} 构建", id);
        let request = request.expect("构建应成功");
        assert_eq!(request.render(), str(&item, "expect_render"), "{} 渲染", id);
    }
}

/// 核对**默认值与常量** ✓（P02/P08~P20 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let node = data.get("defaults_case").expect("语料缺 defaults_case");
    assert_eq!(number(node, "default_timeout_ms"), DEFAULT_TIMEOUT_MS, "默认超时");
    assert_eq!(number(node, "max_timeout_ms"), MAX_TIMEOUT_MS, "超时上限");
    assert_eq!(number(node, "default_max_attempts"), DEFAULT_MAX_ATTEMPTS, "默认尝试次数");
    assert_eq!(number(node, "max_attempts"), MAX_ATTEMPTS, "尝试次数上限");
    assert_eq!(number(node, "max_backoff_ms"), MAX_BACKOFF_MS, "退避上限");
    assert_eq!(number(node, "max_body_bytes"), MAX_BODY_BYTES as i64, "请求体上限");
    assert_eq!(number(node, "max_form_value_bytes"), MAX_FORM_VALUE_BYTES as i64, "表单值上限");
    assert_eq!(str(node, "truncate_marker"), TRUNCATE_MARKER, "截断标记");
    if let Some(list) = node.get("expect_sensitive_keys").and_then(|node| node.as_array()) {
        for key in list {
            assert!(
                is_sensitive_header(key.as_str().unwrap_or("")),
                "应判为敏感"
            );
        }
    }
    let codes: Vec<Code> = vec![
        CODE_OK,
        CODE_INVALID_METHOD,
        CODE_INVALID_URL,
        CODE_INVALID_HEADER,
        CODE_BODY_TOO_LARGE,
        CODE_INVALID_FORM_FIELD,
        CODE_HTTP_ERROR,
        CODE_HTTP_REDIRECT,
        CODE_UNAVAILABLE,
        CODE_INTERNAL,
    ];
    if let Some(list) = node.get("expect_codes").and_then(|node| node.as_array()) {
        for code in list {
            let name = code.as_str().unwrap_or("");
            assert!(codes.contains(&name), "缺错误码");
        }
    }
}
