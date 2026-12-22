//! **邮件发送**的跨语言统一抽象 ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/MAIL-BEHAVIOR.md`（I01~I20 ✓）。
//!
//! 设计要点 ✓：
//!   - 核心只做**校验 / 渲染 / 错误映射** ✓ —— SMTP 由官方 SDK 承担 ✓
//!   - 核心**零第三方依赖** ✓

use std::collections::{BTreeMap, HashSet};

/// **统一结果码** ✓（I14/I20 ✓ —— 字符串值跨语言完全一致 ✓）。
pub type Code = &'static str;

/// 成功 ✓。
pub const CODE_OK: Code = "OK";
/// 地址非法 ✓。
pub const CODE_INVALID_ADDRESS: Code = "INVALID_ADDRESS";
/// 正文缺失 ✓。
pub const CODE_INVALID_CONTENT: Code = "INVALID_CONTENT";
/// 头注入 ✓。
pub const CODE_HEADER_INJECTION: Code = "HEADER_INJECTION";
/// 收件人过多 ✓。
pub const CODE_TOO_MANY_RECIPIENTS: Code = "TOO_MANY_RECIPIENTS";
/// 附件过多 ✓。
pub const CODE_TOO_MANY_ATTACHMENTS: Code = "TOO_MANY_ATTACHMENTS";
/// 附件过大 ✓。
pub const CODE_ATTACHMENT_TOO_LARGE: Code = "ATTACHMENT_TOO_LARGE";
/// 正文过大 ✓。
pub const CODE_BODY_TOO_LARGE: Code = "BODY_TOO_LARGE";
/// SMTP 拒绝 ✓。
pub const CODE_SMTP_REJECTED: Code = "SMTP_REJECTED";
/// SMTP 不可用 ✓。
pub const CODE_SMTP_UNAVAILABLE: Code = "SMTP_UNAVAILABLE";
/// 幂等命中 ✓。
pub const CODE_DUPLICATED: Code = "DUPLICATED";
/// 幂等键非法 ✓。
pub const CODE_INVALID_IDEMPOTENT_KEY: Code = "INVALID_IDEMPOTENT_KEY";
/// 触发频率限制 ✓。
pub const CODE_RATE_LIMITED: Code = "RATE_LIMITED";
/// 内部错误 ✓。
pub const CODE_INTERNAL: Code = "INTERNAL";

/// 单字段收件人上限 ✓。
pub const MAX_RECIPIENTS: usize = 100;
/// 主题长度上限 ✓。
pub const MAX_SUBJECT_LENGTH: usize = 255;
/// 正文上限 ✓。
pub const MAX_BODY_BYTES: usize = 1048576;
/// 附件数上限 ✓。
pub const MAX_ATTACHMENTS: usize = 10;
/// 单附件大小上限 ✓。
pub const MAX_ATTACHMENT_BYTES: usize = 10485760;
/// 幂等键长度上限 ✓。
pub const MAX_IDEMPOTENT_KEY_LENGTH: usize = 128;
/// 重试次数上限 ✓。
pub const MAX_RETRIES: i64 = 5;
/// 每分钟发送上限 ✓。
pub const MAX_RATE_PER_MINUTE: i64 = 10000;
/// 默认重试次数 ✓。
pub const DEFAULT_RETRIES: i64 = 0;

/// 发送成功 ✓。
pub const STATUS_SUCCESS: &str = "SUCCESS";
/// 发送失败 ✓。
pub const STATUS_FAILED: &str = "FAILED";
/// 幂等跳过 ✓。
pub const STATUS_SKIPPED: &str = "SKIPPED";
/// 纯文本 ✓。
pub const CONTENT_TEXT: &str = "TEXT";
/// HTML ✓。
pub const CONTENT_HTML: &str = "HTML";

/// 敏感键集合 ✓（I19 ✓）。
pub const SENSITIVE_KEYS: [&str; 5] = ["password", "secret", "token", "apikey", "api_key"];

/// 判 **键是否敏感** ✓（I19 ✓）。
pub fn is_sensitive_key(key: &str) -> bool {
    let lower = key.trim().to_lowercase();
    SENSITIVE_KEYS.contains(&lower.as_str())
}

/// 渲染 **键值对** ✓（I19 ✓ —— 按**名字典序** ✓）。
pub fn render_params(params: &BTreeMap<String, String>) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(params.len());
    for (key, value) in params {
        let shown = if is_sensitive_key(key) {
            "***".to_string()
        } else {
            value.clone()
        };
        parts.push(format!("{}={}", key, shown));
    }
    parts.join(", ")
}

