//! 一条已经升级的连接：收发消息、心跳、关闭握手。

use std::io;
use std::time::{Duration, Instant};

use rsboot::web::response::Duplex;

use crate::close_code::CloseCode;
use crate::config::Config;
use crate::error::Error;
use crate::frame::{encode_frame, Frame};
use crate::message::Message;
use crate::opcode::OpCode;

/// 升级之后的连接。
///
/// 只做**消息**级的收发：分片、`ping`/`pong`、关闭握手都在内部消化，
/// 业务看到的永远是完整的一条 `Message`。这一点很重要——把帧暴露给业务，
/// 等于每个 handler 都得自己处理"一个中文汉字被拆在三个帧里"。
///
/// ```ignore
/// loop {
///     let msg = conn.recv()?;     // 阻塞期间协程让出，不占 worker
///     conn.send(&msg)?;
/// }
/// ```
pub struct Conn<'a> {
    io: &'a mut dyn Duplex,
    /// 还没解析的字节。帧可能横跨多次 `read`，所以必须留在这里而不是局部变量。
    inbuf: Vec<u8>,
    /// 正在重组的分片：(首帧类型, 已累计的载荷)
    fragment: Option<(OpCode, Vec<u8>)>,
    cfg: Config,
    last_rx: Instant,
    last_ping: Instant,
    closed: bool,
    path: String,
    query: String,
    protocol: Option<String>,
}

impl<'a> Conn<'a> {
    pub(crate) fn new(
        io: &'a mut dyn Duplex,
        cfg: Config,
        path: String,
        query: String,
        protocol: Option<String>,
    ) -> Self {
        let now = Instant::now();
        Self {
            io,
            // 8 KiB 起步：一次系统调用能装下绝大多数帧，又不至于按最大消息
            // （默认 1 MiB）预留。
            inbuf: Vec::with_capacity(8 * 1024),
            fragment: None,
            cfg,
            last_rx: now,
            last_ping: now,
            closed: false,
            path,
            query,
            protocol,
        }
    }

    /// 握手请求的路径。
    pub fn path(&self) -> &str {
        &self.path
    }

    /// 握手请求的查询串。
    pub fn query(&self) -> &str {
        &self.query
    }

    /// 协商出来的子协议。
    pub fn protocol(&self) -> Option<&str> {
        self.protocol.as_deref()
    }

    /// 收一条消息。**会一直等**，直到收到一条、或对端关闭。
    ///
    /// 等待期间每次 `read` 让出时都会检查心跳：空闲到 `ping_interval` 就发
    /// 一个 `ping`，连着三个周期毫无回音才判定对端已死（`Error::Closed`）。
    /// 判定门槛故意宽：移动网络切换、笔记本合盖都会让连接静默几十秒，
    /// 太激进会把"用户切回来还能用"的连接掐掉。
    pub fn recv(&mut self) -> Result<Message, Error> {
        self.recv_until(None)
    }

    /// 收一条消息，最多等 `timeout`。
    ///
    /// 超时返回 `Error::Timeout`，**连接仍然可用**——业务可以借它做
    /// "每 100ms 顺便看一眼别的队列"这种轮询，而不用另起线程。
    pub fn recv_timeout(&mut self, timeout: Duration) -> Result<Message, Error> {
        self.recv_until(Some(Instant::now() + timeout))
    }

    /// 发一条消息（单帧，大的自动用 64 位长度）。
    pub fn send(&mut self, msg: &Message) -> Result<(), Error> {
        match msg {
            Message::Text(s) => self.write_frame(true, OpCode::Text, s.as_bytes()),
            Message::Binary(b) => self.write_frame(true, OpCode::Binary, b),
        }
    }

    /// 发一条文本消息。
    pub fn send_text(&mut self, text: impl AsRef<str>) -> Result<(), Error> {
        self.write_frame(true, OpCode::Text, text.as_ref().as_bytes())
    }

    /// 发一条二进制消息。
    pub fn send_binary(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.write_frame(true, OpCode::Binary, bytes)
    }

    /// 主动发一个 `ping`（心跳默认已自动发，这个给业务自己探活用）。
    pub fn ping(&mut self, payload: &[u8]) -> Result<(), Error> {
        self.write_frame(true, OpCode::Ping, payload)
    }

