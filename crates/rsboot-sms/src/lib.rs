//! 跨语言短信的统一抽象 ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/SMS-BEHAVIOR.md`（S01~S20 ✓）。
//!
//! 设计意图 ✓：**验证码语义是短信里最容易漂移、也最影响安全的部分** ✓ ——
//! 缓存键 ✓ 一次性消费 ✓ 错误次数 ✓ 冷却 ✓ 比对方式 ✓ 全部跨语言统一 ✓。

pub mod memory;

use std::collections::HashMap;
use std::sync::OnceLock;

/// 默认验证码长度 ✓（S08 ✓）。
pub const DEFAULT_CODE_LENGTH: usize = 6;
/// 验证码**最短长度** ✓（S08 ✓）。
pub const MIN_CODE_LENGTH: usize = 4;
/// 验证码**最长长度** ✓（S08 ✓）。
pub const MAX_CODE_LENGTH: usize = 8;
/// 默认有效期（秒 ✓）✓（S10 ✓）。
pub const DEFAULT_CODE_TTL: i64 = 300;
/// 默认最大错误次数 ✓（S12 ✓）。
pub const DEFAULT_MAX_ATTEMPTS: i32 = 5;
/// 默认重发冷却（秒 ✓）✓（S13 ✓）。
pub const DEFAULT_RESEND_COOLDOWN: i64 = 60;
/// 单次发送号码上限 ✓（S07 ✓）。
pub const DEFAULT_MAX_PHONES: usize = 100;
/// 模板参数个数上限 ✓（S06 ✓）。
pub const DEFAULT_MAX_PARAMS: usize = 10;
/// 验证码字符集 ✓（S08 ✓ —— 数字 ✓ 去掉易混的 `0` `1` ✓）。
pub const CODE_CHARSET: &str = "23456789";
/// 验证码缓存键前缀 ✓（S09 ✓）。
pub const CODE_KEY_PREFIX: &str = "sms:code";

/// 统一状态码 ✓（S04 ✓）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// 成功 ✓。
    Ok,
    /// 参数不合法 ✓（S04/S06 ✓）。
    InvalidParam,
    /// 手机号格式非法 ✓（S04/S05 ✓）。
    InvalidPhone,
    /// 模板不存在或未审批 ✓（S04/S17 ✓）。
    InvalidTemplate,
    /// 触发限流 ✓（S04 ✓ —— **可重试** ✓）。
    Throttled,
    /// 余额 / 配额耗尽 ✓（S04 ✓ —— 不可重试 ✓）。
    QuotaExceeded,
    /// 凭证无效 ✓（S04/S19 ✓）。
    InvalidCredentials,
    /// 网关不可用 ✓（S04 ✓ —— **可重试** ✓）。
    Unavailable,
    /// 其他未分类 ✓（S04 ✓）。
    Internal,
    /// 验证码不匹配 ✓（S15 ✓）。
    CodeInvalid,
    /// 验证码过期 ✓（S15 ✓）。
    CodeExpired,
    /// 错误次数超限已锁定 ✓（S15 ✓）。
    CodeLocked,
    /// 没发过验证码 ✓（S15 ✓）。
    CodeNotFound,
    /// 重发冷却中 ✓（S15 ✓）。
    CodeCooldown,
}

impl Code {
    /// 统一码的字面量 ✓（跨语言比对用 ✓）。
    pub fn as_str(&self) -> &'static str {
        match self {
            Code::Ok => "OK",
            Code::InvalidParam => "INVALID_PARAM",
            Code::InvalidPhone => "INVALID_PHONE",
            Code::InvalidTemplate => "INVALID_TEMPLATE",
            Code::Throttled => "THROTTLED",
            Code::QuotaExceeded => "QUOTA_EXCEEDED",
            Code::InvalidCredentials => "INVALID_CREDENTIALS",
            Code::Unavailable => "UNAVAILABLE",
            Code::Internal => "INTERNAL",
            Code::CodeInvalid => "CODE_INVALID",
            Code::CodeExpired => "CODE_EXPIRED",
            Code::CodeLocked => "CODE_LOCKED",
            Code::CodeNotFound => "CODE_NOT_FOUND",
            Code::CodeCooldown => "CODE_COOLDOWN",
        }
    }
}

