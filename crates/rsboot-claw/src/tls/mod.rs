//! 零依赖 TLS 1.3 客户端。
//!
//! rsboot 的扩展 crate 不引第三方依赖，那就没有 `rustls` 可用——所以这套
//! TLS 是**在本仓库里自己实现的**：x25519、ChaCha20-Poly1305、AES-GCM、
//! SHA-256/HMAC/HKDF、X.509 解析与签名校验，全部手写。
//!
//! 这不是"自己造密码学"式的莽撞：上面那些原语都有公开的标准测试向量，
//! 每个都在 `#[test]` 里对过；TLS 1.3 的握手只做**客户端**这一侧，
//! 且强制校验证书链与主机名，不提供"跳过校验"的开关。
//!
//! TLS 1.2 只做"老站点兼容"那一小块：ECDHE + AEAD 的四个套件（`tls12.rs`），
//! CBC、重协商、会话复用、有限域 DHE 全不做——那些是真包袱，收益只是多打开
//! 几个早该淘汰的站。
//!
//! 明确不做：客户端证书、会话票据恢复、ALPN 协商（HTTP/2 不做），以及 DTLS。
//!
//! 分层：`sha256` / `chacha` / `aes` / `x25519` / `p256` / `rsa` 是原语，
//! `x509` 是证书解析与链校验，`handshake` 是记录层与握手状态机。

#[path = "Consts.rs"]

pub(crate) mod consts;
#[path = "Aes.rs"]
pub mod aes;
#[path = "Mont.rs"]
pub mod bignum;
#[path = "Chacha.rs"]
pub mod chacha;
#[path = "ChainError.rs"]
pub mod chain;
#[path = "TlsError.rs"]
pub mod handshake;
#[path = "DerError.rs"]
pub mod der;
#[path = "Curve.rs"]
pub mod ec;
#[path = "Rsa.rs"]
pub mod rsa;
#[path = "Sha256.rs"]
pub mod sha256;
#[path = "Sha512.rs"]
pub mod sha512;
#[path = "Error12.rs"]
pub mod tls12;
#[path = "Fe.rs"]
pub mod x25519;
#[path = "X509Error.rs"]
pub mod x509;