/// 判 **地址是否合法** ✓（I02 ✓ —— 恰好一个 `@` ✓ —— 域名含点 ✓）。
pub fn is_valid_address(address: &str) -> bool {
    let trimmed = address.trim();
    if trimmed.is_empty() {
        return false;
    }
    let parts: Vec<&str> = trimmed.split('@').collect();
    if parts.len() != 2 {
        return false;
    }
    if parts[0].is_empty() || parts[1].is_empty() {
        return false;
    }
    parts[1].contains('.')
}

/// 判 **是否含换行** ✓（I09 ✓）。
pub fn has_injection(value: &str) -> bool {
    value.contains('\r') || value.contains('\n')
}

/// 截断 **主题** ✓（I04 ✓ —— 按**字符数** ✓）。
pub fn truncate_subject(subject: &str) -> String {
    if subject.chars().count() <= MAX_SUBJECT_LENGTH {
        return subject.to_string();
    }
    subject.chars().take(MAX_SUBJECT_LENGTH).collect()
}

/// 渲染 **模板** ✓（I10 ✓ —— 缺失占位符**原样保留** ✓）。
pub fn render_template(template: &str, params: &BTreeMap<String, String>) -> String {
    let mut out = template.to_string();
    for (key, value) in params {
        out = out.replace(&format!("{{{}}}", key), value);
    }
    out
}

/// 转义 **HTML** ✓（I11 ✓ —— **先转义 `&`** ✓）。
pub fn escape_html(raw: &str) -> String {
    let out = raw.replace('&', "&amp;");
    let out = out.replace('<', "&lt;");
    let out = out.replace('>', "&gt;");
    let out = out.replace('"', "&quot;");
    out.replace('\'', "&#39;")
}

/// 归一 **重试次数** ✓（I16 ✓）。
pub fn normalize_retries(retries: i64) -> i64 {
    if retries < 0 {
        return 0;
    }
    retries.min(MAX_RETRIES)
}

/// 归一 **频率上限** ✓（I17 ✓ —— 0 表示不限制 ✓）。
pub fn normalize_rate(rate: i64) -> i64 {
    if rate < 0 {
        return 0;
    }
    rate.min(MAX_RATE_PER_MINUTE)
}

/// 归一 **地址列表** ✓（I01 ✓ —— 去空白 ✓ —— 忽略空项 ✓）。
pub fn normalize_addresses(items: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

/// 把 **传输层错误**映射成统一码 ✓（I14 ✓）。
pub fn map_transport_error(message: &str) -> Code {
    let lower = message.to_lowercase();
    if lower.contains("reject") || lower.contains("550") {
        return CODE_SMTP_REJECTED;
    }
    CODE_SMTP_UNAVAILABLE
}

/// **附件** ✓（I06/I07 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Attachment {
    /// 文件名 ✓。
    pub filename: String,
    /// 字节数 ✓。
    pub size: usize,
}

/// **邮件** ✓（I01 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Mail {
    /// 发件人 ✓。
    pub from: String,
    /// 收件人 ✓。
    pub to: Vec<String>,
    /// 抄送 ✓。
    pub cc: Vec<String>,
    /// 密送 ✓。
    pub bcc: Vec<String>,
    /// 回复地址 ✓。
    pub reply_to: String,
    /// 主题 ✓。
    pub subject: String,
    /// 纯文本正文 ✓。
    pub text: String,
    /// HTML 正文 ✓。
    pub html: String,
    /// 附件列表 ✓。
    pub attachments: Vec<Attachment>,
    /// 幂等键 ✓。
    pub idempotent_key: String,
    /// 重试次数 ✓。
    pub retries: i64,
    /// 任务参数 ✓。
    pub params: BTreeMap<String, String>,
}

/// **发送结果** ✓（I13/I15 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Result {
    /// 状态 ✓。
    pub status: String,
    /// 错误码 ✓。
    pub code: String,
    /// 错误信息 ✓。
    pub message: String,
}

