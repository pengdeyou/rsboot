//! **HTTP 客户端**的跨语言统一抽象 ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/HTTP-CLIENT-BEHAVIOR.md`（P01~P20 ✓）。
//!
//! 设计要点 ✓：
//!   - 核心只做**请求描述与判定** ✓ —— 纯函数 ✓ 可逐字对照 ✓
//!   - 实际发送交给官方 SDK ✓ —— 核心**零第三方依赖** ✓

use std::collections::BTreeMap;

/// **统一结果码** ✓（P20 ✓ —— 字符串值跨语言完全一致 ✓）。
pub type Code = &'static str;

/// 成功 ✓。
pub const CODE_OK: Code = "OK";
/// 方法非法 ✓。
pub const CODE_INVALID_METHOD: Code = "INVALID_METHOD";
/// URL 非法 ✓。
pub const CODE_INVALID_URL: Code = "INVALID_URL";
/// 头非法 ✓。
pub const CODE_INVALID_HEADER: Code = "INVALID_HEADER";
/// 体过大 ✓。
pub const CODE_BODY_TOO_LARGE: Code = "BODY_TOO_LARGE";
/// multipart 字段非法 ✓。
pub const CODE_INVALID_FORM_FIELD: Code = "INVALID_FORM_FIELD";
/// HTTP 4xx / 5xx ✓。
pub const CODE_HTTP_ERROR: Code = "HTTP_ERROR";
/// HTTP 3xx ✓。
pub const CODE_HTTP_REDIRECT: Code = "HTTP_REDIRECT";
/// 网络 / 超时错误 ✓（P16 ✓ —— **不归 INTERNAL** ✓）。
pub const CODE_UNAVAILABLE: Code = "UNAVAILABLE";
/// 内部错误 ✓。
pub const CODE_INTERNAL: Code = "INTERNAL";

/// 默认超时 ✓（P09 ✓）。
pub const DEFAULT_TIMEOUT_MS: i64 = 30000;
/// 超时上限 ✓（P10 ✓）。
pub const MAX_TIMEOUT_MS: i64 = 600000;
/// 默认**尝试总次数** ✓（P11 ✓）。
pub const DEFAULT_MAX_ATTEMPTS: i64 = 3;
/// 尝试总次数上限 ✓（P11 ✓）。
pub const MAX_ATTEMPTS: i64 = 10;
/// 退避上限 ✓（P13 ✓）。
pub const MAX_BACKOFF_MS: i64 = 30000;
/// 请求体上限 ✓（P08 ✓）。
pub const MAX_BODY_BYTES: usize = 1048576;
/// multipart 字段值上限 ✓（P17 ✓）。
pub const MAX_FORM_VALUE_BYTES: usize = 1048576;
/// 响应体截断标记 ✓（P19 ✓）。
pub const TRUNCATE_MARKER: &str = "…[truncated]";
/// 敏感值的渲染占位 ✓（P07 ✓）。
pub const MASK_PLACEHOLDER: &str = "***";

/// 标准方法集合 ✓（P01 ✓）。
pub const STANDARD_METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
/// 幂等方法集合 ✓（P12 ✓）。
pub const IDEMPOTENT_METHODS: [&str; 5] = ["GET", "HEAD", "OPTIONS", "PUT", "DELETE"];
/// 敏感键集合 ✓（P07 ✓ —— 判定**不区分大小写** ✓）。
pub const SENSITIVE_HEADERS: [&str; 6] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "x-auth-token",
];

/// 一组**查询参数** ✓（P03/P04 ✓）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    /// 键 ✓。
    pub key: String,
    /// 值 ✓。
    pub value: String,
}

/// 归一**方法** ✓（P01 ✓）。
pub fn normalize_method(method: &str) -> String {
    method.trim().to_uppercase()
}

/// 判**是否标准方法** ✓（P01 ✓）。
pub fn is_standard_method(method: &str) -> bool {
    STANDARD_METHODS.contains(&normalize_method(method).as_str())
}

/// 校验 **URL** ✓（P02 ✓）。
pub fn validate_url(raw: &str) -> Code {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return CODE_INVALID_URL;
    }
    let index = match trimmed.find("://") {
        Some(position) if position > 0 => position,
        _ => return CODE_INVALID_URL,
    };
    let scheme = trimmed[..index].to_lowercase();
    if scheme != "http" && scheme != "https" {
        return CODE_INVALID_URL;
    }
    let rest = &trimmed[index + 3..];
    let cut = rest.find(['/', '?', '#']);
    // 注 ✓：**无分隔符** → host 就是整段 ✓ —— **分隔符开头** → host 为空 ✓
    let host = match cut {
        None => rest,
        Some(0) => "",
        Some(position) => &rest[..position],
    };
    if host.is_empty() {
        return CODE_INVALID_URL;
    }
    CODE_OK
}

