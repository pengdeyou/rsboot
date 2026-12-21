//! 最小 HTTP/2 客户端（h2c prior-knowledge，零依赖手写，不引 hyper / tonic）。
//!
//! etcd 内网默认明文 h2c，所以这里只实现 cleartext：连接前导 + SETTINGS +
//! HEADERS（HPACK 字面量，不做哈夫曼）+ DATA，读响应帧攒 DATA 载荷。
//! 支持 unary RPC —— gRPC 注册中心只需要 unary（Put/Range/Delete/Lease）。

use crate::grpc::{decode_frame, GrpcError};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

// 帧类型
const FRAME_SETTINGS: u8 = 0x4;
const FRAME_HEADERS: u8 = 0x1;
const FRAME_DATA: u8 = 0x0;
const FRAME_WINDOW_UPDATE: u8 = 0x8;
const FRAME_PING: u8 = 0x6;
const FRAME_GOAWAY: u8 = 0x7;

// 帧标志
const FLAG_END_STREAM: u8 = 0x1;
const FLAG_END_HEADERS: u8 = 0x4;
const FLAG_ACK: u8 = 0x1;

/// 组装一帧 HTTP/2。
fn frame(typ: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(9 + payload.len());
    let len = payload.len() as u32;
    out.push((len >> 16) as u8);
    out.push((len >> 8) as u8);
    out.push(len as u8);
    out.push(typ);
    out.push(flags);
    out.extend_from_slice(&stream.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// HPACK 字符串字面量（7 位长度前缀，不做哈夫曼）。
fn hpack_string(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    debug_assert!(bytes.len() < 128);
    out.push(bytes.len() as u8);
    out.extend_from_slice(bytes);
}

/// HPACK：索引名 + 字面量值（不带索引）。
fn hpack_indexed_name(index: u8, value: &str) -> Vec<u8> {
    let mut out = vec![index]; // 0x00 前缀 + 7 位索引
    hpack_string(&mut out, value);
    out
}

/// HPACK：新名字 + 字面量值（不带索引）。
fn hpack_new_name(name: &str, value: &str) -> Vec<u8> {
    let mut out = vec![0x00];
    hpack_string(&mut out, name);
    hpack_string(&mut out, value);
    out
}

/// 构造请求 HEADERS 的 HPACK 块。
/// 静态表：1=:authority, 3=:method POST, 6=:scheme http, 31=content-type。
fn request_headers(authority: &str, path: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0x83]); // :method POST（静态索引 3）
    out.extend_from_slice(&[0x86]); // :scheme http（静态索引 6）
    out.extend_from_slice(&hpack_new_name(":path", path));
    out.extend_from_slice(&hpack_indexed_name(1, authority)); // :authority
    out.extend_from_slice(&hpack_indexed_name(31, "application/grpc")); // content-type
    out.extend_from_slice(&hpack_new_name("te", "trailers")); // te: trailers
    out
}

/// 读一帧（返回 type / flags / stream / payload）。
fn read_frame(stream: &mut TcpStream) -> Result<(u8, u8, u32, Vec<u8>), GrpcError> {
    let mut head = [0u8; 9];
    stream
        .read_exact(&mut head)
        .map_err(|e| GrpcError::Frame(format!("读帧头失败: {e}")))?;
    let len = ((head[0] as usize) << 16) | ((head[1] as usize) << 8) | head[2] as usize;
    let typ = head[3];
    let flags = head[4];
    let sid = u32::from_be_bytes(head[5..9].try_into().unwrap()) & 0x7FFF_FFFF;
    let mut payload = vec![0u8; len];
    stream
        .read_exact(&mut payload)
        .map_err(|e| GrpcError::Frame(format!("读帧载荷失败: {e}")))?;
    Ok((typ, flags, sid, payload))
}

/// 一次 h2c 连接（每个 unary RPC 新建连接，简单可靠；etcd 内网成本可接受）。
pub struct Http2Client {
    host: String,
    port: u16,
    timeout: Duration,
}

