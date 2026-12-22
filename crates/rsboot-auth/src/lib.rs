//! 跨语言认证授权的**统一抽象** ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/AUTH-BEHAVIOR.md`（A01~A20 ✓）。
//!
//! 设计意图 ✓：**认证语义是五语言里最容易漂移的部分** ✓ ——
//! 前缀规则 ✓ 密钥门槛 ✓ 缓存键 ✓ 客户端认证 ✓ 权限表达式 ✓ 错误码 ✓ 全部跨语言统一 ✓。

pub mod provider;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// 标准 Bearer 前缀 ✓（A02 ✓）。
pub const SCHEME_BEARER: &str = "bearer";
/// 加密体前缀 ✓（A02 ✓）。
pub const SCHEME_CRYPTO: &str = "crypto";
/// 前缀长度 ✓（A02 ✓ —— 6 ✓）。
pub const SCHEME_LENGTH: usize = 6;
/// 前缀 + 分隔符总长 ✓（A02 ✓ —— 7 ✓）。
pub const AUTH_LENGTH: usize = 7;

/// 认证头名 ✓（A13 ✓）。
pub const AUTH_HEADER: &str = "Authorization";
/// 兼容别名 ✓（A13 ✓ —— `Macro-Auth` ✓）。
pub const AUTH_HEADER_ALIAS: &str = "Macro-Auth";

/// 密钥最短字节数 ✓（A03 ✓）。
pub const MIN_SECRET_LENGTH: usize = 32;
/// 默认 access token 有效期（秒 ✓）✓（A05/A10 ✓）。
pub const DEFAULT_ACCESS_TOKEN_VALIDITY: i64 = 3600;
/// 默认 refresh token 有效期（秒 ✓）✓（A05/A10 ✓ —— 7 天 ✓）。
pub const DEFAULT_REFRESH_TOKEN_VALIDITY: i64 = 604800;
/// 默认时钟偏移（秒 ✓）✓（A06 ✓）。
pub const DEFAULT_CLOCK_SKEW: i64 = 30;
/// 默认 PBKDF2 迭代次数 ✓（A16 ✓）。
pub const DEFAULT_PASSWORD_ITERATIONS: u32 = 10000;
/// PBKDF2 最小迭代次数 ✓（A16 ✓）。
pub const MIN_PASSWORD_ITERATIONS: u32 = 1000;
/// 口令哈希前缀 ✓（A16 ✓）。
pub const PASSWORD_HASH_PREFIX: &str = "pbkdf2-sha256$";
/// 令牌缓存键前缀 ✓（A08 ✓）。
pub const TOKEN_CACHE_PREFIX: &str = "j:token::token:state:";
/// 盐长度（字节 ✓）✓（A16 ✓）。
pub const PASSWORD_SALT_LENGTH: usize = 16;
/// 派生密钥长度（字节 ✓）✓（A16 ✓）。
pub const PASSWORD_HASH_LENGTH: usize = 32;

/// 访问令牌 ✓（A19 ✓）。
pub const TOKEN_TYPE_ACCESS: &str = "access_token";
/// 刷新令牌 ✓（A19 ✓）。
pub const TOKEN_TYPE_REFRESH: &str = "refresh_token";

/// 用户 ID claim ✓（A07 ✓）。
pub const CLAIM_USER_ID: &str = "user_id";
/// 租户 ID claim ✓（A07 ✓）。
pub const CLAIM_TENANT_ID: &str = "tenant_id";
/// 账号 claim ✓（A07 ✓）。
pub const CLAIM_ACCOUNT: &str = "account";
/// 用户名 claim ✓（A07 ✓）。
pub const CLAIM_USER_NAME: &str = "user_name";
/// 角色 ID claim ✓（A07 ✓）。
pub const CLAIM_ROLE_ID: &str = "role_id";
/// 角色名 claim ✓（A07 ✓）。
pub const CLAIM_ROLE_NAME: &str = "role_name";
/// 部门 ID claim ✓（A07 ✓）。
pub const CLAIM_DEPT_ID: &str = "dept_id";
/// 客户端 ID claim ✓（A07 ✓）。
pub const CLAIM_CLIENT_ID: &str = "client_id";
/// 令牌类型 claim ✓（A19 ✓）。
pub const CLAIM_TOKEN_TYPE: &str = "token_type";
/// 签发时刻 claim ✓（A05 ✓）。
pub const CLAIM_IAT: &str = "iat";
/// 过期时刻 claim ✓（A05 ✓）。
pub const CLAIM_EXP: &str = "exp";
/// 生效时刻 claim ✓（A06 ✓）。
pub const CLAIM_NBF: &str = "nbf";
/// 签发者 claim ✓（A05 ✓）。
pub const CLAIM_ISS: &str = "iss";
/// 受众 claim ✓（A05 ✓）。
pub const CLAIM_AUD: &str = "aud";

