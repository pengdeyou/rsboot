use super::*;

/// 连接级限制。放在一个结构里传，避免 serve_conn 长出七个参数。
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_body: usize,
    /// 读写超时。空闲连接超过它就断开。
    ///
    /// 5 秒而不是 30 秒：keep-alive 的价值在于一个页面连发十几个请求，
    /// 那种场景是毫秒级的。留 30 秒只会让关闭变得更慢，并让大量僵尸连接
    /// 占着 worker。客户端真要复用长连接，5 秒足够发下一批。
    pub io_timeout: Duration,
    /// 一条 keep-alive 连接最多处理多少个请求。
    pub max_requests: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body: 1024 * 1024,
            io_timeout: Duration::from_secs(5),
            max_requests: 100,
        }
    }
}
