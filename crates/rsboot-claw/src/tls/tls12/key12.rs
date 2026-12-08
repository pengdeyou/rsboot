use super::*;

/// 1.2 的记录密钥。
pub struct Key12 {
    pub(crate) suite: Suite12,
    pub(crate) key: Vec<u8>,
    pub(crate) iv: Vec<u8>,
}

impl Key12 {
    pub(crate) fn new(suite: Suite12, key: Vec<u8>, iv: Vec<u8>) -> Key12 {
        Key12 { suite, key, iv }
    }

    /// 解一条记录。`body` 是记录里的密文（GCM 还带 8 字节显式 nonce 前缀）。
    pub fn open(&self, seq: u64, ct: u8, body: &[u8]) -> Option<Vec<u8>> {
        match self.suite {
            Suite12::Aes128Gcm => {
                if body.len() < 8 + 16 {
                    return None;
                }
                let pt_len = body.len() - 8 - 16;
                let aad = aad12(seq, ct, pt_len);
                let explicit = &body[..8];
                let mut nonce = [0u8; 12];
                nonce[..4].copy_from_slice(&self.iv[..4]);
                nonce[4..].copy_from_slice(explicit);
                let k: [u8; 16] = self.key.as_slice().try_into().ok()?;
                super::super::aes::open(&k, &nonce, &aad, &body[8..])
            }
            Suite12::Chacha20 => {
                if body.len() < 16 {
                    return None;
                }
                let aad = aad12(seq, ct, body.len() - 16);
                let nonce: [u8; 12] = self.iv.as_slice().try_into().ok()?;
                let k: [u8; 32] = self.key.as_slice().try_into().ok()?;
                super::super::chacha::open(&k, &nonce, &aad, body)
            }
        }
    }

    /// 封一条记录，返回记录体（GCM 前面带 8 字节显式 nonce）。
    pub fn seal(&self, seq: u64, ct: u8, plain: &[u8]) -> Vec<u8> {
        // extra：GCM 要把 8 字节显式 nonce 写进记录体，ChaCha 不写
        let extra = match self.suite {
            Suite12::Aes128Gcm => 8,
            Suite12::Chacha20 => 0,
        };
        let aad = aad12(seq, ct, plain.len());
        match self.suite {
            Suite12::Aes128Gcm => {
                let mut nonce = [0u8; 12];
                nonce[..4].copy_from_slice(&self.iv[..4]);
                nonce[4..].copy_from_slice(&seq.to_be_bytes());
                let k: [u8; 16] = self.key.as_slice().try_into().expect("16 字节");
                let mut out = Vec::with_capacity(extra + plain.len() + 16);
                out.extend_from_slice(&seq.to_be_bytes());
                out.extend_from_slice(&super::super::aes::seal(&k, &nonce, &aad, plain));
                out
            }
            Suite12::Chacha20 => {
                let nonce: [u8; 12] = self.iv.as_slice().try_into().expect("12 字节");
                let k: [u8; 32] = self.key.as_slice().try_into().expect("32 字节");
                super::super::chacha::seal(&k, &nonce, &aad, plain)
            }
        }
    }
}
