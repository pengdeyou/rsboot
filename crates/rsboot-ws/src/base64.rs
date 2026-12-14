//! Base64（RFC 4648 §4，标准字母表 + `=` 填充）。
//!
//! 只有两个用途：校验 `Sec-WebSocket-Key` 是不是"16 字节的 base64"，
//! 以及把 20 字节摘要编码进 `Sec-WebSocket-Accept`。都在握手这一次，
//! 所以实现得直白比实现得快重要。

const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// 编码。输出总是 4 的倍数，按标准补 `=`。
pub(crate) fn encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// 解码。**严格**：长度必须是 4 的倍数、只认标准字母表、填充只允许在结尾
/// 且只允许 `=`/`==`。握手校验宁可拒掉一个奇怪的 key，也不要放过它——
/// 放过之后浏览器那边是"连上了但不通"，排查成本高得多。
pub(crate) fn decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    // MSRV 1.80 没有 `is_multiple_of`，这里就是取模判断，不换成位运算。
    #[allow(clippy::manual_is_multiple_of)]
    let aligned = bytes.len() % 4 == 0;
    if !aligned || bytes.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let total = bytes.len() / 4;
    for (i, chunk) in bytes.chunks(4).enumerate() {
        let last = i + 1 == total;
        let mut pad = 0;
        let mut n = 0u32;
        for (j, &c) in chunk.iter().enumerate() {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => {
                    // 填充只能出现在最后一组，且只能占末位
                    if !last || j < 2 {
                        return None;
                    }
                    pad += 1;
                    0
                }
                _ => return None,
            };
            if pad > 0 && c != b'=' {
                return None; // 填充之后又有数据
            }
            n = (n << 6) | v as u32;
        }
        if pad == 2 {
            out.push((n >> 16) as u8);
        } else if pad == 1 {
            out.push((n >> 16) as u8);
            out.push((n >> 8) as u8);
        } else {
            out.push((n >> 16) as u8);
            out.push((n >> 8) as u8);
            out.push(n as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    #[test]
    fn round_trips_every_remainder() {
        // 空串从 1 开始：`decode("")` 故意返回 `None`——握手那边只认
        // "16 字节的 key"，把空串当合法 base64 只会让 400 晚一步出现
        for n in 1..=9usize {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            let enc = encode(&data);
            assert_eq!(enc.len() % 4, 0, "{n}: {enc}");
            assert_eq!(decode(&enc).as_deref(), Some(&data[..]), "{n}: {enc}");
        }
    }

    #[test]
    fn known_vectors() {
        assert_eq!(encode(b"f"), "Zg==");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(encode(b"foo"), "Zm9v");
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode("Zg=").is_none(), "长度不是 4 的倍数");
        assert!(decode("Zg===").is_none());
        assert!(decode("Z!==").is_none());
        assert!(decode("Z=g=").is_none(), "填充之后又有数据");
        assert!(decode("=Zg=").is_none(), "填充不许出现在前两位");
        assert!(decode("w6k=").is_some(), "非 ASCII 输出是合法的");
    }
}
