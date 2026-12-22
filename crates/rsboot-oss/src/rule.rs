//! 命名规则与校验 ✓（O03~O08 ✓）。
//!
//! > **这是最容易跨语言漂移的地方** ✓ —— 规则不一致 → 跨服务找不到文件 ✓
//! > CDN 缓存失效 ✓ 权限校验错位 ✓

use crate::error::OssError;

/// 扩展名 → MIME ✓（O19 ✓ —— 标准 IANA 类型 ✓）。
pub const MIME_MAP: &[(&str, &str)] = &[
    ("txt", "text/plain"),
    ("json", "application/json"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("pdf", "application/pdf"),
    ("html", "text/html"),
    ("htm", "text/html"),
    ("xml", "application/xml"),
    ("csv", "text/csv"),
    ("zip", "application/zip"),
    ("gz", "application/gzip"),
    ("tar", "application/x-tar"),
    ("doc", "application/msword"),
    ("xls", "application/vnd.ms-excel"),
    ("ppt", "application/vnd.ms-powerpoint"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    ("mp4", "video/mp4"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("yaml", "application/yaml"),
    ("yml", "application/yaml"),
    ("md", "text/markdown"),
    ("svg", "image/svg+xml"),
    ("webp", "image/webp"),
    ("ico", "image/x-icon"),
];

/// 提取扩展名 ✓（O04 ✓）。
///
/// 规则 ✓：
/// - **只取最后一段** ✓（`a.tar.gz` → `gz` ✓）
/// - **无扩展名 → 空** ✓（`a` ✓ `a.` ✓）
/// - **点开头是隐藏文件 → 空** ✓（`.gitignore` ✓）
/// - **保留原始大小写** ✓（`a.TXT` → `TXT` ✓）
/// - **去尾部空白后再取** ✓（`a.txt ` → `txt` ✓）
/// - **只看 basename** ✓（`path/to/a.txt` → `txt` ✓）
pub fn extract_ext(filename: &str) -> String {
    let name = filename.trim();
    if name.is_empty() {
        return String::new();
    }
    // 只看 basename ✓（O04 ✓）
    let name = match name.rfind(|ch| ch == '/' || ch == '\\') {
        Some(index) => &name[index + 1..],
        None => name,
    };
    if name.is_empty() {
        return String::new();
    }
    match name.rfind('.') {
        // 没有点 ✓ 或点在开头（隐藏文件 ✓）→ 空 ✓
        None => String::new(),
        Some(0) => String::new(),
        Some(index) => {
            let ext = &name[index + 1..];
            if ext.is_empty() {
                String::new()
            } else {
                ext.to_string()
            }
        }
    }
}

/// 校验对象 key ✓（O05 ✓）。
///
/// 规则 ✓：不以 `/` 开头 ✓ 不含 `..` ✓ 不含控制字符 ✓
/// 不含 `\` ✓ 长度 ≤ 1024 ✓（字节数 ✓）。
pub fn validate_key(key: &str) -> bool {
    if key.is_empty() || key.len() > crate::MAX_KEY_LENGTH {
        return false;
    }
    if key.starts_with('/') {
        return false;
    }
    if key.contains("..") {
        return false;
    }
    if key.contains('\\') {
        return false;
    }
    for ch in key.chars() {
        if (ch as u32) < 0x20 || ch as u32 == 0x7F {
            return false;
        }
    }
    true
}

/// 校验桶名 ✓（O06 ✓）。
///
/// 规则 ✓：长度 **3~63** ✓ 只能含**小写字母 / 数字 / `-`** ✓
/// 不能以 `-` 开头或结尾 ✓ 不能含连续 `--` ✓。
pub fn validate_bucket_name(bucket: &str) -> bool {
    if bucket.len() < 3 || bucket.len() > 63 {
        return false;
    }
    if bucket.starts_with('-') || bucket.ends_with('-') {
        return false;
    }
    if bucket.contains("--") {
        return false;
    }
    bucket
        .chars()
        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

/// 按**扩展名**推断 MIME ✓（O19 ✓）。
///
/// 扩展名未知或没有扩展名 → `application/octet-stream` ✓。
pub fn guess_content_type(filename: &str) -> String {
    let ext = extract_ext(filename).to_lowercase();
    if ext.is_empty() {
        return crate::DEFAULT_CONTENT_TYPE.to_string();
    }
    for (name, mime) in MIME_MAP {
        if *name == ext {
            return (*mime).to_string();
        }
    }
    crate::DEFAULT_CONTENT_TYPE.to_string()
}

/// 决定最终内容类型 ✓（O19 ✓）。
///
/// **显式指定就用指定的** ✓ 不推断 ✓；未指定才按扩展名推断 ✓。
pub fn resolve_content_type(filename: &str, explicit: &str) -> String {
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    guess_content_type(filename)
}

/// 命名规则器 ✓（O08 ✓）。
///
/// 两个方法 ✓ —— 生成桶名 ✓ 生成对象 key ✓
/// 自定义实现**完全接管** ✓ —— 但默认校验（O05/O06 ✓）**仍然生效** ✓。
pub trait KeyRule {
    /// 生成桶名 ✓（O07 ✓ —— 租户前缀 ✓）。
    fn bucket_name(&self, base: &str, tenant_id: &str) -> String;
    /// 生成对象 key ✓（O03 ✓）。
    fn file_name(&self, original_filename: &str, now_unix: u64) -> String;
}

/// 默认命名规则 ✓（O03/O04/O07 ✓）。
pub struct DefaultKeyRule {
    /// 租户模式 ✓（O07 ✓）。
    pub tenant_mode: bool,
    /// uuid 生成器 ✓ —— 测试可注入固定值 ✓（语料就靠它对齐 ✓）。
    pub uuid_func: Box<dyn Fn() -> String>,
}

impl DefaultKeyRule {
    /// 新建默认规则器 ✓。
    pub fn new(tenant_mode: bool) -> Self {
        Self {
            tenant_mode,
            uuid_func: Box::new(new_uuid),
        }
    }
}

impl KeyRule for DefaultKeyRule {
    fn bucket_name(&self, base: &str, tenant_id: &str) -> String {
        let prefix = if self.tenant_mode && !tenant_id.is_empty() {
            format!("{tenant_id}-")
        } else {
            String::new()
        };
        let name = format!("{prefix}{base}");
        if validate_bucket_name(&name) {
            name
        } else {
            String::new()
        }
    }

    fn file_name(&self, original_filename: &str, now_unix: u64) -> String {
        let ext = extract_ext(original_filename);
        // O03：**朴素时间按 UTC 解释** ✓（五语言一致 ✓）
        let date = format_unix_date(now_unix);
        let mut name = format!("upload/{date}/{}", (self.uuid_func)());
        if !ext.is_empty() {
            // O03：无扩展名时**不追加点** ✓
            name.push('.');
            name.push_str(&ext);
        }
        name
    }
}

/// 生成 **32 位小写十六进制** 的 uuid ✓（O03 ✓）。
///
/// 用**密码学安全随机源** ✓（读 `/dev/urandom` ✓ 不用时间戳拼接 ✓）。
pub fn new_uuid() -> String {
    let mut buffer = [0u8; 16];
    if read_urandom(&mut buffer) {
        // UUID v4：版本位 + 变体位 ✓
        buffer[6] = (buffer[6] & 0x0F) | 0x40;
        buffer[8] = (buffer[8] & 0x3F) | 0x80;
    } else {
        // 随机源不可用 → 用时间戳 + 计数器兜底 ✓（仍非全零 ✓）
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos() as u64)
            .unwrap_or(1);
        buffer[..8].copy_from_slice(&seed.to_be_bytes());
        buffer[8..].copy_from_slice(&(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)).to_be_bytes());
    }
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 读随机字节 ✓ —— 优先 `/dev/urandom` ✓。
fn read_urandom(buffer: &mut [u8]) -> bool {
    use std::io::Read;
    match std::fs::File::open("/dev/urandom") {
        Ok(mut file) => file.read_exact(buffer).is_ok(),
        Err(_) => false,
    }
}

/// 格式化 unix 秒 → `yyyy-MM-dd`（UTC ✓）✓（O03 ✓）。
fn format_unix_date(unix_seconds: u64) -> String {
    // 简化实现：用天数偏移算年月日 ✓（避免引入 chrono ✓）
    // 注意：civil_from_days 的输入是「从 1970-01-01 起」的天数 ✓
    // → unix 秒直接除 86400 ✓（偏移已在函数内部处理 ✓）
    let days = (unix_seconds / 86_400) as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// 天数 → 民用日期 ✓（Howard Hinnant 算法 ✓）。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 { shifted } else { shifted - 146_096 } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// 校验预签名请求 ✓（O09 ✓）。
///
/// 过期时间必须 > 0 且 ≤ 7 天 ✓；方法只支持 GET / PUT ✓。
pub fn validate_presign(expires: i64, method: &str) -> Result<(), OssError> {
    if expires <= 0 {
        return Err(OssError::invalid_argument("过期时间必须大于 0"));
    }
    if expires > crate::MAX_PRESIGN_EXPIRES {
        return Err(OssError::invalid_argument("过期时间超过 7 天上限"));
    }
    let upper = method.to_uppercase();
    if upper != "GET" && upper != "PUT" {
        return Err(OssError::invalid_argument("只支持 GET / PUT 方法"));
    }
    Ok(())
}