/// 缺失 user_id 时的默认值 ✓（A07 ✓ —— 与 `kernel-secure` 的 `getUserId()` 一致 ✓）。
pub const DEFAULT_USER_ID: &str = "-1";

/// **统一错误码集合** ✓（A15 ✓ —— 跨语言完全同名 ✓）。
pub const CODES: [&str; 11] = [
    "OK",
    "MISSING_TOKEN",
    "UNKNOWN_SCHEME",
    "INVALID_TOKEN",
    "INVALID_SIGNATURE",
    "EXPIRED",
    "NOT_YET_VALID",
    "INVALID_ISSUER",
    "INVALID_AUDIENCE",
    "INVALID_CLIENT",
    "FORBIDDEN",
];

/// **统一身份模型** ✓（A07 ✓）。
///
/// 字段与 claim 名**一一对应** ✓ —— 五语言字段顺序与含义一致 ✓。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Principal {
    /// 用户 ID ✓ —— **缺失时取 `-1`** ✓（A07 ✓）。
    pub user_id: String,
    /// 租户 ID ✓ —— **缺失取空串** ✓（A07 ✓）。
    pub tenant_id: String,
    /// 账号 ✓。
    pub account: String,
    /// 用户名 ✓。
    pub user_name: String,
    /// 角色 ID ✓。
    pub role_id: String,
    /// 角色名 ✓ —— **超管判定看它** ✓（A12 ✓）。
    pub role_name: String,
    /// 部门 ID ✓。
    pub dept_id: String,
    /// 客户端 ID ✓。
    pub client_id: String,
}

impl Principal {
    /// 由**载荷**造身份 ✓（A07 ✓）。
    ///
    /// 规则 ✓：`user_id` **缺失时取 `-1`** ✓ —— 其余缺失 claim **取空串** ✓。
    pub fn from_claims(claims: &[(String, String)]) -> Self {
        let get = |key: &str| -> String {
            claims
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        };
        let user_id = get(CLAIM_USER_ID);
        let user_id = if user_id.is_empty() {
            DEFAULT_USER_ID.to_string()
        } else {
            user_id
        };
        Self {
            user_id,
            tenant_id: get(CLAIM_TENANT_ID),
            account: get(CLAIM_ACCOUNT),
            user_name: get(CLAIM_USER_NAME),
            role_id: get(CLAIM_ROLE_ID),
            role_name: get(CLAIM_ROLE_NAME),
            dept_id: get(CLAIM_DEPT_ID),
            client_id: get(CLAIM_CLIENT_ID),
        }
    }
}

/// 令牌载荷 ✓（A05/A07 ✓）。
pub type Claims = Vec<(String, String)>;

/// 取 claim 值 ✓（A07 ✓ —— **缺失取空串** ✓）。
pub fn claims_of(claims: &Claims, key: &str) -> String {
    claims
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
        .unwrap_or_default()
}

/// 统一令牌模型 ✓（A05 ✓）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenInfo {
    /// 令牌串 ✓。
    pub token: String,
    /// 令牌类型 ✓（A19 ✓）。
    pub token_type: String,
    /// 有效期（秒 ✓）✓（A05 ✓）。
    pub expires_in: i64,
}

/// 客户端详情 ✓（A10 ✓ —— 与 `kernel-secure` 的 `ClientDetails` 一致 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Client {
    /// 客户端 ID ✓。
    pub client_id: String,
    /// 客户端密钥 ✓。
    pub client_secret: String,
    /// access token 有效期（秒 ✓）✓ —— **≤ 0 回落默认** ✓（A10 ✓）。
    pub access_token_validity: i64,
    /// refresh token 有效期（秒 ✓）✓ —— **≤ 0 回落默认** ✓（A10 ✓）。
    pub refresh_token_validity: i64,
}

impl Client {
    /// 实际生效的 access token 有效期 ✓（A10 ✓）。
    pub fn effective_access_token_validity(&self) -> i64 {
        if self.access_token_validity <= 0 {
            DEFAULT_ACCESS_TOKEN_VALIDITY
        } else {
            self.access_token_validity
        }
    }

