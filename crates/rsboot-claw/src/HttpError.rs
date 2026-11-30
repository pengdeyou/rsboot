//! 极简 HTTP/1.1 客户端。
//!
//! 只做爬虫需要的那半边：`GET`、keep-alive 复用、`Content-Length` / `chunked`
//! / 读到 EOF 三种 body 形态、3xx 跟随、cookie、可选 TLS（`tls` feature）。
//! 不做的：HTTP/2、gzip 解压、缓存。
//!
//! 为什么不用现成的 client：rsboot 核心零第三方依赖，扩展 crate 也守这条线；
//! 而爬虫对客户端的要求比一般 API 调用**更松**——不需要连接池并发安全，
//! 因为每个工作线程自己持有一个 `Client`，池天然是线程私有的。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, SystemTime};

use crate::cookies::Jar;
use crate::url::Url;

#[path = "ReadWrite.rs"]
pub mod read_write;
pub use read_write::ReadWrite;
#[path = "Error.rs"]
pub mod error;
pub use error::Error;
#[path = "Response.rs"]
pub mod response;
pub use response::Response;
#[path = "Proxy.rs"]
pub mod proxy;
pub use proxy::Proxy;
#[path = "Client.rs"]
pub mod client;
pub use client::Client;

impl<T: Read + Write> ReadWrite for T {}

pub type Conn = Box<dyn ReadWrite + Send>;

pub type Result<T> = std::result::Result<T, Error>;

/// `exchange` 的返回：`(状态, 头, body, 连接是否还能复用)`。
/// 拆成别名是因为 4 元组直接写在签名里会触发 `type_complexity`。
type Exchange = (u16, Vec<(String, String)>, Vec<u8>, bool);

/// 标准 base64（RFC 4648），只为 `Proxy-Authorization` 服务。
fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len() * 4 / 3 + 4);
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn header_of<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn read_head(r: &mut impl BufRead) -> Result<(u16, Vec<(String, String)>)> {
    let mut line = String::new();
    let n = r.read_line(&mut line)?;
    if n == 0 {
        return Err(Error::Protocol("empty response".into()));
    }
    let status_line = line.trim_end();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| Error::Protocol(format!("bad status line: {status_line}")))?;

    let mut headers = Vec::new();
    let mut total = 0usize;
    loop {
        line.clear();
        let n = r.read_line(&mut line)?;
        if n == 0 {
            return Err(Error::Protocol("truncated headers".into()));
        }
        total += n;
        if total > 64 * 1024 {
            return Err(Error::Protocol("headers too large".into()));
        }
        let l = line.trim_end_matches(['\r', '\n']);
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    Ok((status, headers))
}

