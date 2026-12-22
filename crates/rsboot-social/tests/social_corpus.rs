//! **SOCIAL 语料对照** ✓（J01~J20 ✓）。

use rsboot_social::{
    authorize_url, is_sensitive_key, is_token_expired, map_oauth_error, map_profile, new_state,
    parse_token_response, pkce_challenge, refresh_request_form, render_params, revoke_request_form,
    token_request_form, Code, SocialConfig, StateStore, CODE_INTERNAL, CODE_INVALID_CLIENT,
    CODE_INVALID_CLIENT_ID, CODE_INVALID_CODE, CODE_INVALID_CODE_VERIFIER, CODE_INVALID_GRANT,
    CODE_INVALID_REDIRECT_URI, CODE_INVALID_STATE, CODE_INVALID_TOKEN_RESPONSE,
    CODE_INVALID_USER_RESPONSE, CODE_OAUTH_ERROR, CODE_OK, CODE_REDIRECT_URI_NOT_ALLOWED,
    CODE_SCOPE_NOT_ALLOWED, CODE_STATE_EXPIRED, CODE_UNAUTHORIZED_CLIENT,
    CODE_UNSUPPORTED_GRANT_TYPE, CODE_UNSUPPORTED_RESPONSE_TYPE, PKCE_VERIFIER_MAX_LENGTH,
    PKCE_VERIFIER_MIN_LENGTH, SENSITIVE_KEYS, STATE_LENGTH, STATE_TTL_SECONDS,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = fs::read_to_string("testdata/social_corpus/social_corpus.json")
        .expect("读不到语料 social_corpus.json");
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

/// 按语料造**授权配置** ✓。
fn config(item: &Value) -> SocialConfig {
    let mut config = SocialConfig {
        provider: str(item, "provider"),
        client_id: str(item, "client_id"),
        client_secret: str(item, "client_secret"),
        redirect_uri: str(item, "redirect_uri"),
        response_type: str(item, "response_type"),
        authorize_endpoint: String::new(),
        allowed_redirect_uris: Vec::new(),
        allowed_scopes: Vec::new(),
    };
    if let Some(list) = item.get("allowed_redirect_uris").and_then(|node| node.as_array()) {
        for value in list {
            config
                .allowed_redirect_uris
                .push(value.as_str().unwrap_or("").to_string());
        }
    }
    if let Some(list) = item.get("allowed_scopes").and_then(|node| node.as_array()) {
        for value in list {
            config.allowed_scopes.push(value.as_str().unwrap_or("").to_string());
        }
    }
    config
}

/// 核对**授权 URL** ✓（J01/J02/J05/J06/J20 ✓）。
#[test]
fn corpus_authorize() {
    let data = corpus();
    for item in items(&data, "authorize_cases") {
        let id = str(&item, "id");
        let state = if flag(&item, "generate_state") {
            new_state()
        } else {
            str(&item, "state")
        };
        let (url, code) = authorize_url(&config(&item), &str(&item, "scope"), &state);
        assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
        if code != CODE_OK {
            continue;
        }
        if item.get("expect_url").is_some() {
            assert_eq!(url, str(&item, "expect_url"), "{} URL", id);
        }
        if item.get("expect_state_length").is_some() {
            assert_eq!(state.len() as i64, number(&item, "expect_state_length"), "{} state 长度", id);
            assert!(
                state.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{} state 必须小写十六进制",
                id
            );
        }
    }
}

/// 核对 **state 校验** ✓（J03/J04/J18 ✓）。
#[test]
fn corpus_state() {
    let data = corpus();
    for item in items(&data, "state_cases") {
        let id = str(&item, "id");
        let mut store = StateStore::new(600);
        match str(&item, "action").as_str() {
            "verify_missing" => {
                assert_eq!(store.verify("nope"), str(&item, "expect_code"), "{} 码", id);
            }
            "verify_ok" => {
                store.put("st");
                assert_eq!(store.verify("st"), str(&item, "expect_code"), "{} 码", id);
            }
            "verify_twice" => {
                store.put("st");
                store.verify("st");
                assert_eq!(store.verify("st"), str(&item, "expect_code"), "{} 码", id);
            }
            "verify_expired" => {
                let mut expired = StateStore::new(-1);
                expired.put("st");
                assert_eq!(expired.verify("st"), str(&item, "expect_code"), "{} 码", id);
            }
            "consume_once" => {
                store.put("st");
                assert_eq!(store.verify("st"), str(&item, "expect_code"), "{} 码", id);
                assert_eq!(
                    store.verify("st"),
                    str(&item, "expect_second_code"),
                    "{} 二次码",
                    id
                );
            }
            _ => {}
        }
    }
}

/// 核对 **token 表单 / 解析 / 映射** ✓（J07~J15 ✓）。
#[test]
fn corpus_token() {
    let data = corpus();
    for item in items(&data, "token_cases") {
        let id = str(&item, "id");
        let action = str(&item, "action");
        let cfg = config(&item);
        if action == "parse_token" {
            let mut raw: BTreeMap<String, String> = BTreeMap::new();
            if let Some(object) = item.get("token_json").and_then(|node| node.as_object()) {
                for (key, value) in object {
                    let text = match value {
                        serde_json::Value::Number(number) => number.to_string(),
                        serde_json::Value::String(text) => text.clone(),
                        other => other.to_string(),
                    };
                    raw.insert(key.clone(), text);
                }
            }
            let (token, code) = parse_token_response(&raw);
            if item.get("expect_code").is_some() {
                assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
                continue;
            }
            let token = token.expect("应解析出令牌");
            assert_eq!(token.access_token, str(&item, "expect_access_token"), "{} access_token", id);
            assert_eq!(token.token_type, str(&item, "expect_token_type"), "{} token_type", id);
            assert_eq!(token.expires_in, number(&item, "expect_expires_in"), "{} expires_in", id);
            assert_eq!(
                token.refresh_token,
                str(&item, "expect_refresh_token"),
                "{} refresh_token",
                id
            );
            continue;
        }
        if action == "map_error" {
            assert_eq!(
                map_oauth_error(&str(&item, "error")),
                str(&item, "expect_code"),
                "{} 码",
                id
            );
            continue;
        }
        if action == "is_expired" {
            assert_eq!(
                is_token_expired(number(&item, "expires_in"), number(&item, "elapsed")),
                flag(&item, "expect_expired"),
                "{} 过期",
                id
            );
            continue;
        }
        if action == "pkce_challenge" {
            let (challenge, code) = pkce_challenge(&str(&item, "code_verifier"));
            assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
            if item.get("expect_challenge_length").is_some() {
                assert_eq!(
                    challenge.len() as i64,
                    number(&item, "expect_challenge_length"),
                    "{} challenge 长度",
                    id
                );
            }
            continue;
        }
        if item.get("refresh_token").is_some() {
            let (form, code) = refresh_request_form(&cfg, &str(&item, "refresh_token"));
            assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
            if code == CODE_OK {
                assert_form(&id, &form.expect("表单应存在"), &item);
            }
            continue;
        }
        if item.get("token").is_some() {
            let (form, code) = revoke_request_form(&cfg, &str(&item, "token"));
            assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
            if code == CODE_OK {
                assert_form(&id, &form.expect("表单应存在"), &item);
            }
            continue;
        }
        if item.get("code_verifier").is_some() {
            let (_, code) = pkce_challenge(&str(&item, "code_verifier"));
            assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
            continue;
        }
        if item.get("code").is_some() {
            let (form, code) = token_request_form(&cfg, &str(&item, "code"));
            assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
            if code == CODE_OK {
                assert_form(&id, &form.expect("表单应存在"), &item);
            }
        }
    }
}

/// 核对**表单项** ✓（J07/J11/J12 ✓ —— 顺序固定 ✓）。
fn assert_form(id: &str, form: &[String], item: &Value) {
    let expected = item
        .get("expect_form")
        .and_then(|node| node.as_array())
        .cloned()
        .unwrap_or_default();
    if expected.is_empty() {
        return;
    }
    assert_eq!(form.len(), expected.len(), "{} 表单项数", id);
    for (index, value) in expected.iter().enumerate() {
        assert_eq!(form[index], value.as_str().unwrap_or(""), "{} 第 {} 项", id, index);
    }
}

/// 核对**用户信息映射与脱敏** ✓（J14~J16 ✓）。
#[test]
fn corpus_profile() {
    let data = corpus();
    for item in items(&data, "profile_cases") {
        let id = str(&item, "id");
        if let Some(object) = item.get("user_json").and_then(|node| node.as_object()) {
            let mut raw: BTreeMap<String, String> = BTreeMap::new();
            for (key, value) in object {
                let text = match value {
                    serde_json::Value::Number(number) => number.to_string(),
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                raw.insert(key.clone(), text);
            }
            let (profile, code) = map_profile(&str(&item, "provider"), &raw);
            if item.get("expect_code").is_some() {
                assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
                continue;
            }
            let profile = profile.expect("应映射出资料");
            assert_eq!(profile.provider, str(&item, "expect_provider"), "{} provider", id);
            assert_eq!(profile.user_id, str(&item, "expect_user_id"), "{} user_id", id);
            assert_eq!(profile.nickname, str(&item, "expect_nickname"), "{} nickname", id);
            assert_eq!(profile.email, str(&item, "expect_email"), "{} email", id);
            assert_eq!(profile.avatar, str(&item, "expect_avatar"), "{} avatar", id);
            continue;
        }
        let mut params: BTreeMap<String, String> = BTreeMap::new();
        if let Some(object) = item.get("params").and_then(|node| node.as_object()) {
            for (key, value) in object {
                params.insert(key.clone(), value.as_str().unwrap_or("").to_string());
            }
        }
        assert_eq!(
            render_params(&params),
            str(&item, "expect_render"),
            "{} 渲染",
            id
        );
    }
}

/// 核对**默认值与常量** ✓（J01/J02/J04/J06/J13/J16/J19 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let node = data.get("defaults_case").expect("语料缺 defaults_case");
    assert_eq!(number(node, "state_length"), STATE_LENGTH as i64, "state 长度");
    assert_eq!(number(node, "state_ttl_seconds"), STATE_TTL_SECONDS, "state TTL");
    assert_eq!(
        number(node, "pkce_verifier_min_length"),
        PKCE_VERIFIER_MIN_LENGTH as i64,
        "PKCE 下限"
    );
    assert_eq!(
        number(node, "pkce_verifier_max_length"),
        PKCE_VERIFIER_MAX_LENGTH as i64,
        "PKCE 上限"
    );
    if let Some(list) = node.get("sensitive_keys").and_then(|node| node.as_array()) {
        for key in list {
            assert!(is_sensitive_key(key.as_str().unwrap_or("")), "应判为敏感");
        }
    }
    let codes: Vec<Code> = vec![
        CODE_OK,
        CODE_INVALID_CLIENT_ID,
        CODE_INVALID_REDIRECT_URI,
        CODE_REDIRECT_URI_NOT_ALLOWED,
        CODE_SCOPE_NOT_ALLOWED,
        CODE_UNSUPPORTED_RESPONSE_TYPE,
        CODE_INVALID_STATE,
        CODE_STATE_EXPIRED,
        CODE_INVALID_CODE,
        CODE_INVALID_TOKEN_RESPONSE,
        CODE_INVALID_GRANT,
        CODE_INVALID_CLIENT,
        CODE_UNAUTHORIZED_CLIENT,
        CODE_UNSUPPORTED_GRANT_TYPE,
        CODE_OAUTH_ERROR,
        CODE_INVALID_CODE_VERIFIER,
        CODE_INVALID_USER_RESPONSE,
        CODE_INTERNAL,
    ];
    if let Some(list) = node.get("expect_codes").and_then(|node| node.as_array()) {
        for code in list {
            assert!(codes.contains(&code.as_str().unwrap_or("")), "缺错误码");
        }
    }
}
