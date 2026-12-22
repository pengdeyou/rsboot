//! 统一错误与厂商映射 ✓（O14/O15 ✓）。

use std::collections::HashMap;
use std::sync::OnceLock;

/// 统一错误码 ✓（O14 ✓）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// 对象 / 桶不存在 ✓。
    NotFound,
    /// 无权限 ✓。
    PermissionDenied,
    /// 桶已存在 ✓（**对象已存在不算** ✓）。
    AlreadyExists,
    /// 参数不合法 ✓。
    InvalidArgument,
    /// 条件写不满足 ✓。
    FailedPrecondition,
    /// 配额 / 限流 ✓。
    QuotaExceeded,
    /// 网关不可用 ✓（**网络类一律这里** ✓）。
    Unavailable,
    /// 其他未分类 ✓。
    Internal,
}

impl std::fmt::Display for Code {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Code {
    /// 统一码的字面量 ✓（跨语言比对用 ✓）。
    pub fn as_str(&self) -> &'static str {
        match self {
            Code::NotFound => "NotFound",
            Code::PermissionDenied => "PermissionDenied",
            Code::AlreadyExists => "AlreadyExists",
            Code::InvalidArgument => "InvalidArgument",
            Code::FailedPrecondition => "FailedPrecondition",
            Code::QuotaExceeded => "QuotaExceeded",
            Code::Unavailable => "Unavailable",
            Code::Internal => "Internal",
        }
    }
}

/// 统一错误 ✓（O14 ✓）。
///
/// 厂商原始错误**必须先映射**到本类型 ✓ —— 业务层只认 `code` ✓（O14 ✓）。
#[derive(Debug, Clone)]
pub struct OssError {
    /// 统一错误码 ✓（O14 ✓）。
    pub code: Code,
    /// 人类可读描述 ✓（**不含敏感信息** ✓）。
    pub message: String,
    /// **厂商原始错误码** ✓ —— 保留供排障 ✓ 但**不作判定依据** ✓（O14 ✓）。
    pub vendor_code: String,
}

impl OssError {
    /// 造一个统一错误 ✓。
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            vendor_code: String::new(),
        }
    }

    /// 造一个 InvalidArgument ✓。
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new(Code::InvalidArgument, message)
    }

    /// 造一个 NotFound ✓。
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(Code::NotFound, message)
    }

    /// 造一个 FailedPrecondition ✓。
    pub fn failed_precondition(message: impl Into<String>) -> Self {
        Self::new(Code::FailedPrecondition, message)
    }

    /// 带厂商码造一个统一错误 ✓（O14 ✓ —— 保留原始信息 ✓）。
    pub fn with_vendor(code: Code, message: impl Into<String>, vendor_code: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            vendor_code: vendor_code.into(),
        }
    }
}

/// 厂商特征 → 统一码 ✓（O15 ✓）—— key 用**小写**匹配 ✓。
fn vendor_map() -> &'static HashMap<&'static str, Code> {
    static MAP: OnceLock<HashMap<&'static str, Code>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::new();
        // 404 类 ✓
        for key in [
            "nosuchkey",
            "nosuchbucket",
            "nosuchfile",
            "notfound",
            "404",
            "nosuchuploadid",
            "nosuchupload",
            "nosuchversion",
            "entitynotfound",
        ] {
            map.insert(key, Code::NotFound);
        }
        // 403 类 ✓
        for key in [
            "accessdenied",
            "permissiondenied",
            "signaturedoesnotmatch",
            "403",
            "forbidden",
        ] {
            map.insert(key, Code::PermissionDenied);
        }
        // 409 类 ✓
        for key in ["bucketalreadyexists", "bucketalreadyownedbyyou", "409"] {
            map.insert(key, Code::AlreadyExists);
        }
        // 400 类 ✓
        for key in [
            "invalidargument",
            "invalidrequest",
            "invalidbucketname",
            "invalidobjectname",
            "400",
        ] {
            map.insert(key, Code::InvalidArgument);
        }
        // 412 类 ✓
        for key in ["preconditionfailed", "412"] {
            map.insert(key, Code::FailedPrecondition);
        }
        // 429 类 ✓
        for key in ["toomanyrequests", "slowdown", "limitexceeded", "429"] {
            map.insert(key, Code::QuotaExceeded);
        }
        // 网络 / 5xx 类 ✓（**不归 Internal** ✓）
        for key in [
            "serviceunavailable",
            "networkerror",
            "timeout",
            "timedout",
            "connectionreset",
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

/// 把厂商错误**映射**成统一码 ✓（O15 ✓）—— 未知码 → Internal ✓。
pub fn map_vendor_error(vendor_code: &str) -> Code {
    if vendor_code.trim().is_empty() {
        return Code::Internal;
    }
    vendor_map()
        .get(vendor_code.trim().to_lowercase().as_str())
        .copied()
        .unwrap_or(Code::Internal)
}

/// 把厂商错误包成统一错误 ✓（O14 ✓）。
pub fn wrap_vendor_error(
    vendor_code: &str,
    message: impl Into<String>,
) -> OssError {
    OssError::with_vendor(
        map_vendor_error(vendor_code),
        message,
        vendor_code,
    )
}

/// 判断该错误**能否重试** ✓（O15 ✓）。
///
/// 口径 ✓：QuotaExceeded（限流）→ 可重试 ✓ Unavailable → 可重试 ✓ 其他 → **不可重试** ✓。
pub fn is_retryable(code: Code) -> bool {
    matches!(code, Code::QuotaExceeded | Code::Unavailable)
}
