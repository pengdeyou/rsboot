//! 帧编解码（RFC 6455 §5）。
//!
//! 两件事：把缓冲区头部的一帧解析出来（客户端 → 服务端，**必须带掩码**），
//! 以及把一帧编成字节（服务端 → 客户端，**必须不带掩码**）。
//!
//! ## 未收全时不能消费缓冲
//!
//! 帧头里的长度字段可能指向一段还没到的载荷。`parse_client` 的契约是：
//! **不足一帧就原样返回 `Ok(None)`，缓冲一个字节都不动**。否则半帧被吃掉，
//! 下一次解析对的就是帧中间，后面全错位。
//!
//! ## 长度上限先判后分配
//!
//! 一个 `0x7F` 的长度字段能声称 8 EiB。先 `Vec::with_capacity` 再等数据，
//! 等于把"对端发 10 个字节"变成"服务端分配 1 GiB"。所以超限在
//! **看到长度字段的那一刻**就拒（`Error::TooBig`），不碰内存。

use crate::error::Error;
use crate::opcode::OpCode;

/// 一帧。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// 是不是这条消息的最后一片。
    pub fin: bool,
    /// 帧类型。
    pub opcode: OpCode,
    /// 载荷（解析后已去掩码；编码前是原始字节）。
    pub payload: Vec<u8>,
}

impl Frame {
    /// 造一帧。
    pub fn new(fin: bool, opcode: OpCode, payload: Vec<u8>) -> Self {
        Self {
            fin,
            opcode,
            payload,
        }
    }

    /// 编码。`mask` 为 `Some` 时按客户端规则加掩码——服务端发帧必须传 `None`。
    ///
    /// 暴露掩码参数是为了让测试和同 crate 的小客户端能复用同一份编码器；
    /// 服务端自己的 `Conn` 永远走 `None`。
    pub fn encode(&self, mask: Option<[u8; 4]>) -> Vec<u8> {
        encode_frame(self.fin, self.opcode, &self.payload, mask)
    }

    /// 从缓冲头部解析**一帧客户端帧**。
    ///
    /// 服务端必须拒绝未掩码的客户端帧（RFC 6455 §5.1）：不拒就等于允许
    /// 中间人缓存投毒——掩码的存在意义就是让"攻击者预先构造的字节"
    /// 无法原样出现在线路上。
    pub fn parse_client(buf: &mut Vec<u8>, max_payload: usize) -> Result<Option<Frame>, Error> {
        if buf.len() < 2 {
            return Ok(None);
        }
        let b0 = buf[0];
        let b1 = buf[1];

        if b0 & 0x70 != 0 {
            return Err(Error::protocol("RSV 位非零：没有协商任何扩展"));
        }
        let fin = b0 & 0x80 != 0;
        let opcode = OpCode::from_u8(b0 & 0x0f).ok_or_else(|| Error::protocol("保留的 opcode"))?;

        let masked = b1 & 0x80 != 0;
        if !masked {
            return Err(Error::protocol("客户端帧必须带掩码"));
        }
        let len7 = (b1 & 0x7f) as usize;

        let (len, mut off) = match len7 {
            126 => {
                if buf.len() < 4 {
                    return Ok(None);
                }
                (u16::from_be_bytes([buf[2], buf[3]]) as usize, 4)
            }
            127 => {
                if buf.len() < 10 {
                    return Ok(None);
                }
                let mut eight = [0u8; 8];
                eight.copy_from_slice(&buf[2..10]);
                let v = u64::from_be_bytes(eight);
                if v >> 63 != 0 {
                    return Err(Error::protocol("64 位长度最高位必须为 0"));
                }
                // u64 → usize 在 32 位上会截断；先按上限判，超了直接拒
                if v > usize::MAX as u64 {
                    return Err(Error::too_big(max_payload));
                }
                (v as usize, 10)
            }
            n => (n, 2),
        };

        if opcode.is_control() {
            if !fin {
                return Err(Error::protocol("控制帧不能分片"));
            }
            if len > 125 {
                return Err(Error::protocol("控制帧载荷不能超过 125 字节"));
            }
        }
        if len > max_payload {
            return Err(Error::too_big(max_payload));
        }

        let need = off + 4 + len;
        if buf.len() < need {
            return Ok(None);
        }
        let key = [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
        off += 4;
        let mut payload = buf[off..off + len].to_vec();
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= key[i & 3];
        }
        buf.drain(..need);

        Ok(Some(Frame {
            fin,
            opcode,
            payload,
        }))
    }
}

