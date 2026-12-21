//! protobuf wire 格式编解码（行为规范 G11~G18 ✓）。
//!
//! **零依赖** ✓ —— 不引 prost ✓ 自己按 wire 规范实现 ✓
//!
//! 设计要点 ✓：
//!
//! - 字段按**编号升序**写出 ✓（G15 ✓ 规范化编码 ✓ 字节可比对 ✓）
//! - proto3 **零值省略** ✓（G14 ✓）
//! - repeated 数值字段 **packed** ✓（G17 ✓）
//! - 有符号整数用 **zigzag** ✓（G13 ✓）

use crate::frame::GrpcError;
use std::collections::BTreeMap;

/// protobuf 线类型码 ✓（G11 ✓）。
pub const WIRE_VARINT: u8 = 0;
/// FIXED64 线类型 ✓（G11 ✓）。
pub const WIRE_FIXED64: u8 = 1;
/// LENGTH 线类型 ✓（G11 ✓）。
pub const WIRE_BYTES: u8 = 2;
/// FIXED32 线类型 ✓（G11 ✓）。
pub const WIRE_FIXED32: u8 = 5;

/// 字段的逻辑类型 ✓。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    /// string ✓。
    String,
    /// bytes ✓。
    Bytes,
    /// bool ✓。
    Bool,
    /// int32 ✓。
    Int32,
    /// int64 ✓。
    Int64,
    /// uint32 ✓。
    Uint32,
    /// uint64 ✓。
    Uint64,
    /// sint32 ✓。
    Sint32,
    /// sint64 ✓。
    Sint64,
    /// float ✓。
    Float,
    /// double ✓。
    Double,
    /// enum ✓。
    Enum,
    /// 嵌套 message ✓。
    Message,
}

impl FieldType {
    /// 线类型 ✓（G11 ✓）。
    pub fn wire_type(self) -> u8 {
        match self {
            FieldType::String | FieldType::Bytes | FieldType::Message => WIRE_BYTES,
            FieldType::Float => WIRE_FIXED32,
            FieldType::Double => WIRE_FIXED64,
            _ => WIRE_VARINT,
        }
    }

    /// 是否数值型 ✓（决定能否 packed ✓ G17 ✓）。
    pub fn is_numeric(self) -> bool {
        matches!(self.wire_type(), WIRE_VARINT) || matches!(self, FieldType::Float | FieldType::Double)
    }

    /// 从字符串解析 ✓（语料用字符串表达 ✓）。
    pub fn parse(value: &str) -> Option<FieldType> {
        Some(match value {
            "string" => FieldType::String,
            "bytes" => FieldType::Bytes,
            "bool" => FieldType::Bool,
            "int32" => FieldType::Int32,
            "int64" => FieldType::Int64,
            "uint32" => FieldType::Uint32,
            "uint64" => FieldType::Uint64,
            "sint32" => FieldType::Sint32,
            "sint64" => FieldType::Sint64,
            "float" => FieldType::Float,
            "double" => FieldType::Double,
            "enum" => FieldType::Enum,
            "message" => FieldType::Message,
            _ => return None,
        })
    }
}

/// 字段描述 ✓。
#[derive(Debug, Clone)]
pub struct Field {
    /// 字段名 ✓。
    pub name: String,
    /// 字段编号 ✓。
    pub number: u32,
    /// 字段类型 ✓。
    pub field_type: FieldType,
    /// 是否重复 ✓。
    pub repeated: bool,
    /// 嵌套消息描述 ✓。
    pub sub: Option<Box<MessageSpec>>,
}

impl Field {
    /// 构造字段 ✓。
    pub fn new(name: impl Into<String>, number: u32, field_type: FieldType) -> Self {
        Self {
            name: name.into(),
            number,
            field_type,
            repeated: false,
            sub: None,
        }
    }

    /// 设为重复字段 ✓。
    pub fn repeated(mut self) -> Self {
        self.repeated = true;
        self
    }

    /// 设嵌套消息 ✓。
    pub fn with_sub(mut self, sub: MessageSpec) -> Self {
        self.sub = Some(Box::new(sub));
        self
    }
}

