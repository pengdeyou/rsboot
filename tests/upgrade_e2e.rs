//! 协议升级的端到端测试：真 socket 上看 `101` 头长什么样、字节流接得上不。
//!
//! 这条通道单测覆盖不到：`101` 的头必须**没有** `content-length`、必须是
//! `connection: upgrade`，写完头之后服务端不能再往连接上插任何 HTTP 字节。
//! 这三点都只有在真连接上才验证得出来。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use rsboot::config::Config;
use rsboot::web::http::Status;
use rsboot::web::response::Response;
use rsboot::web::route::Router;
use rsboot::App;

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

/// 逐字节读到空行为止，这样头之后跟着的字节一个都不会被吃掉。
fn read_head(s: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    loop {
        let n = s.read(&mut b).unwrap();
        assert!(
            n > 0,
            "头还没读完连接就断了：{:?}",
            String::from_utf8_lossy(&buf)
        );
        buf.push(b[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8(buf).unwrap()
}

#[test]
fn upgrade_writes_a_clean_101_and_hands_over_the_stream() {
    let router = Router::new()
        .get("/raw", |_, _| {
            Response::new(Status::SWITCHING_PROTOCOLS)
                .with_header("upgrade", "raw-test")
                .on_upgrade(|io| {
                    // 升级之后这里说多少就是多少：读 4 字节、回 4 字节
                    let mut buf = [0u8; 4];
                    io.read_exact(&mut buf)?;
                    io.write_all(&buf)?;
                    Ok(())
                })
        })
        .unwrap();

    let addr = serve(router);
    let mut s = connect(&addr);
    s.write_all(
        b"GET /raw HTTP/1.1\r\nHost: x\r\nUpgrade: raw-test\r\nConnection: Upgrade\r\n\r\n",
    )
    .unwrap();

    let head = read_head(&mut s);
    let lower = head.to_ascii_lowercase();
    assert!(lower.starts_with("http/1.1 101 "), "{head:?}");
    assert!(lower.contains("connection: upgrade"), "{head:?}");
    assert!(lower.contains("upgrade: raw-test"), "{head:?}");
    assert!(
        !lower.contains("content-length"),
        "101 不能带 content-length（严格的客户端会判协议错误）：{head:?}"
    );
    assert!(
        !lower.contains("connection: close"),
        "升级之后连接不是要关，而是要换协议：{head:?}"
    );

    // 字节流双向可用
    s.write_all(b"ping").unwrap();
    let mut back = [0u8; 4];
    s.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"ping");

    // 闭包返回即关连接：客户端看到 EOF，而不是一个继续挂在 keep-alive 上的连接
    let mut extra = [0u8; 1];
    assert_eq!(s.read(&mut extra).unwrap(), 0, "处理器返回后连接必须关闭");
}

#[test]
fn upgrade_sees_bytes_already_pipelined_after_the_handshake() {
    // 脚本客户端常把握手和第一段数据一次写出去：那时字节已经在连接的读缓冲
    // 里了，如果升级时不交出去，第一帧就永远收不到。
    let router = Router::new()
        .get("/raw", |_, _| {
            Response::new(Status::SWITCHING_PROTOCOLS)
                .with_header("upgrade", "raw-test")
                .on_upgrade(|io| {
                    let mut buf = [0u8; 5];
                    io.read_exact(&mut buf)?;
                    io.write_all(&buf)?;
                    Ok(())
                })
        })
        .unwrap();

    let addr = serve(router);
    let mut s = connect(&addr);
    // 头 + 数据一次写
    s.write_all(
        b"GET /raw HTTP/1.1\r\nHost: x\r\nUpgrade: raw-test\r\nConnection: Upgrade\r\n\r\nearly",
    )
    .unwrap();

    let head = read_head(&mut s);
    assert!(head.starts_with("HTTP/1.1 101"), "{head:?}");
    let mut back = [0u8; 5];
    s.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"early", "握手后紧跟的字节必须被交进新协议");
}

#[test]
fn plain_response_still_gets_content_length() {
    // 反向断言：只有带 upgrade 的响应才走短路径
    let router = Router::new()
        .get("/plain", |_, _| Response::text("ok"))
        .unwrap();
    let addr = serve(router);
    let mut s = connect(&addr);
    s.write_all(b"GET /plain HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .unwrap();
    let head = read_head(&mut s);
    let lower = head.to_ascii_lowercase();
    assert!(lower.contains("content-length: 2"), "{head:?}");
    assert!(lower.contains("connection: close"), "{head:?}");
}
