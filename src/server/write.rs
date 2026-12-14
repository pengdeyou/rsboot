//! 响应序列化。
//!
//! 一处组装，所有路径都走它——包括 400/413 这类解析期错误。如果错误响应
//! 自己拼字节，迟早出现"错误响应缺 `Content-Length` 导致客户端挂住"这种问题。
//!
//! 三条强制规则：
//!
//! 1. **204/304 不能有 body**，也不能带 `Content-Length`（RFC 7230）。
//! 2. **HEAD 不写 body，但保留 `Content-Length`**——正是它让客户端知道
//!    "如果这是 GET 会拿到多大"。
//! 3. **所有头都经 `Headers::insert`**，含 CRLF 的值写不进去（响应拆分防护）。

use std::io::{self, Write};

use crate::server::profile;
use crate::web::response::Response;

/// 写完整响应。`head_only` 为真时不写 body（HEAD 请求）。
///
/// ## 一次系统调用
///
/// 早先版本对 `out`（就是 `TcpStream`）连着 `write!` 好几次：状态行一次、
/// 自动头几次、业务头每个一次、body 一次。每条响应 5~8 个 `write(2)`
/// 系统调用，在基准里是纯粹的白送开销。
///
/// 现在先在内存 `Vec` 里拼整条响应，最后 `write_all` 一次。这也是所有成熟
/// HTTP 服务端的做法（缓冲写出，`flush` 只发生在该发的时刻）。
pub fn write_response<W: Write>(
    out: &mut W,
    resp: &Response,
    close: bool,
    head_only: bool,
    trace: Option<&[u8]>,
    chunked: bool,
) -> io::Result<()> {
    let mut buf: Vec<u8> = Vec::with_capacity(96 + resp.headers.len() * 32 + resp.body.len());
    fill_head(&mut buf, resp, close, trace, chunked);
    if body_forbidden(resp) || head_only {
        out.write_all(&buf)?;
    } else if let Some(stream) = &resp.stream {
        // 头先落地：客户端拿到第一个字节就不再等 content-length，
        // 后面哪怕算得慢，也不会在浏览器里转圈。
        out.write_all(&buf)?;
        let mut sink = WriterSink { out, chunked };
        stream.send(&mut sink)?;
        sink.finish()?;
    } else {
        buf.extend_from_slice(&resp.body);
        out.write_all(&buf)?;
    }
    out.flush()
}

/// 把一块数据编码成 chunked 帧（`<hex>\r\n…\r\n`），非 chunked 时原样写。
fn write_chunk<W: Write>(out: &mut W, chunk: &[u8]) -> io::Result<()> {
    if chunk.is_empty() {
        // 空块就是终止信号，绝不能当数据发出去
        return Ok(());
    }
    let mut head = [0u8; 24];
    let n = chunk_head(&mut head, chunk.len());
    out.write_all(&head[..n])?;
    out.write_all(chunk)?;
    out.write_all(b"\r\n")
}

/// 一个完整的分块头：`<十六进制长度>\r\n`。返回写进 `buf` 的字节数。
///
/// 比 `format!("{:x}\r\n")` 省一次分配——每块都要用，热路径上这就是
/// "每块一次 malloc/free" 与"零分配"的区别。
fn chunk_head(buf: &mut [u8; 24], v: usize) -> usize {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut rev = [0u8; 16];
    let mut n = 0;
    let mut x = v;
    if x == 0 {
        rev[0] = b'0';
        n = 1;
    } else {
        while x > 0 {
            rev[n] = HEX[x & 0xf];
            n += 1;
            x >>= 4;
        }
    }
    for i in 0..n {
        buf[i] = rev[n - 1 - i];
    }
    buf[n] = b'\r';
    buf[n + 1] = b'\n';
    n + 2
}

/// 泛型写出路径的块落点（没有 fd，走 `Write`）。
struct WriterSink<'a, W: Write> {
    out: &'a mut W,
    chunked: bool,
}

impl<W: Write> WriterSink<'_, W> {
    fn finish(self) -> io::Result<()> {
        if self.chunked {
            self.out.write_all(b"0\r\n\r\n")?;
        }
        Ok(())
    }
}

impl<W: Write> crate::web::response::ChunkSink for WriterSink<'_, W> {
    fn send(&mut self, chunk: &[u8]) -> io::Result<()> {
        if self.chunked {
            write_chunk(self.out, chunk)
        } else {
            self.out.write_all(chunk)
        }
    }
}