/// 消息描述 ✓。
#[derive(Debug, Clone, Default)]
pub struct MessageSpec {
    /// 字段列表 ✓。
    pub fields: Vec<Field>,
}

impl MessageSpec {
    /// 新建消息描述 ✓。
    pub fn new(fields: Vec<Field>) -> Self {
        Self { fields }
    }

    /// 按编号找字段 ✓。
    pub fn field_by_number(&self, number: u32) -> Option<&Field> {
        self.fields.iter().find(|item| item.number == number)
    }

    /// 按编号升序排好的字段 ✓（G15 ✓）。
    pub fn sorted_fields(&self) -> Vec<&Field> {
        let mut sorted: Vec<&Field> = self.fields.iter().collect();
        sorted.sort_by_key(|item| item.number);
        sorted
    }
}

/// 字段值 ✓（protobuf 解出来的值 ✓）。
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// 布尔 ✓。
    Bool(bool),
    /// 有符号整数 ✓。
    Int(i64),
    /// 无符号整数 ✓。
    Uint(u64),
    /// 浮点 ✓。
    Float(f64),
    /// 字符串 ✓。
    Str(String),
    /// 字节串 ✓。
    Bytes(Vec<u8>),
    /// 重复字段 ✓。
    List(Vec<Value>),
    /// 嵌套消息 ✓。
    Map(BTreeMap<String, Value>),
}

impl Value {
    /// 是否 proto3 零值 ✓（G14 ✓）。
    pub fn is_zero(&self) -> bool {
        match self {
            Value::Bool(value) => !*value,
            Value::Int(value) => *value == 0,
            Value::Uint(value) => *value == 0,
            Value::Float(value) => *value == 0.0,
            Value::Str(value) => value.is_empty(),
            Value::Bytes(value) => value.is_empty(),
            Value::List(value) => value.is_empty(),
            Value::Map(value) => value.is_empty(),
        }
    }

    /// 取字符串 ✓。
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(value) => Some(value),
            _ => None,
        }
    }

    /// 取字节串 ✓。
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(value) => Some(value),
            _ => None,
        }
    }

    /// 取整数 ✓。
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(value) => Some(*value),
            Value::Uint(value) => Some(*value as i64),
            _ => None,
        }
    }

    /// 取列表 ✓。
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(value) => Some(value),
            _ => None,
        }
    }
}

/// 把字段值编成 protobuf 字节 ✓（G11~G18 ✓）。
pub fn encode(spec: &MessageSpec, values: &BTreeMap<String, Value>) -> Result<Vec<u8>, GrpcError> {
    let mut out = Vec::new();
    for field in spec.sorted_fields() {
        let Some(value) = values.get(&field.name) else {
            // G14：缺失字段 → 不写 ✓
            continue;
        };
        if value.is_zero() && !field.repeated {
            // G14：零值省略 ✓
            continue;
        }
        if field.number < 1 || field.number > 536_870_911 {
            return Err(GrpcError::new(format!(
                "字段 {} 的编号非法（{}）",
                field.name, field.number
            )));
        }
        if field.repeated {
            let items = match value {
                Value::List(items) => items,
                _ => {
                    return Err(GrpcError::new(format!("字段 {} 应为数组", field.name)));
                }
            };
            encode_repeated(&mut out, field, items)?;
        } else {
            encode_single(&mut out, field, value)?;
        }
    }
    Ok(out)
}

/// 编重复字段 ✓（G17 ✓ 数值型 packed ✓）。
fn encode_repeated(
    out: &mut Vec<u8>,
    field: &Field,
    items: &[Value],
) -> Result<(), GrpcError> {
    if items.is_empty() {
        // G17：空 repeated → 不写任何字节 ✓
        return Ok(());
    }
    if !field.field_type.is_numeric() {
        for item in items {
            encode_single(out, field, item)?;
        }
        return Ok(());
    }
    let mut payload = Vec::new();
    for item in items {
        // G14/G17：repeated 里的零值元素**仍然要写** ✓
        let encoded = encode_scalar_payload(field, item)?;
        payload.extend_from_slice(&encoded.unwrap_or_else(|| zero_payload(field)));
    }
    append_tag(out, field.number, WIRE_BYTES);
    append_varint(out, payload.len() as u64);
    out.extend_from_slice(&payload);
    Ok(())
}

