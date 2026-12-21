//! 自研 protobuf wire format 编解码（零外部依赖，不引 prost / protobuf crate）。
//!
//! Rust 没有运行时反射，所以用**动态 schema**（`MessageSpec` / `FieldSpec`）描述字段，
//! 在 JSON map 与 protobuf 字节之间转换 —— 与 gboot-cloud 的 `protobuf_schema.go`
//! 同构（网关报文映射也能复用）。
//!
//! 字节层面与标准 protobuf 完全兼容：
//! - wire 0（varint）：int / sint(zigzag) / bool / enum
//! - wire 1（fixed64）：fixed64 / sfixed64 / double
//! - wire 2（length-delimited）：string / bytes / message / packed repeated
//! - wire 5（fixed32）：fixed32 / sfixed32 / float
//! - proto3 零值不编码；未知字段跳过（向前兼容）。

use serde_json::{Map, Value};
use std::fmt;

/// 线型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wire {
    Varint = 0,
    Fixed64 = 1,
    Len = 2,
    Fixed32 = 5,
}

/// 一个字段的描述。
#[derive(Debug, Clone)]
pub struct FieldSpec {
    /// 字段号（1..=2^29-1）。
    pub number: u32,
    /// JSON 里的键名。
    pub name: String,
    /// 线型。
    pub wire: Wire,
    /// sint32/sint64 用 zigzag。
    pub zigzag: bool,
    /// repeated（数值用 packed，string/bytes 用重复 tag）。
    pub repeated: bool,
    /// 嵌套 message：解码时保留原始字节（不按 UTF-8 字符串解）。
    pub message: bool,
}

impl FieldSpec {
    pub fn new(number: u32, name: impl Into<String>, wire: Wire) -> Self {
        Self {
            number,
            name: name.into(),
            wire,
            zigzag: false,
            repeated: false,
            message: false,
        }
    }
    pub fn zigzag(mut self) -> Self {
        self.zigzag = true;
        self
    }
    pub fn repeated(mut self) -> Self {
        self.repeated = true;
        self
    }
    /// 标记为嵌套 message（解码保留原始字节）。
    pub fn message(mut self) -> Self {
        self.message = true;
        self
    }
}

/// 一条消息的字段描述。
#[derive(Debug, Clone, Default)]
pub struct MessageSpec {
    pub fields: Vec<FieldSpec>,
}

impl MessageSpec {
    pub fn new(fields: Vec<FieldSpec>) -> Self {
        Self { fields }
    }
}

/// 编解码错误。
#[derive(Debug)]
pub enum ProtoError {
    /// 字段值类型不对。
    Type(String),
    /// 字段号非法。
    Number(u32),
    /// 字节流损坏。
    Wire(String),
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtoError::Type(s) => write!(f, "protobuf 类型错误: {s}"),
            ProtoError::Number(n) => write!(f, "protobuf 字段号非法: {n}"),
            ProtoError::Wire(s) => write!(f, "protobuf 线型错误: {s}"),
        }
    }
}
impl std::error::Error for ProtoError {}

// ---- varint ----

fn put_varint(buf: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        buf.push((v as u8) | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

fn get_varint(data: &[u8], pos: &mut usize) -> Result<u64, ProtoError> {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        if *pos >= data.len() {
            return Err(ProtoError::Wire("varint 截断".into()));
        }
        let b = data[*pos];
        *pos += 1;
        v |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Ok(v);
        }
        shift += 7;
        if shift >= 64 {
            return Err(ProtoError::Wire("varint 过长".into()));
        }
    }
}

fn zigzag_encode(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}
fn zigzag_decode(v: u64) -> i64 {
    ((v >> 1) as i64) ^ (-((v & 1) as i64))
}

fn tag(number: u32, wire: Wire) -> u64 {
    ((number as u64) << 3) | (wire as u64)
}

// ---- JSON 值 → 数值 ----

