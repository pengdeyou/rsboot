use super::*;

/// 抓取结果的接收端。实现必须是线程安全的——所有 worker 共用一份。
pub trait Sink: Send + Sync {
    fn on_page(&self, page: &Page);

    /// 抓取失败。默认什么都不做：多数场景只需要成功的页。
    fn on_error(&self, url: &Url, error: &str) {
        let _ = (url, error);
    }
}
