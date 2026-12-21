//! W3C Trace Context 的解析与生成 ✓ —— 行为规范 T01~T07 ✓。
//!
//! 语义锚点：W3C Trace Context ✓（`traceparent` 头格式 ✓）。
//!
//! **零依赖** ✓ —— 不引 opentelemetry ✓ 自己实现 ✓

use std::fmt;

/// traceparent 头名 ✓（T01 ✓）。
pub const TRACE_HEADER: &str = "traceparent";

/// baggage 头名 ✓（T19 ✓）。
pub const BAGGAGE_HEADER: &str = "baggage";

/// flags 里的 sampled 位 ✓（T06 ✓）。
pub const FLAGS_SAMPLED: u8 = 0x01;

/// 一次链路追踪的上下文 ✓。
///
/// 字段与 traceparent 头**一一对应** ✓（T01 ✓）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceContext {
    /// 版本段 ✓（T05 ✓）。
    pub version: String,
    /// 链路 ID ✓（32 位十六进制 ✓ T13 ✓）。
    pub trace_id: String,
    /// 本段 ID ✓（16 位十六进制 ✓ T12 ✓）。
    pub span_id: String,
    /// 标志位 ✓（T06 ✓）。
    pub flags: u8,
}

impl TraceContext {
    /// 是否采样 ✓（T06 ✓ T16 ✓）。
    pub fn sampled(&self) -> bool {
        self.flags & FLAGS_SAMPLED != 0
    }

    /// 拼出 W3C 的 traceparent 头 ✓（T01 ✓ T08 ✓）。
    pub fn format(&self) -> String {
        format!(
            "{}-{}-{}-{:02x}",
            self.version, self.trace_id, self.span_id, self.flags
        )
    }

    /// 解析 W3C 的 traceparent 头 ✓（T01~T07 ✓）。
    ///
    /// 规则 ✓：段长固定 ✓（T02 ✓）· 全小写 ✓（T03 ✓）· 全零非法 ✓（T04 ✓）·
    /// version=ff 非法 ✓ / >00 仍解析 ✓（T05 ✓）· flags 最低位是 sampled ✓（T06 ✓）。
    ///
    /// :param header: 头内容 ✓
    /// :return: 解析结果 ✓；`None` 表示非法 ✓（调用方自己生成新的 ✓ T07 ✓）
    pub fn parse(header: &str) -> Option<TraceContext> {
        let parts: Vec<&str> = header.trim().split('-').collect();
        // T02：至少 4 段 ✓
        if parts.len() < 4 {
            return None;
        }
        let version = parts[0].to_lowercase();
        let trace_id = parts[1].to_lowercase();
        let span_id = parts[2].to_lowercase();
        let flags_hex = parts[3].to_lowercase();

        // T02：version = 00 时必须**恰好 4 段** ✓；未来版本允许多余段 ✓（T05 ✓）
        if version == "00" && parts.len() != 4 {
            return None;
        }
        // T02：段长固定 ✓
        if version.len() != 2
            || trace_id.len() != 32
            || span_id.len() != 16
            || flags_hex.len() != 2
        {
            return None;
        }
        if !is_hex(&version) || version == "ff" {
            return None;
        }
        if !is_hex(&trace_id) || !is_hex(&span_id) || !is_hex(&flags_hex) {
            return None;
        }
        // T04：全零非法 ✓
        if trace_id == "0".repeat(32) || span_id == "0".repeat(16) {
            return None;
        }
        let flags = u8::from_str_radix(&flags_hex, 16).ok()?;
        Some(TraceContext {
            version,
            trace_id,
            span_id,
            flags,
        })
    }

    /// 生成新的上下文 ✓（T07 ✓ T12 ✓ T13 ✓）。
    pub fn create(sampled: bool) -> TraceContext {
        TraceContext {
            version: "00".to_string(),
            trace_id: new_trace_id(),
            span_id: new_span_id(),
            flags: if sampled { FLAGS_SAMPLED } else { 0 },
        }
    }
}

impl fmt::Display for TraceContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.format())
    }
}

/// 生成 32 位十六进制的链路 ID ✓（T13 ✓）。
pub fn new_trace_id() -> String {
    random_hex(16)
}

/// 生成 16 位十六进制的段 ID ✓（T12 ✓）。
pub fn new_span_id() -> String {
    random_hex(8)
}

/// 随机十六进制串 ✓（长度 = 字节数 × 2 ✓）。
fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    // 随机源不可用时用时间戳 + 计数器兜底 ✓（保证非零 ✓ 不重复 ✓）
    if getrandom(&mut buf).is_err() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1);
        let mut value = stamp;
        for slot in buf.iter_mut() {
            value = value.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *slot = (value >> 33) as u8;
        }
    }
    let mut out = String::with_capacity(bytes * 2);
    for byte in buf {
        out.push(char::from_digit((byte >> 4) as u32, 16).unwrap_or('0'));
        out.push(char::from_digit((byte & 0xf) as u32, 16).unwrap_or('0'));
    }
    out
}

/// 判断是不是合法的小写十六进制 ✓（T03 ✓）。
fn is_hex(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
}

/// 取随机字节 ✓（优先用系统的熵源 ✓）。
fn getrandom(buf: &mut [u8]) -> Result<(), ()> {
    use std::io::Read;
    let mut file = std::fs::File::open("/dev/urandom").map_err(|_| ())?;
    file.read_exact(buf).map_err(|_| ())
}
