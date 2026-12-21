//! gRPC 线格式的帧编解码（行为规范 G01~G03 ✓ G04 ✓ G06 ✓ G09 ✓ G10 ✓）。
//!
//! gRPC 消息 = **1 字节压缩标志 + 4 字节大端长度 + 消息体** ✓
//!
//! **零依赖** ✓ —— 不引 tonic ✓ 自己按官方线格式实现 ✓
//! 与家族其他语言口径一致 ✓。

use std::collections::BTreeMap;

/// 帧头字节数 ✓（1 字节标志 + 4 字节长度 ✓）。
pub const FRAME_HEADER_SIZE: usize = 5;

/// protobuf 的 content-type ✓（G04 ✓）。
pub const CONTENT_TYPE_PROTO: &str = "application/grpc+proto";

/// JSON 的 content-type ✓（G04 ✓）。
pub const CONTENT_TYPE_JSON: &str = "application/grpc+json";

/// gRPC 的基础 content-type ✓（G04 ✓）。
pub const CONTENT_TYPE_BASE: &str = "application/grpc";

/// 状态码 trailer 头名 ✓（G06 ✓）。
pub const HEADER_GRPC_STATUS: &str = "Grpc-Status";

/// 状态消息 trailer 头名 ✓（G06 ✓）。
pub const HEADER_GRPC_MESSAGE: &str = "Grpc-Message";

/// 超时头名 ✓（G10 ✓ 保留头 ✓）。
pub const HEADER_TIMEOUT: &str = "Grpc-Timeout";

/// gRPC 的通用错误 ✓。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrpcError {
    /// 错误消息 ✓。
    pub message: String,
}

impl GrpcError {
    /// 造一个错误 ✓。
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for GrpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "grpc: {}", self.message)
    }
}

impl std::error::Error for GrpcError {}

/// 保留头集合 ✓（G10 ✓）。
const RESERVED_HEADERS: [&str; 8] = [
    "content-type",
    "grpc-timeout",
    "grpc-status",
    "grpc-message",
    "te",
    "user-agent",
    "grpc-encoding",
    "grpc-accept-encoding",
];

/// 按 gRPC 帧格式编码 ✓（G01 ✓）。
pub fn encode_frame(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(FRAME_HEADER_SIZE + message.len());
    out.push(0); // 未压缩 ✓
    out.extend_from_slice(&(message.len() as u32).to_be_bytes());
    out.extend_from_slice(message);
    out
}

/// 解 gRPC 帧 ✓（G01 ✓ G02 ✓ G03 ✓）。
///
/// G03：空输入 → 空消息 ✓ **不是错误** ✓
pub fn decode_frame(raw: &[u8]) -> Result<Vec<u8>, GrpcError> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    if raw.len() < FRAME_HEADER_SIZE {
        return Err(GrpcError::new(format!(
            "帧长度不足：需要 {} 字节，实际 {}",
            FRAME_HEADER_SIZE,
            raw.len()
        )));
    }
    if raw[0] != 0 {
        return Err(GrpcError::new(format!(
            "不支持压缩帧（标志位 {}）",
            raw[0]
        )));
    }
    let length = u32::from_be_bytes([raw[1], raw[2], raw[3], raw[4]]) as usize;
    if raw.len() - FRAME_HEADER_SIZE < length {
        return Err(GrpcError::new(format!(
            "帧声明长度超过实际数据（声明 {} 实际 {}）",
            length,
            raw.len() - FRAME_HEADER_SIZE
        )));
    }
    Ok(raw[FRAME_HEADER_SIZE..FRAME_HEADER_SIZE + length].to_vec())
}

/// 解一组连续到达的帧 ✓（G02 ✓）。
pub fn decode_frames(raw: &[u8]) -> Result<Vec<Vec<u8>>, GrpcError> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset < raw.len() {
        if raw.len() - offset < FRAME_HEADER_SIZE {
            return Err(GrpcError::new(format!(
                "剩余 {} 字节不足一帧",
                raw.len() - offset
            )));
        }
        let length =
            u32::from_be_bytes([raw[offset + 1], raw[offset + 2], raw[offset + 3], raw[offset + 4]])
                as usize;
        if raw.len() - offset - FRAME_HEADER_SIZE < length {
            return Err(GrpcError::new(format!(
                "帧声明长度超过实际数据（声明 {}）",
                length
            )));
        }
        out.push(
            raw[offset + FRAME_HEADER_SIZE..offset + FRAME_HEADER_SIZE + length].to_vec(),
        );
        offset += FRAME_HEADER_SIZE + length;
    }
    Ok(out)
}

/// 规整 content-type ✓（G04 ✓）。
pub fn normalize_content_type(value: &str) -> String {
    let lower = value.trim().to_lowercase();
    match lower.find(';') {
        Some(index) => lower[..index].trim().to_string(),
        None => lower,
    }
}

/// 判断是不是 gRPC 的 content-type ✓（G04 ✓）。
pub fn is_grpc_content_type(value: &str) -> bool {
    let normalized = normalize_content_type(value);
    normalized == CONTENT_TYPE_BASE || normalized.starts_with(&format!("{CONTENT_TYPE_BASE}+"))
}

/// 校验 content-type ✓（G04 ✓）。
pub fn validate_content_type(value: &str) -> Result<(), GrpcError> {
    let normalized = normalize_content_type(value);
    if normalized.is_empty() {
        return Err(GrpcError::new("缺少 content-type"));
    }
    if !is_grpc_content_type(value) {
        return Err(GrpcError::new(format!(
            "content-type 不是 gRPC（\"{value}\"）"
        )));
    }
    Ok(())
}

/// 判断头名是不是保留头 ✓（G10 ✓）。
pub fn is_reserved_header(name: &str) -> bool {
    RESERVED_HEADERS
        .iter()
        .any(|item| item.eq_ignore_ascii_case(name.trim()))
}

/// 去掉保留头 ✓（G10 ✓）。
pub fn sanitize_headers(headers: &BTreeMap<String, Vec<String>>) -> BTreeMap<String, Vec<String>> {
    headers
        .iter()
        .filter(|(key, _)| !is_reserved_header(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// 把头映射规整成小写键 ✓（G09 ✓）。
pub fn normalize_metadata(headers: &BTreeMap<String, Vec<String>>) -> BTreeMap<String, Vec<String>> {
    headers
        .iter()
        .filter_map(|(key, value)| {
            let lower = key.trim().to_lowercase();
            if lower.is_empty() {
                None
            } else {
                Some((lower, value.clone()))
            }
        })
        .collect()
}
