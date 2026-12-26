//! 配置中心客户端 ✓ —— 对齐家族规范 X01~X20 ✓。
//!
//! 与 Go / Java / PHP / Python 侧**同语义** ✓ —— 同一个配置在五种语言里
//! 取值与通知行为一致 ✓。
//!
//! 三层取值优先级 ✓（高 → 低 ✓）：
//! 1. **本地强制覆盖**（[`ConfigClient::override_key`] ✓ —— 灰度 / 本地调试 ✓）
//! 2. **远端快照**（[`ConfigSource::fetch`] 拉来的 ✓）
//! 3. **启动默认值**（构造时给的 ✓ —— 配置中心挂了也能起 ✓）
//!
//! 关键语义 ✓：
//! - `get` **只读内存** ✓ —— 不打网络 ✓
//! - 拉取失败**保留上一份快照** ✓ —— 网络抖动不该把配置清空 ✓
//! - 值**真变了**才通知 ✓ —— 轮询不该每次都惊动业务 ✓
//! - 远端删掉 key → 回落默认值 + 发 [`ConfigEventType::Removed`] ✓

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex};

/// 配置变更类型 ✓（X07 ✓）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigEventType {
    /// 新增 ✓。
    Added,
    /// 变更 ✓。
    Updated,
    /// 删除 ✓（远端删掉了 key ✓ —— 本地回落默认值 ✓）。
    Removed,
}

impl fmt::Display for ConfigEventType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            ConfigEventType::Added => "added",
            ConfigEventType::Updated => "updated",
            ConfigEventType::Removed => "removed",
        };
        write!(f, "{}", text)
    }
}

/// 配置变更事件 ✓（带新旧值 ✓ 便于对比 ✓）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigEvent {
    /// 变更类型 ✓。
    pub event_type: ConfigEventType,
    /// 键 ✓。
    pub key: String,
    /// 新值 ✓（删除时为空串 ✓）。
    pub value: String,
    /// 旧值 ✓（新增时为空串 ✓）。
    pub old_value: String,
}

/// 配置源（远端配置中心 ✓）—— X04 / X18 ✓。
///
/// 只管**拉取全量快照** ✓ —— 不管缓存 ✓ 不管通知 ✓
/// （那是 [`ConfigClient`] 的活 ✓）。
pub trait ConfigSource: Send + Sync {
    /// 拉取全量配置快照 ✓。
    ///
    /// # Errors
    /// 拉取失败时返回错误 ✓（客户端会保留上一份快照 ✓）。
    fn fetch(&self) -> Result<BTreeMap<String, String>, String>;

    /// 配置源名字（日志与指标用 ✓）。
    fn name(&self) -> &str;
}

/// 内存 / 静态配置源 ✓（X18 ✓ —— 本地开发与单测用 ✓）。
pub struct MappingConfigSource {
    values: Mutex<BTreeMap<String, String>>,
    source_name: String,
}

impl MappingConfigSource {
    /// 新建配置源 ✓。
    pub fn new(values: BTreeMap<String, String>) -> Self {
        MappingConfigSource {
            values: Mutex::new(values),
            source_name: "memory".to_string(),
        }
    }

    /// 写一个配置项 ✓。
    pub fn set(&self, key: &str, value: &str) {
        let mut values = match self.values.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        values.insert(key.to_string(), value.to_string());
    }

    /// 删一个配置项 ✓。
    pub fn remove(&self, key: &str) {
        let mut values = match self.values.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        values.remove(key);
    }
}

impl ConfigSource for MappingConfigSource {
    fn fetch(&self) -> Result<BTreeMap<String, String>, String> {
        let values = match self.values.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        Ok(values.clone())
    }

    fn name(&self) -> &str {
        &self.source_name
    }
}

/// 环境变量配置源 ✓（X18 ✓）。
///
/// 键的规则 ✓：`{前缀}{环境变量名}` ✓ —— 大小写**保持原样** ✓。
pub struct EnvConfigSource {
    prefix: String,
    names: Option<Vec<String>>,
}

impl EnvConfigSource {
    /// 新建配置源 ✓。
    pub fn new(prefix: &str) -> Self {
        EnvConfigSource {
            prefix: prefix.to_string(),
            names: None,
        }
    }

    /// 限定要读的环境变量名 ✓（不给就全读 ✓）。
    pub fn with_names(prefix: &str, names: Vec<String>) -> Self {
        EnvConfigSource {
            prefix: prefix.to_string(),
            names: Some(names),
        }
    }
}

impl ConfigSource for EnvConfigSource {
    fn fetch(&self) -> Result<BTreeMap<String, String>, String> {
        let mut result = BTreeMap::new();
        if let Some(names) = &self.names {
            for name in names {
                if let Ok(value) = std::env::var(name) {
                    result.insert(name.clone(), value);
                }
            }
            return Ok(result);
        }
        for (key, value) in std::env::vars() {
            if !self.prefix.is_empty() && !key.starts_with(&self.prefix) {
                continue;
            }
            result.insert(key, value);
        }
        Ok(result)
    }

