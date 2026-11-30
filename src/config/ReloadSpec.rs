use super::*;

pub struct ReloadSpec {
    pub path: PathBuf,
    /// 允许热生效的键模式。结尾 `*` 为前缀匹配。空 = 一个都不热更。
    pub hot: Vec<String>,
    pub interval: Duration,
    /// 代码层的配置（重放分层时作为最高优先级输入）
    pub base: Config,
    pub env_prefix: Option<String>,
}

impl ReloadSpec {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            hot: Vec::new(),
            interval: Duration::from_secs(1),
            base: Config::new(),
            env_prefix: None,
        }
    }
}
