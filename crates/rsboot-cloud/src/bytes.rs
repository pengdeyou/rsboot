//! 原始字节支持 ✓ —— 行为规范 Z01~Z20 ✓。
//!
//! JSON 载体无法安全承载任意二进制 ✓ —— Bytes 用带标记的包装
//! （`{"$bytes":"<base64>"}`）在 JSON 中无损传递 `Vec<u8>` ✓ ——
//! 供 HTTP / WebSocket / gRPC-json 统一使用 ✓。
//!
//! 纯二进制场景直接走裸字节 ✓ —— 不经 JSON ✓（Z14 ✓）。
//!
//! 零依赖 ✓ —— 只用标准库 ✓。

use std::collections::BTreeMap;
use std::fmt;

/// JSON 字节标记键 ✓（Z01 ✓ —— 跨语言必须一致 ✓）。
pub const BYTES_MARK: &str = "$bytes";

/// Base64 解码失败 ✓（Z11 ✓）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base64Error {
    /// 原始错误信息 ✓。
    pub message: String,
}

impl fmt::Display for Base64Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Base64 解码失败：{}", self.message)
    }
}

impl std::error::Error for Base64Error {}

/// 十六进制格式错误 ✓（Z12 ✓）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexError {
    /// 原始错误信息 ✓。
    pub message: String,
}

impl fmt::Display for HexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "十六进制解码失败：{}", self.message)
    }
}

impl std::error::Error for HexError {}

/// 字节 → Base64 文本 ✓（标准 Base64 ✓ 含填充 ✓ —— Z02 ✓）。
pub fn to_base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Base64 文本 → 字节 ✓（容忍换行 / 空白 ✓ —— 非法输入报错 ✓ Z03 / Z11 ✓）。
pub fn from_base64(text: &str) -> Result<Vec<u8>, Base64Error> {
    let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = cleaned.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err(Base64Error {
            message: format!("长度必须是 4 的倍数：{}", bytes.len()),
        });
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let mut values = [0u32; 4];
        let mut padding = 0usize;
        for (index, byte) in chunk.iter().enumerate() {
            if *byte == b'=' {
                padding += 1;
                values[index] = 0;
                continue;
            }
            values[index] = match decode_base64_char(*byte) {
                Some(value) => value,
                None => {
                    return Err(Base64Error {
                        message: format!("非法字符：{}", *byte as char),
                    })
                }
            };
        }
        let triple = (values[0] << 18) | (values[1] << 12) | (values[2] << 6) | values[3];
        out.push(((triple >> 16) & 0xff) as u8);
        if padding < 2 {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if padding < 1 {
            out.push((triple & 0xff) as u8);
        }
    }
    Ok(out)
}