    /// 关闭握手：发一个关闭帧，把原因带上（最多 123 字节）。
    ///
    /// 发完不立刻断开——对端可能还有最后几句要说。真正的断开发生在
    /// handler 返回时，所以调用方一般在 `close` 之后直接 `return Ok(())`。
    pub fn close(&mut self, code: CloseCode, reason: &str) -> Result<(), Error> {
        if self.closed {
            return Ok(());
        }
        // 保留码不许上线（1005/1006/1015 只能用于本地报告）
        let code = if code.is_sendable() {
            code
        } else {
            CloseCode::NORMAL
        };
        let mut payload = Vec::with_capacity(2 + reason.len().min(123));
        payload.extend_from_slice(&code.0.to_be_bytes());
        let mut end = reason.len().min(123);
        while !reason.is_char_boundary(end) {
            end -= 1;
        }
        payload.extend_from_slice(&reason.as_bytes()[..end]);
        self.write_frame(true, OpCode::Close, &payload)?;
        self.closed = true;
        Ok(())
    }

    /// 收尾：还没关就发一个正常关闭帧。
    ///
    /// `Ws::serve` 在 handler 正常返回后自动调用；handler 里自己 `close`
    /// 过的不会发第二次。
    pub(crate) fn finish(&mut self) {
        let _ = self.close(CloseCode::NORMAL, "");
    }

    fn recv_until(&mut self, deadline: Option<Instant>) -> Result<Message, Error> {
        loop {
            if let Some(msg) = self.take_message()? {
                return Ok(msg);
            }
            self.fill(deadline)?;
        }
    }

    /// 把缓冲里能解析的帧都消化掉；解析出一条完整消息就返回它。
    fn take_message(&mut self) -> Result<Option<Message>, Error> {
        loop {
            let Some(frame) = Frame::parse_client(&mut self.inbuf, self.cfg.max_message)? else {
                return Ok(None);
            };
            match frame.opcode {
                OpCode::Ping => {
                    // 控制帧可以插在分片中间，所以这里不能动 `fragment`
                    self.write_frame(true, OpCode::Pong, &frame.payload)?;
                }
                OpCode::Pong => {}
                OpCode::Close => {
                    let code = parse_close(&frame.payload);
                    if !self.closed {
                        // 回显对端的状态码（RFC 6455 §5.5.1）
                        let mut echo = Vec::new();
                        if let Some(c) = code {
                            if c.is_sendable() {
                                echo.extend_from_slice(&c.0.to_be_bytes());
                            }
                        }
                        let _ = self.write_frame(true, OpCode::Close, &echo);
                        self.closed = true;
                    }
                    return Err(Error::Closed(code));
                }
                OpCode::Text | OpCode::Binary => {
                    if self.fragment.is_some() {
                        return Err(Error::protocol("上一条分片消息还没结束就来了新消息首帧"));
                    }
                    if frame.fin {
                        return Ok(Some(finish_message(frame.opcode, frame.payload)?));
                    }
                    self.fragment = Some((frame.opcode, frame.payload));
                }
                OpCode::Continue => {
                    let Some((op, mut acc)) = self.fragment.take() else {
                        return Err(Error::protocol("收到续帧，但没有正在重组的分片消息"));
                    };
                    if acc.len() + frame.payload.len() > self.cfg.max_message {
                        return Err(Error::too_big(self.cfg.max_message));
                    }
                    acc.extend_from_slice(&frame.payload);
                    if frame.fin {
                        return Ok(Some(finish_message(op, acc)?));
                    }
                    self.fragment = Some((op, acc));
                }
            }
        }
    }

    /// 从连接上再读一批字节。
    ///
    /// `WouldBlock` 在这里是**正常**的：底层是让出式 I/O，等不到数据就先返回，
    /// 顺手做心跳与超时判定。真正的等待由 `recv_until` 的循环承担。
    fn fill(&mut self, deadline: Option<Instant>) -> Result<(), Error> {
        let mut chunk = [0u8; 8 * 1024];
        loop {
            match self.io.read(&mut chunk) {
                // 0 = 对端直接断（没有关闭帧）：报 1006，别硬编成 1000
                Ok(0) => {
                    self.closed = true;
                    return Err(Error::Closed(Some(CloseCode::ABNORMAL)));
                }
                Ok(n) => {
                    self.inbuf.extend_from_slice(&chunk[..n]);
                    self.last_rx = Instant::now();
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let now = Instant::now();
                    if let Some(dl) = deadline {
                        if now >= dl {
                            return Err(Error::Timeout);
                        }
                    }
                    self.heartbeat(now)?;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    self.closed = true;
                    return Err(Error::Io(e));
                }
            }
        }
    }

