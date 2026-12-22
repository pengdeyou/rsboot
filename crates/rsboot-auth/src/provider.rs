//! **认证抽象接口** ✓（A01 ✓）+ **内存 provider** ✓（A17 ✓ —— 撤销表在内存 ✓）。

use std::collections::HashSet;
use std::sync::Mutex;

use crate::{
    authorize, claims_of, sign_jwt, token_cache_key, validate_secret, verify_jwt, Claims,
    Principal, TokenInfo, DEFAULT_ACCESS_TOKEN_VALIDITY, DEFAULT_CLOCK_SKEW,
    DEFAULT_REFRESH_TOKEN_VALIDITY, TOKEN_TYPE_ACCESS, TOKEN_TYPE_REFRESH,
};

/// provider 配置 ✓。
#[derive(Debug, Clone)]
pub struct Options {
    /// 签名密钥 ✓ —— **不足 32 字节直接失败** ✓（A03 ✓）。
    pub secret: String,
    /// 签发者 ✓（空 → 不校验 ✓）。
    pub issuer: String,
    /// 受众 ✓（空 → 不校验 ✓）。
    pub audience: String,
    /// 允许的时钟偏移（秒 ✓）✓（A06 ✓）。
    pub clock_skew: i64,
    /// 是否强制要求 `exp` ✓（A06 ✓）。
    pub require_expiration: bool,
    /// 是否单点模式 ✓（A08 ✓ —— 缓存键结尾用 user_id ✓）。
    pub single_token_mode: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            secret: String::new(),
            issuer: String::new(),
            audience: String::new(),
            clock_skew: DEFAULT_CLOCK_SKEW,
            require_expiration: true,
            single_token_mode: false,
        }
    }
}

/// **内存 provider** ✓（A01 ✓）。
pub struct MemoryProvider {
    options: Options,
    revoked: Mutex<HashSet<String>>,
    clock: Mutex<Option<i64>>,
}

impl MemoryProvider {
    /// 造 provider ✓ —— **密钥不足 32 字节直接失败** ✓（A03 ✓）。
    pub fn new(options: Options) -> Result<Self, String> {
        if !validate_secret(&options.secret) {
            return Err("auth: secret too short".to_string());
        }
        Ok(Self {
            options,
            revoked: Mutex::new(HashSet::new()),
            clock: Mutex::new(None),
        })
    }

    /// 注入**时钟** ✓ —— 测试用 ✓。
    pub fn set_clock(&self, unix: i64) {
        *self.clock.lock().expect("锁中毒") = Some(unix);
    }

    /// 当前秒级时刻 ✓。
    fn now(&self) -> i64 {
        match *self.clock.lock().expect("锁中毒") {
            Some(fixed) => fixed,
            None => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
        }
    }

    /// 签发令牌 ✓（A05/A19 ✓）。
    pub fn issue(
        &self,
        user_id: &str,
        tenant_id: &str,
        account: &str,
        user_name: &str,
        role_id: &str,
        role_name: &str,
        dept_id: &str,
        client_id: &str,
        token_type: &str,
    ) -> Result<TokenInfo, String> {
        let token_type = if token_type.is_empty() {
            TOKEN_TYPE_ACCESS
        } else {
            token_type
        };
        if token_type != TOKEN_TYPE_ACCESS && token_type != TOKEN_TYPE_REFRESH {
            return Err("auth: invalid token type".to_string());
        }
        let validity = if token_type == TOKEN_TYPE_REFRESH {
            DEFAULT_REFRESH_TOKEN_VALIDITY
        } else {
            DEFAULT_ACCESS_TOKEN_VALIDITY
        };
        let mut claims: Claims = vec![
            (crate::CLAIM_USER_ID.to_string(), user_id.to_string()),
            (crate::CLAIM_TENANT_ID.to_string(), tenant_id.to_string()),
            (crate::CLAIM_ACCOUNT.to_string(), account.to_string()),
            (crate::CLAIM_USER_NAME.to_string(), user_name.to_string()),
            (crate::CLAIM_ROLE_ID.to_string(), role_id.to_string()),
            (crate::CLAIM_ROLE_NAME.to_string(), role_name.to_string()),
            (crate::CLAIM_DEPT_ID.to_string(), dept_id.to_string()),
            (crate::CLAIM_CLIENT_ID.to_string(), client_id.to_string()),
            (crate::CLAIM_TOKEN_TYPE.to_string(), token_type.to_string()),
        ];
        if !self.options.issuer.is_empty() {
            claims.push((crate::CLAIM_ISS.to_string(), self.options.issuer.clone()));
        }
        if !self.options.audience.is_empty() {
            claims.push((crate::CLAIM_AUD.to_string(), self.options.audience.clone()));
        }
        let token = sign_jwt(&self.options.secret, &claims, self.now(), validity)?;
        Ok(TokenInfo {
            token,
            token_type: token_type.to_string(),
            expires_in: validity,
        })
    }