/// 编单个字段 ✓。
fn encode_single(out: &mut Vec<u8>, field: &Field, value: &Value) -> Result<(), GrpcError> {
    let Some(payload) = encode_scalar_payload(field, value)? else {
        // G14：零值 → 整个字段不写 ✓
        return Ok(());
    };
    let wire = field.field_type.wire_type();
    append_tag(out, field.number, wire);
    match wire {
        WIRE_BYTES => {
            append_varint(out, payload.len() as u64);
            out.extend_from_slice(&payload);
        }
        _ => out.extend_from_slice(&payload),
    }
    Ok(())
}

/// 编字段的**载荷** ✓（`None` = 零值省略 ✓）。
fn encode_scalar_payload(
    field: &Field,
    value: &Value,
) -> Result<Option<Vec<u8>>, GrpcError> {
    match field.field_type {
        FieldType::String => {
            let text = match value {
                Value::Str(text) => text,
                _ => return Err(GrpcError::new(format!("字段 {} 应为字符串", field.name))),
            };
            if text.is_empty() {
                return Ok(None);
            }
            Ok(Some(text.as_bytes().to_vec()))
        }
        FieldType::Bytes => {
            let raw = match value {
                Value::Bytes(raw) => raw.clone(),
                Value::Str(text) => text.as_bytes().to_vec(),
                _ => return Err(GrpcError::new(format!("字段 {} 应为字节串", field.name))),
            };
            if raw.is_empty() {
                return Ok(None);
            }
            Ok(Some(raw))
        }
        FieldType::Bool => {
            let flag = match value {
                Value::Bool(flag) => *flag,
                _ => return Err(GrpcError::new(format!("字段 {} 应为布尔", field.name))),
            };
            if !flag {
                return Ok(None);
            }
            Ok(Some(vec![1]))
        }
        FieldType::Int32 | FieldType::Int64 | FieldType::Enum => {
            let number = to_i64(value)?;
            if number == 0 {
                return Ok(None);
            }
            Ok(Some(append_varint_vec(number as u64)))
        }
        FieldType::Uint32 | FieldType::Uint64 => {
            let number = to_u64(value)?;
            if number == 0 {
                return Ok(None);
            }
            Ok(Some(append_varint_vec(number)))
        }
        FieldType::Sint32 => {
            let number = to_i64(value)?;
            if number == 0 {
                return Ok(None);
            }
            // G13：zigzag（32 位算术右移 ✓）
            let shifted = ((number as i32) << 1 ^ ((number as i32) >> 31)) as u32;
            Ok(Some(append_varint_vec(shifted as u64)))
        }
        FieldType::Sint64 => {
            let number = to_i64(value)?;
            if number == 0 {
                return Ok(None);
            }
            // G13：zigzag ✓
            Ok(Some(append_varint_vec(((number << 1) ^ (number >> 63)) as u64)))
        }
        FieldType::Float => {
            let number = to_f64(value)?;
            if number == 0.0 {
                return Ok(None);
            }
            Ok(Some((number as f32).to_le_bytes().to_vec()))
        }
        FieldType::Double => {
            let number = to_f64(value)?;
            if number == 0.0 {
                return Ok(None);
            }
            Ok(Some(number.to_le_bytes().to_vec()))
        }
        FieldType::Message => {
            let Some(sub) = field.sub.as_ref() else {
                return Err(GrpcError::new(format!(
                    "字段 {} 是嵌套消息但缺少描述",
                    field.name
                )));
            };
            let Value::Map(inner) = value else {
                return Err(GrpcError::new(format!("字段 {} 应为对象", field.name)));
            };
            Ok(Some(encode(sub, inner)?))
        }
    }
}

/// 某个类型的**零值载荷** ✓（repeated 里的零值元素 ✓）。
fn zero_payload(field: &Field) -> Vec<u8> {
    match field.field_type {
        FieldType::Bool => vec![0],
        FieldType::Float => vec![0; 4],
        FieldType::Double => vec![0; 8],
        _ => vec![0],
    }
}

