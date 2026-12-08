#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PubKey {
    Rsa {
        modulus: Vec<u8>,
        exponent: Vec<u8>,
    },
    /// P-256 的未压缩点（0x04 || X || Y）
    EcP256 {
        point: Vec<u8>,
    },
    /// P-384 的未压缩点（0x04 || X || Y，97 字节）
    EcP384 {
        point: Vec<u8>,
    },
    Other(String),
}
