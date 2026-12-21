//! 流量染色：版本 / 灰度键 / 标签跟着请求走（对齐 gboot-cloud 的 traffic.go）。

/// 灰度版本头。
pub const VERSION_HEADER: &str = "X-Canary-Version";
/// 灰度键头（按用户 / 租户稳定分桶）。
pub const KEY_HEADER: &str = "X-Canary-Key";
/// 流量标签头。
pub const TAG_HEADER: &str = "X-Traffic-Tag";

/// 一次调用的染色信息。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrafficContext {
    pub version: String,
    pub key: String,
    pub tag: String,
}

impl TrafficContext {
    /// 从请求头构造（键大小写不敏感）。
    pub fn from_headers<'a, I>(headers: I) -> Self
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let mut out = Self::default();
        for (k, v) in headers {
            if k.eq_ignore_ascii_case(VERSION_HEADER) {
                out.version = v.to_string();
            } else if k.eq_ignore_ascii_case(KEY_HEADER) {
                out.key = v.to_string();
            } else if k.eq_ignore_ascii_case(TAG_HEADER) {
                out.tag = v.to_string();
            }
        }
        out
    }

    /// 是否有染色信息。
    pub fn active(&self) -> bool {
        !self.version.is_empty() || !self.key.is_empty() || !self.tag.is_empty()
    }

    /// 要透传的染色头（没值的项不带）。
    pub fn headers(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if !self.version.is_empty() {
            out.push((VERSION_HEADER.to_string(), self.version.clone()));
        }
        if !self.key.is_empty() {
            out.push((KEY_HEADER.to_string(), self.key.clone()));
        }
        if !self.tag.is_empty() {
            out.push((TAG_HEADER.to_string(), self.tag.clone()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_headers_case_insensitive() {
        let ctx = TrafficContext::from_headers([
            ("x-canary-version", "v2"),
            ("X-CANARY-KEY", "user-7"),
            ("Other", "x"),
        ]);
        assert_eq!(ctx.version, "v2");
        assert_eq!(ctx.key, "user-7");
        assert!(ctx.active());
    }

    #[test]
    fn headers_roundtrip() {
        let ctx = TrafficContext {
            version: "v3".into(),
            key: "".into(),
            tag: "promo".into(),
        };
        let h = ctx.headers();
        assert_eq!(h.len(), 2);
        let parsed = TrafficContext::from_headers(h.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        assert_eq!(parsed, ctx);
    }

    #[test]
    fn empty_is_inactive() {
        assert!(!TrafficContext::default().active());
    }
}