    /// 空闲时的心跳：到点发 `ping`，三个周期没有任何回音就收尾。
    fn heartbeat(&mut self, now: Instant) -> Result<(), Error> {
        if self.cfg.ping_interval.is_zero() || self.closed {
            return Ok(());
        }
        if self.last_rx.elapsed() >= self.cfg.ping_interval * 3 {
            let _ = self.close(CloseCode::GOING_AWAY, "心跳超时");
            return Err(Error::Closed(Some(CloseCode::GOING_AWAY)));
        }
        if self.last_rx.elapsed() >= self.cfg.ping_interval
            && self.last_ping.elapsed() >= self.cfg.ping_interval
        {
            self.write_frame(true, OpCode::Ping, b"")?;
            self.last_ping = now;
        }
        Ok(())
    }

    fn write_frame(&mut self, fin: bool, opcode: OpCode, payload: &[u8]) -> Result<(), Error> {
        // 服务端发帧一律不加掩码（RFC 6455 §5.1）
        let bytes = encode_frame(fin, opcode, payload, None);
        self.io.write_all(&bytes).map_err(Error::Io)
    }
}

/// 消息首帧到完整消息：文本要按 UTF-8 校验（**整条**校验，不能逐帧）。
fn finish_message(op: OpCode, payload: Vec<u8>) -> Result<Message, Error> {
    match op {
        OpCode::Text => String::from_utf8(payload)
            .map(Message::Text)
            .map_err(|_| Error::protocol("文本消息不是合法 UTF-8")),
        _ => Ok(Message::Binary(payload)),
    }
}