impl Code {
    /// 从**统一码字符串**构造 ✓（跨语言语料比对用 ✓）。
    pub fn from_str(value: &str) -> Code {
        match value {
            "OK" => Code::Ok,
            "INVALID_PARAM" => Code::InvalidParam,
            "INVALID_PHONE" => Code::InvalidPhone,
            "INVALID_TEMPLATE" => Code::InvalidTemplate,
            "THROTTLED" => Code::Throttled,
            "QUOTA_EXCEEDED" => Code::QuotaExceeded,
            "INVALID_CREDENTIALS" => Code::InvalidCredentials,
            "UNAVAILABLE" => Code::Unavailable,
            "INTERNAL" => Code::Internal,
            "CODE_INVALID" => Code::CodeInvalid,
            "CODE_EXPIRED" => Code::CodeExpired,
            "CODE_LOCKED" => Code::CodeLocked,
            "CODE_NOT_FOUND" => Code::CodeNotFound,
            "CODE_COOLDOWN" => Code::CodeCooldown,
            _ => Code::Internal,
        }
    }
}

impl std::fmt::Display for Code {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 短信错误 ✓（S04 ✓）。
#[derive(Debug, Clone)]
pub struct SmsError {
    /// 统一状态码 ✓（S04 ✓）。
    pub code: Code,
    /// 人类可读描述 ✓。
    pub message: String,
}

impl SmsError {
    /// 造一个短信错误 ✓。
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for SmsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "sms: {}: {}", self.code, self.message)
    }
}

impl std::error::Error for SmsError {}

/// 厂商码 → 统一码 ✓（S19 ✓）—— key 用**小写**匹配 ✓。
fn vendor_map() -> &'static HashMap<&'static str, Code> {
    static MAP: OnceLock<HashMap<&'static str, Code>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::new();
        for key in ["ok", "success", "delivered"] {
            map.insert(key, Code::Ok);
        }
        for key in [
            "invalidparameter",
            "invalidparameters",
            "invalidparam",
            "invalidrequest",
            "malformedparameter",
        ] {
            map.insert(key, Code::InvalidParam);
        }
        for key in [
            "templatenotfound",
            "templatemiss",
            "templateisnotexist",
            "isv.sms_template_illegal",
        ] {
            map.insert(key, Code::InvalidTemplate);
        }
        for key in [
            "limitexceeded",
            "isv.business_limit_control",
            "islocked",
            "too frequent",
        ] {
            map.insert(key, Code::Throttled);
        }
        for key in [
            "isv.out_of_service",
            "outofservice",
            "balanceisnotenough",
        ] {
            map.insert(key, Code::QuotaExceeded);
        }
        for key in [
            "isv.sms_signature_illegal",
            "isv.sms_template_illegal_2",
            "signatureincorrect",
            "unauthorized",
        ] {
            map.insert(key, Code::InvalidCredentials);
        }
        // 网络类 ✓（**不归 INTERNAL** ✓）
        for key in [
            "networkerror",
            "networktimeout",
            "timeout",
            "serviceunavailable",
            "internalerror",
            "500",
            "502",
            "503",
            "504",
        ] {
            map.insert(key, Code::Unavailable);
        }
        map
    })
}

/// 把厂商码**映射**成统一码 ✓（S19 ✓）—— 未知 → INTERNAL ✓。
pub fn map_vendor_code(vendor_code: &str) -> Code {
    if vendor_code.trim().is_empty() {
        return Code::Internal;
    }
    vendor_map()
        .get(vendor_code.trim().to_lowercase().as_str())
        .copied()
        .unwrap_or(Code::Internal)
}

