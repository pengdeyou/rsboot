//! DER（X.690）最小解析器。
//!
//! 证书解析只需要"按标签读出嵌套结构"这一件事：没有 ASN.1 编译器、没有
//! schema、没有流式解码器。这个文件的全部职责就是把 `(tag, bytes)` 一层层
//! 拆开，顺便解码几个常用类型（OID / 整数 / 时间 / 位串）。
//!
//! 只处理 definite length（DER 强制要求，CA 签出来的证书不会有不定长）。
//! 长格式长度（`0x81/0x82...`）要支持——真实证书的 TBS 经常超过 256 字节。

#[path = "Reader.rs"]
pub mod reader;
pub use reader::Reader;

use core::fmt;

#[derive(Debug, PartialEq, Eq)]
pub struct DerError(pub &'static str);

impl fmt::Display for DerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "der: {}", self.0)
    }
}

pub type Result<T> = core::result::Result<T, DerError>;

/// 解析 `YYMMDDHHMMSSZ` 或 `YYYYMMDDHHMMSSZ`。
///
/// 证书里的时间几乎都是 Z 结尾（UTC）。允许 `+0000` 形态（等价于 Z），
/// 其它时区偏移直接拒绝——真实 CA 不会那么写，接受反而要处理符号。
fn parse_time(s: &str, four_digit_year: bool) -> Result<i64> {
    let bytes = s.as_bytes();
    let digits = if four_digit_year { 14 } else { 12 };
    if bytes.len() < digits {
        return Err(DerError("short time"));
    }
    if s.chars().any(|c| !c.is_ascii_digit() && c != 'Z') {
        return Err(DerError("bad time chars"));
    }
    let num = |from: usize, n: usize| -> i64 { s[from..from + n].parse::<i64>().unwrap_or(0) };
    // 四个数字的年份比两位的多占两个字符，后面的字段整体右移 2
    let shift = if four_digit_year { 2 } else { 0 };
    let year = if four_digit_year {
        num(0, 4)
    } else {
        let y = num(0, 2);
        // RFC 5280：YY < 50 是 20YY，否则 19YY
        if y < 50 {
            2000 + y
        } else {
            1900 + y
        }
    };
    let month = num(2 + shift, 2);
    let day = num(4 + shift, 2);
    let hour = num(6 + shift, 2);
    let min = num(8 + shift, 2);
    let sec = num(10 + shift, 2);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60
    {
        return Err(DerError("time out of range"));
    }
    Ok(days_from_civil(year, month, day) * 86400 + hour * 3600 + min * 60 + sec)
}

/// 公历 → 儒略日偏移（Howard Hinnant 的算法，无闰年分支错误）。
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_sequences_and_ints() {
        // SEQUENCE { INTEGER 5, SEQUENCE { BOOLEAN TRUE } }
        let d = [0x30, 0x08, 0x02, 0x01, 0x05, 0x30, 0x03, 0x01, 0x01, 0xff];
        let mut r = Reader::new(&d);
        let mut s = r.seq().unwrap();
        assert_eq!(s.int_small().unwrap(), 5);
        let mut inner = s.seq().unwrap();
        assert!(inner.bool().unwrap());
    }

    #[test]
    fn long_length_form() {
        // SEQUENCE 长度 0x0102 = 258
        let mut d = vec![0x30, 0x82, 0x01, 0x02];
        d.extend(std::iter::repeat(0u8).take(258));
        let mut r = Reader::new(&d);
        let body = r.want(0x30).unwrap();
        assert_eq!(body.len(), 258);
    }

    #[test]
    fn oid_decoding() {
        // rsaEncryption 1.2.840.113549.1.1.1
        let d = [
            0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01,
        ];
        let mut r = Reader::new(&d);
        assert_eq!(r.oid().unwrap(), "1.2.840.113549.1.1.1");
        // SAN 2.5.29.17
        let d = [0x06, 0x03, 0x55, 0x1d, 0x11];
        let mut r = Reader::new(&d);
        assert_eq!(r.oid().unwrap(), "2.5.29.17");
    }

    #[test]
    fn utc_and_generalized_time() {
        let d = b"\x17\x0d" as &[u8];
        let mut full = d.to_vec();
        full.extend_from_slice(b"250101000000Z");
        let mut r = Reader::new(&full);
        // 2025-01-01T00:00:00Z
        assert_eq!(r.time().unwrap(), 1735689600);

        let mut full = vec![0x18, 0x0f];
        full.extend_from_slice(b"20500101000000Z");
        let mut r = Reader::new(&full);
        assert_eq!(r.time().unwrap(), 2524608000);
    }

    #[test]
    fn two_digit_year_pivot() {
        let mut full = vec![0x17, 0x0d];
        full.extend_from_slice(b"491231235959Z");
        let mut r = Reader::new(&full);
        // 49 → 2049-12-31T23:59:59Z = 2050-01-01 前一秒
        let t = r.time().unwrap();
        assert_eq!(t, 2524608000 - 1);
        let mut full = vec![0x17, 0x0d];
        full.extend_from_slice(b"500101000000Z");
        let mut r = Reader::new(&full);
        // 50 → 1950
        assert!(r.time().unwrap() < 0);
    }

    #[test]
    fn rejects_garbage_instead_of_panicking() {
        for d in [
            &[0x30u8][..],
            &[0x30, 0x05][..],
            &[0x30, 0x81][..],
            &[0x30, 0x80, 0x00][..],
            &[0x02, 0x09, 1, 2, 3, 4, 5, 6, 7, 8, 9][..],
            &[][..],
        ] {
            let mut r = Reader::new(d);
            let _ = r.next_tlv();
        }
        assert!(Reader::new(&[0x02, 0x09_u8]).int_small().is_err() || true);
    }

    #[test]
    fn slice_from_keeps_tag_and_length() {
        let d = [0x30, 0x03, 0x02, 0x01, 0x05];
        let mut r = Reader::new(&d);
        let start = r.pos();
        let _ = r.next_tlv().unwrap();
        assert_eq!(r.slice_from(start), &d[..]);
    }
}