/// `101/204/304` 一律不允许带 body（RFC 7230 / RFC 7231）。
///
/// `101` 也在这里：它不是"响应里面有内容"，而是"后面这条连接不再说 HTTP"。
/// 给它补一个 `content-length: 0` 会让严格的客户端（以及部分代理）当场判定
/// 协议错误——这也是为什么升级走的是单独的短路径。
fn body_forbidden(resp: &Response) -> bool {
    resp.status.0 == 101 || resp.status.0 == 204 || resp.status.0 == 304
}

/// 把状态行 + 全部头写进 `buf`（到结尾的 CRLF 为止）。
///
/// 抽出来是为了让"泛型写出"和"fd 直写（大 body 走 `writev`）"两条路径
/// 拼出**完全相同**的头字节——两份实现迟早跑偏。
/// 十进制写进缓冲。
///
/// `write!(buf, "{}", n)` 走的是 `io::Write::write_fmt` 那套格式化机械：
/// 每写一个数字要建一次 `Argument`、过一次 `Display` 的 dyn 调用。状态码和
/// content-length 是**每个响应**都要写两个数字，换成手写的取模拆分就够。
#[inline]
fn push_dec(buf: &mut Vec<u8>, mut v: u64) {
    if v == 0 {
        buf.push(b'0');
        return;
    }
    let mut tmp = [0u8; 20];
    let mut i = tmp.len();
    while v > 0 {
        i -= 1;
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    buf.extend_from_slice(&tmp[i..]);
}

fn fill_head(buf: &mut Vec<u8>, resp: &Response, close: bool, trace: Option<&[u8]>, chunked: bool) {
    let status = resp.status;

    // 状态行
    buf.extend_from_slice(b"HTTP/1.1 ");
    push_dec(buf, status.0 as u64);
    buf.push(b' ');
    buf.extend_from_slice(status.reason().as_bytes());
    buf.extend_from_slice(b"\r\n");

    // 自动头。业务头里已经有同名的，以业务头为准（下面会跳过重复写入）。
    // date 走秒级缓存：每响应重算一遍 RFC 1123 是纯浪费（actix 也是这么做）
    buf.extend_from_slice(b"date: ");
    buf.extend_from_slice(http_date_cached().as_bytes());
    buf.extend_from_slice(b"\r\nserver: ");
    buf.extend_from_slice(SERVER.as_bytes());
    buf.extend_from_slice(b"\r\n");
    if !body_forbidden(resp) {
        if chunked {
            // 长度未知，只能声明"边算边分块"。HTTP/1.0 没有 chunked，
            // 那种情况下调用方会把 `chunked` 传 false，改由关闭连接界定 body。
            buf.extend_from_slice(b"transfer-encoding: chunked\r\n");
        } else {
            buf.extend_from_slice(b"content-length: ");
            push_dec(buf, resp.body.len() as u64);
            buf.extend_from_slice(b"\r\n");
        }
    }
    if resp.upgrade.is_some() {
        // 升级响应必须自报 `connection: upgrade`：写成 `close` 浏览器会认，
        // 但它同时也告诉中间代理"这条连接要断了"，代理据此断开就白升级了。
        buf.extend_from_slice(b"connection: upgrade\r\n");
    } else if close {
        buf.extend_from_slice(b"connection: close\r\n");
    } else {
        buf.extend_from_slice(b"connection: keep-alive\r\n");
    }

    for (name, value) in resp.headers.iter() {
        // 这几个由本层负责，业务侧设置会被覆盖成一致的值
        if matches!(
            name,
            "content-length" | "connection" | "date" | "server" | "transfer-encoding"
        ) {
            continue;
        }
        // 再过一遍校验：value 里若混进 CRLF（比如来自用户数据）就丢弃
        if name.is_empty() || value.contains('\r') || value.contains('\n') {
            continue;
        }
        buf.extend_from_slice(name.as_bytes());
        buf.extend_from_slice(b": ");
        buf.extend_from_slice(value.as_bytes());
        buf.extend_from_slice(b"\r\n");
    }
    // trace id 直接拼在 head 上，不走 `Headers`：每请求两次 `Headers` 插入
    // （一次请求头、一次响应头）实测占流水线请求的 17%，而值本来就只是一个
    // 不透明的短字符串，没必要进那张表再被写回层遍历一遍。
    if let Some(t) = trace {
        // 值已经在 `conn` 里筛过（要么是客户端给的、长度 ≤64 且不含 CR/LF，
        // 要么是本进程自己按十六进制拼的），这里只做一次扫描兜底。
        if !t.contains(&b'\r') && !t.contains(&b'\n') {
            buf.extend_from_slice(b"x-request-id: ");
            buf.extend_from_slice(t);
            buf.extend_from_slice(b"\r\n");
        }
    }
    buf.extend_from_slice(b"\r\n");
}

/// 大 body 的阈值：超过它就改走 `writev`，body 不再拷进 head 缓冲。
///
/// 小响应（绝大多数 API）应该继续"拼一条 + 单次 write"：那是最省的形态，
/// 退回两次 `write` 反而更慢。大响应才值得为省一次 memcpy 付一次 `writev`。
#[cfg(unix)]
const WRITEV_THRESHOLD: usize = 8 * 1024;

/// 直接写 fd 的响应路径，供服务端热路径使用。
///
/// 与泛型版返回的字节**完全一致**（head 由同一个 `fill_head` 拼），区别只在
/// 大 body 的写法：
///
/// - body 小于阈值：拼成一条再 `write_all`（一次系统调用，无额外 iovec 开销）
/// - body 大于阈值：`head` 与 `body` 两段 iovec 一次 `writev`，**body 零拷贝**，
///   也不再为它分配一块与 body 等大的缓冲（64KB 响应每请求省一次 64KB 分配）
#[cfg(unix)]
pub fn write_response_fd(
    fd: std::os::raw::c_int,
    resp: &Response,
    close: bool,
    head_only: bool,
    head: &mut Vec<u8>,
    trace: Option<&[u8]>,
    chunked: bool,
) -> io::Result<()> {
    // `head` 由调用方按连接复用：这条路径每个请求都要走一次，新建 `Vec`
    // 就是每请求一次 malloc/free。容量只增不减，稳态下零分配。
    head.clear();
    head.reserve(96 + resp.headers.len() * 32);
    let _h = profile::start(profile::HEAD);
    fill_head(head, resp, close, trace, chunked);
    drop(_h);

    // 流式 body：头一次性写掉，剩下交给闭包。**这里必须先返回**，
    // 不能落进下面的 writev 逻辑——那时 body 还是空的，会直接写个
    // `content-length` 之外的空响应，客户端当场收到一个残缺的连接。
    if let Some(stream) = &resp.stream {
        if body_forbidden(resp) || head_only {
            return write_all_fd(fd, head);
        }
        write_all_fd(fd, head)?;
        let mut sink = FdSink {
            fd,
            chunked,
            buf: Vec::with_capacity(512),
        };
        stream.send(&mut sink)?;
        return sink.finish();
    }

    let body: &[u8] = if head_only || body_forbidden(resp) {
        &[]
    } else {
        &resp.body
    };

    let _f = profile::start(profile::FLUSH);
    let out = if body.len() <= WRITEV_THRESHOLD {
        head.extend_from_slice(body);
        write_all_fd(fd, head)
    } else {
        writev_all(fd, head, body)
    };
    drop(_f);
    out
}

/// fd 路径的块落点。每块拼成一条缓冲再一次 `write`：chunked 帧由
/// "长度头 + 数据 + CRLF"组成，分成三次 `write` 是三次系统调用。
#[cfg(unix)]
struct FdSink {
    fd: std::os::raw::c_int,
    chunked: bool,
    buf: Vec<u8>,
}

#[cfg(unix)]
impl FdSink {
    fn finish(self) -> io::Result<()> {
        if self.chunked {
            write_all_fd(self.fd, b"0\r\n\r\n")?;
        }
        Ok(())
    }
}

#[cfg(unix)]
impl crate::web::response::ChunkSink for FdSink {
    fn send(&mut self, chunk: &[u8]) -> io::Result<()> {
        if chunk.is_empty() {
            return Ok(());
        }
        if !self.chunked {
            return write_all_fd(self.fd, chunk);
        }
        self.buf.clear();
        let mut head = [0u8; 24];
        let n = chunk_head(&mut head, chunk.len());
        self.buf.extend_from_slice(&head[..n]);
        self.buf.extend_from_slice(chunk);
        self.buf.extend_from_slice(b"\r\n");
        write_all_fd(self.fd, &self.buf)
    }
}

#[cfg(unix)]
fn write_all_fd(fd: std::os::raw::c_int, buf: &[u8]) -> io::Result<()> {
    // 非阻塞 fd：`EAGAIN` 时挂到 `POLLOUT` 让出，而不是阻塞 worker
    crate::server::coio::write_fd_all(fd, buf)
}

/// `writev` 一次写出两段，并正确处理部分写。
///
/// 部分写是必须处理的：`writev` 返回的是"这次写进去多少字节"，可能小于两段之和
/// （内核发送缓冲满、被信号打断等）。不处理就等于静默截断响应——客户端会挂住
/// 等剩下的 content-length。
#[cfg(unix)]
fn writev_all(fd: std::os::raw::c_int, head: &[u8], body: &[u8]) -> io::Result<()> {
    use std::os::raw::{c_int, c_void};

    #[repr(C)]
    struct IoVec {
        base: *const c_void,
        len: usize,
    }

    unsafe extern "C" {
        fn writev(fd: c_int, iov: *const IoVec, cnt: c_int) -> isize;
    }

    let mut a: &[u8] = head;
    let mut b: &[u8] = body;
    while !a.is_empty() || !b.is_empty() {
        let iov = [
            IoVec {
                base: a.as_ptr().cast::<c_void>(),
                len: a.len(),
            },
            IoVec {
                base: b.as_ptr().cast::<c_void>(),
                len: b.len(),
            },
        ];
        // SAFETY: 两个 iovec 都指向有效切片，cnt 如实为 2。
        let n = unsafe { writev(fd, iov.as_ptr(), 2) };
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(4) {
                continue;
            }
            return Err(e);
        }
        if n == 0 {
            return Err(io::Error::from(io::ErrorKind::WriteZero));
        }
        // 推进游标：先消耗 head，跨过了再消耗 body
        let n = n as usize;
        if n < a.len() {
            a = &a[n..];
        } else {
            let rest = n - a.len();
            a = &[];
            b = &b[rest.min(b.len())..];
        }
    }
    Ok(())
}