/// 编码一帧。
pub(crate) fn encode_frame(
    fin: bool,
    opcode: OpCode,
    payload: &[u8],
    mask: Option<[u8; 4]>,
) -> Vec<u8> {
    let len = payload.len();
    let mask_bit = if mask.is_some() { 0x80u8 } else { 0 };
    let mut out = Vec::with_capacity(len + 14);
    out.push(if fin { 0x80 } else { 0 } | opcode.as_u8());
    if len < 126 {
        out.push(mask_bit | len as u8);
    } else if len <= u16::MAX as usize {
        out.push(mask_bit | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(mask_bit | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    match mask {
        Some(k) => {
            out.extend_from_slice(&k);
            let start = out.len();
            out.extend_from_slice(payload);
            for i in 0..len {
                out[start + i] ^= k[i & 3];
            }
        }
        None => out.extend_from_slice(payload),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(bytes: &[u8]) -> Result<Option<Frame>, Error> {
        let mut buf = bytes.to_vec();
        Frame::parse_client(&mut buf, 1 << 20)
    }

    #[test]
    fn short_payload_round_trips_with_mask() {
        let f = Frame::new(true, OpCode::Text, b"hello".to_vec());
        let wire = f.encode(Some([0x37, 0xfa, 0x21, 0x3d]));
        // 掩码后线路上看不到明文
        assert!(!wire.windows(5).any(|w| w == b"hello"));
        assert_eq!(wire[1] & 0x80, 0x80, "mask 位必须置上");
        assert_eq!(parse(&wire).unwrap(), Some(f));
    }

    #[test]
    fn medium_and_long_lengths_use_extended_headers() {
        for n in [125usize, 126, 65_535, 65_536] {
            let f = Frame::new(true, OpCode::Binary, vec![7u8; n]);
            let wire = f.encode(Some([1, 2, 3, 4]));
            if n < 126 {
                assert_eq!(wire[1] & 0x7f, n as u8);
            } else if n <= 65_535 {
                assert_eq!(wire[1] & 0x7f, 126);
            } else {
                assert_eq!(wire[1] & 0x7f, 127);
            }
            assert_eq!(parse(&wire).unwrap(), Some(f), "n={n}");
        }
    }

    #[test]
    fn incomplete_frame_is_not_consumed() {
        let f = Frame::new(true, OpCode::Text, vec![b'x'; 300]);
        let wire = f.encode(Some([9, 9, 9, 9]));
        for cut in [1usize, 2, 3, 4, 5, 10, wire.len() - 1] {
            let mut buf = wire[..cut].to_vec();
            let before = buf.clone();
            assert_eq!(
                Frame::parse_client(&mut buf, 1 << 20).unwrap(),
                None,
                "{cut}"
            );
            assert_eq!(buf, before, "半帧不能吃掉缓冲（cut={cut}）");
        }
    }

    #[test]
    fn unmasked_client_frame_is_a_protocol_error() {
        let wire = Frame::new(true, OpCode::Text, b"x".to_vec()).encode(None);
        assert!(matches!(
            parse(&wire),
            Err(Error::Protocol(m)) if m.contains("掩码")
        ));
    }

    #[test]
    fn reserved_bits_and_opcodes_are_rejected() {
        let mut wire = Frame::new(true, OpCode::Text, b"x".to_vec()).encode(Some([0; 4]));
        wire[0] |= 0x40; // RSV1
        assert!(matches!(parse(&wire), Err(Error::Protocol(_))));

        let mut wire = Frame::new(true, OpCode::Text, b"x".to_vec()).encode(Some([0; 4]));
        wire[0] = (wire[0] & 0xf0) | 0x03; // 保留 opcode
        assert!(matches!(parse(&wire), Err(Error::Protocol(_))));
    }

    #[test]
    fn control_frames_must_be_final_and_small() {
        let frag = Frame::new(false, OpCode::Ping, b"".to_vec()).encode(Some([0; 4]));
        assert!(matches!(parse(&frag), Err(Error::Protocol(_))));

        let big = Frame::new(true, OpCode::Ping, vec![0u8; 126]).encode(Some([0; 4]));
        assert!(matches!(parse(&big), Err(Error::Protocol(_))));
    }

    #[test]
    fn oversized_declared_length_fails_before_allocating() {
        // 声称 1 GiB，实际只有 10 字节：必须先拒，不能先分配
        let mut buf = vec![0x82u8, 0x80 | 127];
        buf.extend_from_slice(&(1u64 << 30).to_be_bytes());
        buf.extend_from_slice(&[0, 0, 0, 0]);
        assert!(matches!(
            Frame::parse_client(&mut buf, 1 << 20),
            Err(Error::TooBig(_))
        ));

        // 最高位为 1 是非法长度
        let mut buf = vec![0x82u8, 0x80 | 127];
        buf.extend_from_slice(&(1u64 << 63).to_be_bytes());
        assert!(matches!(
            Frame::parse_client(&mut buf, 1 << 20),
            Err(Error::Protocol(_))
        ));
    }
}
