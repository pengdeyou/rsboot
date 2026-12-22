//! 认证授权语料对照 ✓（A01~A20 ✓）。
//!
//! 与 Go / Java / PHP / Python 跑**同一份语料** ✓ —— 同一输入 → 同一错误码 ✓ 同一前缀判定 ✓ 同一缓存键 ✓。

use rsboot_auth::provider::{MemoryProvider, Options};
use rsboot_auth::{
    authorize, b64url_decode, b64url_encode, claims_of, extract_token, hash_password,
    is_administrator, is_exempt, parse_basic_auth, parse_scheme, sign_jwt, token_cache_key,
    validate_secret, verify_jwt, verify_password, Claims, Principal, TOKEN_TYPE_REFRESH,
};
use serde_json::Value;

const CORPUS_PATH: &str = "testdata/auth_corpus/auth_corpus.json";
const TEST_SECRET: &str = "0123456789abcdef0123456789abcdef0123456789";
const NOW: i64 = 1_700_000_000;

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

/// 取数值字段 ✓。
fn num(item: &Value, key: &str) -> i64 {
    item.get(key).and_then(|v| v.as_i64()).unwrap_or(0)
}

/// 造 provider ✓。
fn provider(now: Option<i64>) -> MemoryProvider {
    let options = Options {
        secret: TEST_SECRET.to_string(),
        issuer: "issuer-1".to_string(),
        audience: "aud-1".to_string(),
        ..Options::default()
    };
    let provider = MemoryProvider::new(options).expect("造 provider 失败");
    if let Some(fixed) = now {
        provider.set_clock(fixed);
    }
    provider
}

/// 造 claim 集合 ✓。
fn claims(token_type: &str, issuer: Option<&str>, audience: Option<&str>, exp: Option<i64>, nbf: Option<i64>) -> Claims {
    let mut out: Claims = vec![
        ("user_id".to_string(), "u1".to_string()),
        ("tenant_id".to_string(), "t1".to_string()),
        ("account".to_string(), "alice".to_string()),
        ("token_type".to_string(), token_type.to_string()),
    ];
    if let Some(issuer) = issuer {
        out.push(("iss".to_string(), issuer.to_string()));
    }
    if let Some(audience) = audience {
        out.push(("aud".to_string(), audience.to_string()));
    }
    if let Some(exp) = exp {
        out.push(("exp".to_string(), exp.to_string()));
    }
    if let Some(nbf) = nbf {
        out.push(("nbf".to_string(), nbf.to_string()));
    }
    out
}

/// 篡改**签名段** ✓（A04 ✓）。
fn tamper_signature(token: &str) -> String {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return token.to_string();
    }
    format!(
        "{}.{}.{}",
        parts[0],
        parts[1],
        "A".repeat(parts[2].len())
    )
}

/// 篡改**载荷段** ✓（A04 ✓）—— 结构仍合法 ✓ 但签名对不上 ✓。
fn tamper_payload(token: &str) -> String {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return token.to_string();
    }
    let raw = match b64url_decode(parts[1]) {
        Some(bytes) => bytes,
        None => return token.to_string(),
    };
    let text = String::from_utf8_lossy(&raw).to_string();
    let tampered = text.replace("\"u1\"", "\"hacked\"");
    format!("{}.{}.{}", parts[0], b64url_encode(tampered.as_bytes()), parts[2])
}

/// 逐条核对**前缀规则** ✓（A02 ✓）。
#[test]
fn corpus_scheme() {
    for item in corpus()["scheme_cases"].as_array().expect("scheme_cases") {
        let (scheme, token) = parse_scheme(&str(item, "header"));
        assert_eq!(scheme, str(item, "expect_scheme"), "{} 前缀", str(item, "id"));
        assert_eq!(token, str(item, "expect_token"), "{} 令牌", str(item, "id"));
    }
}

/// 逐条核对**密钥长度门槛** ✓（A03 ✓）。
#[test]
fn corpus_secret() {
    for item in corpus()["secret_cases"].as_array().expect("secret_cases") {
        assert_eq!(
            validate_secret(&str(item, "secret")),
            flag(item, "expect_valid"),
            "{} 密钥合法性",
            str(item, "id")
        );
    }
}