    /// 实际生效的 refresh token 有效期 ✓（A10 ✓）。
    pub fn effective_refresh_token_validity(&self) -> i64 {
        if self.refresh_token_validity <= 0 {
            DEFAULT_REFRESH_TOKEN_VALIDITY
        } else {
            self.refresh_token_validity
        }
    }
}

/// 解析**令牌前缀** ✓（A02 ✓）。
///
/// 规则 ✓：首尾空白**先裁掉** ✓（A13 ✓）· 只看**前 6 个字符** ✓ 转小写比较 ✓ ·
/// 长度必须 **> 7** ✓ → `bearer` ✗ `bearer ` ✗ · **裸令牌不识别** ✓。
pub fn parse_scheme(header: &str) -> (String, String) {
    let value = header.trim();
    if value.len() <= AUTH_LENGTH {
        return (String::new(), String::new());
    }
    let head = value[..SCHEME_LENGTH].to_ascii_lowercase();
    if head == SCHEME_BEARER {
        return (SCHEME_BEARER.to_string(), value[AUTH_LENGTH..].to_string());
    }
    if head == SCHEME_CRYPTO {
        return (SCHEME_CRYPTO.to_string(), value[AUTH_LENGTH..].to_string());
    }
    (String::new(), String::new())
}

/// 从请求里**取令牌** ✓（A13 ✓）—— **头优先于查询参数** ✓。
pub fn extract_token(header: &str, alias: &str, query: &str) -> (String, &'static str) {
    let mut raw = header.trim().to_string();
    if raw.is_empty() {
        raw = alias.trim().to_string();
    }
    if raw.is_empty() {
        raw = query.trim().to_string();
    }
    if raw.is_empty() {
        return (String::new(), "MISSING_TOKEN");
    }
    let (_, token) = parse_scheme(&raw);
    if token.is_empty() {
        return (String::new(), "UNKNOWN_SCHEME");
    }
    (token, "OK")
}

/// 校验**签名密钥长度** ✓（A03 ✓）—— **按 UTF-8 字节数**算 ✓。
pub fn validate_secret(secret: &str) -> bool {
    secret.as_bytes().len() >= MIN_SECRET_LENGTH
}

/// 造**令牌缓存键** ✓（A08 ✓）—— 租户为空时**省略整段** ✓。
pub fn token_cache_key(
    tenant_id: &str,
    user_id: &str,
    access_token: &str,
    single: bool,
) -> String {
    let mut key = String::new();
    if !tenant_id.is_empty() {
        key.push_str(tenant_id);
        key.push(':');
    }
    key.push_str(TOKEN_CACHE_PREFIX);
    if single {
        key.push_str(user_id);
    } else {
        key.push_str(access_token);
    }
    key
}

/// 判定**是否超管** ✓（A12 ✓）—— **子串匹配** ✓ **大小写敏感** ✓。
pub fn is_administrator(role_name: &str) -> bool {
    role_name.contains("admin")
}

/// 判定**是否豁免** ✓（A14 ✓）—— **纯字符串前缀** ✓ **大小写敏感** ✓。
pub fn is_exempt(path: &str, exempt: &[&str]) -> bool {
    exempt.iter().any(|prefix| !prefix.is_empty() && path.starts_with(prefix))
}

/// 判定**权限** ✓（A11 ✓）。
///
/// 规则 ✓：只支持 `hasRole('x')` ✓ `hasAuthority('x')` ✓ `permitAll` ✓ ·
/// `hasRole` → 身份 `role_name` **包含**即通过 ✓（子串 ✓）· 多角色用 `,` 分隔 ✓ ·
/// `permitAll` → **恒通过** ✓ · **未知表达式 → 不通过** ✓ · 表达式**大小写敏感** ✓。
pub fn authorize(principal: Option<&Principal>, expr: &str) -> bool {
    let expression = expr.trim();
    if expression.is_empty() {
        return false;
    }
    if expression == "permitAll" {
        return true;
    }
    let roles = match parse_role_expr(expression) {
        Some(roles) => roles,
        None => return false,
    };
    let principal = match principal {
        Some(principal) => principal,
        None => return false,
    };
    roles
        .iter()
        .any(|role| !role.is_empty() && principal.role_name.contains(role))
}