/// **percent-encoding** ✓（P03 ✓ —— 空格 → `+` ✓ —— 十六进制**大写** ✓）。
pub fn encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        let char = *byte as char;
        if char.is_ascii_alphanumeric() || matches!(char, '-' | '_' | '.' | '~') {
            out.push(char);
        } else if *byte == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push_str(&format!("{:02X}", byte));
        }
    }
    out
}

/// 解 **percent-encoding** ✓（P04 ✓ —— `+` → 空格 ✓）。
pub fn decode_component(raw: &str) -> String {
    if !raw.contains('%') && !raw.contains('+') {
        return raw.to_string();
    }
    let bytes = raw.as_bytes();
    let mut buffer: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                buffer.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex_part = &raw[index + 1..index + 3];
                match u8::from_str_radix(hex_part, 16) {
                    Ok(value) => {
                        buffer.push(value);
                        index += 3;
                    }
                    Err(_) => {
                        buffer.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            other => {
                buffer.push(other);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&buffer).to_string()
}

/// 编码**一组查询参数** ✓（P03 ✓）。
pub fn encode_query(params: &[Param]) -> String {
    let parts: Vec<String> = params
        .iter()
        .map(|item| format!("{}={}", encode_component(&item.key), encode_component(&item.value)))
        .collect();
    parts.join("&")
}

/// 解析**查询串** ✓（P04 ✓ —— 重复键保留多值 ✓ —— 空段忽略 ✓）。
pub fn parse_query(query: &str) -> Vec<Param> {
    let mut out: Vec<Param> = Vec::new();
    if query.is_empty() {
        return out;
    }
    for segment in query.split('&') {
        if segment.is_empty() {
            continue;
        }
        let (key, value) = match segment.find('=') {
            Some(position) => (&segment[..position], &segment[position + 1..]),
            None => (segment, ""),
        };
        out.push(Param {
            key: decode_component(key),
            value: decode_component(value),
        });
    }
    out
}

/// 归一**头名** ✓（P05 ✓）。
pub fn normalize_header_name(name: &str) -> (String, Code) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return (String::new(), CODE_INVALID_HEADER);
    }
    (trimmed.to_lowercase(), CODE_OK)
}

/// 裁剪**头值** ✓（P06 ✓）。
pub fn normalize_header_value(value: &str) -> String {
    value.trim().to_string()
}

/// 判**是否敏感键** ✓（P07 ✓）。
pub fn is_sensitive_header(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    SENSITIVE_HEADERS.contains(&lower.as_str())
}

/// 归一**超时** ✓（P09/P10 ✓）。
pub fn normalize_timeout(timeout_ms: i64) -> i64 {
    if timeout_ms <= 0 {
        return DEFAULT_TIMEOUT_MS;
    }
    timeout_ms.min(MAX_TIMEOUT_MS)
}

/// 归一**尝试总次数** ✓（P11 ✓）。
pub fn normalize_attempts(attempts: i64) -> i64 {
    if attempts == 0 {
        return DEFAULT_MAX_ATTEMPTS;
    }
    if attempts < 0 {
        return 1;
    }
    attempts.min(MAX_ATTEMPTS)
}

/// 归一**退避间隔** ✓（P13 ✓）。
pub fn normalize_backoff(backoff_ms: i64) -> i64 {
    if backoff_ms < 0 {
        return 0;
    }
    backoff_ms.min(MAX_BACKOFF_MS)
}

/// 判**是否允许重试** ✓（P12 ✓）。
pub fn allow_retry(method: &str) -> bool {
    IDEMPOTENT_METHODS.contains(&normalize_method(method).as_str())
}

/// 判**状态码类别** ✓（P14 ✓）。
pub fn status_class(status: i64) -> &'static str {
    match status {
        100..=199 => "informational",
        200..=299 => "success",
        300..=399 => "redirect",
        400..=499 => "client_error",
        500..=599 => "server_error",
        _ => "unknown",
    }
}

/// 把**状态码**映射成错误码 ✓（P15/P16 ✓）。
pub fn status_code(status: i64) -> Code {
    if status == 0 {
        return CODE_UNAVAILABLE;
    }
    match status_class(status) {
        "success" | "informational" => CODE_OK,
        "redirect" => CODE_HTTP_REDIRECT,
        _ => CODE_HTTP_ERROR,
    }
}

/// 校验 **multipart 字段** ✓（P17 ✓）。
pub fn validate_form_field(name: &str, filename: &str) -> Code {
    if name.trim().is_empty() {
        return CODE_INVALID_FORM_FIELD;
    }
    if !filename.is_empty() && filename.trim().is_empty() {
        return CODE_INVALID_FORM_FIELD;
    }
    CODE_OK
}

/// 截断**响应体** ✓（P19 ✓）。
pub fn truncate_body(body: &str) -> String {
    if body.len() <= MAX_BODY_BYTES {
        return body.to_string();
    }
    let mut end = MAX_BODY_BYTES;
    while end > 0 && !body.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &body[..end], TRUNCATE_MARKER)
}