/// 校验并**构建邮件** ✓（I01~I09/I12/I15 ✓）。
pub fn build(mut mail: Mail) -> (Option<Mail>, Code) {
    if mail.idempotent_key.len() > MAX_IDEMPOTENT_KEY_LENGTH {
        return (None, CODE_INVALID_IDEMPOTENT_KEY);
    }
    if has_injection(&mail.subject) || has_injection(&mail.from) || has_injection(&mail.reply_to) {
        return (None, CODE_HEADER_INJECTION);
    }
    for item in mail.to.iter().chain(mail.cc.iter()).chain(mail.bcc.iter()) {
        if has_injection(item) {
            return (None, CODE_HEADER_INJECTION);
        }
    }
    mail.from = mail.from.trim().to_string();
    mail.subject = mail.subject.trim().to_string();
    mail.reply_to = mail.reply_to.trim().to_string();
    mail.to = normalize_addresses(&mail.to);
    mail.cc = normalize_addresses(&mail.cc);
    mail.bcc = normalize_addresses(&mail.bcc);
    if !is_valid_address(&mail.from) {
        return (None, CODE_INVALID_ADDRESS);
    }
    for group in [&mail.to, &mail.cc, &mail.bcc] {
        if group.len() > MAX_RECIPIENTS {
            return (None, CODE_TOO_MANY_RECIPIENTS);
        }
        for item in group.iter() {
            if !is_valid_address(item) {
                return (None, CODE_INVALID_ADDRESS);
            }
        }
    }
    if mail.to.is_empty() && mail.cc.is_empty() && mail.bcc.is_empty() {
        return (None, CODE_INVALID_ADDRESS);
    }
    if mail.text.is_empty() && mail.html.is_empty() {
        return (None, CODE_INVALID_CONTENT);
    }
    if mail.text.len() + mail.html.len() > MAX_BODY_BYTES {
        return (None, CODE_BODY_TOO_LARGE);
    }
    if mail.attachments.len() > MAX_ATTACHMENTS {
        return (None, CODE_TOO_MANY_ATTACHMENTS);
    }
    for item in &mail.attachments {
        if item.size > MAX_ATTACHMENT_BYTES {
            return (None, CODE_ATTACHMENT_TOO_LARGE);
        }
    }
    mail.subject = truncate_subject(&mail.subject);
    mail.retries = normalize_retries(mail.retries);
    (Some(mail), CODE_OK)
}

/// 判 **内容类型** ✓（I08 ✓）。
pub fn content_type(mail: &Option<Mail>) -> &'static str {
    match mail {
        Some(value) if !value.html.is_empty() => CONTENT_HTML,
        _ => CONTENT_TEXT,
    }
}

/// 合并 **收件人** ✓（I12 ✓ —— 顺序 to→cc→bcc ✓）。
pub fn merged_recipients(mail: &Option<Mail>) -> Vec<String> {
    match mail {
        Some(value) => {
            let mut out = Vec::with_capacity(value.to.len() + value.cc.len() + value.bcc.len());
            out.extend(value.to.iter().cloned());
            out.extend(value.cc.iter().cloned());
            out.extend(value.bcc.iter().cloned());
            out
        }
        None => Vec::new(),
    }
}

/// **发送器** ✓（I13/I15/I17/I18 ✓ —— 核心只管状态判定 ✓）。
#[derive(Debug, Default)]
pub struct Sender {
    seen: HashSet<String>,
    sent_count: i64,
    rate_limit: i64,
}

impl Sender {
    /// 造发送器 ✓。
    pub fn new(rate_limit: i64) -> Self {
        Sender {
            seen: HashSet::new(),
            sent_count: 0,
            rate_limit: normalize_rate(rate_limit),
        }
    }

    /// 发送 **一封**邮件 ✓（I13/I15/I17 ✓）。
    pub fn send(&mut self, mail: &Mail, transport: Option<&dyn Fn(&Mail) -> String>) -> Result {
        if !mail.idempotent_key.is_empty() {
            if self.seen.contains(&mail.idempotent_key) {
                return Result {
                    status: STATUS_SKIPPED.to_string(),
                    code: CODE_DUPLICATED.to_string(),
                    message: "幂等命中".to_string(),
                };
            }
            self.seen.insert(mail.idempotent_key.clone());
        }
        if self.rate_limit > 0 && self.sent_count >= self.rate_limit {
            return Result {
                status: STATUS_FAILED.to_string(),
                code: CODE_RATE_LIMITED.to_string(),
                message: "超出频率限制".to_string(),
            };
        }
        self.sent_count += 1;
        if let Some(transport) = transport {
            let error = transport(mail);
            if !error.is_empty() {
                return Result {
                    status: STATUS_FAILED.to_string(),
                    code: map_transport_error(&error).to_string(),
                    message: error,
                };
            }
        }
        Result {
            status: STATUS_SUCCESS.to_string(),
            code: CODE_OK.to_string(),
            message: String::new(),
        }
    }

    /// 批量 **发送** ✓（I18 ✓ —— 部分失败不影响其它 ✓）。
    pub fn batch_send(
        &mut self,
        mails: &[Mail],
        transport: Option<&dyn Fn(&Mail) -> String>,
    ) -> Vec<Result> {
        let mut out: Vec<Result> = Vec::with_capacity(mails.len());
        for mail in mails {
            out.push(self.send(mail, transport));
        }
        out
    }
}

/// 汇总 **批量状态** ✓（I18 ✓ —— 有失败则 `FAILED` ✓）。
pub fn batch_status(results: &[Result]) -> &'static str {
    for item in results {
        if item.status == STATUS_FAILED {
            return STATUS_FAILED;
        }
    }
    if results.is_empty() {
        return STATUS_SUCCESS;
    }
    for item in results {
        if item.status == STATUS_SKIPPED {
            return STATUS_SKIPPED;
        }
    }
    STATUS_SUCCESS
}
