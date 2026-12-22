//! **MAIL 语料对照** ✓（I01~I20 ✓）。

use rsboot_mail::{
    batch_status, build, content_type, escape_html, is_sensitive_key, is_valid_address,
    merged_recipients, normalize_retries, render_params, render_template, Attachment, Mail, Result,
    Sender, CODE_ATTACHMENT_TOO_LARGE, CODE_BODY_TOO_LARGE, CODE_DUPLICATED, CODE_HEADER_INJECTION,
    CODE_INTERNAL, CODE_INVALID_ADDRESS, CODE_INVALID_CONTENT, CODE_INVALID_IDEMPOTENT_KEY,
    CODE_OK, CODE_RATE_LIMITED, CODE_SMTP_REJECTED, CODE_SMTP_UNAVAILABLE, CODE_TOO_MANY_ATTACHMENTS,
    CODE_TOO_MANY_RECIPIENTS, CONTENT_HTML, CONTENT_TEXT, DEFAULT_RETRIES, MAX_ATTACHMENTS,
    MAX_ATTACHMENT_BYTES, MAX_BODY_BYTES, MAX_IDEMPOTENT_KEY_LENGTH, MAX_RATE_PER_MINUTE,
    MAX_RECIPIENTS, MAX_RETRIES, MAX_SUBJECT_LENGTH, STATUS_FAILED, STATUS_SKIPPED, STATUS_SUCCESS,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = fs::read_to_string("testdata/mail_corpus/mail_corpus.json")
        .expect("读不到语料 mail_corpus.json");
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

/// 取字符串列表 ✓。
fn text_list(item: &Value, key: &str) -> Vec<String> {
    item.get(key)
        .and_then(|node| node.as_array())
        .map(|list| {
            list.iter()
                .map(|entry| entry.as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// 按语料造**邮件** ✓。
fn build_mail(item: &Value) -> Mail {
    let mut mail = Mail {
        from: str(item, "from"),
        to: text_list(item, "to"),
        cc: text_list(item, "cc"),
        bcc: text_list(item, "bcc"),
        subject: str(item, "subject"),
        text: str(item, "text"),
        html: str(item, "html"),
        idempotent_key: str(item, "idempotent_key"),
        ..Default::default()
    };
    if item.get("subject_count").is_some() {
        mail.subject = str(item, "subject_repeat").repeat(number(item, "subject_count") as usize);
    }
    if item.get("text_count").is_some() {
        mail.text = str(item, "text_repeat").repeat(number(item, "text_count") as usize);
    }
    let count = number(item, "attachment_count") as usize;
    for _ in 0..count {
        mail.attachments.push(Attachment {
            filename: "a.txt".to_string(),
            size: number(item, "attachment_size") as usize,
        });
    }
    mail
}

/// 造一封**合法邮件** ✓。
fn valid_mail(item: &Value) -> Mail {
    Mail {
        from: "a@example.com".to_string(),
        to: vec!["b@example.com".to_string()],
        subject: "s".to_string(),
        text: "t".to_string(),
        idempotent_key: str(item, "idempotent_key"),
        ..Default::default()
    }
}

/// 核对**地址校验** ✓（I02 ✓）。
#[test]
fn corpus_address() {
    let data = corpus();
    for item in items(&data, "address_cases") {
        assert_eq!(
            is_valid_address(&str(&item, "address")),
            flag(&item, "expect_valid"),
            "{} 地址",
            str(&item, "id")
        );
    }
}

/// 核对**邮件构建** ✓（I01/I03~I09/I12/I15 ✓）。
#[test]
fn corpus_build() {
    let data = corpus();
    for item in items(&data, "build_cases") {
        let id = str(&item, "id");
        let (mail, code) = build(build_mail(&item));
        assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
        if code != CODE_OK {
            continue;
        }
        let mail = mail.expect("邮件应存在");
        if item.get("expect_content_type").is_some() {
            assert_eq!(
                content_type(&Some(mail.clone())),
                str(&item, "expect_content_type"),
                "{} 内容类型",
                id
            );
        }
        if item.get("expect_merged").is_some() {
            let expected = text_list(&item, "expect_merged");
            let got = merged_recipients(&Some(mail.clone()));
            assert_eq!(expected, got, "{} 收件人", id);
        }
        if item.get("expect_subject_length").is_some() {
            assert_eq!(
                number(&item, "expect_subject_length") as usize,
                mail.subject.chars().count(),
                "{} 主题长度",
                id
            );
        }
    }
}

/// 核对**模板与转义** ✓（I10/I11 ✓）。
#[test]
fn corpus_template() {
    let data = corpus();
    for item in items(&data, "template_cases") {
        let id = str(&item, "id");
        if item.get("template").is_some() {
            let mut params: BTreeMap<String, String> = BTreeMap::new();
            if let Some(object) = item.get("params").and_then(|node| node.as_object()) {
                for (key, value) in object {
                    params.insert(key.clone(), value.as_str().unwrap_or("").to_string());
                }
            }
            assert_eq!(
                render_template(&str(&item, "template"), &params),
                str(&item, "expect"),
                "{} 渲染",
                id
            );
            continue;
        }
        assert_eq!(
            escape_html(&str(&item, "raw")),
            str(&item, "expect"),
            "{} 转义",
            id
        );
    }
}

/// 核对**发送结果与错误映射** ✓（I13~I15/I17/I18 ✓）。
#[test]
fn corpus_result() {
    let data = corpus();
    for item in items(&data, "result_cases") {
        let id = str(&item, "id");
        let mut sender = Sender::new(0);
        match str(&item, "action").as_str() {
            "build" => {
                let (_, code) = build(build_mail(&item));
                assert_eq!(code, str(&item, "expect_code"), "{} 码", id);
            }
            "success" => {
                let transport = |_: &Mail| String::new();
                let result = sender.send(&valid_mail(&item), Some(&transport));
                assert_eq!(result.status, str(&item, "expect_status"), "{} 状态", id);
            }
            "failed" => {
                let transport = |_: &Mail| "boom".to_string();
                let result = sender.send(&valid_mail(&item), Some(&transport));
                assert_eq!(result.status, str(&item, "expect_status"), "{} 状态", id);
            }
            "duplicated" => {
                let mail = valid_mail(&item);
                let transport = |_: &Mail| String::new();
                sender.send(&mail, Some(&transport));
                let result = sender.send(&mail, Some(&transport));
                assert_eq!(result.status, str(&item, "expect_status"), "{} 状态", id);
                assert_eq!(result.code, str(&item, "expect_code"), "{} 码", id);
            }
            "smtp_rejected" => {
                let transport = |_: &Mail| "550 rejected".to_string();
                let result = sender.send(&valid_mail(&item), Some(&transport));
                assert_eq!(result.code, str(&item, "expect_code"), "{} 码", id);
            }
            "smtp_unavailable" => {
                let transport = |_: &Mail| "connection refused".to_string();
                let result = sender.send(&valid_mail(&item), Some(&transport));
                assert_eq!(result.code, str(&item, "expect_code"), "{} 码", id);
            }
            "rate_limited" => {
                let mut limited = Sender::new(1);
                let transport = |_: &Mail| String::new();
                limited.send(&valid_mail(&item), Some(&transport));
                let result = limited.send(&valid_mail(&item), Some(&transport));
                assert_eq!(result.code, str(&item, "expect_code"), "{} 码", id);
            }
            "batch_partial" => {
                let good = valid_mail(&item);
                let mut bad = valid_mail(&item);
                // 注 ✓：Rust 的 Mail 是**值类型** ✓ —— 用**主题**区分两封 ✓
                bad.subject = "s2".to_string();
                let transport = |mail: &Mail| {
                    if mail.subject == "s" {
                        String::new()
                    } else {
                        "boom".to_string()
                    }
                };
                let results = sender.batch_send(&[good.clone(), bad], Some(&transport));
                assert_eq!(batch_status(&results), str(&item, "expect_status"), "{} 汇总状态", id);
                let success = results
                    .iter()
                    .filter(|item| item.status == STATUS_SUCCESS)
                    .count();
                let failed = results
                    .iter()
                    .filter(|item| item.status == STATUS_FAILED)
                    .count();
                assert_eq!(success as i64, number(&item, "expect_success_count"), "{} 成功数", id);
                assert_eq!(failed as i64, number(&item, "expect_failed_count"), "{} 失败数", id);
            }
            "batch_all" => {
                let good = valid_mail(&item);
                let transport = |_: &Mail| String::new();
                let results = sender.batch_send(&[good.clone(), good], Some(&transport));
                assert_eq!(batch_status(&results), str(&item, "expect_status"), "{} 汇总状态", id);
            }
            _ => {}
        }
    }
}

/// 核对**敏感信息脱敏** ✓（I19 ✓）。
#[test]
fn corpus_render() {
    let data = corpus();
    for item in items(&data, "render_cases") {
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
            str(&item, "id")
        );
    }
}

/// 核对**重试次数** ✓（I16 ✓）。
#[test]
fn corpus_retry() {
    let data = corpus();
    for item in items(&data, "retry_cases") {
        assert_eq!(
            normalize_retries(number(&item, "retries")),
            number(&item, "expect_retries"),
            "{} 重试",
            str(&item, "id")
        );
    }
}

/// 核对**默认值与常量** ✓（I03~I07/I15~I17/I19/I20 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let node = data.get("defaults_case").expect("语料缺 defaults_case");
    assert_eq!(number(node, "max_recipients"), MAX_RECIPIENTS as i64, "收件人上限");
    assert_eq!(number(node, "max_subject_length"), MAX_SUBJECT_LENGTH as i64, "主题上限");
    assert_eq!(number(node, "max_body_bytes"), MAX_BODY_BYTES as i64, "正文上限");
    assert_eq!(number(node, "max_attachments"), MAX_ATTACHMENTS as i64, "附件数上限");
    assert_eq!(number(node, "max_attachment_bytes"), MAX_ATTACHMENT_BYTES as i64, "附件大小上限");
    assert_eq!(
        number(node, "max_idempotent_key_length"),
        MAX_IDEMPOTENT_KEY_LENGTH as i64,
        "幂等键上限"
    );
    assert_eq!(number(node, "max_retries"), MAX_RETRIES, "重试上限");
    assert_eq!(number(node, "max_rate_per_minute"), MAX_RATE_PER_MINUTE, "频率上限");
    assert_eq!(number(node, "default_retries"), DEFAULT_RETRIES, "默认重试数");
    if let Some(list) = node.get("sensitive_keys").and_then(|node| node.as_array()) {
        for key in list {
            assert!(is_sensitive_key(key.as_str().unwrap_or("")), "应判为敏感");
        }
    }
    let codes = [
        CODE_INVALID_ADDRESS,
        CODE_INVALID_CONTENT,
        CODE_HEADER_INJECTION,
        CODE_TOO_MANY_RECIPIENTS,
        CODE_TOO_MANY_ATTACHMENTS,
        CODE_ATTACHMENT_TOO_LARGE,
        CODE_BODY_TOO_LARGE,
        CODE_SMTP_REJECTED,
        CODE_SMTP_UNAVAILABLE,
        CODE_DUPLICATED,
        CODE_INTERNAL,
        CODE_INVALID_IDEMPOTENT_KEY,
        CODE_RATE_LIMITED,
    ];
    if let Some(list) = node.get("expect_codes").and_then(|node| node.as_array()) {
        for code in list {
            let name = code.as_str().unwrap_or("");
            assert!(codes.contains(&name), "缺错误码");
        }
    }
    let statuses = [STATUS_SUCCESS, STATUS_FAILED, STATUS_SKIPPED];
    if let Some(list) = node.get("expect_statuses").and_then(|node| node.as_array()) {
        for status in list {
            assert!(statuses.contains(&status.as_str().unwrap_or("")), "缺状态");
        }
    }
    let content_types = [CONTENT_TEXT, CONTENT_HTML];
    if let Some(list) = node.get("expect_content_types").and_then(|node| node.as_array()) {
        for content in list {
            assert!(content_types.contains(&content.as_str().unwrap_or("")), "缺内容类型");
        }
    }
}
