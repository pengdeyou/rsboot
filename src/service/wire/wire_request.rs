pub struct WireRequest {
    pub method: &'static str,
    /// 源站路径（含查询串）。代理模式下这里会是绝对 URI，暂不支持。
    pub target: String,
    pub host: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl WireRequest {
    pub fn serialize(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.body.len());
        out.extend_from_slice(self.method.as_bytes());
        out.push(b' ');
        out.extend_from_slice(self.target.as_bytes());
        out.extend_from_slice(b" HTTP/1.1\r\n");

        // `host` 必须有：HTTP/1.1 强制要求，缺了很多网关直接 400
        out.extend_from_slice(b"host: ");
        out.extend_from_slice(self.host.as_bytes());
        out.extend_from_slice(b"\r\n");

        for (k, v) in &self.headers {
            // 头里出现 CR/LF 就是请求走私的原料，直接跳过而不是写进去
            if k.contains(['\r', '\n']) || v.contains(['\r', '\n']) {
                continue;
            }
            out.extend_from_slice(k.as_bytes());
            out.extend_from_slice(b": ");
            out.extend_from_slice(v.as_bytes());
            out.extend_from_slice(b"\r\n");
        }

        if !self.body.is_empty() {
            out.extend_from_slice(b"content-length: ");
            out.extend_from_slice(self.body.len().to_string().as_bytes());
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(b"connection: keep-alive\r\n\r\n");
        out.extend_from_slice(&self.body);
        out
    }
}