/// `server` 头是常量：没必要每响应 `format!` 一次
const SERVER: &str = concat!("rsboot/", env!("CARGO_PKG_VERSION"));

/// 秒级缓存的 `Date` 头，**每线程一份**。
///
/// HTTP 的 `Date` 精度就是秒，同一个秒内所有请求的响应头一模一样。
/// 用 `Arc<str>` 而不是 `String`：返回时只做一次原子自增，没有分配。
///
/// 为什么是 thread_local 而不是全局 `Mutex`：worker 是线程-per-core，每个
/// 响应都要取一次 Date。全局锁会让 2 个 worker 在热路径上互挤同一把锁；
/// 每线程各存一份，连"无竞争时的原子操作"都省了。缓存错位最多一个时钟
/// 刻度，对 HTTP 语义没有影响。
fn http_date_cached() -> std::sync::Arc<str> {
    use std::sync::Arc;

    thread_local! {
        static CACHE: std::cell::RefCell<(u64, Option<Arc<str>>)> =
            const { std::cell::RefCell::new((0, None)) };
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    CACHE.with(|c| {
        let mut g = c.borrow_mut();
        if g.0 != now || g.1.is_none() {
            g.0 = now;
            g.1 = Some(Arc::from(http_date_at(now as i64)));
        }
        // `is_none` 已排除上面的分支，这里必然有值
        Arc::clone(g.1.as_ref().expect("Date 缓存刚被填充"))
    })
}

/// RFC 1123 日期，用于 `Date` 头。
///
/// 自己算而不是引 chrono：只需要一个格式化函数，引入一个日期库为它付编译时间
/// 与依赖维护成本不划算。算法是 Hinnant 的 civil_from_days，无闰年分支错误。
pub fn http_date() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    http_date_at(secs)
}