    fn name(&self) -> &str {
        "env"
    }
}

/// 配置版本号（内容哈希 ✓）—— X15~X16 ✓。
///
/// 内容没变版本就不变 ✓ —— 顺序不同也算没变 ✓。
pub fn config_version(values: &BTreeMap<String, String>) -> String {
    let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
    for (key, value) in values {
        for byte in key
            .as_bytes()
            .iter()
            .chain(std::iter::once(&0u8))
            .chain(value.as_bytes().iter())
            .chain(std::iter::once(&0u8))
        {
            digest ^= u64::from(*byte);
            digest = digest.wrapping_mul(0x1000_0000_01b3);
        }
    }
    format!("{:016x}", digest)
}

struct Subscription {
    keys: Option<Vec<String>>,
    callback: Box<dyn Fn(ConfigEvent) + Send + Sync>,
}

/// 配置中心客户端 ✓（X01~X20 ✓）。
pub struct ConfigClient {
    source: Option<Arc<dyn ConfigSource>>,
    defaults: BTreeMap<String, String>,
    inner: Mutex<ClientState>,
}

struct ClientState {
    remote: BTreeMap<String, String>,
    overrides: BTreeMap<String, String>,
    subscriptions: Vec<Subscription>,
    error: Option<String>,
}

impl ConfigClient {
    /// 新建配置客户端 ✓。
    ///
    /// 参数
    /// - `source`：配置源 ✓（None 时只有默认值可用 ✓）
    /// - `defaults`：启动默认值 ✓（配置中心不可用时的兜底 ✓）
    pub fn new(source: Option<Arc<dyn ConfigSource>>, defaults: BTreeMap<String, String>) -> Self {
        ConfigClient {
            source,
            defaults,
            inner: Mutex::new(ClientState {
                remote: BTreeMap::new(),
                overrides: BTreeMap::new(),
                subscriptions: Vec::new(),
                error: None,
            }),
        }
    }

    /// 取一个配置项 ✓（只读内存 ✓ —— 不打网络 ✓）。
    pub fn get(&self, key: &str) -> Option<String> {
        let state = self.lock();
        if let Some(value) = state.overrides.get(key) {
            return Some(value.clone());
        }
        if let Some(value) = state.remote.get(key) {
            return Some(value.clone());
        }
        self.defaults.get(key).cloned()
    }

    /// 取配置项 ✓（没有就用给定默认值 ✓ —— 不会返回 None ✓）。
    pub fn get_or_default(&self, key: &str, fallback: &str) -> String {
        self.get(key).unwrap_or_else(|| fallback.to_string())
    }

    /// 取整型配置 ✓（解析失败回落默认值 ✓）。
    pub fn get_int(&self, key: &str, fallback: i64) -> i64 {
        match self.get(key) {
            Some(raw) => raw.trim().parse::<i64>().unwrap_or(fallback),
            None => fallback,
        }
    }

