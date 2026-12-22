//! **CONTEXT 语料对照** ✓（E01~E20 ✓）。

use rsboot_context::{
    is_sensitive_key, normalize_key, normalize_value, Code, Context, MAX_KEY_LENGTH, MAX_VALUE_LENGTH,
    MASK_PLACEHOLDER, RENDER_ASSIGN, RENDER_SEPARATOR, CODE_INTERNAL, CODE_INVALID_KEY, CODE_KEY_TOO_LONG,
    CODE_OK,
};
use serde_json::Value;
use std::fs;

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = fs::read_to_string("testdata/context_corpus/context_corpus.json")
        .expect("读不到语料 context_corpus.json");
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
    item.get(key)
        .and_then(|node| node.as_str())
        .unwrap_or("")
        .to_string()
}

/// 取布尔 ✓。
fn flag(item: &Value, key: &str) -> bool {
    item.get(key).and_then(|node| node.as_bool()).unwrap_or(false)
}

/// 取数字 ✓。
fn number(item: &Value, key: &str) -> i64 {
    item.get(key).and_then(|node| node.as_i64()).unwrap_or(0)
}

/// 取键值列表 ✓。
fn entries(item: &Value, key: &str) -> Vec<(String, String)> {
    item.get(key)
        .and_then(|node| node.as_array())
        .map(|list| {
            list.iter()
                .map(|entry| (str(entry, "key"), str(entry, "value")))
                .collect()
        })
        .unwrap_or_default()
}

/// 造**预填**上下文 ✓。
fn filled(item: &Value) -> Context {
    let mut context = Context::new();
    for (key, value) in entries(item, "entries") {
        context.set(&key, &value);
    }
    context
}

/// 取语料里的**值** ✓ —— 支持重复字符构造 ✓。
fn value_of(item: &Value) -> String {
    if item.get("value").is_some() {
        return str(item, "value");
    }
    str(item, "repeat_char").repeat(number(item, "repeat_count").max(0) as usize)
}

/// 核对**键规范** ✓（E02/E18 ✓）。
#[test]
fn corpus_key() {
    let data = corpus();
    for item in items(&data, "key_cases") {
        let id = str(&item, "id");
        let (key, code) = normalize_key(&str(&item, "key"));
        assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
        if item.get("expect_key").is_some() {
            assert_eq!(key, str(&item, "expect_key"), "{} 键", id);
        }
    }
}

/// 核对**值规范** ✓（E03 ✓）。
#[test]
fn corpus_value() {
    let data = corpus();
    for item in items(&data, "value_cases") {
        let id = str(&item, "id");
        let mut context = Context::new();
        assert_eq!(
            context.set(&str(&item, "key"), &value_of(&item)),
            str(&item, "expect_code"),
            "{} 码",
            id
        );
        let got = context.get(&str(&item, "key"));
        if item.get("expect_value").is_some() {
            assert_eq!(got, str(&item, "expect_value"), "{} 值", id);
        }
        if item.get("expect_value_length").is_some() {
            assert_eq!(
                got.len() as i64,
                number(&item, "expect_value_length"),
                "{} 值长度",
                id
            );
        }
    }
}

/// 核对**取值与类型转换** ✓（E05/E06/E07/E08/E17 ✓）。
#[test]
fn corpus_get() {
    let data = corpus();
    for item in items(&data, "get_cases") {
        let id = str(&item, "id");
        let context = filled(&item);
        match str(&item, "kind").as_str() {
            "int" => {
                // 注 ✓：int 用例的默认值与期望值在语料里是**字符串** ✓
                let fallback = str(&item, "default_value").parse::<i64>().unwrap_or(0);
                let want = str(&item, "expect_value").parse::<i64>().unwrap_or(0);
                assert_eq!(context.get_int(&str(&item, "key"), fallback), want, "{} int", id);
            }
            "bool" => {
                let fallback = str(&item, "default_value") == "true";
                let got = context.get_bool(&str(&item, "key"), fallback);
                assert_eq!(
                    got,
                    str(&item, "expect_value") == "true",
                    "{} bool",
                    id
                );
            }
            _ => {
                if item.get("default_value").is_some() {
                    assert_eq!(
                        context.get_or(&str(&item, "key"), &str(&item, "default_value")),
                        str(&item, "expect_value"),
                        "{} 默认值",
                        id
                    );
                } else if item.get("expect_value").is_some() {
                    assert_eq!(
                        context.get(&str(&item, "key")),
                        str(&item, "expect_value"),
                        "{} 值",
                        id
                    );
                }
            }
        }
        if item.get("expect_account").is_some() {
            assert_eq!(
                context.account_id(),
                str(&item, "expect_account"),
                "{} 账户",
                id
            );
        }
        if item.get("expect_tenant").is_some() {
            assert_eq!(
                context.tenant_id(),
                str(&item, "expect_tenant"),
                "{} 租户",
                id
            );
        }
    }
}