fn as_i64(v: &Value) -> Result<i64, ProtoError> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().map(|u| u as i64))
            .ok_or_else(|| ProtoError::Type(format!("{v} 不是整数"))),
        Value::Bool(b) => Ok(*b as i64),
        _ => Err(ProtoError::Type(format!("{v} 不是数值"))),
    }
}

fn is_zero(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !*b,
        Value::Number(n) => n.as_i64() == Some(0) || n.as_u64() == Some(0) || n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}

// ---- 编码 ----

fn encode_field(buf: &mut Vec<u8>, f: &FieldSpec, v: &Value) -> Result<(), ProtoError> {
    match f.wire {
        Wire::Varint => {
            let n = as_i64(v)?;
            let encoded = if f.zigzag { zigzag_encode(n) } else { n as u64 };
            put_varint(buf, tag(f.number, Wire::Varint));
            put_varint(buf, encoded);
        }
        Wire::Fixed64 => {
            put_varint(buf, tag(f.number, Wire::Fixed64));
            let bits = if let Value::Number(n) = v {
                n.as_u64().unwrap_or(n.as_f64().unwrap_or(0.0).to_bits())
            } else {
                as_i64(v)? as u64
            };
            buf.extend_from_slice(&bits.to_le_bytes());
        }
        Wire::Fixed32 => {
            put_varint(buf, tag(f.number, Wire::Fixed32));
            let bits = if let Value::Number(n) = v {
                n.as_u64().unwrap_or(n.as_f64().unwrap_or(0.0).to_bits()) as u32
            } else {
                as_i64(v)? as u32
            };
            buf.extend_from_slice(&bits.to_le_bytes());
        }
        Wire::Len => {
            let payload: Vec<u8> = match v {
                Value::String(s) => s.as_bytes().to_vec(),
                Value::Array(_) => {
                    // 字节数组（嵌套 message 的原始字节）或 packed 数值
                    let items = v.as_array().unwrap();
                    // 判断是字节数组（每项 0..=255 且标记 message）还是数值序列
                    if f.message {
                        items
                            .iter()
                            .map(|b| b.as_u64().map(|n| n as u8).unwrap_or(0))
                            .collect()
                    } else {
                        let mut inner = Vec::new();
                        for item in items {
                            let n = as_i64(item)?;
                            put_varint(&mut inner, if f.zigzag { zigzag_encode(n) } else { n as u64 });
                        }
                        inner
                    }
                }
                Value::Object(_) => {
                    return Err(ProtoError::Type(
                        "嵌套 message 请用 message() 标记并以字节数组给出".into(),
                    ));
                }
                _ => {
                    return Err(ProtoError::Type(format!("{v} 不能作为 length-delimited")));
                }
            };
            put_varint(buf, tag(f.number, Wire::Len));
            put_varint(buf, payload.len() as u64);
            buf.extend_from_slice(&payload);
        }
    }
    Ok(())
}

/// 把 JSON map 编成 protobuf 字节（按字段号升序，proto3 零值跳过）。
pub fn encode(spec: &MessageSpec, values: &Map<String, Value>) -> Result<Vec<u8>, ProtoError> {
    let mut fields: Vec<&FieldSpec> = spec.fields.iter().collect();
    fields.sort_by_key(|f| f.number);
    let mut buf = Vec::with_capacity(64);
    for f in fields {
        if f.number == 0 || f.number > (1 << 29) - 1 {
            return Err(ProtoError::Number(f.number));
        }
        let Some(v) = values.get(&f.name) else { continue };
        if f.repeated {
            if let Value::Array(items) = v {
                if items.is_empty() {
                    continue;
                }
                // 数值 repeated 用 packed（一个 tag + 长度 + 连续 varint）
                if f.wire == Wire::Varint {
                    let mut inner = Vec::new();
                    for item in items {
                        let n = as_i64(item)?;
                        put_varint(&mut inner, if f.zigzag { zigzag_encode(n) } else { n as u64 });
                    }
                    put_varint(&mut buf, tag(f.number, Wire::Len));
                    put_varint(&mut buf, inner.len() as u64);
                    buf.extend_from_slice(&inner);
                } else {
                    for item in items {
                        encode_field(&mut buf, f, item)?;
                    }
                }
                continue;
            }
        }
        if is_zero(v) {
            continue;
        }
        encode_field(&mut buf, f, v)?;
    }
    Ok(buf)
}