/// 关闭帧载荷：0 字节是"没给状态码"，2 字节是状态码，后面是 UTF-8 原因。
fn parse_close(payload: &[u8]) -> Option<CloseCode> {
    if payload.len() < 2 {
        return None;
    }
    Some(CloseCode(u16::from_be_bytes([payload[0], payload[1]])))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 内存里的假连接：读自 `input`，写进 `output`。
    ///
    /// `eof` 决定读完之后是"暂时没有数据"（`WouldBlock`，模拟空闲连接）
    /// 还是"对端断开"（`Ok(0)`）——两种收尾在协议上完全不同。
    struct Pipe {
        input: Vec<u8>,
        pos: usize,
        eof: bool,
        output: Vec<u8>,
    }

    impl io::Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.pos >= self.input.len() {
                if self.eof {
                    return Ok(0);
                }
                // 用 WouldBlock 模拟"暂时没有更多字节"，正好走一遍心跳分支
                return Err(io::Error::new(io::ErrorKind::WouldBlock, "empty"));
            }
            let n = (self.input.len() - self.pos).min(buf.len());
            buf[..n].copy_from_slice(&self.input[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    impl io::Write for Pipe {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.output.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn cfg() -> Config {
        Config {
            max_message: 1024,
            // 关掉心跳：单测里没有真实时间流逝，开着只会让行为依赖机器速度
            ping_interval: Duration::ZERO,
        }
    }

    fn pipe(input: Vec<u8>) -> Pipe {
        Pipe {
            input,
            pos: 0,
            eof: true,
            output: Vec::new(),
        }
    }

    fn client_frame(fin: bool, op: OpCode, payload: &[u8]) -> Vec<u8> {
        encode_frame(fin, op, payload, Some([1, 2, 3, 4]))
    }

    #[test]
    fn fragmented_text_is_reassembled() {
        let mut input = client_frame(false, OpCode::Text, "你".as_bytes());
        input.extend(client_frame(true, OpCode::Continue, "好".as_bytes()));
        let mut pipe = pipe(input);
        let mut c = Conn::new(&mut pipe, cfg(), "/".into(), String::new(), None);
        assert_eq!(c.recv().unwrap(), Message::text("你好"));
    }

    #[test]
    fn ping_inside_a_fragment_does_not_break_it() {
        let mut input = client_frame(false, OpCode::Binary, &[1, 2]);
        input.extend(client_frame(true, OpCode::Ping, b"hi"));
        input.extend(client_frame(true, OpCode::Continue, &[3]));
        let mut pipe = pipe(input);
        let mut c = Conn::new(&mut pipe, cfg(), "/".into(), String::new(), None);
        assert_eq!(c.recv().unwrap(), Message::binary(vec![1, 2, 3]));
        // 回了一个 pong，载荷原样
        let pong = encode_frame(true, OpCode::Pong, b"hi", None);
        assert!(pipe.output.windows(pong.len()).any(|w| w == pong));
    }

    #[test]
    fn close_frame_reports_the_code_and_echoes_it() {
        let mut input = Vec::new();
        input.extend(client_frame(
            true,
            OpCode::Close,
            &CloseCode::POLICY_VIOLATION.0.to_be_bytes(),
        ));
        let mut pipe = pipe(input);
        let mut c = Conn::new(&mut pipe, cfg(), "/".into(), String::new(), None);
        match c.recv() {
            Err(Error::Closed(Some(code))) => assert_eq!(code, CloseCode::POLICY_VIOLATION),
            other => panic!("期望关闭，实际 {other:?}"),
        }
        let echo = encode_frame(
            true,
            OpCode::Close,
            &CloseCode::POLICY_VIOLATION.0.to_be_bytes(),
            None,
        );
        assert!(pipe.output.windows(echo.len()).any(|w| w == echo));
    }

    #[test]
    fn invalid_utf8_text_is_a_protocol_error() {
        let input = client_frame(true, OpCode::Text, &[0xff, 0xfe]);
        let mut pipe = pipe(input);
        let mut c = Conn::new(&mut pipe, cfg(), "/".into(), String::new(), None);
        assert!(matches!(c.recv(), Err(Error::Protocol(_))));
    }

    #[test]
    fn unexpected_continuation_is_a_protocol_error() {
        let input = client_frame(true, OpCode::Continue, b"x");
        let mut pipe = pipe(input);
        let mut c = Conn::new(&mut pipe, cfg(), "/".into(), String::new(), None);
        assert!(matches!(c.recv(), Err(Error::Protocol(_))));
    }

    #[test]
    fn new_message_before_finishing_is_a_protocol_error() {
        let mut input = client_frame(false, OpCode::Text, b"a");
        input.extend(client_frame(true, OpCode::Text, b"b"));
        let mut pipe = pipe(input);
        let mut c = Conn::new(&mut pipe, cfg(), "/".into(), String::new(), None);
        assert!(matches!(c.recv(), Err(Error::Protocol(_))));
    }

    #[test]
    fn eof_without_close_frame_reports_abnormal() {
        let mut pipe = pipe(Vec::new());
        let mut c = Conn::new(&mut pipe, cfg(), "/".into(), String::new(), None);
        match c.recv_timeout(Duration::from_millis(1)) {
            Err(Error::Closed(Some(code))) => assert_eq!(code, CloseCode::ABNORMAL),
            Err(Error::Timeout) => {}
            other => panic!("实际 {other:?}"),
        }
    }

    #[test]
    fn send_writes_unmasked_frames() {
        let mut pipe = pipe(Vec::new());
        let mut c = Conn::new(&mut pipe, cfg(), "/".into(), String::new(), None);
        c.send_text("hi").unwrap();
        assert_eq!(pipe.output, vec![0x81, 0x02, b'h', b'i']);
    }

    #[test]
    fn close_reason_is_truncated_on_a_char_boundary() {
        let mut pipe = pipe(Vec::new());
        let mut c = Conn::new(&mut pipe, cfg(), "/".into(), String::new(), None);
        // 122 个汉字 = 366 字节，必然要在中间截
        c.close(CloseCode::GOING_AWAY, &"超".repeat(122)).unwrap();
        let payload_len = pipe.output[1] as usize;
        assert!(payload_len <= 125, "{payload_len}");
        let body = &pipe.output[2..];
        assert_eq!(body.len(), payload_len);
        // 去掉 2 字节状态码后剩余部分仍是合法 UTF-8
        assert!(std::str::from_utf8(&body[2..]).is_ok());
    }
}