/// 把 protobuf 字节解成字段值 ✓（G11~G18 ✓）。
pub fn decode(
    spec: &MessageSpec,
    data: &[u8],
) -> Result<BTreeMap<String, Value>, GrpcError> {
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    let mut offset = 0usize;
    while offset < data.len() {
        let (tag, read) = read_varint(data, offset)?;
        offset += read;
        let number = (tag >> 3) as u32;
        let wire = (tag & 0x7) as u8;
        if number < 1 {
            return Err(GrpcError::new("字段编号非法（0）"));
        }
        let Some(field) = spec.field_by_number(number) else {
            // 未知字段 → 跳过 ✓（前向兼容 ✓）
            let (_, consumed) = read_payload(data, offset, wire)?;
            offset += consumed;
            continue;
        };
        let (payload, consumed) = read_payload(data, offset, wire)?;
        offset += consumed;
        if field.repeated && field.field_type.is_numeric() && wire == WIRE_BYTES {
            // G17：packed repeated → 逐元素拆开 ✓
            let items = decode_packed(field, &payload)?;
            let entry = out.entry(field.name.clone()).or_insert_with(|| Value::List(Vec::new()));
            if let Value::List(list) = entry {
                list.extend(items);
            }
            continue;
        }
        let value = decode_field_value(field, wire, &payload)?;
        if field.repeated {
            let entry = out.entry(field.name.clone()).or_insert_with(|| Value::List(Vec::new()));
            if let Value::List(list) = entry {
                list.push(value);
            }
            continue;
        }
        out.insert(field.name.clone(), value);
    }
    Ok(out)
}

/// 拆 packed repeated 的载荷 ✓（G17 ✓）。
fn decode_packed(field: &Field, payload: &[u8]) -> Result<Vec<Value>, GrpcError> {
    let mut items = Vec::new();
    let mut offset = 0usize;
    while offset < payload.len() {
        let wire = match field.field_type {
            FieldType::Float => WIRE_FIXED32,
            FieldType::Double => WIRE_FIXED64,
            _ => WIRE_VARINT,
        };
        let (chunk, consumed) = read_payload(payload, offset, wire)?;
        offset += consumed;
        items.push(decode_field_value(field, wire, &chunk)?);
    }
    Ok(items)
}

/// 读载荷 ✓。
fn read_payload(data: &[u8], offset: usize, wire: u8) -> Result<(Vec<u8>, usize), GrpcError> {
    match wire {
        WIRE_VARINT => {
            let (_, read) = read_varint(data, offset)?;
            Ok((data[offset..offset + read].to_vec(), read))
        }
        WIRE_FIXED32 => {
            if data.len() - offset < 4 {
                return Err(GrpcError::new("FIXED32 长度不足"));
            }
            Ok((data[offset..offset + 4].to_vec(), 4))
        }
        WIRE_FIXED64 => {
            if data.len() - offset < 8 {
                return Err(GrpcError::new("FIXED64 长度不足"));
            }
            Ok((data[offset..offset + 8].to_vec(), 8))
        }
        WIRE_BYTES => {
            let (length, header) = read_varint(data, offset)?;
            if data.len() - offset - header < length as usize {
                return Err(GrpcError::new(format!(
                    "LENGTH 字段声明 {length} 实际 {}",
                    data.len() - offset - header
                )));
            }
            let start = offset + header;
            Ok((
                data[start..start + length as usize].to_vec(),
                header + length as usize,
            ))
        }
        other => Err(GrpcError::new(format!("未知的线类型 {other}"))),
    }
}

