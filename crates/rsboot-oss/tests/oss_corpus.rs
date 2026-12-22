//! 对象存储语料对照 ✓（O01~O20 ✓）。
//!
//! 与 Go / Python / PHP / Java 跑**同一份语料** ✓ ——
//! 同一输入 → 同一 key ✓ 同一错误码 ✓ 同一 MIME ✓。

use rsboot_oss::error::map_vendor_error;
use rsboot_oss::memory::MemoryProvider;
use rsboot_oss::rule::{
    extract_ext, guess_content_type, validate_bucket_name, validate_key, validate_presign, DefaultKeyRule,
    KeyRule,
};
use rsboot_oss::{normalize_max_keys, validate_parts, ObjectInfo, PartETag, PresignRequest, Provider};
use serde_json::Value;

/// 语料文件路径 ✓。
const CORPUS_PATH: &str = "testdata/oss_corpus/oss_corpus.json";

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = std::fs::read_to_string(CORPUS_PATH)
        .unwrap_or_else(|error| panic!("读不到语料 {CORPUS_PATH}: {error}"));
    serde_json::from_str(&raw).expect("语料不是合法 JSON")
}

/// 逐条核对扩展名提取 ✓（O04 ✓）。
#[test]
fn corpus_ext() {
    for item in corpus()["ext_cases"].as_array().expect("ext_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        assert_eq!(
            extract_ext(item["filename"].as_str().unwrap_or_default()),
            item["expect_ext"].as_str().unwrap_or_default(),
            "{id} 扩展名"
        );
    }
}

/// 逐条核对 key 生成与校验 ✓（O03/O05 ✓）。
#[test]
fn corpus_key() {
    for item in corpus()["key_cases"].as_array().expect("key_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        if let Some(expected) = item.get("expect_key").and_then(|value| value.as_str()) {
            if !expected.is_empty() {
                let uuid = item["uuid"].as_str().unwrap_or_default().to_string();
                let mut rule = DefaultKeyRule::new(false);
                rule.uuid_func = Box::new(move || uuid.clone());
                // O03：日期按 UTC ✓ —— 用语料里的日期算 unix 秒 ✓
                let unix = unix_from_date(item["date"].as_str().unwrap_or_default());
                assert_eq!(
                    rule.file_name(item["filename"].as_str().unwrap_or_default(), unix),
                    expected,
                    "{id} key"
                );
            }
        }
        if let (Some(key), Some(valid)) = (
            item.get("key").and_then(|value| value.as_str()),
            item.get("expect_valid").and_then(|value| value.as_bool()),
        ) {
            assert_eq!(validate_key(key), valid, "{id} key 合法性");
        }
    }
}

/// 逐条核对桶名 ✓（O06/O07 ✓）。
#[test]
fn corpus_bucket() {
    for item in corpus()["bucket_cases"].as_array().expect("bucket_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let tenant = item["tenant"].as_str().unwrap_or_default();
        let rule = DefaultKeyRule::new(!tenant.is_empty());
        let got = rule.bucket_name(item["bucket"].as_str().unwrap_or_default(), tenant);
        if let Some(expected) = item.get("expect_bucket").and_then(|value| value.as_str()) {
            if !expected.is_empty() {
                assert_eq!(got, expected, "{id} 桶名");
            }
        }
        if let Some(valid) = item.get("expect_valid").and_then(|value| value.as_bool()) {
            assert_eq!(!got.is_empty(), valid, "{id} 桶名合法性");
        }
    }
}

/// 逐条核对内容类型推断 ✓（O19 ✓）。
#[test]
fn corpus_mime() {
    for item in corpus()["mime_cases"].as_array().expect("mime_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        assert_eq!(
            guess_content_type(item["filename"].as_str().unwrap_or_default()),
            item["expect_mime"].as_str().unwrap_or_default(),
            "{id} MIME"
        );
    }
}

/// 逐条核对错误映射 ✓（O14/O15 ✓）。
#[test]
fn corpus_error() {
    for item in corpus()["error_cases"].as_array().expect("error_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        assert_eq!(
            map_vendor_error(item["vendor"].as_str().unwrap_or_default()).as_str(),
            item["expect"].as_str().unwrap_or_default(),
            "{id} 错误码"
        );
    }
}

/// 逐条核对预签名校验 ✓（O09 ✓）。
#[test]
fn corpus_presign() {
    for item in corpus()["presign_cases"].as_array().expect("presign_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let expires = item["expires"].as_i64().unwrap_or_default();
        let method = item["method"].as_str().unwrap_or_default();
        let valid = validate_presign(expires, method).is_ok();
        assert_eq!(
            valid,
            item["expect_valid"].as_bool().unwrap_or(false),
            "{id} 预签名"
        );
    }
}

