//! 短信语料对照 ✓（S01~S20 ✓）。
//!
//! 与 Go / Python / PHP / Java 跑**同一份语料** ✓ ——
//! 同一输入 → 同一状态码 ✓ 同一验证码字符集 ✓ 同一缓存键 ✓。

use rsboot_sms::memory::MemoryProvider;
use rsboot_sms::{
    code_cache_key, generate_code, is_retryable, map_vendor_code, mask_phone, validate_code_request,
    validate_phone, validate_request, Code, Provider, SmsRequest,
};
use serde_json::Value;

/// 语料文件路径 ✓。
const CORPUS_PATH: &str = "testdata/sms_corpus/sms_corpus.json";

const PHONE: &str = "13800138000";
const SCENE: &str = "login";

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = std::fs::read_to_string(CORPUS_PATH)
        .unwrap_or_else(|error| panic!("读不到语料 {CORPUS_PATH}: {error}"));
    serde_json::from_str(&raw).expect("语料不是合法 JSON")
}

/// 逐条核对手机号校验 ✓（S05 ✓）。
#[test]
fn corpus_phone() {
    for item in corpus()["phone_cases"].as_array().expect("phone_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        assert_eq!(
            validate_phone(item["phone"].as_str().unwrap_or_default()),
            item["expect_valid"].as_bool().unwrap_or(false),
            "{id} 手机号"
        );
    }
}

/// 逐条核对参数校验 ✓（S06/S17 ✓）。
#[test]
fn corpus_param() {
    for item in corpus()["param_cases"].as_array().expect("param_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let mut params = std::collections::HashMap::new();
        if let Some(entries) = item.get("params").and_then(|value| value.as_object()) {
            for (key, value) in entries {
                params.insert(key.clone(), value.as_str().unwrap_or_default().to_string());
            }
        }
        let request = SmsRequest {
            template_id: item["template_id"].as_str().unwrap_or_default().to_string(),
            sign_name: item["sign_name"].as_str().unwrap_or_default().to_string(),
            params,
            phones: vec![PHONE.to_string()],
            scene: item["scene"].as_str().unwrap_or_default().to_string(),
        };
        let code = validate_request(&request);
        if let Some(expected) = item.get("expect_code").and_then(|value| value.as_str()) {
            if !expected.is_empty() {
                assert_eq!(code.as_str(), expected, "{id} 状态码");
            }
        }
    }
}

/// 逐条核对验证码请求校验 ✓（S16 ✓）。
#[test]
fn corpus_code_request() {
    for item in corpus()["code_request_cases"].as_array().expect("code_request_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let phone = item["phone"].as_str().unwrap_or(PHONE);
        let length = item["length"].as_u64().unwrap_or_default() as usize;
        let code = validate_code_request(phone, "", length, 0);
        assert_eq!(
            code.as_str(),
            item["expect_code"].as_str().unwrap_or_default(),
            "{id} 状态码"
        );
    }
}

/// 逐条核对验证码生成 ✓（S08 ✓）。
#[test]
fn corpus_code_gen() {
    for item in corpus()["code_gen_cases"].as_array().expect("code_gen_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let length = item["length"].as_u64().unwrap_or_default() as usize;
        if let Some(expected) = item.get("expect_code").and_then(|value| value.as_str()) {
            if !expected.is_empty() {
                let error = generate_code(length).expect_err("应报错");
                assert_eq!(error.code.as_str(), expected, "{id} 错误码");
                continue;
            }
        }
        let value = generate_code(length).expect("生成失败");
        if let Some(expected) = item.get("expect_length").and_then(|value| value.as_u64()) {
            assert_eq!(value.chars().count() as u64, expected, "{id} 长度");
        }
        if let Some(expected) = item.get("expect_charset").and_then(|value| value.as_str()) {
            for ch in value.chars() {
                assert!(expected.contains(ch), "{id} 字符集");
            }
        }
    }
}

/// 逐条核对缓存键 ✓（S09 ✓）。
#[test]
fn corpus_code_key() {
    for item in corpus()["code_key_cases"].as_array().expect("code_key_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        assert_eq!(
            code_cache_key(
                item["scene"].as_str().unwrap_or_default(),
                item["phone"].as_str().unwrap_or_default()
            ),
            item["expect_key"].as_str().unwrap_or_default(),
            "{id} 缓存键"
        );
    }
}

