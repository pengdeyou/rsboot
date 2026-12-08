use super::*;

/// 连接可以是明文 `TcpStream`，也可以是 TLS 会话。
/// 用 trait object 让 `BufReader` 与池的类型保持不变。
pub trait ReadWrite: Read + Write {}