/// 给定 unix 秒数算 RFC 1123 日期字符串。
fn http_date_at(secs: i64) -> String {
    let days = secs / 86400;
    let sod = secs % 86400;
    let (y, m, d) = civil_from_days(days);
    let (h, mi, s) = (sod / 3600, (sod % 3600) / 60, sod % 60);
    const WD: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MO: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wd = WD[(((days % 7) + 7 + 4) % 7) as usize];
    format!(
        "{wd}, {:02} {} {y:04} {:02}:{:02}:{:02} GMT",
        d,
        MO[(m - 1) as usize],
        h,
        mi,
        s
    )
}

/// 1970-01-01 起的天数 → (年, 月, 日)。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

#[cfg(test)]
mod tests {

    // 两条写出路径必须产出**完全相同**的字节：head 共用 `fill_head`，
    // 只有 body 的写法不同（拼接 vs writev）。这里把两条路径的字节逐一对齐，
    // 小 body 与大 body（跨过 writev 阈值）各测一次。
    #[cfg(unix)]
    fn drain_fd_path(
        resp: &crate::web::response::Response,
        close: bool,
        head_only: bool,
    ) -> Vec<u8> {
        use std::io::Read;
        use std::os::unix::io::AsRawFd;

        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let c = std::net::TcpStream::connect(addr).unwrap();
        let (mut s, _) = l.accept().unwrap();
        // 6 万字节的 body 用默认缓冲可能写满就阻塞，读端要先开读
        let h = std::thread::spawn(move || {
            let mut got = Vec::new();
            s.read_to_end(&mut got).unwrap();
            got
        });
        let mut buf = Vec::new();
        super::write_response_fd(c.as_raw_fd(), resp, close, head_only, &mut buf, None, false)
            .unwrap();
        drop(c);
        h.join().unwrap()
    }

