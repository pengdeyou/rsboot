//! 最小 gRPC 帧层（零依赖手写，不引 tonic / hyper）。
//!
//! gRPC 消息 = 1 字节压缩标志 + 4 字节大端长度 + protobuf 载荷。
//! HTTP/2 传输层见 `etcd_grpc` 里的 `Http2Conn`。

use std::fmt;

/// gRPC 帧错误。
#[derive(Debug)]
pub enum GrpcError {
    Frame(String),
    Status(u32, String),
}

impl fmt::Display for GrpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GrpcError::Frame(s) => write!(f, "gRPC 帧错误: {s}"),
            GrpcError::Status(code, msg) => write!(f, "gRPC status {code}: {msg}"),
        }
    }
}
impl std::error::Error for GrpcError {}

/// 包一帧 gRPC 消息。
pub fn encode_frame(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(0); // 未压缩
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// 从字节流取一帧（返回 (载荷, 消耗字节数)）。
pub fn decode_frame(data: &[u8]) -> Result<(&[u8], usize), GrpcError> {
    if data.len() < 5 {
        return Err(GrpcError::Frame("帧头不足 5 字节".into()));
    }
    let compressed = data[0];
    if compressed != 0 {
        return Err(GrpcError::Frame(format!("不支持压缩帧: {compressed}")));
    }
    let len = u32::from_be_bytes(data[1..5].try_into().unwrap()) as usize;
    if data.len() < 5 + len {
        return Err(GrpcError::Frame("帧载荷不足".into()));
    }
    Ok((&data[5..5 + len], 5 + len))
}

/// 解析 trailer 里的 grpc-status / grpc-message。
pub fn grpc_status(headers: &[(String, String)]) -> Result<(), GrpcError> {
    let mut code = 0u32;
    let mut msg = String::new();
    for (k, v) in headers {
        match k.to_ascii_lowercase().as_str() {
            "grpc-status" => code = v.parse().unwrap_or(0),
            "grpc-message" => msg = v.clone(),
            _ => {}
        }
    }
    if code == 0 {
        Ok(())
    } else {
        Err(GrpcError::Status(code, msg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip() {
        let frame = encode_frame(&[0x08, 0x96, 0x01]);
        assert_eq!(frame, vec![0, 0, 0, 0, 3, 0x08, 0x96, 0x01]);
        let (payload, used) = decode_frame(&frame).unwrap();
        assert_eq!(payload, &[0x08, 0x96, 0x01]);
        assert_eq!(used, 8);
    }

    #[test]
    fn truncated_frame() {
        assert!(decode_frame(&[0, 0, 0]).is_err());
        assert!(decode_frame(&[0, 0, 0, 0, 9, 1]).is_err());
    }

    #[test]
    fn status_ok_and_error() {
        assert!(grpc_status(&[("grpc-status".into(), "0".into())]).is_ok());
        assert!(grpc_status(&[
            ("grpc-status".into(), "5".into()),
            ("grpc-message".into(), "not found".into()),
        ])
        .is_err());
    }
}