    /// 校验令牌 ✓（A06/A17/A19 ✓）。
    ///
    /// :return: 统一码 + 身份 ✓ —— 失败时身份为 **None** ✓
    pub fn verify(&self, token: &str, expect_type: &str) -> (&'static str, Option<Principal>) {
        if token.is_empty() {
            return ("MISSING_TOKEN", None);
        }
        if self.revoked.lock().expect("锁中毒").contains(token) {
            // 撤销 → `INVALID_SIGNATURE` ✓ —— **不是** `EXPIRED` ✓（A17 ✓）
            return ("INVALID_SIGNATURE", None);
        }
        let (code, claims) = verify_jwt(
            &self.options.secret,
            token,
            self.now(),
            self.options.clock_skew,
            &self.options.issuer,
            &self.options.audience,
            self.options.require_expiration,
        );
        if code != "OK" {
            return (code, None);
        }
        let claims = claims.unwrap_or_default();
        if !expect_type.is_empty() {
            let token_type = claims_of(&claims, crate::CLAIM_TOKEN_TYPE);
            let token_type = if token_type.is_empty() {
                TOKEN_TYPE_ACCESS.to_string()
            } else {
                token_type
            };
            if token_type != expect_type {
                // 类型不符 → `INVALID_TOKEN` ✓ —— **不是** `INVALID_SIGNATURE` ✓（A19 ✓）
                return ("INVALID_TOKEN", None);
            }
        }
        ("OK", Some(Principal::from_claims(&claims)))
    }

    /// 判定权限 ✓（A11 ✓）。
    pub fn authorize(&self, principal: Option<&Principal>, expr: &str) -> bool {
        authorize(principal, expr)
    }

    /// 撤销令牌 ✓（A17 ✓ —— 幂等 ✓）。
    pub fn revoke(&self, token: &str) {
        if !token.is_empty() {
            self.revoked.lock().expect("锁中毒").insert(token.to_string());
        }
    }

    /// 用 refresh token 换 access token ✓（A18 ✓）。
    pub fn refresh(&self, refresh_token: &str) -> Result<TokenInfo, String> {
        let (code, principal) = self.verify(refresh_token, TOKEN_TYPE_REFRESH);
        let principal = match principal {
            Some(principal) if code == "OK" => principal,
            _ => return Err(format!("auth: refresh failed {code}")),
        };
        let mut claims: Claims = vec![
            (crate::CLAIM_USER_ID.to_string(), principal.user_id.clone()),
            (crate::CLAIM_TENANT_ID.to_string(), principal.tenant_id.clone()),
            (crate::CLAIM_ACCOUNT.to_string(), principal.account.clone()),
            (crate::CLAIM_USER_NAME.to_string(), principal.user_name.clone()),
            (crate::CLAIM_ROLE_ID.to_string(), principal.role_id.clone()),
            (crate::CLAIM_ROLE_NAME.to_string(), principal.role_name.clone()),
            (crate::CLAIM_DEPT_ID.to_string(), principal.dept_id.clone()),
            (crate::CLAIM_CLIENT_ID.to_string(), principal.client_id.clone()),
            (crate::CLAIM_TOKEN_TYPE.to_string(), TOKEN_TYPE_ACCESS.to_string()),
        ];
        if !self.options.issuer.is_empty() {
            claims.push((crate::CLAIM_ISS.to_string(), self.options.issuer.clone()));
        }
        if !self.options.audience.is_empty() {
            claims.push((crate::CLAIM_AUD.to_string(), self.options.audience.clone()));
        }
        let token = sign_jwt(
            &self.options.secret,
            &claims,
            self.now(),
            DEFAULT_ACCESS_TOKEN_VALIDITY,
        )?;
        Ok(TokenInfo {
            token,
            token_type: TOKEN_TYPE_ACCESS.to_string(),
            expires_in: DEFAULT_ACCESS_TOKEN_VALIDITY,
        })
    }

    /// 造**令牌缓存键** ✓（A08 ✓ —— 尊重单点模式配置 ✓）。
    pub fn token_cache_key(&self, principal: Option<&Principal>, access_token: &str) -> String {
        token_cache_key(
            principal.map(|p| p.tenant_id.as_str()).unwrap_or(""),
            principal.map(|p| p.user_id.as_str()).unwrap_or(""),
            access_token,
            self.options.single_token_mode,
        )
    }
}