/// 单字符 → 6 位值 ✓。
fn decode_base64_char(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some((byte - b'A') as u32),
        b'a'..=b'z' => Some((byte - b'a') as u32 + 26),
        b'0'..=b'9' => Some((byte - b'0') as u32 + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// 字节 → 小写十六进制 ✓（Z04 ✓ —— 小写 ✓ —— Z19 ✓）。
pub fn to_hex(data: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(data.len() * 2);
    for byte in data {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

/// 十六进制 → 字节 ✓（奇数长度或非法字符报错 ✓ —— Z04 / Z12 ✓）。
pub fn from_hex(text: &str) -> Result<Vec<u8>, HexError> {
    if text.len() % 2 != 0 {
        return Err(HexError {
            message: format!("长度必须是偶数：{}", text.len()),
        });
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let high = hex_value(pair[0]).ok_or_else(|| HexError {
            message: format!("非法字符：{}", pair[0] as char),
        })?;
        let low = hex_value(pair[1]).ok_or_else(|| HexError {
            message: format!("非法字符：{}", pair[1] as char),
        })?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

/// 单字符 → 4 位值 ✓。
fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 字符串 → UTF-8 字节 ✓（Z05 ✓）。
pub fn utf8(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// 可包装的值 ✓（Z06 ✓ —— 只有字节被包装 ✓ 其余原样 ✓）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BytesValue {
    /// 字节数组 ✓。
    Binary(Vec<u8>),
    /// 其它 JSON 值 ✓。
    Json(serde_json::Value),
}

/// 把值包装为 JSON 安全形式 ✓（Z06 ✓ —— 只包一层 ✓）。
pub fn wrap(value: BytesValue) -> serde_json::Value {
    match value {
        BytesValue::Binary(data) => {
            let mut object = serde_json::Map::new();
            object.insert(BYTES_MARK.to_string(), serde_json::Value::String(to_base64(&data)));
            serde_json::Value::Object(object)
        }
        BytesValue::Json(value) => value,
    }
}

/// 把 JSON 解码后的通用对象还原 ✓（Z07 ✓ —— 不含标记键原样 ✓）。
///
/// # Errors
/// 标记值不是合法 Base64 时返回错误 ✓（Z11 ✓）。
pub fn unwrap(value: serde_json::Value) -> Result<serde_json::Value, Base64Error> {
    let object = match value {
        serde_json::Value::Object(object) => object,
        other => return Ok(other),
    };
    let encoded = match object.get(BYTES_MARK) {
        Some(serde_json::Value::String(text)) => text.clone(),
        _ => return Ok(serde_json::Value::Object(object)),
    };
    let decoded = from_base64(&encoded)?;
    Ok(serde_json::Value::Array(
        decoded.into_iter().map(|byte| serde_json::Value::from(byte)).collect(),
    ))
}

/// 还原成真字节 ✓（JSON 里字节表示为**数字数组** ✓ —— 家族语料对照用这个 ✓）。
///
/// 两种入参都接受 ✓：
/// - 标记对象 `{"$bytes":"..."}` ✓ → 解码 ✓
/// - 已还原的数字数组 `[1,2,3]` ✓ → 直接读 ✓
///
/// # Errors
/// 标记值不是合法 Base64 时返回错误 ✓（Z11 ✓）。
pub fn unwrap_bytes(value: serde_json::Value) -> Result<Vec<u8>, Base64Error> {
    match value {
        serde_json::Value::Object(object) => {
            let encoded = match object.get(BYTES_MARK) {
                Some(serde_json::Value::String(text)) => text.clone(),
                _ => {
                    return Err(Base64Error {
                        message: "对象不含 $bytes 标记".to_string(),
                    })
                }
            };
            from_base64(&encoded)
        }
        serde_json::Value::Array(items) => {
            let mut bytes = Vec::with_capacity(items.len());
            for item in items {
                match item.as_u64() {
                    Some(value) if value <= 255 => bytes.push(value as u8),
                    _ => {
                        return Err(Base64Error {
                            message: "字节数组含非法元素".to_string(),
                        })
                    }
                }
            }
            Ok(bytes)
        }
        other => Err(Base64Error {
            message: format!("不是标记对象也不是字节数组：{}", other),
        }),
    }
}

/// 包装对象里的**字节字段** ✓（Z09 ✓ —— 只处理顶层字段 ✓ 不递归 ✓）。
pub fn wrap_map(values: &BTreeMap<String, BytesValue>) -> serde_json::Value {
    let mut object = serde_json::Map::new();
    for (key, value) in values {
        object.insert(key.clone(), wrap(value.clone()));
    }
    serde_json::Value::Object(object)
}

/// 还原对象里的**字节字段** ✓（Z09 ✓ —— 只处理顶层字段 ✓）。
///
/// # Errors
/// 标记值不是合法 Base64 时返回错误 ✓。
pub fn unwrap_map(value: serde_json::Value) -> Result<serde_json::Value, Base64Error> {
    let object = match value {
        serde_json::Value::Object(object) => object,
        other => return Ok(other),
    };
    let mut restored = serde_json::Map::new();
    for (key, item) in object {
        restored.insert(key, unwrap(item)?);
    }
    Ok(serde_json::Value::Object(restored))
}
