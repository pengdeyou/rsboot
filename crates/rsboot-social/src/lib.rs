//! **第三方登录**的跨语言统一抽象 ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/SOCIAL-BEHAVIOR.md`（J01~J20 ✓）。
//!
//! 设计要点 ✓：
//!   - 核心只约定 **OAuth 2.0 授权码流程**语义 ✓ —— 各家 provider 差异由配置吸收 ✓
#![allow(clippy::needless_return)]

use base64::Engine;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

/// **统一结果码** ✓（J19 ✓ —— 字符串值跨语言完全一致 ✓）。
pub type Code = &'static str;

/// 成功 ✓。
pub const CODE_OK: Code = "OK";
/// client_id 非法 ✓。
pub const CODE_INVALID_CLIENT_ID: Code = "INVALID_CLIENT_ID";
/// redirect_uri 为空 ✓。
pub const CODE_INVALID_REDIRECT_URI: Code = "INVALID_REDIRECT_URI";
/// redirect_uri 不在白名单 ✓。
pub const CODE_REDIRECT_URI_NOT_ALLOWED: Code = "REDIRECT_URI_NOT_ALLOWED";
/// scope 不在允许集合 ✓。
pub const CODE_SCOPE_NOT_ALLOWED: Code = "SCOPE_NOT_ALLOWED";
/// 授权类型不支持 ✓。
pub const CODE_UNSUPPORTED_RESPONSE_TYPE: Code = "UNSUPPORTED_RESPONSE_TYPE";
/// state 非法 ✓。
pub const CODE_INVALID_STATE: Code = "INVALID_STATE";
/// state 过期 ✓。
pub const CODE_STATE_EXPIRED: Code = "STATE_EXPIRED";
/// code 非法 ✓。
pub const CODE_INVALID_CODE: Code = "INVALID_CODE";
/// token 响应非法 ✓。
pub const CODE_INVALID_TOKEN_RESPONSE: Code = "INVALID_TOKEN_RESPONSE";
/// 授权码无效 ✓。
pub const CODE_INVALID_GRANT: Code = "INVALID_GRANT";
/// 客户端无效 ✓。
pub const CODE_INVALID_CLIENT: Code = "INVALID_CLIENT";
/// 客户端未授权 ✓。
pub const CODE_UNAUTHORIZED_CLIENT: Code = "UNAUTHORIZED_CLIENT";
/// 授权类型不支持 ✓。
pub const CODE_UNSUPPORTED_GRANT_TYPE: Code = "UNSUPPORTED_GRANT_TYPE";
/// 其它 OAuth 错误 ✓。
pub const CODE_OAUTH_ERROR: Code = "OAUTH_ERROR";
/// PKCE 校验器非法 ✓。
pub const CODE_INVALID_CODE_VERIFIER: Code = "INVALID_CODE_VERIFIER";
/// 用户信息响应非法 ✓。
pub const CODE_INVALID_USER_RESPONSE: Code = "INVALID_USER_RESPONSE";
/// 内部错误 ✓。
pub const CODE_INTERNAL: Code = "INTERNAL";

/// state 长度 ✓。
pub const STATE_LENGTH: usize = 32;
/// state 默认存活秒数 ✓。
pub const STATE_TTL_SECONDS: i64 = 600;
/// PKCE 校验器最小长度 ✓。
pub const PKCE_VERIFIER_MIN_LENGTH: usize = 43;
/// PKCE 校验器最大长度 ✓。
pub const PKCE_VERIFIER_MAX_LENGTH: usize = 128;

/// 敏感键集合 ✓（J16 ✓）。
pub const SENSITIVE_KEYS: [&str; 5] = [
    "client_secret",
    "access_token",
    "refresh_token",
    "code",
    "id_token",
];

/// 各 provider 的授权端点 ✓（J01 ✓）。
pub fn authorize_endpoint(provider: &str) -> &'static str {
    match provider.trim().to_lowercase().as_str() {
        "github" => "https://github.com/login/oauth/authorize",
        "google" => "https://accounts.google.com/o/oauth2/v2/auth",
        "wechat" => "https://open.weixin.qq.com/connect/qrconnect",
        "qq" => "https://graph.qq.com/o/oauth2.0/authorize",
        _ => "",
    }
}

/// 判 **键是否敏感** ✓（J16 ✓）。
pub fn is_sensitive_key(key: &str) -> bool {
    let lower = key.trim().to_lowercase();
    SENSITIVE_KEYS.contains(&lower.as_str())
}

/// 渲染 **键值对** ✓（J16 ✓ —— 按**名字典序** ✓）。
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

/// **percent-encoding** ✓（J01 ✓ —— 空格 → `+` ✓）。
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

