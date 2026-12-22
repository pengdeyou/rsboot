//! 多租户语料对照 ✓（N01~N20 + R01~R03 ✓）。
//!
//! 与 Go / Java / PHP / Python 跑**同一份语料** ✓。

use rsboot_tenant::provider::{ContextStack, DataSourceRegistry, Router};
use rsboot_tenant::{
    apply_scope, build_scope_condition, datasource_cache_key, datasource_exist_key, is_in_dept_tree,
    isolate, parse_custom_values, resolve_tenant, validate_tenant_id, Scope, ScopeType,
};
use serde_json::Value;

const CORPUS_PATH: &str = "testdata/tenant_corpus/tenant_corpus.json";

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

/// 取字符串数组字段 ✓。
fn str_list(item: &Value, key: &str) -> Vec<String> {
    item.get(key)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .map(|v| v.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// 假注册表 ✓。
struct FakeRegistry {
    has: bool,
}

impl DataSourceRegistry for FakeRegistry {
    fn has(&self, _tenant_id: &str) -> bool {
        self.has
    }

    fn load(&self, tenant_id: &str) -> Option<String> {
        if self.has {
            Some(tenant_id.to_string())
        } else {
            None
        }
    }
}

/// 逐条核对**租户来源优先级** ✓（N02 ✓）。
#[test]
fn corpus_resolve() {
    for item in corpus()["resolve_cases"].as_array().expect("resolve_cases") {
        let got = resolve_tenant(
            &str(item, "explicit"),
            &str(item, "header"),
            &str(item, "query"),
            &str(item, "claim"),
        );
        assert_eq!(got, str(item, "expect_tenant"), "{} 租户", str(item, "id"));
    }
}

/// 逐条核对**租户 ID 校验** ✓（N03 ✓）。
#[test]
fn corpus_valid() {
    for item in corpus()["valid_cases"].as_array().expect("valid_cases") {
        assert_eq!(
            validate_tenant_id(&str(item, "tenant_id")),
            flag(item, "expect_valid"),
            "{} 合法性",
            str(item, "id")
        );
    }
}

/// 逐条核对**租户隔离** ✓（N04/N06/N16/N20 ✓）。
#[test]
fn corpus_isolate() {
    for item in corpus()["isolate_cases"].as_array().expect("isolate_cases") {
        let excluded = str_list(item, "excluded");
        let refs: Vec<&str> = excluded.iter().map(|s| s.as_str()).collect();
        let got = isolate(
            &str(item, "sql"),
            &str(item, "tenant_id"),
            &str(item, "column"),
            &refs,
            flag(item, "ignore"),
        );
        assert_eq!(got, str(item, "expect_sql"), "{} 隔离", str(item, "id"));
    }
}

/// 逐条核对**数据范围** ✓（N07/N08 ✓）。
#[test]
fn corpus_scope() {
    for item in corpus()["scope_cases"].as_array().expect("scope_cases") {
        let scope = Scope::new(
            &str(item, "column"),
            ScopeType::from_value(item["scope_type"].as_i64().unwrap_or(1)),
            &str(item, "scope_value"),
        );
        let dept_ids = str_list(item, "dept_ids");
        let refs: Vec<&str> = dept_ids.iter().map(|s| s.as_str()).collect();
        let got = build_scope_condition(Some(&scope), &str(item, "user_id"), &refs);
        assert_eq!(
            got,
            str(item, "expect_condition"),
            "{} 范围条件",
            str(item, "id")
        );
        let code = str(item, "scope_code");
        if !code.is_empty() {
            assert_eq!(
                ScopeType::from_code(&code),
                ScopeType::from_value(item["scope_type"].as_i64().unwrap_or(1)),
                "{} 码串反查",
                str(item, "id")
            );
        }
    }
}

/// 逐条核对**自定义范围** ✓（N11 ✓）。
#[test]
fn corpus_custom() {
    for item in corpus()["custom_cases"].as_array().expect("custom_cases") {
        let got = parse_custom_values(&str(item, "scope_value"));
        let want = str_list(item, "expect_values");
        assert_eq!(got, want, "{}", str(item, "id"));
    }
}

/// 逐条核对**部门树** ✓（N10 ✓）。
#[test]
fn corpus_dept() {
    for item in corpus()["dept_cases"].as_array().expect("dept_cases") {
        assert_eq!(
            is_in_dept_tree(&str(item, "ancestors"), &str(item, "dept_id")),
            flag(item, "expect_in_child"),
            "{} 子树",
            str(item, "id")
        );
    }
}

/// 逐条核对**数据源路由** ✓（N12/R01/R03 ✓）。
#[test]
fn corpus_route() {
    for item in corpus()["route_cases"].as_array().expect("route_cases") {
        let tenant_id = str(item, "tenant_id");
        let has = flag(item, "has_datasource");
        let mut router = Router::new(Some(Box::new(FakeRegistry { has })));
        assert_eq!(
            router.route(&tenant_id),
            str(item, "expect_route"),
            "{} 路由",
            str(item, "id")
        );
        router.route(&tenant_id);
        assert_eq!(
            router.load_count(&tenant_id),
            item["expect_load_count"].as_u64().unwrap_or(0) as usize,
            "{} 加载次数",
            str(item, "id")
        );
        if let Some(expected) = item.get("expect_existence_query_count").and_then(|v| v.as_u64()) {
            assert_eq!(
                router.existence_query_count(&tenant_id),
                expected as usize,
                "{} 存在性查询次数",
                str(item, "id")
            );
        }
    }
}

/// 逐条核对**数据源缓存键** ✓（R02 ✓）。
#[test]
fn corpus_key() {
    for item in corpus()["key_cases"].as_array().expect("key_cases") {
        let tenant_id = str(item, "tenant_id");
        let got = if str(item, "id").contains("exist") {
            datasource_exist_key(&tenant_id)
        } else {
            datasource_cache_key(&tenant_id)
        };
        assert_eq!(got, str(item, "expect_key"), "{} 缓存键", str(item, "id"));
    }
}

/// 逐条核对**租户切换** ✓（N13 ✓）。
#[test]
fn corpus_switch() {
    for item in corpus()["switch_cases"].as_array().expect("switch_cases") {
        let mut stack = ContextStack::new("t1");
        let mut got_code = "OK";
        for action in str_list(item, "actions") {
            if let Some(tenant) = action.strip_prefix("switch:") {
                let code = stack.switch_to(tenant);
                if code != "OK" {
                    got_code = code;
                }
            } else if action == "pop" {
                stack.pop();
            }
        }
        assert_eq!(
            stack.current(),
            str(item, "expect_current"),
            "{} 当前租户",
            str(item, "id")
        );
        if let Some(expected) = item.get("expect_code").and_then(|v| v.as_str()) {
            assert_eq!(got_code, expected, "{} 错误码", str(item, "id"));
        }
    }
}

/// 逐条核对**租户与范围叠加** ✓（N17 ✓）。
#[test]
fn corpus_combined() {
    for item in corpus()["combined_cases"]
        .as_array()
        .expect("combined_cases")
    {
        let scope = Scope::new(
            &str(item, "scope_column"),
            ScopeType::from_value(item["scope_type"].as_i64().unwrap_or(1)),
            "",
        );
        let excluded = str_list(item, "excluded");
        let refs: Vec<&str> = excluded.iter().map(|s| s.as_str()).collect();
        let sql = isolate(
            &str(item, "sql"),
            &str(item, "tenant_id"),
            &str(item, "column"),
            &refs,
            false,
        );
        let dept_ids = str_list(item, "dept_ids");
        let dept_refs: Vec<&str> = dept_ids.iter().map(|s| s.as_str()).collect();
        let got = apply_scope(&sql, Some(&scope), "u1", &dept_refs);
        assert_eq!(got, str(item, "expect_sql"), "{} 叠加", str(item, "id"));
    }
}

/// 逐条核对**上下文传递** ✓（N14 ✓）。
#[test]
fn corpus_context() {
    for item in corpus()["context_cases"].as_array().expect("context_cases") {
        let store = rsboot_tenant::ContextStore::new();
        store.set(rsboot_tenant::ContextSnapshot {
            tenant_id: str(item, "parent_tenant"),
            ..Default::default()
        });
        if flag(item, "clear_before_child") {
            // **线程池复用时必须显式清理** ✓（N14 ✓ —— 否则脏租户泄漏 ✓）
            store.clear();
        }
        let child_set = str(item, "child_set");
        if !child_set.is_empty() {
            store.set(rsboot_tenant::ContextSnapshot {
                tenant_id: child_set,
                ..Default::default()
            });
        }
        let got = match store.current() {
            Some(snapshot) => snapshot.tenant_id,
            None => String::new(),
        };
        assert_eq!(
            got,
            str(item, "expect_child_tenant"),
            "{} 子线程租户",
            str(item, "id")
        );
    }
}

/// 核对**默认值与接口** ✓（N01/N02/N07/N08/N09/N18/N19 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let def = &data["defaults_case"];
    assert_eq!(rsboot_tenant::DEFAULT_TENANT, def["default_tenant"].as_str().unwrap());
    assert_eq!(
        rsboot_tenant::DEFAULT_TENANT_COLUMN,
        def["tenant_column"].as_str().unwrap()
    );
    assert_eq!(
        rsboot_tenant::DEFAULT_SCOPE_COLUMN,
        def["scope_column"].as_str().unwrap()
    );
    assert_eq!(rsboot_tenant::TENANT_HEADER, def["tenant_header"].as_str().unwrap());
    assert_eq!(rsboot_tenant::TENANT_QUERY, def["tenant_query"].as_str().unwrap());
    assert_eq!(rsboot_tenant::MASTER_ROUTE, def["master_route"].as_str().unwrap());
    if let Some(types) = def["expect_scope_types"].as_object() {
        for (code, value) in types {
            assert_eq!(
                ScopeType::from_code(code).value(),
                value.as_i64().unwrap(),
                "{code}"
            );
        }
    }
}

/// 核对**统一错误码集合** ✓（N18 ✓）。
#[test]
fn corpus_code_set() {
    let data = corpus();
    let expect: Vec<&str> = data["code_set_case"]["expect_codes"]
        .as_array()
        .expect("expect_codes")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(expect.len(), rsboot_tenant::CODES.len());
    for code in expect {
        assert!(rsboot_tenant::CODES.contains(&code), "错误码集合缺 {code}");
    }
}