// ---- 解码 ----

fn decode_varint_value(encoded: u64, f: &FieldSpec) -> Value {
    let n = if f.zigzag {
        zigzag_decode(encoded)
    } else {
        encoded as i64
    };
    Value::Number(n.into())
}

fn bytes_value(payload: &[u8]) -> Value {
    Value::Array(
        payload
            .iter()
            .map(|b| Value::Number((*b).into()))
            .collect(),
    )
}

fn decode_len_payload(payload: &[u8], f: &FieldSpec) -> Result<Value, ProtoError> {
    if f.wire == Wire::Varint {
        // packed repeated
        let mut pos = 0;
        let mut items = Vec::new();
        while pos < payload.len() {
            let v = get_varint(payload, &mut pos)?;
            items.push(decode_varint_value(v, f));
        }
        return Ok(Value::Array(items));
    }
    if f.message {
        // 嵌套 message：保留原始字节，交给上层用子 schema 再解
        return Ok(bytes_value(payload));
    }
    // string（UTF-8 合法就当字符串，否则当字节数组）
    match std::str::from_utf8(payload) {
        Ok(s) => Ok(Value::String(s.to_string())),
        Err(_) => Ok(bytes_value(payload)),
    }
}

/// 把 protobuf 字节解成 JSON map（未知字段跳过）。
pub fn decode(spec: &MessageSpec, data: &[u8]) -> Result<Map<String, Value>, ProtoError> {
    let mut out = Map::new();
    let mut pos = 0;
    while pos < data.len() {
        let t = get_varint(data, &mut pos)?;
        let number = (t >> 3) as u32;
        let wire_id = (t & 0x7) as u8;
        let f = spec.fields.iter().find(|f| f.number == number);

        // 先按 wire 取原始值（即使未知字段也要正确跳过）
        let wire = match wire_id {
            0 => Wire::Varint,
            1 => Wire::Fixed64,
            2 => Wire::Len,
            5 => Wire::Fixed32,
            other => return Err(ProtoError::Wire(format!("不支持的 wire type {other}"))),
        };
        match wire {
            Wire::Varint => {
                let v = get_varint(data, &mut pos)?;
                if let Some(f) = f {
                    if f.repeated {
                        let arr = out.entry(f.name.clone()).or_insert_with(|| Value::Array(vec![]));
                        arr.as_array_mut().unwrap().push(decode_varint_value(v, f));
                    } else {
                        out.insert(f.name.clone(), decode_varint_value(v, f));
                    }
                }
            }
            Wire::Fixed64 => {
                if pos + 8 > data.len() {
                    return Err(ProtoError::Wire("fixed64 截断".into()));
                }
                let bits = u64::from_le_bytes(data[pos..pos + 8].try_into().unwrap());
                pos += 8;
                if let Some(f) = f {
                    out.insert(f.name.clone(), Value::Number(bits.into()));
                }
            }
            Wire::Fixed32 => {
                if pos + 4 > data.len() {
                    return Err(ProtoError::Wire("fixed32 截断".into()));
                }
                let bits = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap());
                pos += 4;
                if let Some(f) = f {
                    out.insert(f.name.clone(), Value::Number(bits.into()));
                }
            }
            Wire::Len => {
                let len = get_varint(data, &mut pos)? as usize;
                if pos + len > data.len() {
                    return Err(ProtoError::Wire("length-delimited 截断".into()));
                }
                let payload = &data[pos..pos + len];
                pos += len;
                if let Some(f) = f {
                    let value = decode_len_payload(payload, f)?;
                    if f.repeated && f.wire != Wire::Varint {
                        let arr = out.entry(f.name.clone()).or_insert_with(|| Value::Array(vec![]));
                        arr.as_array_mut().unwrap().push(value);
                    } else {
                        out.insert(f.name.clone(), value);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// gRPC + protobuf 的 content-type。
pub const CONTENT_TYPE: &str = "application/grpc+proto";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec() -> MessageSpec {
        MessageSpec::new(vec![
            FieldSpec::new(1, "id", Wire::Varint),
            FieldSpec::new(2, "name", Wire::Len),
        ])
    }

    #[test]
    fn known_bytes_id_150_name_hi() {
        let s = spec();
        let mut m = Map::new();
        m.insert("id".into(), json!(150));
        m.insert("name".into(), json!("Hi"));
        let got = encode(&s, &m).unwrap();
        assert_eq!(got, vec![0x08, 0x96, 0x01, 0x12, 0x02, b'H', b'i']);
        let back = decode(&s, &got).unwrap();
        assert_eq!(back.get("id"), Some(&json!(150)));
        assert_eq!(back.get("name"), Some(&json!("Hi")));
    }

    #[test]
    fn zero_values_skipped() {
        let s = spec();
        let mut m = Map::new();
        m.insert("id".into(), json!(0));
        m.insert("name".into(), json!(""));
        assert!(encode(&s, &m).unwrap().is_empty());
    }

    #[test]
    fn zigzag_bytes() {
        let s = MessageSpec::new(vec![
            FieldSpec::new(1, "a", Wire::Varint).zigzag(),
            FieldSpec::new(2, "b", Wire::Varint).zigzag(),
        ]);
        let mut m = Map::new();
        m.insert("a".into(), json!(-1));
        m.insert("b".into(), json!(1));
        let got = encode(&s, &m).unwrap();
        assert_eq!(got, vec![0x08, 0x01, 0x10, 0x02]);
        let back = decode(&s, &got).unwrap();
        assert_eq!(back.get("a"), Some(&json!(-1)));
        assert_eq!(back.get("b"), Some(&json!(1)));
    }

    #[test]
    fn packed_repeated() {
        let s = MessageSpec::new(vec![
            FieldSpec::new(1, "ids", Wire::Varint).repeated(),
            FieldSpec::new(2, "tags", Wire::Len).repeated(),
        ]);
        let mut m = Map::new();
        m.insert("ids".into(), json!([1, 2, 3]));
        m.insert("tags".into(), json!(["a", "b"]));
        let got = encode(&s, &m).unwrap();
        assert_eq!(
            got,
            vec![0x0a, 0x03, 0x01, 0x02, 0x03, 0x12, 0x01, b'a', 0x12, 0x01, b'b']
        );
        let back = decode(&s, &got).unwrap();
        assert_eq!(back.get("ids"), Some(&json!([1, 2, 3])));
        assert_eq!(back.get("tags"), Some(&json!(["a", "b"])));
    }

    #[test]
    fn unknown_fields_skipped() {
        let s = spec();
        // field1=42, field2="Ok", field3=99（未知）
        let data = vec![0x08, 0x2a, 0x12, 0x02, b'O', b'k', 0x18, 0x63];
        let back = decode(&s, &data).unwrap();
        assert_eq!(back.get("id"), Some(&json!(42)));
        assert_eq!(back.get("name"), Some(&json!("Ok")));
    }

    #[test]
    fn fixed32_fixed64() {
        let s = MessageSpec::new(vec![
            FieldSpec::new(1, "f32", Wire::Fixed32),
            FieldSpec::new(2, "f64", Wire::Fixed64),
        ]);
        let mut m = Map::new();
        m.insert("f32".into(), json!(7));
        m.insert("f64".into(), json!(300));
        let got = encode(&s, &m).unwrap();
        assert_eq!(got.len(), 1 + 4 + 1 + 8);
        let back = decode(&s, &got).unwrap();
        assert_eq!(back.get("f32"), Some(&json!(7)));
        assert_eq!(back.get("f64"), Some(&json!(300)));
    }
}