/// 逐条核对**客户端认证** ✓（A09 ✓）。
#[test]
fn corpus_client() {
    for item in corpus()["client_cases"].as_array().expect("client_cases") {
        let (client_id, secret, valid) = parse_basic_auth(&str(item, "header"));
        assert_eq!(client_id, str(item, "expect_client_id"), "{} client_id", str(item, "id"));
        assert_eq!(secret, str(item, "expect_secret"), "{} client_secret", str(item, "id"));
        assert_eq!(valid, flag(item, "expect_valid"), "{} 解析结果", str(item, "id"));
    }
}

/// 逐条核对**令牌缓存键** ✓（A08 ✓）。
#[test]
fn corpus_token_key() {
    for item in corpus()["key_cases"].as_array().expect("key_cases") {
        let key = token_cache_key(
            &str(item, "tenant_id"),
            &str(item, "user_id"),
            &str(item, "access_token"),
            flag(item, "single"),
        );
        assert_eq!(key, str(item, "expect_key"), "{} 缓存键", str(item, "id"));
    }
}

/// 逐条核对**客户端有效期回落** ✓（A10 ✓）。
#[test]
fn corpus_client_validity() {
    for item in corpus()["client_validity_cases"]
        .as_array()
        .expect("client_validity_cases")
    {
        let client = rsboot_auth::Client {
            client_id: "c".to_string(),
            client_secret: "s".to_string(),
            access_token_validity: num(item, "access_token_validity"),
            refresh_token_validity: num(item, "refresh_token_validity"),
        };
        assert_eq!(
            client.effective_access_token_validity(),
            num(item, "expect_access"),
            "{} access 有效期",
            str(item, "id")
        );
        assert_eq!(
            client.effective_refresh_token_validity(),
            num(item, "expect_refresh"),
            "{} refresh 有效期",
            str(item, "id")
        );
    }
}

/// 逐条核对**签发** ✓（A05/A19 ✓）。
#[test]
fn corpus_issue() {
    for item in corpus()["issue_cases"].as_array().expect("issue_cases") {
        let provider = provider(None);
        let info = provider
            .issue(
                "u1",
                "t1",
                "alice",
                "",
                "",
                "",
                "",
                "",
                &str(item, "token_type"),
            )
            .expect("签发失败");
        assert_eq!(
            info.token_type,
            str(item, "expect_token_type"),
            "{} 令牌类型",
            str(item, "id")
        );
        let (code, _) = provider.verify(&info.token, "");
        assert_eq!(code, "OK", "{} 校验", str(item, "id"));
        let (_, claims) = verify_jwt(
            TEST_SECRET,
            &info.token,
            NOW,
            30,
            "issuer-1",
            "aud-1",
            true,
        );
        let claims = claims.expect("载荷为空");
        if flag(item, "expect_has_iat") {
            assert!(claims_of(&claims, "iat").len() > 0, "{} 缺 iat", str(item, "id"));
        }
        if flag(item, "expect_has_exp") {
            assert!(claims_of(&claims, "exp").len() > 0, "{} 缺 exp", str(item, "id"));
        }
    }
}