fn read_chunked(r: &mut impl BufRead, max: usize) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        r.read_line(&mut line)?;
        let size_part = line.split([';', '\r', '\n']).next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_part, 16)
            .map_err(|_| Error::Protocol(format!("bad chunk size: {size_part:?}")))?;
        if size == 0 {
            // trailer
            loop {
                line.clear();
                let n = r.read_line(&mut line)?;
                if n == 0 || line.trim_end_matches(['\r', '\n']).is_empty() {
                    break;
                }
            }
            return Ok(body);
        }
        if body.len() + size > max {
            return Err(Error::BodyTooLarge { limit: max });
        }
        let mut chunk = vec![0u8; size];
        r.read_exact(&mut chunk)?;
        body.extend_from_slice(&chunk);
        // 块尾的 CRLF
        line.clear();
        r.read_line(&mut line)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    /// 起一个只服务 `n` 个连接的假服务器，请求内容交给 `f` 处理。
    fn serve(n: usize, f: impl Fn(&str, usize) -> String + Send + 'static) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        thread::spawn(move || {
            let mut served = 0usize;
            while served < n {
                let (mut s, _) = l.accept().unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                // 一个连接上可能连着好几个 keep-alive 请求
                while served < n {
                    let mut req = String::new();
                    loop {
                        let mut line = String::new();
                        if r.read_line(&mut line).unwrap() == 0 {
                            return;
                        }
                        if line.trim_end().is_empty() {
                            break;
                        }
                        req.push_str(&line);
                    }
                    let body = f(&req, served);
                    served += 1;
                    let keep = !body.contains("Connection: close");
                    let _ = s.write_all(body.as_bytes());
                    if !keep {
                        break;
                    }
                }
            }
        });
        format!("{addr}")
    }

    fn url(addr: &str, path: &str) -> Url {
        Url::parse(&format!("http://{addr}{path}")).unwrap()
    }

    #[test]
    fn reads_content_length() {
        let addr = serve(1, |_req, _| {
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"
                .into()
        });
        let mut c = Client::new();
        let r = c.get(&url(&addr, "/x")).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.text(), "hello");
        assert!(r.is_html());
        assert_eq!(r.url.path, "/x");
    }

    #[test]
    fn reads_chunked() {
        let addr = serve(1, |_req, _| {
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n7;x=y\r\n, world\r\n0\r\n\r\n".into()
        });
        let mut c = Client::new();
        let r = c.get(&url(&addr, "/")).unwrap();
        assert_eq!(r.text(), "hello, world");
    }

    #[test]
    fn reads_until_eof_when_no_length() {
        let addr = serve(1, |_req, _| {
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\nbody".into()
        });
        let mut c = Client::new();
        assert_eq!(c.get(&url(&addr, "/")).unwrap().text(), "body");
    }

    #[test]
    fn follows_redirects_relatively() {
        let addr = serve(2, |_req, i| {
            if i == 0 {
                "HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
            } else {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".into()
            }
        });
        let mut c = Client::new();
        let r = c.get(&url(&addr, "/start")).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.text(), "ok");
        assert_eq!(r.url.path, "/final");
    }

    #[test]
    fn redirect_loop_is_bounded() {
        let addr = serve(10, |_req, _| {
            "HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
        });
        let mut c = Client::new().max_body_bytes(1024);
        match c.get(&url(&addr, "/loop")) {
            Err(Error::TooManyRedirects(_)) => {}
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn keep_alive_reuses_connection() {
        let addr = serve(2, |_req, _| {
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc".into()
        });
        let mut c = Client::new();
        for _ in 0..2 {
            assert_eq!(c.get(&url(&addr, "/")).unwrap().text(), "abc");
        }
        assert_eq!(c.connects(), 1, "第二次应当复用连接");
    }

    #[test]
    fn body_limit_is_enforced() {
        let addr = serve(1, |_req, _| {
            "HTTP/1.1 200 OK\r\nContent-Length: 9999\r\nConnection: close\r\n\r\n".into()
        });
        let mut c = Client::new().max_body_bytes(1024);
        match c.get(&url(&addr, "/")) {
            Err(Error::BodyTooLarge { limit }) => assert_eq!(limit, 1024),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn extra_headers_override_ua_and_drop_reserved() {
        let addr = serve(1, |req, _| {
            let body = format!(
                "ua={}|xtoken={}|host={}",
                req.matches("User-Agent:").count(),
                req.contains("X-Token: abc"),
                req.contains("Host: ")
            );
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
        });
        let mut c = Client::new().user_agent("default-agent");
        let extra = vec![
            ("User-Agent".to_string(), "rotated-agent".to_string()),
            ("X-Token".to_string(), "abc".to_string()),
            ("Host".to_string(), "evil.example".to_string()),
        ];
        let r = c.get_with(&url(&addr, "/"), &extra).unwrap();
        assert_eq!(
            r.text(),
            "ua=1|xtoken=true|host=true",
            "UA 必须唯一且被覆盖"
        );
    }

    #[test]
    fn header_injection_is_blocked() {
        let addr = serve(1, |req, _| {
            let injected = req.contains("X-Evil");
            let body = if injected { "LEAK" } else { "clean" };
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
        });
        let mut c = Client::new();
        let extra = vec![("X-Bad".to_string(), "a\r\nX-Evil: 1".to_string())];
        assert_eq!(
            c.get_with(&url(&addr, "/"), &extra).unwrap().text(),
            "clean"
        );
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
    }

    #[test]
    fn proxy_spec_parsing() {
        let p = Proxy::parse("http://127.0.0.1:8888").unwrap();
        assert_eq!(p.addr(), "127.0.0.1:8888");
        assert!(p.auth.is_none());
        let q = Proxy::parse("http://u:p@proxy.local:3128").unwrap();
        assert_eq!(q.addr(), "proxy.local:3128");
        assert_eq!(q.auth.as_deref(), Some("Basic dTpw"));
        assert_eq!(
            Proxy::parse("proxy.local").unwrap().port,
            8080,
            "缺端口按 8080"
        );
        assert!(Proxy::parse("").is_none());
    }

    #[test]
    fn proxied_request_uses_absolute_uri_and_auth() {
        use std::sync::{Arc, Mutex};
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let seen = Arc::new(Mutex::new(String::new()));
        let s2 = seen.clone();
        thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut req = String::new();
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap() == 0 || line.trim_end().is_empty() {
                        break;
                    }
                    req.push_str(&line);
                }
                *s2.lock().unwrap() = req;
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            }
        });
        let mut c = Client::new().proxy(Some(Proxy::parse(&format!("http://u:p@{addr}")).unwrap()));
        let u = Url::parse("http://example.invalid/path?q=1").unwrap();
        assert_eq!(c.get(&u).unwrap().text(), "ok");
        let req = seen.lock().unwrap().clone();
        assert!(
            req.starts_with("GET http://example.invalid/path?q=1 HTTP/1.1"),
            "走代理必须用 absolute-form：{req}"
        );
        assert!(req.contains("Host: example.invalid"), "{req}");
        assert!(req.contains("Proxy-Authorization: Basic dTpw"), "{req}");
    }

    #[test]
    fn unknown_scheme_is_rejected_clearly() {
        // https 现在是走自研 TLS 的（要联网，不进单测）；这里只测白名单本身
        let mut c = Client::new();
        let u = Url {
            scheme: "ftp".to_string(),
            host: "example.com".to_string(),
            port: None,
            path: "/".to_string(),
            query: None,
        };
        match c.get(&u) {
            Err(Error::UnsupportedScheme(s)) => assert_eq!(s, "ftp"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn dead_pooled_connection_retries() {
        // 第一个连接正常返回但随即关闭；第二次请求应当自动重连
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        thread::spawn(move || {
            let mut count = 0;
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                while r.read_line(&mut line).unwrap() > 0 && !line.trim_end().is_empty() {
                    line.clear();
                }
                count += 1;
                let _ = s.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                        count, count
                    )
                    .as_bytes(),
                );
                if count >= 2 {
                    break;
                }
            }
        });
        let mut c = Client::new();
        assert_eq!(c.get(&url(&addr, "/")).unwrap().text(), "1");
        assert_eq!(c.get(&url(&addr, "/")).unwrap().text(), "2");
        assert_eq!(c.connects(), 2);
    }
}
