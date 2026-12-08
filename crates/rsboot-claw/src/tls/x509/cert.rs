use super::*;

#[derive(Debug, Clone)]
pub struct Cert {
    /// 整张证书的 DER
    pub der: Vec<u8>,
    /// 待签名部分（TBSCertificate）的 DER，验签用
    pub tbs: Vec<u8>,
    /// 签发者名字的 DER（链匹配：与 issuer 的 subject 逐字节相等）
    pub issuer: Vec<u8>,
    pub subject: Vec<u8>,
    pub serial: Vec<u8>,
    pub sig_alg: SigAlg,
    pub signature: Vec<u8>,
    pub key: PubKey,
    pub not_before: i64,
    pub not_after: i64,
    /// SAN 里的 dNSName（小写）
    pub dns_names: Vec<String>,
    /// SAN 里的 iPAddress（点分）
    pub ip_addrs: Vec<String>,
    pub is_ca: bool,
    /// subject 里的 CN，仅在证书没有 SAN 时才用来兜底匹配
    pub cn: Option<String>,
}

impl Cert {
    pub fn valid_at(&self, unix_secs: i64) -> bool {
        unix_secs >= self.not_before && unix_secs <= self.not_after
    }

    /// 目标主机是否被这张证书覆盖。
    ///
    /// 规则（RFC 6125）：有 SAN 就只看 SAN；没有才回退 CN（老证书）。
    /// 通配符 `*.example.com` 只匹配**一级**标签，`example.com` 本身不算，
    /// `a.b.example.com` 也不算——这是浏览器现在的行为。
    pub fn matches_host(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
            return self.ip_addrs.iter().any(|a| *a == ip.to_string());
        }
        if !self.dns_names.is_empty() {
            return self.dns_names.iter().any(|p| match_dns(p, &host));
        }
        match &self.cn {
            Some(cn) => match_dns(&cn.to_ascii_lowercase(), &host),
            None => false,
        }
    }
}
