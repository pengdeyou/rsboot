use super::*;

/// 1.2 的 AEAD 套件（哈希固定 SHA-256）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Suite12 {
    Aes128Gcm,
    Chacha20,
}

impl Suite12 {
    pub fn from_id(id: u16) -> Option<Suite12> {
        match id {
            ECDHE_ECDSA_AES128_GCM_SHA256 | ECDHE_RSA_AES128_GCM_SHA256 => Some(Suite12::Aes128Gcm),
            ECDHE_RSA_CHACHA20_POLY1305_SHA256 | ECDHE_ECDSA_CHACHA20_POLY1305_SHA256 => {
                Some(Suite12::Chacha20)
            }
            _ => None,
        }
    }

    pub fn key_len(self) -> usize {
        match self {
            Suite12::Aes128Gcm => 16,
            Suite12::Chacha20 => 32,
        }
    }

    /// key block 里的 write_IV 长度：GCM 是 4 字节隐式部分（显式部分写在记录里），
    /// ChaCha20-Poly1305 是完整 12 字节（RFC 7905 不加显式 nonce）。
    pub fn iv_len(self) -> usize {
        match self {
            Suite12::Aes128Gcm => 4,
            Suite12::Chacha20 => 12,
        }
    }
}
