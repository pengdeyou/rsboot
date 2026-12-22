//! **I18N 语料对照** ✓（U01~U20 ✓）。

use rsboot_i18n::{
    accept_language_resolver, chain_resolver, cookie_resolver, header_resolver, query_resolver,
    Bundle, Locale, MessageSource, Messages, Request, Scope, Value, CODE_INTERNAL,
    CODE_INVALID_LOCALE, CODE_INVALID_PLACEHOLDER, CODE_MESSAGE_NOT_FOUND, CODE_OK,
    CODE_SOURCE_UNAVAILABLE, CODE_UNSUPPORTED_LOCALE, DEFAULT_COOKIE_NAME, DEFAULT_HEADER_NAME,
    DEFAULT_QUERY_PARAM, MISSING_PREFIX, MISSING_SUFFIX,
};
use serde_json::Value as Json;
use std::collections::HashMap;
use std::fs;

/// 读语料 ✓。
fn corpus() -> Json {
    let raw = fs::read_to_string("testdata/i18n_corpus/i18n_corpus.json")
        .expect("读不到语料 i18n_corpus.json");
    serde_json::from_str(&raw).expect("语料不是合法 JSON")
}

/// 取段落 ✓。
fn items(data: &Json, section: &str) -> Vec<Json> {
    data.get(section)
        .and_then(|node| node.as_array())
        .cloned()
        .unwrap_or_default()
}

/// 取字符串 ✓。
fn str(item: &Json, key: &str) -> String {
    item.get(key).and_then(|node| node.as_str()).unwrap_or("").to_string()
}

/// 取布尔 ✓。
fn flag(item: &Json, key: &str) -> bool {
    item.get(key).and_then(|node| node.as_bool()).unwrap_or(false)
}

/// 取字符串字典 ✓。
fn text_map(item: &Json, key: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Some(node) = item.get(key).and_then(|node| node.as_object()) {
        for (name, value) in node {
            out.insert(name.clone(), value.as_str().unwrap_or("").to_string());
        }
    }
    out
}

/// 取嵌套字典 ✓（`messages` → locale → `{key: value}` ✓）。
fn nested_map(item: &Json, key: &str) -> HashMap<String, HashMap<String, String>> {
    let mut out = HashMap::new();
    if let Some(node) = item.get(key).and_then(|node| node.as_object()) {
        for (locale, values) in node {
            let mut bucket = HashMap::new();
            if let Some(inner) = values.as_object() {
                for (name, value) in inner {
                    bucket.insert(name.clone(), value.as_str().unwrap_or("").to_string());
                }
            }
            out.insert(locale.clone(), bucket);
        }
    }
    out
}

/// 取参数表 ✓（null 保留为 Null ✓）。
fn args_of(item: &Json) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(node) = item.get("args").and_then(|node| node.as_array()) {
        for value in node {
            let converted = if value.is_null() {
                Value::Null
            } else if let Some(flag) = value.as_bool() {
                Value::Bool(flag)
            } else if let Some(number) = value.as_i64() {
                Value::Int(number)
            } else if let Some(number) = value.as_f64() {
                Value::Float(number)
            } else {
                Value::Str(value.as_str().unwrap_or("").to_string())
            };
            out.push(converted);
        }
    }
    out
}

/// 核对 **locale 规范化** ✓（U01/U02 ✓）。
#[test]
fn test_locale() {
    let data = corpus();
    for item in items(&data, "locale_cases") {
        let case_id = str(&item, "id");
        let locale = Locale::parse(&str(&item, "tag"));
        assert_eq!(locale.language, str(&item, "expect_language"), "{} language", case_id);
        assert_eq!(locale.region, str(&item, "expect_region"), "{} region", case_id);
    }
}

/// 核对 **解析器链** ✓（U03~U06/U09 ✓）。
#[test]
fn test_resolver() {
    let data = corpus();
    for item in items(&data, "resolver_cases") {
        let case_id = str(&item, "id");
        let request = Request {
            query: text_map(&item, "query"),
            headers: text_map(&item, "headers"),
            cookies: text_map(&item, "cookies"),
        };
        let resolver = match str(&item, "resolver").as_str() {
            "query" => query_resolver(""),
            "header" => header_resolver(""),
            "cookie" => cookie_resolver(""),
            _ => chain_resolver(vec![query_resolver(""), header_resolver("")]),
        };
        let source = MessageSource::new(Locale::parse(&str(&item, "default_locale")));
        let bundle = Bundle::new(source, Locale::root(), Some(resolver));
        let resolved = bundle.resolve(&request);
        let want = str(&item, "expect_locale");
        if want.is_empty() {
            assert!(resolved.is_empty(), "{} 期望未解析到，实际 {}", case_id, resolved);
        } else {
            assert_eq!(resolved.to_string(), want, "{} locale", case_id);
        }
    }
}

