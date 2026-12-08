use super::*;

/// 追加写 JSON Lines（一行一条，`\n` 结尾）。
///
/// 为什么不是"攒一批再写"：爬虫的瓶颈在网络，写盘那点开销不算什么；
/// 而攒批意味着进程被杀时会丢最后一批——爬了几个小时的 seen 集合
/// 和一页页结果，能少丢就少丢。
pub struct JsonlSink {
    pub(crate) file: Mutex<File>,
    pub(crate) rows: AtomicUsize,
    pub(crate) failed: AtomicUsize,
}

impl JsonlSink {
    /// 新建（覆盖已有文件）。父目录不会自动创建——路径写错要立刻报错，
    /// 而不是在别处偷偷建出一棵目录树。
    pub fn create(path: impl AsRef<Path>) -> std::io::Result<Self> {
        Self::from_file(File::create(path)?)
    }

    /// 追加到已有文件（续爬的场景）。
    pub fn append(path: impl AsRef<Path>) -> std::io::Result<Self> {
        Self::from_file(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?,
        )
    }

    pub(crate) fn from_file(f: File) -> std::io::Result<Self> {
        Ok(Self {
            file: Mutex::new(f),
            rows: AtomicUsize::new(0),
            failed: AtomicUsize::new(0),
        })
    }

    /// 已写成功的行数。
    pub fn rows(&self) -> usize {
        self.rows.load(Ordering::Relaxed)
    }

    /// 写失败的行数（磁盘满之类）。不 panic：爬虫不该因为写日志失败就停。
    pub fn failed(&self) -> usize {
        self.failed.load(Ordering::Relaxed)
    }

    pub(crate) fn write_line(&self, line: &str) {
        let mut f = self.file.lock().unwrap();
        if f.write_all(line.as_bytes()).is_ok() && f.write_all(b"\n").is_ok() {
            self.rows.fetch_add(1, Ordering::Relaxed);
        } else {
            self.failed.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Sink for JsonlSink {
    fn on_page(&self, page: &Page) {
        self.write_line(&page.to_json());
    }

    fn on_error(&self, url: &Url, error: &str) {
        self.write_line(&format!(
            "{{\"url\":{},\"error\":{}}}",
            crate::json_string(&url.to_string()),
            crate::json_string(error)
        ));
    }
}
