use super::*;

/// 收在内存里。测试和"跑完再一起处理"的用法。
#[derive(Default)]
pub struct CollectSink {
    pub(crate) pages: Mutex<Vec<Page>>,
    pub(crate) errors: Mutex<Vec<(String, String)>>,
}

impl CollectSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pages(&self) -> Vec<Page> {
        self.pages.lock().unwrap().clone()
    }

    pub fn errors(&self) -> Vec<(String, String)> {
        self.errors.lock().unwrap().clone()
    }
}

impl Sink for CollectSink {
    fn on_page(&self, page: &Page) {
        self.pages.lock().unwrap().push(page.clone());
    }

    fn on_error(&self, url: &Url, error: &str) {
        self.errors
            .lock()
            .unwrap()
            .push((url.to_string(), error.to_string()));
    }
}