/// 解一个字段的值 ✓。
fn decode_field_value(
    field: &Field,
    _wire: u8,
    payload: &[u8],
) -> Result<Value, GrpcError> {
    Ok(match field.field_type {
        FieldType::String => {
            // G18：string 必须是合法 UTF-8 ✓
            let text = std::str::from_utf8(payload)
                .map_err(|_| GrpcError::new(format!("字段 {} 不是合法 UTF-8", field.name)))?;
            Value::Str(text.to_string())
        }
        FieldType::Bytes => Value::Bytes(payload.to_vec()),
        FieldType::Bool => Value::Bool(read_varint(payload, 0)?.0 != 0),
        FieldType::Int32 => Value::Int(read_varint(payload, 0)?.0 as u32 as i32 as i64),
        FieldType::Int64 => Value::Int(read_varint(payload, 0)?.0 as i64),
        FieldType::Uint32 => Value::Uint(read_varint(payload, 0)?.0 as u32 as u64),
        FieldType::Uint64 => Value::Uint(read_varint(payload, 0)?.0),
        FieldType::Sint32 => {
            let raw = read_varint(payload, 0)?.0;
            // G13：反 zigzag（32 位 ✓）
            let decoded = ((raw as u32 >> 1) as i32) ^ -((raw & 1) as i32);
            Value::Int(decoded as i64)
        }
        FieldType::Sint64 => {
            let raw = read_varint(payload, 0)?.0;
            // G13：反 zigzag ✓
            let decoded = ((raw >> 1) as i64) ^ -((raw & 1) as i64);
            Value::Int(decoded)
        }
        FieldType::Float => Value::Float(f32::from_le_bytes([
            payload[0], payload[1], payload[2], payload[3],
        ]) as f64),
        FieldType::Double => Value::Float(f64::from_le_bytes([
            payload[0], payload[1], payload[2], payload[3], payload[4], payload[5], payload[6],
            payload[7],
        ])),
        FieldType::Enum => Value::Int(read_varint(payload, 0)?.0 as i64),
        FieldType::Message => {
            let Some(sub) = field.sub.as_ref() else {
                return Err(GrpcError::new(format!(
                    "字段 {} 是嵌套消息但缺少描述",
                    field.name
                )));
            };
            Value::Map(decode(sub, payload)?)
        }
    })
}

/// 写 tag ✓（G11 ✓）。
fn append_tag(out: &mut Vec<u8>, number: u32, wire: u8) {
    append_varint(out, ((number as u64) << 3) | wire as u64);
}

/// 写 varint ✓（G12 ✓）。
fn append_varint(out: &mut Vec<u8>, value: u64) {
    let mut remaining = value;
    while remaining >= 0x80 {
        out.push((remaining as u8) | 0x80);
        remaining >>= 7;
    }
    out.push(remaining as u8);
}

/// 写 varint 并返回字节 ✓。
fn append_varint_vec(value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    append_varint(&mut out, value);
    out
}

/// 读 varint ✓（G12 ✓ 最多 10 字节 ✓）。
fn read_varint(data: &[u8], offset: usize) -> Result<(u64, usize), GrpcError> {
    let mut value: u64 = 0;
    let mut shift = 0u32;
    let mut index = offset;
    while index < data.len() {
        if shift >= 64 {
            return Err(GrpcError::new("varint 超过 10 字节"));
        }
        let byte = data[index];
        index += 1;
        value |= ((byte & 0x7f) as u64) << shift;
        if byte < 0x80 {
            return Ok((value, index - offset));
        }
        shift += 7;
    }
    Err(GrpcError::new("varint 不完整"))
}

/// 取 i64 ✓。
fn to_i64(value: &Value) -> Result<i64, GrpcError> {
    match value {
        Value::Int(number) => Ok(*number),
        Value::Uint(number) => Ok(*number as i64),
        Value::Bool(flag) => Ok(if *flag { 1 } else { 0 }),
        Value::Float(number) => Ok(*number as i64),
        _ => Err(GrpcError::new("不是整数")),
    }
}

/// 取 u64 ✓。
fn to_u64(value: &Value) -> Result<u64, GrpcError> {
    match value {
        Value::Uint(number) => Ok(*number),
        Value::Int(number) => Ok(*number as u64),
        Value::Bool(flag) => Ok(if *flag { 1 } else { 0 }),
        Value::Float(number) => Ok(*number as u64),
        _ => Err(GrpcError::new("不是整数")),
    }
}

/// 取 f64 ✓。
fn to_f64(value: &Value) -> Result<f64, GrpcError> {
    match value {
        Value::Float(number) => Ok(*number),
        Value::Int(number) => Ok(*number as f64),
        Value::Uint(number) => Ok(*number as f64),
        _ => Err(GrpcError::new("不是数值")),
    }
}