/// 逐条核对验证码语义 ✓（S11~S16 ✓）。
#[test]
fn corpus_verify() {
    for item in corpus()["verify_cases"].as_array().expect("verify_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let mut provider = MemoryProvider::new();
        let clock = std::sync::Arc::new(std::sync::Mutex::new(1_800_000_000i64));
        let holder = clock.clone();
        provider.set_clock(Box::new(move || *holder.lock().expect("锁中毒")));
        let action = item["action"].as_str().unwrap_or_default();

        match action {
            "verify_correct" => {
                let info = provider.send_code(PHONE, SCENE, 0, 0).expect("发码失败");
                let result = provider.verify_code(PHONE, SCENE, &info.code);
                assert_eq!(
                    result.code.map(|code| code.as_str().to_string()),
                    item["expect_code"].as_str().map(|value| value.to_string()),
                    "{id} 状态码"
                );
                // S11：成功 → **一次性消费** ✓
                let again = provider.verify_code(PHONE, SCENE, &info.code);
                assert_eq!(again.code, Some(Code::CodeNotFound), "{id} 二次校验");
            }
            "verify_wrong" | "verify_wrong_length" => {
                provider.send_code(PHONE, SCENE, 0, 0).expect("发码失败");
                let guess = if action == "verify_wrong" { "000000" } else { "00" };
                let result = provider.verify_code(PHONE, SCENE, guess);
                assert_eq!(
                    result.code.map(|code| code.as_str().to_string()),
                    item["expect_code"].as_str().map(|value| value.to_string()),
                    "{id} 状态码"
                );
            }
            "verify_wrong_repeat" => {
                provider.send_code(PHONE, SCENE, 0, 0).expect("发码失败");
                let attempts = item["attempts"].as_u64().unwrap_or(1);
                let mut result = None;
                for _ in 0..attempts {
                    result = Some(provider.verify_code(PHONE, SCENE, "000000"));
                }
                let result = result.expect("应有结果");
                assert_eq!(
                    result.code.map(|code| code.as_str().to_string()),
                    item["expect_code"].as_str().map(|value| value.to_string()),
                    "{id} 状态码"
                );
            }
            "verify_expired" => {
                provider.send_code(PHONE, SCENE, 0, 1).expect("发码失败");
                // 推进时钟 → 验证码过期 ✓
                *clock.lock().expect("锁中毒") += 2;
                let result = provider.verify_code(PHONE, SCENE, "234567");
                assert_eq!(result.code, Some(Code::CodeExpired), "{id} 过期语义");
            }
            "verify_absent" => {
                let result = provider.verify_code(PHONE, SCENE, "234567");
                assert_eq!(result.code, Some(Code::CodeNotFound), "{id} 状态码");
            }
            "verify_other_scene" => {
                provider.send_code(PHONE, SCENE, 0, 0).expect("发码失败");
                let result = provider.verify_code(PHONE, "reset", "234567");
                assert_eq!(result.code, Some(Code::CodeNotFound), "{id} 状态码");
            }
            "resend_immediately" => {
                provider.send_code(PHONE, SCENE, 0, 0).expect("发码失败");
                let error = provider
                    .send_code(PHONE, SCENE, 0, 0)
                    .expect_err("应触发冷却");
                assert_eq!(error.code.as_str(), item["expect_code"].as_str().unwrap_or_default(), "{id}");
            }
            other => panic!("未知动作 {other}"),
        }
    }
}

/// 逐条核对批量语义 ✓（S07/S18 ✓）。
#[test]
fn corpus_batch() {
    for item in corpus()["batch_cases"].as_array().expect("batch_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let fail_phones: Vec<String> = item["fail_phones"]
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|value| value.as_str().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap_or_default();
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let recorder = sent.clone();
        let mut provider = MemoryProvider::new();
        provider.send_func = Some(Box::new(move |request: &SmsRequest| {
            let mut guard = recorder.lock().expect("锁中毒");
            guard.extend(request.phones.iter().cloned());
            fail_phones.clone()
        }));
        let phones: Vec<String> = item["phones"]
            .as_array()
            .expect("phones")
            .iter()
            .map(|value| value.as_str().unwrap_or_default().to_string())
            .collect();
        let request = SmsRequest {
            template_id: "SMS_1".to_string(),
            sign_name: "acme".to_string(),
            params: [("code".to_string(), "123456".to_string())]
                .into_iter()
                .collect(),
            phones,
            scene: String::new(),
        };
        let result = provider.send(&request);
        if let Some(expected) = item.get("expect_code").and_then(|value| value.as_str()) {
            if !expected.is_empty() {
                assert_eq!(
                    result.code.map(|code| code.as_str().to_string()),
                    Some(expected.to_string()),
                    "{id} 状态码"
                );
            }
        }
        if let Some(expected) = item.get("expect_sent_count").and_then(|value| value.as_u64()) {
            let guard = sent.lock().expect("锁中毒");
            assert_eq!(guard.len() as u64, expected, "{id} 实际发送数");
        }
        if let Some(expected) = item.get("expect_failed_count").and_then(|value| value.as_u64()) {
            assert_eq!(result.failed_phones.len() as u64, expected, "{id} 失败号码数");
        }
        if item["expect_success"].as_bool().unwrap_or(false) {
            assert!(result.success, "{id} 应成功");
        }
    }
}