/// 解析 `hasRole(...)` / `hasAuthority(...)` ✓（A11 ✓）。
fn parse_role_expr(expr: &str) -> Option<Vec<String>> {
    let body = if let Some(rest) = expr.strip_prefix("hasRole(") {
        rest
    } else if let Some(rest) = expr.strip_prefix("hasAuthority(") {
        rest
    } else {
        return None;
    };
    let body = body.strip_suffix(')')?;
    let body = body.trim();
    if body.is_empty() {
        return None;
    }
    Some(
        body.split(',')
            .map(|part| {
                let role = part.trim();
                // **每个元素各自去引号** ✓ —— 不能整体去 ✓
                let role = role.strip_prefix('\'').unwrap_or(role);
                let role = role.strip_suffix('\'').unwrap_or(role);
                let role = role.strip_prefix('"').unwrap_or(role);
                role.strip_suffix('"').unwrap_or(role).to_string()
            })
            .collect(),
    )
}

/// 解析 **Basic** 客户端认证头 ✓（A09 ✓）。
///
/// 规则 ✓：前缀 `Basic ` ✓ —— **兼容 `Basic%20`** ✓ · Base64 解出的原文必须是
/// `clientId:clientSecret` ✓ · **没有冒号** → 非法 ✓ · `clientId` **为空** → 非法 ✓。
pub fn parse_basic_auth(header: &str) -> (String, String, bool) {
    let mut value = header.trim().to_string();
    if value.starts_with("Basic%20") {
        value = format!("Basic {}", &value["Basic%20".len()..]);
    }
    if !value.starts_with("Basic ") {
        return (String::new(), String::new(), false);
    }
    let encoded = value["Basic ".len()..].trim();
    let decoded = match base64::engine::general_purpose::STANDARD.decode(encoded) {
        Ok(bytes) => bytes,
        Err(_) => return (String::new(), String::new(), false),
    };
    let raw = String::from_utf8(decoded).unwrap_or_default();
    let index = match raw.find(':') {
        Some(index) => index,
        None => return (String::new(), String::new(), false),
    };
    let client_id = raw[..index].to_string();
    let client_secret = raw[index + 1..].to_string();
    if client_id.is_empty() {
        return (String::new(), String::new(), false);
    }
    (client_id, client_secret, true)
}

