/// 证书签名算法。TLS 1.3 只认 SHA-256 起步的那几个。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SigAlg {
    RsaPkcs1Sha256,
    /// sha384WithRSAEncryption：不少 DV 中间证书用这一档
    RsaPkcs1Sha384,
    /// sha512WithRSAEncryption
    RsaPkcs1Sha512,
    RsaPssSha256,
    EcdsaP256Sha256,
    /// ecdsa-with-SHA384：真实站点的中间证书大量用它
    EcdsaP384Sha384,
    /// 其它（老证书常见的 sha1WithRSA 等）
    Other(String),
}