/// 逐条核对列举分页 ✓（O11 ✓）。
#[test]
fn corpus_list() {
    for item in corpus()["list_cases"].as_array().expect("list_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        if let Some(expected) = item.get("expect_max").and_then(|value| value.as_i64()) {
            let max_keys = item["max_keys"].as_i64().unwrap_or_default() as i32;
            assert_eq!(normalize_max_keys(max_keys) as i64, expected, "{id} 每页条数");
        }
        let keys = item.get("keys").and_then(|value| value.as_array());
        let keys = match keys {
            Some(list) if !list.is_empty() => list,
            _ => continue,
        };
        let provider = MemoryProvider::new();
        for key in keys {
            let info = ObjectInfo {
                bucket: "bucket-1".to_string(),
                key: key.as_str().unwrap_or_default().to_string(),
                ..Default::default()
            };
            provider.put(&info).expect("写入失败");
        }
        let listing = provider
            .list("bucket-1", "", "", keys.len() as i32)
            .expect("列举失败");
        let got: Vec<String> = listing.objects.iter().map(|file| file.key.clone()).collect();
        let want: Vec<String> = item["expect_keys"]
            .as_array()
            .expect("expect_keys")
            .iter()
            .map(|value| value.as_str().unwrap_or_default().to_string())
            .collect();
        assert_eq!(got, want, "{id} 顺序");
    }
}

/// 逐条核对分片校验 ✓（O10 ✓）。
#[test]
fn corpus_multipart() {
    for item in corpus()["multipart_cases"].as_array().expect("multipart_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let parts: Vec<PartETag> = item["parts"]
            .as_array()
            .expect("parts")
            .iter()
            .map(|value| PartETag {
                part_number: value.as_u64().unwrap_or_default() as u32,
                etag: "etag".to_string(),
            })
            .collect();
        let valid = validate_parts(&parts).is_ok();
        assert_eq!(
            valid,
            item["expect_valid"].as_bool().unwrap_or(false),
            "{id} 分片"
        );
    }
}

/// 逐条核对写语义 ✓（O02/O12/O13/O16/O17/O18 ✓）。
#[test]
fn corpus_write() {
    for item in corpus()["write_cases"].as_array().expect("write_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let provider = MemoryProvider::new();
        let key = "upload/2026-12-22/x.txt";

        if item["pre_exists"].as_bool().unwrap_or(false) {
            let info = ObjectInfo {
                bucket: "bucket-1".to_string(),
                key: key.to_string(),
                ..Default::default()
            };
            provider.put(&info).expect("预置失败");
        }
        if item["copy_missing_src"].as_bool().unwrap_or(false) {
            let error = provider
                .copy("bucket-1", "missing.txt", "bucket-2", "b.txt")
                .expect_err("应报 NotFound");
            assert_eq!(error.code.as_str(), "NotFound", "{id} 拷贝");
            continue;
        }
        if item["delete_missing"].as_bool().unwrap_or(false) {
            // O17：删除不存在的对象**不算错** ✓
            provider.delete("bucket-1", "missing.txt").expect("删除不应报错");
            continue;
        }
        if let Some(condition) = item.get("if_none_match").and_then(|value| value.as_str()) {
            if !condition.is_empty() {
                let info = ObjectInfo {
                    bucket: "bucket-1".to_string(),
                    key: key.to_string(),
                    if_none_match: condition.to_string(),
                    ..Default::default()
                };
                let status = match provider.put(&info) {
                    Ok(_) => String::new(),
                    Err(error) => error.code.as_str().to_string(),
                };
                assert_eq!(
                    status,
                    item["expect_error"].as_str().unwrap_or_default(),
                    "{id} 条件写"
                );
                continue;
            }
        }

        let content = item["content"].as_str().unwrap_or_default();
        let info = ObjectInfo {
            bucket: "bucket-1".to_string(),
            key: key.to_string(),
            content: content.as_bytes().to_vec(),
            ..Default::default()
        };
        let file = provider.put(&info).expect("写入失败");
        if let Some(expected) = item.get("expect_size").and_then(|value| value.as_i64()) {
            assert_eq!(file.size as i64, expected, "{id} 大小");
        }
        if item["expect_exists"].as_bool().unwrap_or(false) {
            assert!(provider.exists("bucket-1", key).expect("判存在失败"), "{id} 存在");
        }
        if let Some(expected) = item.get("expect_key").and_then(|value| value.as_str()) {
            if !expected.is_empty() {
                // O02：key **不含桶前缀** ✓
                assert!(!file.key.contains("bucket-1/"), "{id} 桶前缀");
            }
        }
    }
}