/// 逐条核对**校验** ✓（A06/A17/A18/A19 ✓）。
#[test]
fn corpus_verify() {
    for item in corpus()["verify_cases"].as_array().expect("verify_cases") {
        let id = str(item, "id");
        let action = str(item, "action");
        let token_type = str(item, "token_type");
        let provider = provider(Some(NOW));

        let issued = provider
            .issue(
                "u1",
                "t1",
                "alice",
                "Alice",
                "",
                "admin",
                "",
                "",
                &token_type,
            )
            .expect("签发失败");
        let mut token = issued.token.clone();

        match action.as_str() {
            "issue_then_verify" => {}
            "tamper_signature" => token = tamper_signature(&token),
            "tamper_payload" => token = tamper_payload(&token),
            "expire" => {
                token = sign_jwt(
                    TEST_SECRET,
                    &claims(&token_type, Some("issuer-1"), Some("aud-1"), Some(NOW - 3600), None),
                    NOW,
                    3600,
                )
                .expect("签发失败");
            }
            "not_yet_valid" => {
                token = sign_jwt(
                    TEST_SECRET,
                    &claims(
                        &token_type,
                        Some("issuer-1"),
                        Some("aud-1"),
                        Some(NOW + 7200),
                        Some(NOW + 3600),
                    ),
                    NOW,
                    3600,
                )
                .expect("签发失败");
            }
            "wrong_issuer" => {
                token = sign_jwt(
                    TEST_SECRET,
                    &claims(&token_type, Some("other-issuer"), Some("aud-1"), None, None),
                    NOW,
                    3600,
                )
                .expect("签发失败");
            }
            "wrong_audience" => {
                token = sign_jwt(
                    TEST_SECRET,
                    &claims(&token_type, Some("issuer-1"), Some("other-aud"), None, None),
                    NOW,
                    3600,
                )
                .expect("签发失败");
            }
            "malformed" => token = "not-a-jwt".to_string(),
            "two_segments" => token = "aaa.bbb".to_string(),
            "verify_as_refresh" => {}
            "revoke_then_verify" => provider.revoke(&token),
            "refresh" => {}
            "refresh_with_access" => {}
            other => panic!("{id} 未知 action：{other}"),
        }

        let mut got_code = "OK";
        let mut principal: Option<Principal> = None;
        match action.as_str() {
            "refresh" => {
                let refreshed = provider.refresh(&token).expect("刷新失败");
                let (code, identity) = provider.verify(&refreshed.token, "");
                got_code = code;
                principal = identity;
            }
            "refresh_with_access" => match provider.refresh(&token) {
                Ok(_) => {}
                Err(_) => got_code = "INVALID_TOKEN",
            },
            "verify_as_refresh" => {
                let (code, identity) = provider.verify(&token, TOKEN_TYPE_REFRESH);
                got_code = code;
                principal = identity;
            }
            _ => {
                let (code, identity) = provider.verify(&token, "");
                got_code = code;
                principal = identity;
            }
        }

        assert_eq!(got_code, str(item, "expect_code"), "{id} 错误码");
        if flag(item, "expect_principal_null") {
            assert!(principal.is_none(), "{id} 失败时身份应为 None");
        }
        if let Some(identity) = principal.as_ref() {
            if item.get("expect_user_id").is_some() {
                assert_eq!(identity.user_id, str(item, "expect_user_id"), "{id} user_id");
            }
            if item.get("expect_tenant_id").is_some() {
                assert_eq!(identity.tenant_id, str(item, "expect_tenant_id"), "{id} tenant_id");
            }
            if item.get("expect_account").is_some() {
                assert_eq!(identity.account, str(item, "expect_account"), "{id} account");
            }
        }
    }
}

/// 逐条核对**权限判定** ✓（A11/A12 ✓）。
#[test]
fn corpus_authz() {
    for item in corpus()["authz_cases"].as_array().expect("authz_cases") {
        let id = str(item, "id");
        let principal = Principal {
            role_name: str(item, "role_name"),
            ..Principal::default()
        };
        if item.get("expr").is_some() {
            assert_eq!(
                authorize(Some(&principal), &str(item, "expr")),
                flag(item, "expect_allowed"),
                "{id} 权限"
            );
        }
        if item.get("expect_admin").is_some() {
            assert_eq!(
                is_administrator(&principal.role_name),
                flag(item, "expect_admin"),
                "{id} 超管"
            );
        }
    }
}