/// 核对 **Accept-Language** ✓（U07/U08 ✓）。
#[test]
fn test_accept_language() {
    let data = corpus();
    for item in items(&data, "accept_language_cases") {
        let case_id = str(&item, "id");
        let mut supported: Vec<Locale> = Vec::new();
        if let Some(node) = item.get("supported").and_then(|node| node.as_array()) {
            for tag in node {
                supported.push(Locale::parse(tag.as_str().unwrap_or("")));
            }
        }
        let mut headers = HashMap::new();
        headers.insert(
            "Accept-Language".to_string(),
            str(&item, "header"),
        );
        let request = Request {
            query: HashMap::new(),
            headers,
            cookies: HashMap::new(),
        };
        let resolved = accept_language_resolver(&supported)(&request);
        let want = str(&item, "expect_locale");
        if want.is_empty() {
            assert!(resolved.is_empty(), "{} 期望未解析到，实际 {}", case_id, resolved);
        } else {
            assert_eq!(resolved.to_string(), want, "{} locale", case_id);
        }
    }
}

/// 核对 **消息渲染与回退** ✓（U10~U14/U16~U18 ✓）。
#[test]
fn test_message() {
    let data = corpus();
    for item in items(&data, "message_cases") {
        let case_id = str(&item, "id");
        let mut source = MessageSource::new(Locale::parse(&str(&item, "default_locale")));
        for (locale, messages) in nested_map(&item, "messages") {
            source.add_all(&Locale::parse(&locale), &messages);
        }
        for (locale, messages) in nested_map(&item, "override") {
            source.add_all(&Locale::parse(&locale), &messages);
        }
        source.use_code_as_default_message(flag(&item, "use_code_as_default"));
        let locale = Locale::parse(&str(&item, "locale"));
        let key = str(&item, "key");
        let got = source.get(&key, &locale, &args_of(&item));
        assert_eq!(got, str(&item, "expect"), "{} 渲染", case_id);
        if let Some(expect) = item.get("expect_has").and_then(|node| node.as_bool()) {
            assert_eq!(source.has(&key, &locale), expect, "{} 存在性", case_id);
        }
    }
}

/// 核对 **请求级绑定** ✓（U15 ✓）。
#[test]
fn test_binding() {
    let data = corpus();
    for item in items(&data, "binding_cases") {
        let case_id = str(&item, "id");
        let mut source = MessageSource::new(Locale::parse("zh_CN"));
        for (locale, messages) in nested_map(&item, "messages") {
            source.add_all(&Locale::parse(&locale), &messages);
        }
        if flag(&item, "bind") {
            Scope::bind(Messages::new(
                source.clone(),
                Locale::parse(&str(&item, "locale")),
            ));
        }
        let got = match Scope::current() {
            Some(messages) => messages.get(&str(&item, "key"), &[]),
            None => String::new(),
        };
        assert_eq!(got, str(&item, "expect_bound"), "{} 绑定值", case_id);
        Scope::clear();
        let after = match Scope::current() {
            Some(messages) => messages.get(&str(&item, "key"), &[]),
            None => String::new(),
        };
        assert_eq!(after, str(&item, "expect_after_clear"), "{} 清理后", case_id);
    }
}

/// 核对 **统一外壳与默认参数** ✓（U03~U06/U12/U19/U20 ✓）。
#[test]
fn test_defaults() {
    assert_eq!(DEFAULT_QUERY_PARAM, "lang");
    assert_eq!(DEFAULT_HEADER_NAME, "X-Locale");
    assert_eq!(DEFAULT_COOKIE_NAME, "lang");
    assert_eq!(MISSING_PREFIX, "??");
    assert_eq!(MISSING_SUFFIX, "??");
    assert_eq!(CODE_OK, "OK");
    assert_eq!(CODE_INVALID_LOCALE, "INVALID_LOCALE");
    assert_eq!(CODE_UNSUPPORTED_LOCALE, "UNSUPPORTED_LOCALE");
    assert_eq!(CODE_MESSAGE_NOT_FOUND, "MESSAGE_NOT_FOUND");
    assert_eq!(CODE_INVALID_PLACEHOLDER, "INVALID_PLACEHOLDER");
    assert_eq!(CODE_SOURCE_UNAVAILABLE, "SOURCE_UNAVAILABLE");
    assert_eq!(CODE_INTERNAL, "INTERNAL");
}
