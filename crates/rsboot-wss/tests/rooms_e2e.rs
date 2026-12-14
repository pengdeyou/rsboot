// 路由闭包返回 `Result<Response, ApiError>`：那 144 字节的 Err 形状是核心的
// 公开类型，不归这里的测试改。
#![allow(clippy::result_large_err)]

//! WebSocket 服务端层的端到端：两个真连接、真房间、真广播。
//!
//! 客户端还是手写的（握手 + 掩码帧），和 `rsboot-ws` 的 e2e 一样不借服务端的
//! 解析器来验自己。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use rsboot::config::Config;
use rsboot::web::route::Router;
use rsboot::{App, Response};
use rsboot_ws::{Frame, Message, OpCode, Ws};
use rsboot_wss::{Control, Event, Hub};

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

/// 房间名从 `?room=` 取，缺省 `lobby`。
fn room_of(query: &str) -> String {
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix("room="))
        .unwrap_or("lobby")
        .to_string()
}

fn router(hub: Arc<Hub>) -> Router {
    let ws = Arc::clone(&hub);
    let stats = Arc::clone(&hub);
    Router::new()
        .get("/ws", move |req, _| {
            let hub = Arc::clone(&ws);
            let room = room_of(req.query);
            hub.serve(req, &room, |_conn, peer, event| {
                if let Event::Said(Message::Text(text)) = event {
                    // 广播给同房间的其他人；自己不回，前端本地渲染
                    peer.say(format!("#{}: {text}", peer.id()));
                }
                Control::Continue
            })
        })
        .unwrap()
        .get("/stats", move |_, _| {
            let rooms: Vec<String> = stats
                .rooms()
                .into_iter()
                .map(|r| format!("{}:{}", r.name, r.size))
                .collect();
            Response::text(format!(
                "online={} rooms={}",
                stats.online(),
                rooms.join(",")
            ))
        })
        .unwrap()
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

fn handshake(s: &mut TcpStream, path: &str) -> String {
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    read_head(s)
}

fn open(addr: &str, room: &str) -> TcpStream {
    let mut s = connect(addr);
    let head = handshake(&mut s, &format!("/ws?room={room}"));
    assert!(
        head.to_ascii_lowercase().starts_with("http/1.1 101 "),
        "{head:?}"
    );
    s
}

/// 读一帧服务端帧（必须不带掩码）。
fn read_frame(s: &mut TcpStream) -> Option<String> {
    let mut h = [0u8; 2];
    match s.read_exact(&mut h) {
        Ok(()) => {}
        Err(e)
            if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut =>
        {
            return None;
        }
        Err(e) => panic!("读帧头失败：{e}"),
    }
    assert_eq!(h[1] & 0x80, 0, "服务端帧不能带掩码");
    assert_eq!(h[0] & 0x0f, 0x1, "只测文本帧");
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
    Some(String::from_utf8(payload).unwrap())
}

fn send_text(s: &mut TcpStream, text: &str) {
    let bytes = Frame::new(true, OpCode::Text, text.as_bytes().to_vec())
        .encode(Some([0x11, 0x22, 0x33, 0x44]));
    s.write_all(&bytes).unwrap();
}

fn http_get(addr: &str, path: &str) -> String {
    let mut s = connect(addr);
    let req = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out.split("\r\n\r\n").nth(1).unwrap_or("").to_string()
}

#[test]
fn two_clients_in_one_room_hear_each_other() {
    let hub = Arc::new(Hub::new().ws(Ws::new().ping_interval(Duration::ZERO)));
    let addr = serve(router(hub));

    let mut a = open(&addr, "lobby");
    let mut b = open(&addr, "lobby");

    // a 是 1 号，b 是 2 号
    send_text(&mut a, "你好");
    assert_eq!(read_frame(&mut b).as_deref(), Some("#1: 你好"));

    send_text(&mut b, "hi");
    assert_eq!(read_frame(&mut a).as_deref(), Some("#2: hi"));

    // 不回给自己：a 这次不该再收到东西
    a.set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    assert_eq!(read_frame(&mut a), None, "广播不该回给发送者");
}

#[test]
fn rooms_do_not_leak() {
    let hub = Arc::new(Hub::new().ws(Ws::new().ping_interval(Duration::ZERO)));
    let addr = serve(router(hub));

    let mut a = open(&addr, "red");
    let mut c = open(&addr, "blue");

    send_text(&mut a, "only red");
    c.set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    assert_eq!(read_frame(&mut c), None, "别的房间不该收到");

    // 同房间还是通的
    let mut a2 = open(&addr, "red");
    send_text(&mut a, "red again");
    assert_eq!(read_frame(&mut a2).as_deref(), Some("#1: red again"));
}

#[test]
fn stats_follow_join_and_leave() {
    let hub = Arc::new(Hub::new().ws(Ws::new().ping_interval(Duration::ZERO)));
    let addr = serve(router(Arc::clone(&hub)));

    assert_eq!(http_get(&addr, "/stats"), "online=0 rooms=");
    let mut a = open(&addr, "lobby");
    let b = open(&addr, "lobby");
    assert_eq!(http_get(&addr, "/stats"), "online=2 rooms=lobby:2");

    // 关掉一条：房间表要跟着掉（Peer 的 Drop）
    drop(b);
    for _ in 0..60 {
        if http_get(&addr, "/stats") == "online=1 rooms=lobby:1" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(http_get(&addr, "/stats"), "online=1 rooms=lobby:1");

    // 正常关闭握手：发 close，再断开；服务端要把它从房间表里摘掉
    let bytes = Frame::new(true, OpCode::Close, 1000u16.to_be_bytes().to_vec())
        .encode(Some([0x11, 0x22, 0x33, 0x44]));
    a.write_all(&bytes).unwrap();
    drop(a);
    for _ in 0..60 {
        if hub.online() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(hub.online(), 0);
}