/// **授权配置** ✓（J01/J05/J06 ✓）。
#[derive(Debug, Clone, Default)]
pub struct SocialConfig {
    /// provider 名 ✓。
    pub provider: String,
    /// 客户端 ID ✓。
    pub client_id: String,
    /// 客户端密钥 ✓。
    pub client_secret: String,
    /// 回调地址 ✓。
    pub redirect_uri: String,
    /// 授权类型 ✓ —— **只支持 `code`** ✓（J20 ✓）。
    pub response_type: String,
    /// 授权端点覆盖 ✓。
    pub authorize_endpoint: String,
    /// 回调白名单 ✓。
    pub allowed_redirect_uris: Vec<String>,
    /// scope 允许集合 ✓。
    pub allowed_scopes: Vec<String>,
}

/// 构造 **授权 URL** ✓（J01/J05/J06/J20 ✓）。
pub fn authorize_url(
    config: &SocialConfig,
    scope: &str,
    state: &str,
) -> (String, Code) {
    if !config.response_type.is_empty()
        && config.response_type.trim().to_lowercase() != "code"
    {
        return (String::new(), CODE_UNSUPPORTED_RESPONSE_TYPE);
    }
    if config.client_id.trim().is_empty() {
        return (String::new(), CODE_INVALID_CLIENT_ID);
    }
    if config.redirect_uri.trim().is_empty() {
        return (String::new(), CODE_INVALID_REDIRECT_URI);
    }
    if !config.allowed_redirect_uris.is_empty()
        && !config.allowed_redirect_uris.contains(&config.redirect_uri)
    {
        return (String::new(), CODE_REDIRECT_URI_NOT_ALLOWED);
    }
    if !config.allowed_scopes.is_empty() {
        for item in scope.split_whitespace() {
            if !item.is_empty() && !config.allowed_scopes.contains(&item.to_string()) {
                return (String::new(), CODE_SCOPE_NOT_ALLOWED);
            }
        }
    }
    let endpoint = if !config.authorize_endpoint.is_empty() {
        config.authorize_endpoint.clone()
    } else {
        authorize_endpoint(&config.provider).to_string()
    };
    if endpoint.is_empty() {
        return (String::new(), CODE_INVALID_CLIENT_ID);
    }
    let parts = vec![
        format!("client_id={}", encode_component(&config.client_id)),
        format!("redirect_uri={}", encode_component(&config.redirect_uri)),
        "response_type=code".to_string(),
        format!("scope={}", encode_component(scope)),
        format!("state={}", encode_component(state)),
    ];
    (format!("{}?{}", endpoint, parts.join("&")), CODE_OK)
}

/// 生成 **state** ✓（J02 ✓ —— 32 位小写十六进制 ✓）。
pub fn new_state() -> String {
    let mut buffer = [0u8; STATE_LENGTH / 2];
    if getrandom::getrandom(&mut buffer).is_err() {
        for (index, item) in buffer.iter_mut().enumerate() {
            *item = (index * 7) as u8;
        }
    }
    let mut out = String::with_capacity(STATE_LENGTH);
    for item in buffer.iter() {
        out.push_str(&format!("{:02x}", item));
    }
    out
}

/// **state 存储** ✓（J03/J04/J18 ✓ —— 一次性 ✓ —— 带过期 ✓）。
#[derive(Debug, Clone)]
pub struct StateStore {
    entries: HashMap<String, i64>,
    ttl: i64,
}

impl StateStore {
    /// 造存储 ✓。
    pub fn new(ttl_seconds: i64) -> Self {
        StateStore {
            entries: HashMap::new(),
            ttl: if ttl_seconds == 0 {
                STATE_TTL_SECONDS
            } else {
                ttl_seconds
            },
        }
    }

    /// 写入 **state** ✓。
    pub fn put(&mut self, state: &str) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs() as i64)
            .unwrap_or(0);
        self.entries.insert(state.to_string(), now + self.ttl);
    }

    /// 校验 **state** ✓（**一次性** ✓ —— 过期即拒 ✓）。
    pub fn verify(&mut self, state: &str) -> Code {
        let deadline = match self.entries.remove(state) {
            Some(value) => value,
            None => return CODE_INVALID_STATE,
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs() as i64)
            .unwrap_or(0);
        if now > deadline {
            return CODE_STATE_EXPIRED;
        }
        CODE_OK
    }
}

/// 构造 **code 换 token 表单** ✓（J07 ✓）。
pub fn token_request_form(config: &SocialConfig, code: &str) -> (Option<Vec<String>>, Code) {
    if code.trim().is_empty() {
        return (None, CODE_INVALID_CODE);
    }
    (
        Some(vec![
            "grant_type=authorization_code".to_string(),
            format!("code={}", encode_component(code)),
            format!("redirect_uri={}", encode_component(&config.redirect_uri)),
            format!("client_id={}", encode_component(&config.client_id)),
            format!("client_secret={}", encode_component(&config.client_secret)),
        ]),
        CODE_OK,
    )
}

