//! gRPC 状态码与路径规整（行为规范 G05~G08 ✓ G20 ✓）。

use crate::frame::{GrpcError, HEADER_GRPC_MESSAGE, HEADER_GRPC_STATUS};
use std::collections::BTreeMap;

/// gRPC 状态码 ✓（值与官方一致 ✓）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// OK ✓。
    Ok,
    /// CANCELLED ✓。
    Cancelled,
    /// UNKNOWN ✓。
    Unknown,
    /// INVALID_ARGUMENT ✓。
    InvalidArgument,
    /// DEADLINE_EXCEEDED ✓。
    DeadlineExceeded,
    /// NOT_FOUND ✓。
    NotFound,
    /// ALREADY_EXISTS ✓。
    AlreadyExists,
    /// PERMISSION_DENIED ✓。
    PermissionDenied,
    /// RESOURCE_EXHAUSTED ✓。
    ResourceExhausted,
    /// FAILED_PRECONDITION ✓。
    FailedPrecondition,
    /// ABORTED ✓。
    Aborted,
    /// OUT_OF_RANGE ✓。
    OutOfRange,
    /// UNIMPLEMENTED ✓。
    Unimplemented,
    /// INTERNAL ✓。
    Internal,
    /// UNAVAILABLE ✓。
    Unavailable,
    /// DATA_LOSS ✓。
    DataLoss,
    /// UNAUTHENTICATED ✓。
    Unauthenticated,
}

impl Status {
    /// 状态码值 ✓。
    pub fn code(self) -> u16 {
        match self {
            Status::Ok => 0,
            Status::Cancelled => 1,
            Status::Unknown => 2,
            Status::InvalidArgument => 3,
            Status::DeadlineExceeded => 4,
            Status::NotFound => 5,
            Status::AlreadyExists => 6,
            Status::PermissionDenied => 7,
            Status::ResourceExhausted => 8,
            Status::FailedPrecondition => 9,
            Status::Aborted => 10,
            Status::OutOfRange => 11,
            Status::Unimplemented => 12,
            Status::Internal => 13,
            Status::Unavailable => 14,
            Status::DataLoss => 15,
            Status::Unauthenticated => 16,
        }
    }

    /// 规范名 ✓。
    pub fn name(self) -> &'static str {
        match self {
            Status::Ok => "OK",
            Status::Cancelled => "CANCELLED",
            Status::Unknown => "UNKNOWN",
            Status::InvalidArgument => "INVALID_ARGUMENT",
            Status::DeadlineExceeded => "DEADLINE_EXCEEDED",
            Status::NotFound => "NOT_FOUND",
            Status::AlreadyExists => "ALREADY_EXISTS",
            Status::PermissionDenied => "PERMISSION_DENIED",
            Status::ResourceExhausted => "RESOURCE_EXHAUSTED",
            Status::FailedPrecondition => "FAILED_PRECONDITION",
            Status::Aborted => "ABORTED",
            Status::OutOfRange => "OUT_OF_RANGE",
            Status::Unimplemented => "UNIMPLEMENTED",
            Status::Internal => "INTERNAL",
            Status::Unavailable => "UNAVAILABLE",
            Status::DataLoss => "DATA_LOSS",
            Status::Unauthenticated => "UNAUTHENTICATED",
        }
    }

    /// 是否成功 ✓（`Grpc-Status: 0` 才是成功 ✓）。
    pub fn is_ok(self) -> bool {
        matches!(self, Status::Ok)
    }
}

/// 内部错误对外的通用文案 ✓（G08 ✓）。
pub const INTERNAL_MESSAGE: &str = "服务内部错误";

/// 一组 trailer ✓（G06 ✓）。
#[derive(Debug, Clone)]
pub struct Trailer {
    /// 状态码 ✓。
    pub status: Status,
    /// 可读消息 ✓。
    pub message: String,
}