    /// 取布尔配置 ✓（解析失败回落默认值 ✓）。
    pub fn get_bool(&self, key: &str, fallback: bool) -> bool {
        match self.get(key) {
            Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => true,
                "false" | "0" | "no" | "off" => false,
                _ => fallback,
            },
            None => fallback,
        }
    }

    /// 返回当前生效的**全部**配置 ✓（按优先级合并 ✓ —— 返回拷贝 ✓）。
    pub fn all(&self) -> BTreeMap<String, String> {
        let state = self.lock();
        let mut merged = self.defaults.clone();
        merged.extend(state.remote.iter().map(|(k, v)| (k.clone(), v.clone())));
        merged.extend(
            state
                .overrides
                .iter()
                .map(|(k, v)| (k.clone(), v.clone())),
        );
        merged
    }

    /// 返回全部配置键 ✓（排序过 ✓ —— `BTreeMap` 自带 ✓）。
    pub fn keys(&self) -> Vec<String> {
        self.all().keys().cloned().collect()
    }

    /// 设本地强制覆盖 ✓（优先级最高 ✓ —— 灰度 / 本地调试用 ✓）。
    ///
    /// 只影响**本进程** ✓ —— 不写回远端 ✓（写回远端 = 一个人调试把全站改了 ✓）。
    pub fn override_key(&self, key: &str, value: &str) {
        self.override_key_with_notify(key, value, true)
    }

    /// 设本地强制覆盖 ✓（可静默 ✓）。
    pub fn override_key_with_notify(&self, key: &str, value: &str, notify: bool) {
        let event = {
            let mut state = self.lock();
            let old = state.overrides.get(key).cloned();
            state.overrides.insert(key.to_string(), value.to_string());
            if !notify {
                None
            } else {
                Some(match old {
                    Some(old_value) => ConfigEvent {
                        event_type: ConfigEventType::Updated,
                        key: key.to_string(),
                        value: value.to_string(),
                        old_value,
                    },
                    None => ConfigEvent {
                        event_type: ConfigEventType::Added,
                        key: key.to_string(),
                        value: value.to_string(),
                        old_value: String::new(),
                    },
                })
            }
        };
        if let Some(event) = event {
            self.notify(event);
        }
    }

    /// 清掉本地覆盖 ✓（回落远端值 ✓）。
    pub fn clear_override(&self, key: &str) {
        self.lock().overrides.remove(key);
    }

    /// 订阅配置变更 ✓（X08 ✓ —— 热更新 ✓）。
    ///
    /// 参数
    /// - `keys`：关心的键（None = 全部 ✓）
    /// - `callback`：变更回调 ✓
    pub fn watch<F>(&self, keys: Option<Vec<String>>, callback: F)
    where
        F: Fn(ConfigEvent) + Send + Sync + 'static,
    {
        let mut state = self.lock();
        state.subscriptions.push(Subscription {
            keys,
            callback: Box::new(callback),
        });
    }

    /// 立即拉一次 ✓（拉到就换快照 + 发通知 ✓）。
    ///
    /// # Errors
    /// 拉取失败时返回错误 ✓（**上一份快照保留** ✓ —— 不清空 ✓）。
    pub fn refresh(&self) -> Result<(), String> {
        let source = match &self.source {
            Some(source) => Arc::clone(source),
            None => return Ok(()),
        };
        match source.fetch() {
            Ok(snapshot) => {
                self.lock().error = None;
                self.apply(snapshot);
                Ok(())
            }
            Err(error) => {
                let message = format!("拉取配置失败（{}）：{}", source.name(), error);
                self.lock().error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// 用一份新快照替换当前快照 ✓ 并发出变更通知 ✓（X17 ✓）。
    ///
    /// 用于**推送式**配置源 ✓ —— 配置中心推过来就直接喂进来 ✓。
    pub fn apply(&self, snapshot: BTreeMap<String, String>) {
        let events = {
            let mut state = self.lock();
            let previous = std::mem::replace(&mut state.remote, snapshot);
            diff(&previous, &state.remote)
        };
        for event in events {
            self.notify(event);
        }
    }

    /// 最近一次拉取错误 ✓（没有则 None ✓）。
    pub fn error(&self) -> Option<String> {
        self.lock().error.clone()
    }

    /// 发变更通知 ✓（按订阅过滤 ✓ —— 回调 panic 不影响其它订阅 ✓ X09 ✓）。
    fn notify(&self, event: ConfigEvent) {
        let state = self.lock();
        for subscription in state.subscriptions.iter() {
            let matched = match &subscription.keys {
                None => true,
                Some(keys) => keys.iter().any(|key| key == &event.key),
            };
            if !matched {
                continue;
            }
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (subscription.callback)(event.clone());
            }));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ClientState> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// 比对两份快照 ✓ 产出变更事件 ✓（**只报真变了** ✓ X07 ✓）。
///
/// 顺序按键名排 ✓ —— 行为可预期 ✓（X10 ✓）。
fn diff(
    previous: &BTreeMap<String, String>,
    fresh: &BTreeMap<String, String>,
) -> Vec<ConfigEvent> {
    let mut events = Vec::new();
    let mut keys: Vec<&String> = previous.keys().chain(fresh.keys()).collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let old_value = previous.get(key);
        let new_value = fresh.get(key);
        match (old_value, new_value) {
            (None, Some(new_value)) => events.push(ConfigEvent {
                event_type: ConfigEventType::Added,
                key: key.clone(),
                value: new_value.clone(),
                old_value: String::new(),
            }),
            (Some(old_value), None) => events.push(ConfigEvent {
                event_type: ConfigEventType::Removed,
                key: key.clone(),
                value: String::new(),
                old_value: old_value.clone(),
            }),
            (Some(old_value), Some(new_value)) if old_value != new_value => events.push(ConfigEvent {
                event_type: ConfigEventType::Updated,
                key: key.clone(),
                value: new_value.clone(),
                old_value: old_value.clone(),
            }),
            _ => {}
        }
    }
    events
}

/// 默认值与远端快照合并用的辅助 ✓（测试与调试用 ✓）。
pub fn merge_defaults(
    defaults: &BTreeMap<String, String>,
    remote: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut merged = defaults.clone();
    merged.extend(remote.iter().map(|(k, v)| (k.clone(), v.clone())));
    merged
}

/// 键集合工具 ✓（订阅过滤用 ✓）。
pub fn key_set(keys: &[&str]) -> HashMap<String, bool> {
    keys.iter().map(|key| (key.to_string(), true)).collect()
}