/// 核对**写删清** ✓（E09/E10/E11 ✓）。
#[test]
fn corpus_op() {
    let data = corpus();
    for item in items(&data, "op_cases") {
        let id = str(&item, "id");
        let mut context = filled(&item);
        if id.starts_with("e09_") {
            assert_eq!(
                context.set(&str(&item, "key"), &str(&item, "value")),
                str(&item, "expect_code"),
                "{} 写码",
                id
            );
            if item.get("expect_value").is_some() {
                assert_eq!(
                    context.get(&str(&item, "key")),
                    str(&item, "expect_value"),
                    "{} 值",
                    id
                );
            }
        } else if id.starts_with("e10_") {
            assert_eq!(
                context.remove(&str(&item, "key")),
                str(&item, "expect_code"),
                "{} 删码",
                id
            );
            if item.get("expect_value").is_some() {
                assert_eq!(
                    context.get(&str(&item, "key")),
                    str(&item, "expect_value"),
                    "{} 删后值",
                    id
                );
            }
        } else {
            assert_eq!(context.clear(), str(&item, "expect_code"), "{} 清码", id);
            if item.get("expect_value").is_some() {
                assert_eq!(
                    context.get("a"),
                    str(&item, "expect_value"),
                    "{} 清后值",
                    id
                );
            }
        }
    }
}

/// 核对**快照 / 恢复 / 子作用域** ✓（E12/E13/E16 ✓）。
#[test]
fn corpus_snapshot() {
    let data = corpus();
    for item in items(&data, "snapshot_cases") {
        let id = str(&item, "id");
        let mut context = filled(&item);
        if id.starts_with("e12_") {
            let snapshot = context.snapshot();
            context.set(&str(&item, "mutate_key"), &str(&item, "mutate_value"));
            let found = snapshot
                .iter()
                .find(|(key, _)| key == &str(&item, "mutate_key"))
                .map(|(_, value)| value.clone())
                .unwrap_or_default();
            assert_eq!(found, str(&item, "expect_snapshot_value"), "{} 快照", id);
        } else if id.starts_with("e13_") {
            context.restore(&entries(&item, "snapshot_entries"));
            assert_eq!(context.render(), str(&item, "expect_render"), "{} 恢复", id);
        } else {
            let mut scope = context.scope();
            if item.get("expect_scope_value").is_some() {
                assert_eq!(
                    scope.get(&str(&item, "scope_key")),
                    str(&item, "expect_scope_value"),
                    "{} 子作用域继承",
                    id
                );
            }
            if item.get("scope_value").is_some() {
                scope.set(&str(&item, "scope_key"), &str(&item, "scope_value"));
            }
            if item.get("expect_parent_value").is_some() {
                assert_eq!(
                    context.get(&str(&item, "scope_key")),
                    str(&item, "expect_parent_value"),
                    "{} 父作用域",
                    id
                );
            }
        }
    }
}