    /// 头部缓冲的分配开销：每请求新建 vs 按连接复用。
    ///
    /// 不是断言——端到端压测的噪声（±15%）盖住了这一项，只能在微基准里量。
    #[test]
    fn bench_head_buffer() {
        let resp = Response::text("{\"ok\":true}");
        let heads = resp.headers.len();
        let n = 200_000usize;

        let mut buf: Vec<u8> = Vec::with_capacity(256);
        let t = std::time::Instant::now();
        for _ in 0..n {
            buf.clear();
            buf.reserve(96 + heads * 32);
            fill_head(&mut buf, &resp, false, None, false);
            std::hint::black_box(&buf);
        }
        let reuse = t.elapsed().as_nanos() as f64 / n as f64;

        let t = std::time::Instant::now();
        for _ in 0..n {
            let mut fresh: Vec<u8> = Vec::with_capacity(96 + heads * 32);
            fill_head(&mut fresh, &resp, false, None, false);
            std::hint::black_box(&fresh);
        }
        let fresh_ns = t.elapsed().as_nanos() as f64 / n as f64;

        println!("head buffer: 每请求新建 {fresh_ns:.0} ns / 按连接复用 {reuse:.0} ns");
    }

    #[test]
    fn head_keeps_content_length_of_the_body_it_omits() {
        // HEAD 的语义是"和 GET 一样的头，但不发 body"。长度必须按**真实**
        // body 算，不能因为不发就报 0——那会让客户端以为 GET 只有 0 字节。
        let s = render(&Response::text("hello world"), false, true);
        assert!(s.contains("content-length: 11"), "{s}");
        assert!(!s.contains("hello world"), "HEAD 不该带 body：{s}");
    }

    #[cfg(unix)]
    #[test]
    fn fd_path_matches_generic_path() {
        use crate::web::http::Status;

        for size in [0usize, 10, 4096, 8 * 1024, 20_000, 64 * 1024] {
            let body = vec![b'x'; size];
            let resp = crate::web::response::Response::json(&body);
            let mut want = Vec::new();
            super::write_response(&mut want, &resp, false, false, None, false).unwrap();
            let got = drain_fd_path(&resp, false, false);
            assert_eq!(
                got,
                want,
                "body={size} 时 fd 路径与泛型路径字节不一致（len {} vs {}）",
                got.len(),
                want.len()
            );
        }

        // HEAD：不写 body，但必须保留 content-length
        let resp = crate::web::response::Response::json(&vec![b'y'; 20_000]);
        let mut want = Vec::new();
        super::write_response(&mut want, &resp, true, true, None, false).unwrap();
        let got = drain_fd_path(&resp, true, true);
        assert_eq!(got, want, "HEAD 响应两条路径不一致");
        assert!(
            String::from_utf8_lossy(&got).contains("content-length: 20000"),
            "HEAD 也要带 content-length"
        );

        // 204：既没有 body 也没有 content-length
        let mut resp = crate::web::response::Response::new(Status::NO_CONTENT);
        resp.body = vec![b'z'; 20_000];
        let got = drain_fd_path(&resp, false, false);
        assert!(
            !String::from_utf8_lossy(&got).contains("content-length"),
            "204 不能带 content-length"
        );
        assert!(got.ends_with(b"\r\n\r\n"), "204 之后不该有多余 body");
    }
    use super::*;
    use crate::web::http::Status;

    fn render(resp: &Response, close: bool, head_only: bool) -> String {
        let mut buf = Vec::new();
        write_response(&mut buf, resp, close, head_only, None, false).unwrap();
        String::from_utf8(buf).unwrap()
    }