/// 逐条核对状态映射与可重试 ✓（S19/S20 ✓）。
#[test]
fn corpus_status() {
    for item in corpus()["status_cases"].as_array().expect("status_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        if let Some(vendor) = item.get("vendor").and_then(|value| value.as_str()) {
            if !vendor.is_empty() {
                assert_eq!(
                    map_vendor_code(vendor).as_str(),
                    item["expect"].as_str().unwrap_or_default(),
                    "{id} 状态码"
                );
            }
        }
        if let Some(code) = item.get("code").and_then(|value| value.as_str()) {
            if !code.is_empty() {
                let expected = item["expect_retryable"].as_bool().unwrap_or(false);
                assert_eq!(
                    is_retryable(Code::from_str(code)),
                    expected,
                    "{id} 可重试"
                );
            }
        }
    }
}

/// 逐条核对统一状态码集合 ✓（S04 ✓）。
#[test]
fn corpus_code_set() {
    let item = corpus()["code_set_case"].clone();
    let known = [
        Code::Ok,
        Code::InvalidParam,
        Code::InvalidPhone,
        Code::InvalidTemplate,
        Code::Throttled,
        Code::QuotaExceeded,
        Code::InvalidCredentials,
        Code::Unavailable,
        Code::Internal,
        Code::CodeInvalid,
        Code::CodeExpired,
        Code::CodeLocked,
        Code::CodeNotFound,
        Code::CodeCooldown,
    ];
    for code in item["expect_codes"].as_array().expect("expect_codes") {
        let want = code.as_str().unwrap_or_default();
        assert!(
            known.iter().any(|item| item.as_str() == want),
            "实现缺少统一状态码 {want}"
        );
    }
}

/// 默认值与接口能力 ✓（S01/S02/S03/S10/S14 ✓）。
#[test]
fn corpus_defaults() {
    let item = corpus()["defaults_case"].clone();
    assert_eq!(rsboot_sms::DEFAULT_CODE_LENGTH, item["default_code_length"].as_u64().unwrap_or_default() as usize);
    assert_eq!(rsboot_sms::DEFAULT_CODE_TTL, item["default_code_ttl_seconds"].as_i64().unwrap_or_default());
    assert_eq!(rsboot_sms::DEFAULT_MAX_ATTEMPTS, item["default_max_attempts"].as_i64().unwrap_or_default() as i32);
    assert_eq!(rsboot_sms::DEFAULT_RESEND_COOLDOWN, item["default_resend_cooldown_seconds"].as_i64().unwrap_or_default());
    assert_eq!(rsboot_sms::CODE_CHARSET, item["default_code_charset"].as_str().unwrap_or_default());
    assert_eq!(rsboot_sms::DEFAULT_MAX_PHONES, item["default_max_phones"].as_u64().unwrap_or_default() as usize);
    assert_eq!(rsboot_sms::DEFAULT_MAX_PARAMS, item["default_max_params"].as_u64().unwrap_or_default() as usize);
    assert_eq!(
        mask_phone("13800138000"),
        item["expect_masked_phone"].as_str().unwrap_or_default()
    );
    // 接口能力 ✓（方法名忽略大小写与下划线 ✓）
    for method in item["expect_methods"].as_array().expect("expect_methods") {
        let want = method
            .as_str()
            .unwrap_or_default()
            .replace('_', "")
            .to_lowercase();
        let found = ["send", "send_code", "verify_code"]
            .iter()
            .any(|name| name.replace('_', "").to_lowercase() == want);
        assert!(found, "内存实现缺少方法 {want}");
    }
}

/// 语料要覆盖规范里的每个编号 ✓。
#[test]
fn corpus_covers_all_entries() {
    let file = corpus();
    let mut covered: Vec<String> = Vec::new();
    for section in ["phone_cases", "param_cases", "code_gen_cases", "code_key_cases", "verify_cases",
        "batch_cases", "status_cases", "code_request_cases"] {
        for item in file[section].as_array().expect(section) {
            for ident in item["covers"].as_str().unwrap_or_default().split(',') {
                let ident = ident.trim();
                if !ident.is_empty() {
                    covered.push(ident.to_string());
                }
            }
        }
    }
    for ident in file["code_set_case"]["covers"].as_str().unwrap_or_default().split(',') {
        let ident = ident.trim();
        if !ident.is_empty() {
            covered.push(ident.to_string());
        }
    }
    for ident in file["defaults_case"]["covers"].as_str().unwrap_or_default().split(',') {
        let ident = ident.trim();
        if !ident.is_empty() {
            covered.push(ident.to_string());
        }
    }
    for index in 1..=20 {
        let ident = format!("S{index:02}");
        assert!(covered.contains(&ident), "语料没覆盖 {ident}");
    }
}