/// 核对**跨线程包装** ✓（E14/E15 ✓）。
#[test]
fn corpus_wrap() {
    let data = corpus();
    for item in items(&data, "wrap_cases") {
        let id = str(&item, "id");
        let mut context = filled(&item);
        let body_error = flag(&item, "body_error");
        let body_key = str(&item, "body_key");
        let body_value = str(&item, "body_value");
        let mut observed = String::new();
        let mut thrown = false;
        {
            let wrapped = context.wrap(|ctx: &mut Context| {
                observed = ctx.get(&body_key);
                if !body_key.is_empty() && !body_value.is_empty() {
                    ctx.set(&body_key, &body_value);
                }
                if body_error {
                    panic!("boom");
                }
            });
            // **快照在构造时捕获** ✓（E14 ✓）
            if let Some(mutation) = item.get("mutate_after_capture") {
                context.set(&str(mutation, "key"), &str(mutation, "value"));
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                wrapped.run(&mut context);
            }));
            thrown = result.is_err();
        }
        if body_error {
            assert!(thrown, "{} 异常应向上抛", id);
        }
        if item.get("expect_body_value").is_some() {
            assert_eq!(observed, str(&item, "expect_body_value"), "{} 主体取值", id);
        }
        if item.get("expect_after_value").is_some() {
            assert_eq!(
                context.get(&body_key),
                str(&item, "expect_after_value"),
                "{} 事后取值",
                id
            );
        }
    }
}

/// 核对**渲染与脱敏** ✓（E19/E20 ✓）。
#[test]
fn corpus_render() {
    let data = corpus();
    for item in items(&data, "render_cases") {
        let id = str(&item, "id");
        let context = filled(&item);
        assert_eq!(context.render(), str(&item, "expect_render"), "{} 渲染", id);
    }
}

/// 核对**请求 ID** ✓（E04 ✓）。
#[test]
fn corpus_request_id() {
    let data = corpus();
    for item in items(&data, "request_id_cases") {
        let id = str(&item, "id");
        let mut context = Context::new();
        if !str(&item, "request_id").is_empty() {
            context.set_request_id(&str(&item, "request_id"));
            assert_eq!(
                context.request_id(),
                str(&item, "request_id"),
                "{} 请求 ID",
                id
            );
            continue;
        }
        let first = context.request_id();
        if item.get("expect_length").is_some() {
            assert_eq!(first.len() as i64, number(&item, "expect_length"), "{} 长度", id);
        }
        if flag(&item, "expect_hex") {
            assert!(
                first.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{} 必须小写十六进制：{}",
                id,
                first
            );
        }
        if item.get("expect_unique_count").is_some() {
            let mut seen = vec![first];
            for _ in 1..number(&item, "expect_unique_count") {
                let value = Context::new().request_id();
                assert!(!seen.contains(&value), "{} 请求 ID 应互不相同", id);
                seen.push(value);
            }
        }
    }
}

/// 核对**默认值与常量** ✓（E02/E03/E18/E20 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let node = data.get("defaults_case").expect("语料缺 defaults_case");
    assert_eq!(number(node, "max_key_length"), MAX_KEY_LENGTH as i64, "键长度上限");
    assert_eq!(number(node, "max_value_length"), MAX_VALUE_LENGTH as i64, "值长度上限");
    assert_eq!(str(node, "mask_placeholder"), MASK_PLACEHOLDER, "打码占位");
    assert_eq!(str(node, "render_separator"), RENDER_SEPARATOR, "渲染分隔符");
    assert_eq!(str(node, "render_assign"), RENDER_ASSIGN, "渲染赋值符");
    let codes: Vec<Code> = vec![CODE_OK, CODE_INVALID_KEY, CODE_KEY_TOO_LONG, CODE_INTERNAL];
    for code in node
        .get("expect_codes")
        .and_then(|node| node.as_array())
        .cloned()
        .unwrap_or_default()
    {
        let name = code.as_str().unwrap_or("");
        assert!(codes.contains(&name), "缺错误码");
    }
    for key in node
        .get("expect_sensitive_keys")
        .and_then(|node| node.as_array())
        .cloned()
        .unwrap_or_default()
    {
        assert!(is_sensitive_key(key.as_str().unwrap_or("")), "应判为敏感");
    }
    // **值规范化** ✓ —— 直接核对截断口径 ✓（E03 ✓）
    let long = "v".repeat(MAX_VALUE_LENGTH + 10);
    assert_eq!(normalize_value(&long).len(), MAX_VALUE_LENGTH);
}