/// 判断该状态**能否重试** ✓（S20 ✓）。
///
/// THROTTLED / UNAVAILABLE → **可重试** ✓；
/// QUOTA_EXCEEDED → **不可重试** ✓（要等额度恢复 ✓）；
/// INVALID_* / CODE_* → **不可重试** ✓；INTERNAL → **不可重试** ✓。
pub fn is_retryable(code: Code) -> bool {
    matches!(code, Code::Throttled | Code::Unavailable)
}

/// 统一发送请求 ✓（S02 ✓）。
#[derive(Debug, Clone, Default)]
pub struct SmsRequest {
    /// 模板标识 ✓ —— **必填** ✓（S06 ✓）。
    pub template_id: String,
    /// 短信签名 ✓ —— **必填** ✓（S06/S17 ✓）。
    pub sign_name: String,
    /// 模板参数 ✓（S06 ✓）。
    pub params: HashMap<String, String>,
    /// 收件号码列表 ✓ —— **至少一个** ✓（S07 ✓）。
    pub phones: Vec<String>,
    /// 业务场景标识 ✓ —— **仅验证码用** ✓（S16 ✓）。
    pub scene: String,
}

/// 统一发送结果 ✓（S03 ✓）。
#[derive(Debug, Clone, Default)]
pub struct SmsResult {
    /// 是否成功 ✓。
    pub success: bool,
    /// 统一状态码 ✓（S04 ✓）。
    pub code: Option<Code>,
    /// 人类可读描述 ✓ —— **不含敏感信息** ✓。
    pub message: String,
    /// 厂商请求 ID ✓ —— **原样带回** ✓（S03 ✓）。
    pub request_id: String,
    /// 批量里**失败的号码** ✓（S03/S18 ✓）。
    pub failed_phones: Vec<String>,
}

/// 验证码模型 ✓（S01 ✓）。
#[derive(Debug, Clone, Default)]
pub struct SmsCodeInfo {
    /// 业务场景 ✓。
    pub scene: String,
    /// 手机号 ✓。
    pub phone: String,
    /// 验证码 ✓。
    pub code: String,
    /// 有效期（秒 ✓）✓（S10 ✓）。
    pub ttl: i64,
    /// 过期时刻（unix 秒 ✓）✓。
    pub expires_at: i64,
}

/// 短信抽象接口 ✓（S01 ✓）。
///
/// 每个实现都要有 provider ✓ —— 行为差异**必须被抹平** ✓（S01 ✓）。
pub trait Provider {
    /// 发短信 ✓ —— 单号 / 批量 ✓（S07/S18 ✓）。
    fn send(&self, request: &SmsRequest) -> SmsResult;
    /// 发验证码 ✓（S08/S09/S10/S13 ✓）。
    fn send_code(&self, phone: &str, scene: &str, length: usize, ttl: i64) -> Result<SmsCodeInfo, SmsError>;
    /// 校验验证码 ✓（S11/S12/S14/S15 ✓）。
    fn verify_code(&self, phone: &str, scene: &str, code: &str) -> SmsResult;
}

/// 校验手机号 ✓（S05 ✓）。
///
/// 中国大陆 ✓：`1` 开头 + 第二位 `3~9` + 9 位数字 ✓；
/// 国际（E.164 ✓）：`+` 开头 + ≤ 15 位数字 ✓。
pub fn validate_phone(phone: &str) -> bool {
    if phone.is_empty() {
        return false;
    }
    if let Some(digits) = phone.strip_prefix('+') {
        if digits.is_empty() || digits.len() > 15 {
            return false;
        }
        return digits.chars().all(|ch| ch.is_ascii_digit());
    }
    let chars: Vec<char> = phone.chars().collect();
    if chars.len() != 11 {
        return false;
    }
    if chars[0] != '1' || chars[1] < '3' || chars[1] > '9' {
        return false;
    }
    chars.iter().all(|ch| ch.is_ascii_digit())
}

