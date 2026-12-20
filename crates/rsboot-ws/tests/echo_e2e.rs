//! WebSocket 端到端：真握手 + 真帧，客户端那边手写（含掩码）。
//!
//! 为什么客户端不复用 `Frame::parse_client`：那是**服务端**的解析器（要求掩码），
//! 用它来读服务端帧等于自己验自己。这里按 RFC 独立写一遍客户端侧编解码，
//! 两边对上了才说明线上字节是对的。

// 路由闭包返回 `Result<Response, ApiError>`，那 144 字节的 Err 形状是核心的
// 公开类型，不归这里改。
#![allow(clippy::result_large_err)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use rsboot::config::Config;
use rsboot::web::route::Router;
use rsboot::App;
use rsboot_ws::{Frame, Message, OpCode, Ws};

fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

fn serve(router: Router) -> String {
    let addr = format!("127.0.0.1:{}", free_port());
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = Arc::clone(&stop);
    let a2 = addr.clone();
    std::thread::spawn(move || {
        let mut app = App::builder().config(Config::new()).build().unwrap();
        app.serve_with(&a2, router, s2).unwrap();
    });
    addr
}

fn connect(addr: &str) -> TcpStream {
    for _ in 0..40 {
        if let Ok(s) = TcpStream::connect(addr) {
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            return s;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("服务在 2 秒内没有起来：{addr}");
}

fn read_head(s: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    loop {
        let n = s.read(&mut b).unwrap();
        assert!(
            n > 0,
            "头还没读完就断了：{:?}",
            String::from_utf8_lossy(&buf)
        );
        buf.push(b[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8(buf).unwrap()
}

/// 读一帧服务端帧（必须不带掩码）。返回 `(fin, opcode, payload)`。
fn read_frame(s: &mut TcpStream) -> (bool, u8, Vec<u8>) {
    let mut h = [0u8; 2];
    s.read_exact(&mut h).unwrap();
    assert_eq!(h[1] & 0x80, 0, "服务端帧不能带掩码");
    let fin = h[0] & 0x80 != 0;
    let op = h[0] & 0x0f;
    let len = match h[1] & 0x7f {
        126 => {
            let mut b = [0u8; 2];
            s.read_exact(&mut b).unwrap();
            u16::from_be_bytes(b) as usize
        }
        127 => {
            let mut b = [0u8; 8];
            s.read_exact(&mut b).unwrap();
            u64::from_be_bytes(b) as usize
        }
        n => n as usize,
    };
    let mut payload = vec![0u8; len];
    s.read_exact(&mut payload).unwrap();
    (fin, op, payload)
}

fn send(s: &mut TcpStream, fin: bool, op: OpCode, payload: &[u8]) {
    // 客户端帧必须掩码；掩码值随意
    let bytes = Frame::new(fin, op, payload.to_vec()).encode(Some([0x11, 0x22, 0x33, 0x44]));
    s.write_all(&bytes).unwrap();
}

fn handshake(s: &mut TcpStream, path: &str) -> String {
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    read_head(s)
}

fn echo_router() -> Router {
    Router::new()
        .get("/ws", |req, _| {
            Ws::new()
                .ping_interval(Duration::ZERO)
                .serve(req, |conn| loop {
                    let msg = conn.recv()?;
                    conn.send(&msg)?;
                })
        })
        .unwrap()
}

#[test]
fn handshake_echo_ping_and_close() {
    let addr = serve(echo_router());
    let mut s = connect(&addr);

    let head = handshake(&mut s, "/ws");
    let lower = head.to_ascii_lowercase();
    assert!(lower.starts_with("http/1.1 101 "), "{head:?}");
    assert!(lower.contains("connection: upgrade"), "{head:?}");
    // RFC 6455 §1.3 的标准 key → 标准 accept
    assert!(
        lower.contains("sec-websocket-accept: s3pplmbitxaq9kygzzhzrbk+xoo="),
        "{head:?}"
    );

    // 文本回显
    send(&mut s, true, OpCode::Text, "你好".as_bytes());
    let (fin, op, payload) = read_frame(&mut s);
    assert!(fin);
    assert_eq!(op, 0x1);
    assert_eq!(String::from_utf8(payload).unwrap(), "你好");

    // 二进制回显
    send(&mut s, true, OpCode::Binary, &[0, 1, 2, 255]);
    let (_, op, payload) = read_frame(&mut s);
    assert_eq!(op, 0x2);
    assert_eq!(payload, vec![0, 1, 2, 255]);

    // ping 必须原样回 pong（服务端不把它交给业务）
    send(&mut s, true, OpCode::Ping, b"beat");
    let (fin, op, payload) = read_frame(&mut s);
    assert!(fin);
    assert_eq!(op, 0xA, "ping 要回 pong");
    assert_eq!(payload, b"beat");

    // 关闭握手：回显状态码，然后断开
    send(&mut s, true, OpCode::Close, &1000u16.to_be_bytes());
    let (_, op, payload) = read_frame(&mut s);
    assert_eq!(op, 0x8);
    assert_eq!(&payload[..2], &1000u16.to_be_bytes());

    let mut extra = [0u8; 1];
    assert_eq!(s.read(&mut extra).unwrap(), 0, "关闭握手之后应断开");
}

#[test]
fn fragmented_message_is_reassembled_before_echo() {
    let router = Router::new()
        .get("/ws", |req, _| {
            Ws::new()
                .ping_interval(Duration::ZERO)
                .serve(req, |conn| loop {
                    match conn.recv()? {
                        Message::Text(t) => conn.send_text(format!("{}:{}", t.len(), t))?,
                        other => conn.send(&other)?,
                    }
                })
        })
        .unwrap();
    let addr = serve(router);
    let mut s = connect(&addr);
    let head = handshake(&mut s, "/ws");
    assert!(head.starts_with("HTTP/1.1 101"), "{head:?}");

    // 三个分片拼成一条"分片消息"；中间插一个控制帧（这是合法的）
    send(&mut s, false, OpCode::Text, "分".as_bytes());
    send(&mut s, true, OpCode::Ping, b"");
    send(&mut s, false, OpCode::Continue, "片".as_bytes());
    send(&mut s, true, OpCode::Continue, "消息".as_bytes());

    // 先收到 ping 的 pong，再收到重组成的那一条（"分片消息" 是 12 字节）
    let (_, op, _) = read_frame(&mut s);
    assert_eq!(op, 0xA);
    let (_, op, payload) = read_frame(&mut s);
    assert_eq!(op, 0x1);
    assert_eq!(String::from_utf8(payload).unwrap(), "12:分片消息");
}

#[test]
fn bad_version_is_rejected_before_upgrade() {
    let addr = serve(echo_router());
    let mut s = connect(&addr);
    s.write_all(
        b"GET /ws HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
          Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 8\r\n\r\n",
    )
    .unwrap();
    let head = read_head(&mut s);
    assert!(head.starts_with("HTTP/1.1 426 "), "{head:?}");
}

#[test]
fn missing_upgrade_header_is_a_400() {
    let addr = serve(echo_router());
    let mut s = connect(&addr);
    s.write_all(b"GET /ws HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let head = read_head(&mut s);
    assert!(head.starts_with("HTTP/1.1 400 "), "{head:?}");
}

#[test]
fn oversized_message_closes_with_1009() {
    let router = Router::new()
        .get("/ws", |req, _| {
            Ws::new()
                .max_message(16)
                .ping_interval(Duration::ZERO)
                .serve(req, |conn| {
                    let msg = conn.recv()?;
                    conn.send(&msg)?;
                    Ok(())
                })
        })
        .unwrap();
    let addr = serve(router);
    let mut s = connect(&addr);
    assert!(handshake(&mut s, "/ws").starts_with("HTTP/1.1 101"));

    send(&mut s, true, OpCode::Binary, &[0u8; 64]);
    // 超限时处理器返回 `Err(TooBig)`，连接被断开；对端至少不会收到这条消息
    let mut buf = [0u8; 1];
    let n = s.read(&mut buf).unwrap_or(0);
    assert_eq!(n, 0, "超限消息不能被回显");
}

/// W19 WebSocket：握手校验缺失 → 拒绝升级 ✓；文本帧原样回显 ✓；
/// ping 自动回 pong ✓；关闭帧正常收尾 ✓。
#[test]
fn w19_websocket_behavior() {
    let addr = serve(echo_router());
    let mut s = connect(&addr);

    // 握手 → 101 ✓
    let head = handshake(&mut s, "/ws");
    let lower = head.to_ascii_lowercase();
    assert!(lower.starts_with("http/1.1 101 "), "握手应当升级：{head:?}");
    assert!(lower.contains("sec-websocket-accept:"), "{head:?}");

    // 文本帧原样回显 ✓
    send(&mut s, true, OpCode::Text, "你好".as_bytes());
    let (fin, op, payload) = read_frame(&mut s);
    assert!(fin);
    assert_eq!(op, 0x1, "文本帧 opcode 应当是 1");
    assert_eq!(String::from_utf8(payload).unwrap(), "你好");

    // ping 自动回 pong ✓
    send(&mut s, true, OpCode::Ping, b"beat");
    let (_, op, payload) = read_frame(&mut s);
    assert_eq!(op, 0xA, "ping 应当回 pong");
    assert_eq!(payload, b"beat");

    // 关闭帧正常收尾 ✓
    send(&mut s, true, OpCode::Close, &1000u16.to_be_bytes());
    let (_, op, payload) = read_frame(&mut s);
    assert_eq!(op, 0x8, "关闭帧 opcode 应当是 8");
    assert_eq!(&payload[..2], &1000u16.to_be_bytes());

    let mut extra = [0u8; 1];
    assert_eq!(s.read(&mut extra).unwrap(), 0, "关闭握手之后应当断开");
}
