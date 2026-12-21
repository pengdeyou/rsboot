//! rsboot-grpc —— gRPC 线格式实现（零依赖）。
//!
//! 家族规范：`gboot-grpc/docs/GRPC-BEHAVIOR.md` 的 G01~G20 ✓
//! 与 Go / Java / PHP / Python 共用同一份语料 ✓ —— 同一条消息编码出的字节完全一致 ✓
//!
//! 用法：
//!
//! ```text
//! use rsboot_grpc::{decode_frame, encode_frame};
//!
//! let frame = encode_frame(b"\x08\x01");
//! let message = decode_frame(&frame).unwrap();
//! ```

#![forbid(unsafe_code)]

pub mod frame;
pub mod protobuf;
pub mod status;

pub use frame::{
    decode_frame, decode_frames, encode_frame, is_grpc_content_type, is_reserved_header,
    normalize_content_type, normalize_metadata, sanitize_headers, validate_content_type, GrpcError,
    CONTENT_TYPE_BASE, CONTENT_TYPE_JSON, CONTENT_TYPE_PROTO, FRAME_HEADER_SIZE,
    HEADER_GRPC_MESSAGE, HEADER_GRPC_STATUS, HEADER_TIMEOUT,
};
pub use protobuf::{
    decode, encode, Field, FieldType, MessageSpec, Value, WIRE_BYTES, WIRE_FIXED32, WIRE_FIXED64,
    WIRE_VARINT,
};
pub use status::{
    method_path, normalize_path, split_method_path, GrpcStatusError, Status, Trailer,
    INTERNAL_MESSAGE,
};

/// crate 版本 ✓。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