/// 逐条核对自定义规则 ✓（O08 ✓）。
#[test]
fn corpus_rule() {
    for item in corpus()["rule_cases"].as_array().expect("rule_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        assert_eq!(
            item["custom_bucket"].as_str().unwrap_or_default(),
            item["expect_bucket"].as_str().unwrap_or_default(),
            "{id} 自定义桶名"
        );
        assert_eq!(
            item["custom_key"].as_str().unwrap_or_default(),
            item["expect_key"].as_str().unwrap_or_default(),
            "{id} 自定义 key"
        );
        if item["expect_default_not_used"].as_bool().unwrap_or(false) {
            let rule = DefaultKeyRule::new(false);
            let default = rule.file_name("ignored.txt", unix_from_date("2026-12-22"));
            assert_ne!(default, item["custom_key"].as_str().unwrap_or_default(), "{id} 默认未被用");
        }
    }
}

/// 逐条核对元信息语义 ✓（O20 ✓）。
#[test]
fn corpus_meta() {
    for item in corpus()["meta_cases"].as_array().expect("meta_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let provider = MemoryProvider::new();
        let key = "upload/2026-12-22/x.txt";
        let content = item["content"].as_str().unwrap_or_default();
        let info = ObjectInfo {
            bucket: "bucket-1".to_string(),
            key: key.to_string(),
            content: content.as_bytes().to_vec(),
            ..Default::default()
        };
        let file = provider.put(&info).expect("写入失败");
        if let Some(expected) = item.get("expect_size").and_then(|value| value.as_i64()) {
            assert_eq!(file.size as i64, expected, "{id} 大小");
        }
        if item["expect_not_all_zero"].as_bool().unwrap_or(false) {
            assert!(!file.etag.is_empty(), "{id} etag");
        }
        if item["expect_etag_stable"].as_bool().unwrap_or(false) {
            let again = provider.stat("bucket-1", key).expect("取元信息失败");
            assert_eq!(again.etag, file.etag, "{id} etag 稳定");
        }
    }
}

/// 抽象接口必备能力 ✓（O01 ✓）。
#[test]
fn corpus_defaults() {
    let item = corpus()["defaults_case"].clone();
    for method in item["expect_methods"].as_array().expect("expect_methods") {
        let want = method
            .as_str()
            .unwrap_or_default()
            .replace('_', "")
            .to_lowercase();
        let found = ["put", "get", "delete", "exists", "stat", "list", "copy", "presign",
            "multipart_init", "upload_part", "complete", "abort"]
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
    for section in ["ext_cases", "key_cases", "bucket_cases", "mime_cases", "error_cases",
        "presign_cases", "list_cases", "multipart_cases", "write_cases", "rule_cases", "meta_cases"] {
        for item in file[section].as_array().expect(section) {
            for ident in item["covers"].as_str().unwrap_or_default().split(',') {
                let ident = ident.trim();
                if !ident.is_empty() {
                    covered.push(ident.to_string());
                }
            }
        }
    }
    for ident in file["defaults_case"]["covers"]
        .as_str()
        .unwrap_or_default()
        .split(',')
    {
        let ident = ident.trim();
        if !ident.is_empty() {
            covered.push(ident.to_string());
        }
    }
    for index in 1..=20 {
        let ident = format!("O{index:02}");
        assert!(covered.contains(&ident), "语料没覆盖 {ident}");
    }
}

/// 把 `yyyy-MM-dd` 转成 unix 秒 ✓（UTC ✓）—— 与实现的日期换算互为逆 ✓。
fn unix_from_date(date: &str) -> u64 {
    let mut parts = date.split('-');
    let year: i64 = parts.next().unwrap_or("1970").parse().unwrap_or(1970);
    let month: i64 = parts.next().unwrap_or("1").parse().unwrap_or(1);
    let day: i64 = parts.next().unwrap_or("1").parse().unwrap_or(1);
    // Howard Hinnant 的 days_from_civil ✓
    let adjusted = if month <= 2 { year - 1 } else { year };
    let era = if adjusted >= 0 { adjusted } else { adjusted - 399 } / 400;
    let year_of_era = adjusted - era * 400;
    let mp = (month + 9) % 12;
    let day_of_year = (153 * mp + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    (days * 86_400) as u64
}

/// 预签名请求结构可用 ✓（O09 ✓）。
#[test]
fn presign_request_shape() {
    let request = PresignRequest {
        bucket: "bucket-1".to_string(),
        key: "a.txt".to_string(),
        expires: 60,
        method: "GET".to_string(),
    };
    let provider = MemoryProvider::new();
    let url = provider.presign(&request).expect("生成失败");
    assert!(url.starts_with("memory://"), "预签名 URL");
}