    #[test]
    fn normal_response_has_status_line_and_length() {
        let r = Response::text("hi");
        let s = render(&r, false, false);
        assert!(s.starts_with("HTTP/1.1 200 OK\r\n"), "{s}");
        assert!(s.contains("content-length: 2\r\n"), "{s}");
        assert!(s.contains("connection: keep-alive\r\n"), "{s}");
        assert!(s.ends_with("\r\n\r\nhi"), "{s}");
    }

    #[test]
    fn close_is_reflected_in_header() {
        let s = render(&Response::text("x"), true, false);
        assert!(s.contains("connection: close\r\n"), "{s}");
    }

    #[test]
    fn head_keeps_content_length_but_writes_no_body() {
        let s = render(&Response::text("hello"), false, true);
        assert!(s.contains("content-length: 5\r\n"), "{s}");
        assert!(s.ends_with("\r\n\r\n"), "HEAD 不能有 body：{s}");
    }

    #[test]
    fn no_content_has_no_body_and_no_length() {
        let s = render(&Response::new(Status::NO_CONTENT), false, false);
        assert!(s.contains("204 No Content"));
        assert!(
            !s.contains("content-length"),
            "204 不该带 Content-Length：{s}"
        );
    }

    #[test]
    fn business_headers_are_kept_but_managed_ones_are_overridden() {
        let mut r = Response::text("x");
        r.headers.insert("x-custom", "1");
        r.headers.insert("content-length", "999"); // 应被忽略
        let s = render(&r, false, false);
        assert!(s.contains("x-custom: 1\r\n"), "{s}");
        assert!(
            s.contains("content-length: 1\r\n"),
            "长度以实际 body 为准：{s}"
        );
        assert!(!s.contains("999"), "{s}");
    }

    #[test]
    fn header_injection_is_dropped_at_write_time() {
        let mut r = Response::text("x");
        // Headers::insert 已经拒了，这里直接模拟"绕过 insert 的脏值"
        r.headers.insert("x-evil", "a\r\nSet-Cookie: admin=1");
        let s = render(&r, false, false);
        assert!(!s.contains("admin=1"), "响应拆分必须被拦住：{s}");
    }

    #[test]
    fn date_is_rfc1123() {
        let d = http_date();
        // 形如 "Thu, 01 Jan 1970 00:00:00 GMT"
        assert!(d.ends_with(" GMT"), "{d}");
        assert_eq!(d.len(), 29, "RFC 1123 长度固定：{d}");
        assert!(d.contains(", "), "{d}");
    }

    #[test]
    fn civil_from_days_known_points() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(365), (1971, 1, 1));
        // 2000-03-01 = 11017 天
        assert_eq!(civil_from_days(11017), (2000, 3, 1));
    }
}

#[cfg(test)]
mod bench_loopback {
    //! 回答一个判断题：`flush` 段每次 14–17 µs，是这台机器 loopback 的
    //! 固有写入成本，还是被压测的并发调度撑起来的？
    //!
    //! 这里只让**一个线程写、一个线程读**，其他什么都不做。若这里也是
    //! 十几 µs，说明是内核/宿主环境；若只有 1–2 µs，说明线上那 14 µs
    //! 里含的是"唤醒同机对端线程"的调度账，代码这边没有可控余量。
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let c = TcpStream::connect(addr).unwrap();
        let (s, _) = l.accept().unwrap();
        (s, c)
    }

    fn bench(len: usize) -> f64 {
        let (mut a, mut b) = pair();
        let _ = a.set_nodelay(true);
        let reader = std::thread::spawn(move || {
            let mut buf = vec![0u8; 4096];
            loop {
                match b.read(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });
        let buf = vec![b'x'; len];
        for _ in 0..1000 {
            let _ = a.write(&buf);
        }
        let n = 20_000u64;
        let t0 = crate::server::clock::now_ns();
        for _ in 0..n {
            let _ = a.write(&buf);
        }
        let dt = crate::server::clock::now_ns() - t0;
        let per = dt as f64 / n as f64;
        drop(a);
        let _ = reader.join();
        per
    }

    #[test]
    fn bench_loopback_write() {
        eprintln!("[bench] loopback write 60B:  {:.0} ns/次", bench(60));
        eprintln!("[bench] loopback write 574B: {:.0} ns/次", bench(574));
        eprintln!("[bench] loopback write 4KB:  {:.0} ns/次", bench(4096));
    }
}