/// Base64URL **无填充** 编码 ✓（A04 ✓）。
pub fn b64url_encode(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

/// Base64URL **无填充** 解码 ✓（A04 ✓）。
pub fn b64url_decode(data: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(data).ok()
}

/// 算 **HS256** 签名 ✓（A04 ✓）。
pub fn hmac_sha256(secret: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC 接受任意长度密钥 ✓");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// 算 **PBKDF2-HMAC-SHA256** ✓（A16 ✓）。
///
/// 注 ✓：hmac 0.13 的 `Mac::reset` 需要 `Reset` trait ✓ —— **每轮新建实例** ✓ 避免依赖 ✓。
pub fn pbkdf2_sha256(password: &str, salt: &[u8], iterations: u32, key_length: usize) -> Vec<u8> {
    let key = password.as_bytes();
    let mut derived = Vec::with_capacity(key_length);
    let mut block_index: u32 = 1;
    while derived.len() < key_length {
        // U1 = PRF(P, S || INT(i)) ✓
        let mut mac = HmacSha256::new_from_slice(key).expect("HMAC 接受任意长度密钥 ✓");
        mac.update(salt);
        mac.update(&block_index.to_be_bytes());
        let mut u = mac.finalize().into_bytes().to_vec();
        let mut result = u.clone();
        for _ in 1..iterations {
            let mut round = HmacSha256::new_from_slice(key).expect("HMAC 接受任意长度密钥 ✓");
            round.update(&u);
            u = round.finalize().into_bytes().to_vec();
            for (acc, byte) in result.iter_mut().zip(u.iter()) {
                *acc ^= byte;
            }
        }
        derived.extend_from_slice(&result);
        block_index += 1;
    }
    derived.truncate(key_length);
    derived
}

/// 签发 **HS256** JWT ✓（A05 ✓）。
///
/// 规则 ✓：**必须带 `iat`** ✓ 与 **`exp`** ✓ —— 除非显式关闭 ✓ ·
/// 载荷**必须是 JSON 对象** ✓ —— 数组 / 标量非法 ✓。
pub fn sign_jwt(
    secret: &str,
    claims: &Claims,
    now_unix: i64,
    expires_in: i64,
) -> Result<String, String> {
    if !validate_secret(secret) {
        return Err("auth: secret too short".to_string());
    }
    let mut payload = String::from("{");
    let mut first = true;
    let mut has_iat = false;
    let mut has_exp = false;
    for (key, value) in claims {
        if key == CLAIM_IAT {
            has_iat = true;
        }
        if key == CLAIM_EXP {
            has_exp = true;
        }
        if !first {
            payload.push(',');
        }
        first = false;
        payload.push_str(&json_string(key));
        payload.push(':');
        payload.push_str(&json_string(value));
    }
    if !has_iat {
        if !first {
            payload.push(',');
        }
        first = false;
        payload.push_str(&json_string(CLAIM_IAT));
        payload.push(':');
        payload.push_str(&now_unix.to_string());
    }
    if !has_exp {
        if !first {
            payload.push(',');
        }
        payload.push_str(&json_string(CLAIM_EXP));
        payload.push(':');
        payload.push_str(&(now_unix + expires_in).to_string());
    }
    payload.push('}');

    let header = b64url_encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let body = b64url_encode(payload.as_bytes());
    let signing_input = format!("{header}.{body}");
    let signature = b64url_encode(&hmac_sha256(secret.as_bytes(), signing_input.as_bytes()));
    Ok(format!("{signing_input}.{signature}"))
}

/// JSON 字符串转义 ✓。
fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 校验 **HS256** JWT ✓（A06 ✓）。
///
/// 规则 ✓：**恰好三段** ✓ → 否则 `INVALID_TOKEN` ✓ · header 必须能解出
/// `alg=HS256` 且 `typ=JWT` ✓ · payload 必须是 **JSON 对象** ✓ ·
/// 签名比较用**常量时间** ✓（A04 ✓）· `exp` 已过 → `EXPIRED` ✓ ·
/// `nbf` 未到 → `NOT_YET_VALID` ✓ · 任一步失败 → **返回 None 载荷** ✓。
pub fn verify_jwt(
    secret: &str,
    token: &str,
    now_unix: i64,
    clock_skew: i64,
    issuer: &str,
    audience: &str,
    require_expiration: bool,
) -> (&'static str, Option<Claims>) {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return ("INVALID_TOKEN", None);
    }
    let header_bytes = match b64url_decode(parts[0]) {
        Some(bytes) => bytes,
        None => return ("INVALID_TOKEN", None),
    };
    let header = String::from_utf8_lossy(&header_bytes).to_string();
    if !header.contains("\"alg\":\"HS256\"") || !header.contains("\"typ\":\"JWT\"") {
        return ("INVALID_TOKEN", None);
    }
    let payload_bytes = match b64url_decode(parts[1]) {
        Some(bytes) => bytes,
        None => return ("INVALID_TOKEN", None),
    };
    let payload = String::from_utf8_lossy(&payload_bytes).to_string();
    let claims = match parse_json_object(&payload) {
        Some(claims) => claims,
        None => return ("INVALID_TOKEN", None),
    };
    let signature = match b64url_decode(parts[2]) {
        Some(bytes) => bytes,
        None => return ("INVALID_TOKEN", None),
    };
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let expected = hmac_sha256(secret.as_bytes(), signing_input.as_bytes());
    // **常量时间比较** ✓（A04 ✓ —— 防时序攻击 ✓）
    if !constant_time_equal(&signature, &expected) {
        return ("INVALID_SIGNATURE", None);
    }
    let get = |key: &str| -> Option<String> {
        claims
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    };
    if require_expiration {
        let exp = match get(CLAIM_EXP).and_then(|v| v.parse::<i64>().ok()) {
            Some(exp) => exp,
            None => return ("INVALID_TOKEN", None),
        };
        if now_unix >= exp + clock_skew {
            return ("EXPIRED", None);
        }
    }
    if let Some(nbf_raw) = get(CLAIM_NBF) {
        let nbf = match nbf_raw.parse::<i64>().ok() {
            Some(nbf) => nbf,
            None => return ("INVALID_TOKEN", None),
        };
        if now_unix + clock_skew < nbf {
            return ("NOT_YET_VALID", None);
        }
    }
    if !issuer.is_empty() {
        match get(CLAIM_ISS) {
            Some(value) if value == issuer => {}
            _ => return ("INVALID_ISSUER", None),
        }
    }
    if !audience.is_empty() {
        match get(CLAIM_AUD) {
            Some(value) if value == audience => {}
            _ => return ("INVALID_AUDIENCE", None),
        }
    }
    ("OK", Some(claims))
}

/// 解析 **JSON 对象** ✓ —— 数组 / 标量 / 非法 → None ✓（A04 ✓）。
fn parse_json_object(text: &str) -> Option<Claims> {
    let trimmed = text.trim();
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return None;
    }
    let body = &trimmed[1..trimmed.len() - 1];
    let mut claims = Vec::new();
    let mut index = 0usize;
    let bytes = body.as_bytes();
    while index < bytes.len() {
        while index < bytes.len() && (bytes[index] as char).is_whitespace() {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        if bytes[index] != b'"' {
            return None;
        }
        index += 1;
        let mut key = String::new();
        while index < bytes.len() && bytes[index] != b'"' {
            if bytes[index] == b'\\' {
                index += 1;
                if index >= bytes.len() {
                    return None;
                }
            }
            let ch = body[index..].chars().next()?;
            key.push(ch);
            index += ch.len_utf8();
        }
        if index >= bytes.len() {
            return None;
        }
        index += 1;
        while index < bytes.len() && (bytes[index] as char).is_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] != b':' {
            return None;
        }
        index += 1;
        while index < bytes.len() && (bytes[index] as char).is_whitespace() {
            index += 1;
        }
        if index >= bytes.len() {
            return None;
        }
        let (value, next) = parse_json_value(body, index)?;
        index = next;
        claims.push((key, value));
        while index < bytes.len() && (bytes[index] as char).is_whitespace() {
            index += 1;
        }
        if index < bytes.len() && bytes[index] == b',' {
            index += 1;
        }
    }
    Some(claims)
}