/// 逐条核对**豁免** ✓（A14 ✓）。
#[test]
fn corpus_exempt() {
    for item in corpus()["exempt_cases"].as_array().expect("exempt_cases") {
        let exempt: Vec<String> = item
            .get("exempt")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .map(|v| v.as_str().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap_or_default();
        let refs: Vec<&str> = exempt.iter().map(|s| s.as_str()).collect();
        assert_eq!(
            is_exempt(&str(item, "path"), &refs),
            flag(item, "expect_exempt"),
            "{} 豁免",
            str(item, "id")
        );
    }
}

/// 逐条核对**口令哈希** ✓（A16 ✓）。
#[test]
fn corpus_password() {
    for item in corpus()["hash_cases"].as_array().expect("hash_cases") {
        let id = str(item, "id");
        let iterations = num(item, "iterations").max(0) as u32;
        let hash = match hash_password(&str(item, "password"), iterations) {
            Ok(hash) => hash,
            Err(_) => {
                assert!(!flag(item, "expect_valid"), "{id} 不该成功");
                continue;
            }
        };
        let expect_prefix = str(item, "expect_prefix");
        if !expect_prefix.is_empty() {
            assert!(hash.starts_with(&expect_prefix), "{id} 哈希前缀");
        }
        if let Some(expected) = item.get("expect_iterations").and_then(|v| v.as_i64()) {
            assert!(
                hash.starts_with(&format!("pbkdf2-sha256${expected}$")),
                "{id} 迭代次数：{hash}"
            );
        }
        let verify_password_value = if item.get("verify_password").is_some() {
            str(item, "verify_password")
        } else {
            str(item, "password")
        };
        assert_eq!(
            verify_password(&hash, &verify_password_value),
            flag(item, "expect_valid"),
            "{id} 口令校验"
        );
    }
}

/// 逐条核对**身份模型** ✓（A07 ✓）。
#[test]
fn corpus_principal() {
    for item in corpus()["principal_cases"].as_array().expect("principal_cases") {
        let id = str(item, "id");
        let empty: Claims = Vec::new();
        let claims = match item.get("claims").and_then(|v| v.as_object()) {
            Some(map) => map
                .iter()
                .map(|(key, value)| {
                    (
                        key.clone(),
                        value.as_str().unwrap_or_default().to_string(),
                    )
                })
                .collect(),
            None => empty,
        };
        let principal = Principal::from_claims(&claims);
        if let Some(expected) = item.get("expect_user_id").and_then(|v| v.as_str()) {
            assert_eq!(principal.user_id, expected, "{id} user_id");
        }
        if let Some(expected) = item.get("expect_tenant_id").and_then(|v| v.as_str()) {
            assert_eq!(principal.tenant_id, expected, "{id} tenant_id");
        }
        if let Some(expected) = item.get("expect_account").and_then(|v| v.as_str()) {
            assert_eq!(principal.account, expected, "{id} account");
        }
        if let Some(expected) = item.get("expect_user_name").and_then(|v| v.as_str()) {
            assert_eq!(principal.user_name, expected, "{id} user_name");
        }
        if let Some(expected) = item.get("expect_role_id").and_then(|v| v.as_str()) {
            assert_eq!(principal.role_id, expected, "{id} role_id");
        }
        if let Some(expected) = item.get("expect_role_name").and_then(|v| v.as_str()) {
            assert_eq!(principal.role_name, expected, "{id} role_name");
        }
        if let Some(expected) = item.get("expect_dept_id").and_then(|v| v.as_str()) {
            assert_eq!(principal.dept_id, expected, "{id} dept_id");
        }
        if let Some(expected) = item.get("expect_client_id").and_then(|v| v.as_str()) {
            assert_eq!(principal.client_id, expected, "{id} client_id");
        }
    }
}

/// 核对**默认值与接口** ✓（A01/A05/A10/A13/A15/A20 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let def = &data["defaults_case"];
    assert_eq!(
        rsboot_auth::DEFAULT_ACCESS_TOKEN_VALIDITY,
        def["default_access_token_validity"].as_i64().unwrap()
    );
    assert_eq!(
        rsboot_auth::DEFAULT_REFRESH_TOKEN_VALIDITY,
        def["default_refresh_token_validity"].as_i64().unwrap()
    );
    assert_eq!(
        rsboot_auth::DEFAULT_CLOCK_SKEW,
        def["default_clock_skew_seconds"].as_i64().unwrap()
    );
    assert_eq!(
        rsboot_auth::DEFAULT_PASSWORD_ITERATIONS,
        def["default_password_iterations"].as_i64().unwrap() as u32
    );
    assert_eq!(rsboot_auth::AUTH_HEADER, def["auth_header"].as_str().unwrap());
    assert_eq!(
        rsboot_auth::AUTH_HEADER_ALIAS,
        def["auth_header_alias"].as_str().unwrap()
    );
    assert_eq!(
        rsboot_auth::TOKEN_CACHE_PREFIX,
        def["expect_token_cache_prefix"].as_str().unwrap()
    );
}

/// 核对**统一错误码集合** ✓（A15 ✓）。
#[test]
fn corpus_code_set() {
    let data = corpus();
    let expect: Vec<&str> = data["code_set_case"]["expect_codes"]
        .as_array()
        .expect("expect_codes")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(expect.len(), rsboot_auth::CODES.len());
    for code in expect {
        assert!(rsboot_auth::CODES.contains(&code), "错误码集合缺 {code}");
    }
}

/// 核对**取头** ✓（A13 ✓）。
#[test]
fn corpus_extract_token() {
    let (token, code) = extract_token("bearer abc", "", "");
    assert_eq!(token, "abc");
    assert_eq!(code, "OK");
    let (token, code) = extract_token("", "", "bearer def");
    assert_eq!(token, "def");
    assert_eq!(code, "OK");
    let (_, code) = extract_token("", "", "");
    assert_eq!(code, "MISSING_TOKEN");
}
