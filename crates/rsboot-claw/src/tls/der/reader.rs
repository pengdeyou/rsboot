use super::*;

/// 一个位置的游标。`next_tlv` 只前进，不回溯。
pub struct Reader<'a> {
    pub(crate) d: &'a [u8],
    pub(crate) p: usize,
}

impl<'a> Reader<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        Self { d, p: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.p >= self.d.len()
    }

    pub fn peek(&self) -> Option<u8> {
        self.d.get(self.p).copied()
    }

    /// 当前位置（读 TLV 之前记下来，读完之后切出来就是"含 tag 的原始字节"）。
    pub fn pos(&self) -> usize {
        self.p
    }

    pub fn slice_from(&self, start: usize) -> &'a [u8] {
        &self.d[start..self.p]
    }

    /// 读一个 TLV，返回 `(tag, 内容字节)`。
    pub fn next_tlv(&mut self) -> Result<(u8, &'a [u8])> {
        let tag = *self.d.get(self.p).ok_or(DerError("truncated at tag"))?;
        let len_byte = *self
            .d
            .get(self.p + 1)
            .ok_or(DerError("truncated at length"))?;
        let mut at = self.p + 2;
        let len = if len_byte < 0x80 {
            len_byte as usize
        } else {
            let n = (len_byte & 0x7f) as usize;
            // 不定长（0x80）与超过 4 字节的长度都不接受：DER 里不该出现
            if n == 0 || n > 4 {
                return Err(DerError("bad length encoding"));
            }
            let mut v = 0usize;
            for i in 0..n {
                let b = *self
                    .d
                    .get(at + i)
                    .ok_or(DerError("truncated length bytes"))?;
                v = (v << 8) | b as usize;
            }
            at += n;
            v
        };
        let end = at.checked_add(len).ok_or(DerError("length overflow"))?;
        if end > self.d.len() {
            return Err(DerError("truncated content"));
        }
        let content = &self.d[at..end];
        self.p = end;
        Ok((tag, content))
    }

    /// 要求下一个 TLV 的 tag 正好是 `tag`。
    pub fn want(&mut self, tag: u8) -> Result<&'a [u8]> {
        let (t, c) = self.next_tlv()?;
        if t != tag {
            return Err(DerError("unexpected tag"));
        }
        Ok(c)
    }

    pub fn skip(&mut self) -> Result<()> {
        self.next_tlv().map(|_| ())
    }

    /// 读 SEQUENCE（0x30）并把它变成子游标。
    pub fn seq(&mut self) -> Result<Reader<'a>> {
        Ok(Reader::new(self.want(0x30)?))
    }

    /// 读 INTEGER，返回原始字节（大整数定长、可能带符号——RSA 的模数与指数要看字节）。
    pub fn int_bytes(&mut self) -> Result<&'a [u8]> {
        self.want(0x02)
    }

    pub fn int_small(&mut self) -> Result<i64> {
        let b = self.int_bytes()?;
        if b.len() > 8 {
            return Err(DerError("integer too large"));
        }
        let mut v: i64 = if b.first().is_some_and(|f| f & 0x80 != 0) {
            -1
        } else {
            0
        };
        for x in b {
            v = (v << 8) | *x as i64;
        }
        Ok(v)
    }

    /// 按字节取用（TLS 手消息的头部不是 DER，但复用同一个游标最省事）
    pub fn next_u8(&mut self) -> Result<u8> {
        if self.d.is_empty() {
            return Err(DerError("truncated"));
        }
        let b = self.d[0];
        self.d = &self.d[1..];
        Ok(b)
    }

    /// 24 位大端整数（TLS 的 3 字节长度字段）
    pub fn next_u24(&mut self) -> Result<usize> {
        let b = self.take(3)?;
        Ok(((b[0] as usize) << 16) | ((b[1] as usize) << 8) | b[2] as usize)
    }

    /// 取走前 `n` 个原始字节。
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.d.len() < n {
            return Err(DerError("truncated content"));
        }
        let (head, tail) = self.d.split_at(n);
        self.d = tail;
        Ok(head)
    }

    pub fn bool(&mut self) -> Result<bool> {
        let b = self.want(0x01)?;
        Ok(b.first().is_some_and(|x| *x != 0))
    }

    /// 读 OID，转成点分数字串（够用来做相等比较，也能直接打印）。
    pub fn oid(&mut self) -> Result<String> {
        let b = self.want(0x06)?;
        let mut out = String::new();
        if b.is_empty() {
            return Err(DerError("empty oid"));
        }
        let first = b[0];
        let a = (first / 40).min(2);
        let o = first - a * 40;
        out.push_str(&format!("{a}.{o}"));
        let mut acc: u32 = 0;
        let mut started = false;
        for x in &b[1..] {
            acc = acc * 128 + (*x & 0x7f) as u32;
            started = true;
            if x & 0x80 == 0 {
                out.push('.');
                out.push_str(&acc.to_string());
                acc = 0;
                started = false;
            }
        }
        if started {
            return Err(DerError("truncated oid"));
        }
        Ok(out)
    }

    /// 读 BIT STRING，返回去掉"未使用位数"首字节之后的内容。
    pub fn bit_string(&mut self) -> Result<&'a [u8]> {
        let b = self.want(0x03)?;
        let rest = b.get(1..).ok_or(DerError("short bit string"))?;
        Ok(rest)
    }

    /// 读 OCTET STRING（扩展值就包在这里）。
    pub fn octets(&mut self) -> Result<&'a [u8]> {
        self.want(0x04)
    }

    /// 读时间：UTCTime（0x17，两位年）或 GeneralizedTime（0x18，四位年），
    /// 统一成"自 1970-01-01 起的秒数"（UTC）。
    pub fn time(&mut self) -> Result<i64> {
        let (tag, b) = self.next_tlv()?;
        if tag != 0x17 && tag != 0x18 {
            return Err(DerError("not a time"));
        }
        let s = core::str::from_utf8(b).map_err(|_| DerError("time not ascii"))?;
        parse_time(s, tag == 0x18)
    }
}