/// 解析一个 JSON 值 ✓ —— 返回字符串 + 新位置 ✓。
fn parse_json_value(text: &str, start: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    if start >= bytes.len() {
        return None;
    }
    if bytes[start] == b'"' {
        let mut index = start + 1;
        let mut value = String::new();
        while index < bytes.len() && bytes[index] != b'"' {
            if bytes[index] == b'\\' {
                index += 1;
                if index >= bytes.len() {
                    return None;
                }
            }
            let ch = text[index..].chars().next()?;
            value.push(ch);
            index += ch.len_utf8();
        }
        if index >= bytes.len() {
            return None;
        }
        return Some((value, index + 1));
    }
    let mut index = start;
    while index < bytes.len()
        && bytes[index] != b','
        && bytes[index] != b'}'
        && !(bytes[index] as char).is_whitespace()
    {
        index += 1;
    }
    let raw = &text[start..index];
    if raw == "null" {
        return Some((String::new(), index));
    }
    Some((raw.to_string(), index))
}

/// **常量时间**字节比较 ✓（A04/A16 ✓）。
pub fn constant_time_equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 造**口令哈希** ✓（A16 ✓）。
///
/// 格式 ✓：`pbkdf2-sha256$<iter>$<salt_b64>$<hash_b64>` ✓
pub fn hash_password(password: &str, iterations: u32) -> Result<String, String> {
    let count = if iterations == 0 {
        DEFAULT_PASSWORD_ITERATIONS
    } else {
        iterations
    };
    if count < MIN_PASSWORD_ITERATIONS {
        return Err("auth: password iterations too low".to_string());
    }
    let mut salt = [0u8; PASSWORD_SALT_LENGTH];
    fill_random(&mut salt);
    let derived = pbkdf2_sha256(password, &salt, count, PASSWORD_HASH_LENGTH);
    Ok(format!(
        "{PASSWORD_HASH_PREFIX}{count}${}${}",
        base64::engine::general_purpose::STANDARD.encode(salt),
        base64::engine::general_purpose::STANDARD.encode(derived)
    ))
}

/// 校验**口令哈希** ✓（A16 ✓）—— 比较用**常量时间** ✓。
pub fn verify_password(hash_value: &str, password: &str) -> bool {
    let parts: Vec<&str> = hash_value.split('$').collect();
    if parts.len() != 4 || parts[0] != "pbkdf2-sha256" {
        return false;
    }
    let iterations = match parts[1].parse::<u32>().ok() {
        Some(value) => value,
        None => return false,
    };
    if iterations < MIN_PASSWORD_ITERATIONS {
        return false;
    }
    let salt = match base64::engine::general_purpose::STANDARD.decode(parts[2]) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };
    let expected = match base64::engine::general_purpose::STANDARD.decode(parts[3]) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };
    let derived = pbkdf2_sha256(password, &salt, iterations, expected.len());
    constant_time_equal(&derived, &expected)
}

/// 填**随机字节** ✓（A16 ✓ —— 盐用 ✓ —— **官方随机源** ✓ 不用时间戳伪随机 ✓）。
fn fill_random(buffer: &mut [u8]) {
    getrandom::getrandom(buffer).expect("取随机字节失败");
}