impl Http2Client {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
            timeout: Duration::from_secs(5),
        }
    }

    pub fn with_timeout(mut self, d: Duration) -> Self {
        self.timeout = d;
        self
    }

    /// 发一个 gRPC unary 调用：`path` 形如 `/etcdserverpb.KV/Put`。
    /// `payload` 是 protobuf 消息字节；返回响应的 protobuf 字节。
    pub fn invoke(&self, path: &str, payload: &[u8]) -> Result<Vec<u8>, GrpcError> {
        let addr = format!("{}:{}", self.host, self.port);
        let mut stream = TcpStream::connect(&addr)
            .map_err(|e| GrpcError::Frame(format!("连接 {addr} 失败: {e}")))?;
        stream.set_read_timeout(Some(self.timeout)).ok();
        stream.set_write_timeout(Some(self.timeout)).ok();

        // 1) 连接前导 + 空 SETTINGS
        stream.write_all(PREFACE).unwrap();
        stream.write_all(&frame(FRAME_SETTINGS, 0, 0, &[])).unwrap();
        stream.flush().unwrap();

        // 2) 等服务端 SETTINGS（必须 ACK，否则有的实现不发数据）
        let mut acked = false;
        let mut accumulated = Vec::new();
        let mut saw_end_stream = false;

        // 3) HEADERS（END_HEADERS，不带 END_STREAM）+ DATA（gRPC 帧，END_STREAM）
        let authority = format!("{}:{}", self.host, self.port);
        let headers = request_headers(&authority, path);
        stream
            .write_all(&frame(FRAME_HEADERS, FLAG_END_HEADERS, 1, &headers))
            .unwrap();
        let grpc = crate::grpc::encode_frame(payload);
        stream
            .write_all(&frame(FRAME_DATA, FLAG_END_STREAM, 1, &grpc))
            .unwrap();
        stream.flush().unwrap();

        // 4) 读帧：攒 stream 1 的 DATA；忽略 SETTINGS / WINDOW_UPDATE / PING
        while !saw_end_stream {
            let (typ, flags, sid, frame_payload) = read_frame(&mut stream)?;
            match typ {
                FRAME_SETTINGS if flags & FLAG_ACK == 0 => {
                    stream
                        .write_all(&frame(FRAME_SETTINGS, FLAG_ACK, 0, &[]))
                        .unwrap();
                    stream.flush().unwrap();
                    acked = true;
                }
                FRAME_PING if flags & FLAG_ACK == 0 => {
                    stream
                        .write_all(&frame(FRAME_PING, FLAG_ACK, 0, &frame_payload))
                        .unwrap();
                    stream.flush().unwrap();
                }
                FRAME_GOAWAY => {
                    return Err(GrpcError::Frame("服务端 GOAWAY".into()));
                }
                FRAME_DATA if sid == 1 => {
                    accumulated.extend_from_slice(&frame_payload);
                    if flags & FLAG_END_STREAM != 0 {
                        saw_end_stream = true;
                    }
                }
                FRAME_HEADERS if sid == 1 && flags & FLAG_END_STREAM != 0 => {
                    // trailer-only 结束（错误响应）
                    saw_end_stream = true;
                }
                _ => {}
            }
        }
        let _ = acked;

        if accumulated.is_empty() {
            return Err(GrpcError::Frame("响应没有 DATA".into()));
        }
        // 5) 拆 gRPC 帧（可能多帧，取第一帧的载荷）
        let (body, _) = decode_frame(&accumulated)?;
        Ok(body.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_layout() {
        let f = frame(FRAME_DATA, FLAG_END_STREAM, 1, &[1, 2, 3]);
        assert_eq!(f[..3], [0, 0, 3]);
        assert_eq!(f[3], FRAME_DATA);
        assert_eq!(f[4], FLAG_END_STREAM);
        assert_eq!(&f[5..9], &[0, 0, 0, 1]);
        assert_eq!(&f[9..], &[1, 2, 3]);
    }

    #[test]
    fn hpack_headers_shape() {
        let h = request_headers("127.0.0.1:2379", "/etcdserverpb.KV/Put");
        // :method POST 静态索引 3 → 0x83；:scheme http 静态索引 6 → 0x86
        assert_eq!(h[0], 0x83);
        assert_eq!(h[1], 0x86);
        // :path(5) + 长度 0x14(20) + "/etcdserverpb.KV/Put" 的前 5 字节
        assert!(h.windows(11).any(|w| w == b":path\x14/etcd"));
    }
}