/// 校验发送请求 ✓（S06/S07 ✓）。
pub fn validate_request(request: &SmsRequest) -> Code {
    if request.template_id.is_empty() {
        return Code::InvalidParam;
    }
    if request.sign_name.is_empty() {
        return Code::InvalidParam;
    }
    if request.params.len() > DEFAULT_MAX_PARAMS {
        return Code::InvalidParam;
    }
    for (key, value) in &request.params {
        if key.is_empty() || value.is_empty() {
            return Code::InvalidParam;
        }
    }
    if request.phones.is_empty() {
        return Code::InvalidParam;
    }
    if request.phones.len() > DEFAULT_MAX_PHONES {
        return Code::InvalidParam;
    }
    // 列表内**有非法号码 → 整批拒绝** ✓（S07 ✓ 不部分发送 ✓）
    for phone in &request.phones {
        if !validate_phone(phone) {
            return Code::InvalidPhone;
        }
    }
    Code::Ok
}

/// 校验验证码发送请求 ✓（S08/S16 ✓）。
pub fn validate_code_request(phone: &str, scene: &str, length: usize, ttl: i64) -> Code {
    if !validate_phone(phone) {
        return Code::InvalidPhone;
    }
    if scene.is_empty() {
        return Code::InvalidParam;
    }
    if length > MAX_CODE_LENGTH {
        return Code::InvalidParam;
    }
    if length > 0 && length < MIN_CODE_LENGTH {
        return Code::InvalidParam;
    }
    if ttl < 0 {
        return Code::InvalidParam;
    }
    Code::Ok
}

/// 生成验证码**缓存键** ✓（S09 ✓）。
///
/// 形态 ✓：`sms:code:{scene}:{phone}` ✓ —— 段间用 `:` ✓
/// **原样拼接** ✓（不编码 ✓ 不转义 ✓）phone 用**原始号码** ✓。
pub fn code_cache_key(scene: &str, phone: &str) -> String {
    format!("{CODE_KEY_PREFIX}:{scene}:{phone}")
}

/// 生成验证码 ✓（S08 ✓）。
///
/// 默认 **6 位** ✓ · 字符集 `23456789` ✓ · **密码学安全随机源** ✓。
pub fn generate_code(length: usize) -> Result<String, SmsError> {
    if length > MAX_CODE_LENGTH {
        return Err(SmsError::new(Code::InvalidParam, "验证码长度越界"));
    }
    let length = if length == 0 {
        DEFAULT_CODE_LENGTH
    } else {
        length
    };
    if length < MIN_CODE_LENGTH {
        return Err(SmsError::new(Code::InvalidParam, "验证码长度越界"));
    }
    let charset: Vec<char> = CODE_CHARSET.chars().collect();
    let mut buffer = vec![0u8; length];
    if !read_urandom(&mut buffer) {
        return Err(SmsError::new(Code::Internal, "随机源不可用"));
    }
    Ok(buffer
        .iter()
        .map(|byte| charset[(*byte as usize) % charset.len()])
        .collect())
}

/// **常量时间**比较 ✓（S14 ✓ —— 防时序攻击 ✓ 不能用短路比较 ✓）。
pub fn constant_time_equal(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for index in 0..left.len() {
        diff |= left[index] ^ right[index];
    }
    diff == 0
}

/// 去重并保序 ✓（S07 ✓ —— 保持**首次出现顺序** ✓）。
pub fn normalize_phones(phones: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for phone in phones {
        if !out.contains(phone) {
            out.push(phone.clone());
        }
    }
    out
}

/// 对手机号**脱敏** ✓（S03 ✓ —— 中间四位打码 ✓）。
pub fn mask_phone(phone: &str) -> String {
    let chars: Vec<char> = phone.chars().collect();
    if chars.len() < 7 {
        return phone.to_string();
    }
    let head: String = chars[..3].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}****{tail}")
}

/// 读随机字节 ✓ —— 优先 `/dev/urandom` ✓。
pub(crate) fn read_urandom(buffer: &mut [u8]) -> bool {
    use std::io::Read;
    match std::fs::File::open("/dev/urandom") {
        Ok(mut file) => file.read_exact(buffer).is_ok(),
        Err(_) => false,
    }
}