/// 构造 **刷新 token 表单** ✓（J11 ✓）。
pub fn refresh_request_form(
    config: &SocialConfig,
    refresh_token: &str,
) -> (Option<Vec<String>>, Code) {
    if refresh_token.trim().is_empty() {
        return (None, CODE_INVALID_TOKEN_RESPONSE);
    }
    (
        Some(vec![
            "grant_type=refresh_token".to_string(),
            format!("refresh_token={}", encode_component(refresh_token)),
            format!("client_id={}", encode_component(&config.client_id)),
            format!("client_secret={}", encode_component(&config.client_secret)),
        ]),
        CODE_OK,
    )
}

/// 构造 **注销 token 表单** ✓（J12 ✓）。
pub fn revoke_request_form(config: &SocialConfig, token: &str) -> (Option<Vec<String>>, Code) {
    if token.trim().is_empty() {
        return (None, CODE_INVALID_TOKEN_RESPONSE);
    }
    (
        Some(vec![
            format!("token={}", encode_component(token)),
            format!("client_id={}", encode_component(&config.client_id)),
            format!("client_secret={}", encode_component(&config.client_secret)),
        ]),
        CODE_OK,
    )
}

/// **令牌** ✓（J08 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Token {
    /// 访问令牌 ✓。
    pub access_token: String,
    /// 令牌类型 ✓ —— 缺省 `bearer` ✓。
    pub token_type: String,
    /// 有效期（秒 ✓）✓ —— 缺省 0 ✓。
    pub expires_in: i64,
    /// 刷新令牌 ✓。
    pub refresh_token: String,
}

/// 解析 **token 响应** ✓（J08 ✓）。
pub fn parse_token_response(raw: &BTreeMap<String, String>) -> (Option<Token>, Code) {
    let access = raw.get("access_token").cloned().unwrap_or_default();
    if access.trim().is_empty() {
        return (None, CODE_INVALID_TOKEN_RESPONSE);
    }
    let token_type = match raw.get("token_type") {
        Some(value) if !value.trim().is_empty() => value.clone(),
        _ => "bearer".to_string(),
    };
    let expires_in = raw
        .get("expires_in")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    (
        Some(Token {
            access_token: access,
            token_type,
            expires_in,
            refresh_token: raw.get("refresh_token").cloned().unwrap_or_default(),
        }),
        CODE_OK,
    )
}

/// 映射 **OAuth 错误** ✓（J09 ✓）。
pub fn map_oauth_error(error_code: &str) -> Code {
    match error_code.trim().to_lowercase().as_str() {
        "invalid_grant" => CODE_INVALID_GRANT,
        "invalid_client" => CODE_INVALID_CLIENT,
        "unauthorized_client" => CODE_UNAUTHORIZED_CLIENT,
        "unsupported_grant_type" => CODE_UNSUPPORTED_GRANT_TYPE,
        _ => CODE_OAUTH_ERROR,
    }
}

/// 判 **token 是否过期** ✓（J10 ✓）。
pub fn is_token_expired(expires_in: i64, elapsed: i64) -> bool {
    elapsed >= expires_in
}

/// 计算 **PKCE challenge** ✓（J13 ✓ —— base64url(sha256(verifier)) ✓ 无填充 ✓）。
pub fn pkce_challenge(verifier: &str) -> (String, Code) {
    if verifier.len() < PKCE_VERIFIER_MIN_LENGTH || verifier.len() > PKCE_VERIFIER_MAX_LENGTH {
        return (String::new(), CODE_INVALID_CODE_VERIFIER);
    }
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    let sum = hasher.finalize();
    (
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sum),
        CODE_OK,
    )
}

/// **统一用户资料** ✓（J14/J15 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Profile {
    /// provider 名 ✓。
    pub provider: String,
    /// 用户唯一标识 ✓。
    pub user_id: String,
    /// 昵称 ✓。
    pub nickname: String,
    /// 邮箱 ✓。
    pub email: String,
    /// 头像地址 ✓。
    pub avatar: String,
}

/// 映射 **用户信息** ✓（J14/J15 ✓）。
pub fn map_profile(provider: &str, raw: &BTreeMap<String, String>) -> (Option<Profile>, Code) {
    let mut user_id = raw.get("user_id").cloned().unwrap_or_default();
    if user_id.is_empty() {
        if let Some(value) = raw.get("id") {
            if let Ok(number) = value.parse::<i64>() {
                user_id = number.to_string();
            } else if let Ok(number) = value.parse::<f64>() {
                user_id = format!("{}", number);
            } else {
                user_id = value.trim().to_string();
            }
        }
    }
    if user_id.is_empty() {
        return (None, CODE_INVALID_USER_RESPONSE);
    }
    let mut nickname = raw.get("name").cloned().unwrap_or_default().trim().to_string();
    if nickname.is_empty() {
        nickname = raw.get("login").cloned().unwrap_or_default().trim().to_string();
    }
    if nickname.is_empty() {
        nickname = user_id.clone();
    }
    (
        Some(Profile {
            provider: provider.to_string(),
            user_id,
            nickname,
            email: raw.get("email").cloned().unwrap_or_default().trim().to_string(),
            avatar: raw.get("avatar_url").cloned().unwrap_or_default().trim().to_string(),
        }),
        CODE_OK,
    )
}