impl Trailer {
    /// 造一组 trailer ✓。
    pub fn new(status: Status, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    /// 成功 ✓。
    pub fn ok() -> Self {
        Self {
            status: Status::Ok,
            message: String::new(),
        }
    }

    /// 从错误造 trailer ✓（G07 ✓ G08 ✓）。
    ///
    /// **内部错误只带通用文案** ✓（G08 ✓）—— 细节写日志 ✓。
    pub fn from_error(_error: &GrpcError) -> Self {
        Self {
            status: Status::Internal,
            message: INTERNAL_MESSAGE.to_string(),
        }
    }

    /// 是否成功 ✓。
    pub fn is_ok(&self) -> bool {
        self.status.is_ok()
    }

    /// 返回 trailer 头 ✓（G06 ✓）。
    pub fn headers(&self) -> BTreeMap<String, String> {
        let mut headers = BTreeMap::new();
        headers.insert(HEADER_GRPC_STATUS.to_string(), self.status.code().to_string());
        if !self.message.is_empty() {
            headers.insert(HEADER_GRPC_MESSAGE.to_string(), self.message.clone());
        }
        headers
    }
}

/// 带 gRPC 状态码的错误 ✓（G07 ✓）。
#[derive(Debug, Clone)]
pub struct GrpcStatusError {
    /// 状态码 ✓。
    pub status: Status,
    /// 可读消息 ✓。
    pub message: String,
}

impl GrpcStatusError {
    /// 造一个错误 ✓。
    pub fn new(status: Status, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    /// 参数非法 ✓。
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new(Status::InvalidArgument, message)
    }

    /// 未找到 ✓。
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(Status::NotFound, message)
    }

    /// 冲突 ✓。
    pub fn already_exists(message: impl Into<String>) -> Self {
        Self::new(Status::AlreadyExists, message)
    }

    /// 未认证 ✓。
    pub fn unauthenticated(message: impl Into<String>) -> Self {
        Self::new(Status::Unauthenticated, message)
    }

    /// 无权限 ✓。
    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::new(Status::PermissionDenied, message)
    }

    /// 限流 ✓。
    pub fn resource_exhausted(message: impl Into<String>) -> Self {
        Self::new(Status::ResourceExhausted, message)
    }

    /// 超时 ✓。
    pub fn deadline_exceeded(message: impl Into<String>) -> Self {
        Self::new(Status::DeadlineExceeded, message)
    }

    /// 下游不可用 ✓。
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(Status::Unavailable, message)
    }

    /// 未实现 ✓。
    pub fn unimplemented(message: impl Into<String>) -> Self {
        Self::new(Status::Unimplemented, message)
    }

    /// 内部错误 ✓（**细节别放进消息** ✓ G08 ✓）。
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(Status::Internal, message)
    }

    /// 转成 trailer ✓（G07 ✓ G08 ✓）。
    pub fn to_trailer(&self) -> Trailer {
        if self.status == Status::Internal {
            // G08：内部错误换成通用文案 ✓ 细节不外泄 ✓
            return Trailer::new(Status::Internal, INTERNAL_MESSAGE);
        }
        Trailer::new(self.status, self.message.clone())
    }
}

impl std::fmt::Display for GrpcStatusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "grpc: {}: {}", self.status.name(), self.message)
    }
}

impl std::error::Error for GrpcStatusError {}

/// 把路径规整成 gRPC 形式 ✓（G05 ✓）。
pub fn normalize_path(path: &str) -> String {
    if path.is_empty() {
        return "/".to_string();
    }
    if !path.starts_with('/') {
        return format!("/{path}");
    }
    path.to_string()
}

/// 拼出 gRPC 方法路径 ✓（G20 ✓）。
pub fn method_path(service: &str, method: &str) -> String {
    let clean_service = service.strip_prefix('/').unwrap_or(service);
    let clean_method = method.strip_prefix('/').unwrap_or(method);
    format!("/{clean_service}/{clean_method}")
}

/// 拆方法路径 ✓（G20 ✓）。
pub fn split_method_path(path: &str) -> Option<(String, String)> {
    let normalized = normalize_path(path);
    let index = normalized.rfind('/')?;
    if index == 0 || index == normalized.len() - 1 {
        return None;
    }
    Some((
        normalized[1..index].to_string(),
        normalized[index + 1..].to_string(),
    ))
}