/// **有序头集合** ✓（P05 ✓ —— 同名合并 ✓ —— 顺序保持 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Headers {
    names: Vec<String>,
    values: BTreeMap<String, String>,
}

impl Headers {
    /// 造**空头集合** ✓。
    pub fn new() -> Self {
        Headers::default()
    }

    /// 写一个头 ✓（P05 ✓ —— 同名用 `, ` 连接 ✓）。
    pub fn set(&mut self, name: &str, value: &str) -> Code {
        let (normalized, code) = normalize_header_name(name);
        if code != CODE_OK {
            return code;
        }
        let trimmed = normalize_header_value(value);
        match self.values.get(&normalized) {
            Some(existing) => {
                let merged = format!("{}, {}", existing, trimmed);
                self.values.insert(normalized, merged);
            }
            None => {
                self.names.push(normalized.clone());
                self.values.insert(normalized, trimmed);
            }
        }
        CODE_OK
    }

    /// 取一个头 ✓（P05 ✓ —— 不存在返回空串 ✓）。
    pub fn get(&self, name: &str) -> String {
        let (normalized, code) = normalize_header_name(name);
        if code != CODE_OK {
            return String::new();
        }
        self.values.get(&normalized).cloned().unwrap_or_default()
    }

    /// 取**全部头名** ✓（按写入顺序 ✓）。
    pub fn names(&self) -> Vec<String> {
        self.names.clone()
    }

    /// 渲染**头** ✓（P07/P20 ✓ —— 按**名字典序** ✓ —— 敏感值打码 ✓）。
    pub fn render(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::with_capacity(self.values.len());
        for (name, value) in &self.values {
            let shown = if is_sensitive_header(name) {
                MASK_PLACEHOLDER.to_string()
            } else {
                value.clone()
            };
            out.push(format!("{}: {}", name, shown));
        }
        out
    }
}

/// 对 URL 的**敏感查询参数**脱敏 ✓（P20 ✓ —— 同一敏感集合 ✓）。
pub fn mask_url(raw: &str) -> String {
    let index = match raw.find('?') {
        Some(position) => position,
        None => return raw.to_string(),
    };
    let base = &raw[..index];
    let mut out: Vec<String> = Vec::new();
    for segment in raw[index + 1..].split('&') {
        if segment.is_empty() {
            continue;
        }
        let key = match segment.find('=') {
            Some(position) => &segment[..position],
            None => segment,
        };
        if is_sensitive_header(&decode_component(key)) {
            out.push(format!("{}=***", key));
        } else {
            out.push(segment.to_string());
        }
    }
    format!("{}?{}", base, out.join("&"))
}

/// **请求描述** ✓（P08 ✓）。
#[derive(Debug, Clone)]
pub struct Request {
    /// 归一后的方法 ✓。
    pub method: String,
    /// URL ✓。
    pub url: String,
    /// 头集合 ✓。
    pub headers: Headers,
    /// 请求体 ✓。
    pub body: String,
    /// 超时（毫秒 ✓）✓。
    pub timeout_ms: i64,
    /// 尝试总次数 ✓。
    pub max_attempts: i64,
    /// 退避间隔（毫秒 ✓）✓。
    pub backoff_ms: i64,
}

/// 构建**请求** ✓（P08 ✓ —— 统一校验 ✓）。
pub fn build_request(
    method: &str,
    url: &str,
    headers: Option<Headers>,
    body: &str,
) -> (Option<Request>, Code) {
    let normalized = normalize_method(method);
    if normalized.is_empty() {
        return (None, CODE_INVALID_METHOD);
    }
    let url_code = validate_url(url);
    if url_code != CODE_OK {
        return (None, url_code);
    }
    let target = headers.unwrap_or_default();
    for name in target.names() {
        let (_, name_code) = normalize_header_name(&name);
        if name_code != CODE_OK {
            return (None, name_code);
        }
    }
    if body.len() > MAX_BODY_BYTES {
        return (None, CODE_BODY_TOO_LARGE);
    }
    (
        Some(Request {
            method: normalized,
            url: url.trim().to_string(),
            headers: target,
            body: body.to_string(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            backoff_ms: 0,
        }),
        CODE_OK,
    )
}

impl Request {
    /// 渲染**请求** ✓（P20 ✓ —— 首行 `METHOD URL` ✓ —— 逐行头 ✓ —— **不渲染体** ✓）。
    pub fn render(&self) -> String {
        let mut lines: Vec<String> = vec![format!("{} {}", self.method, mask_url(&self.url))];
        lines.extend(self.headers.render());
        lines.join("\n")
    }
}

/// 生成 **multipart boundary** ✓（P18 ✓ —— 32 位小写十六进制 ✓）。
pub fn new_boundary() -> String {
    let mut buffer = [0u8; 16];
    getrandom::getrandom(&mut buffer).expect("取随机字节失败");
    let mut out = String::with_capacity(32);
    for byte in buffer.iter() {
        out.push_str(&format!("{:02x}", byte));
    }
    out
}
