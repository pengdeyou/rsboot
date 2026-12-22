//! 跨语言缓存的**统一抽象** ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/CACHE-BEHAVIOR.md`（C01~C20 ✓）。
//!
//! 设计意图 ✓：**缓存语义是五语言里最容易各写各的地方** ✓ ——
//! 缓存名规范 ✓ 租户前缀 ✓ 键组装 ✓ TTL ✓ get-or-load ✓ 统计 ✓ 全部跨语言统一 ✓。

use std::collections::HashMap;

/// 默认缓存名 ✓（C02 ✓ —— 与 `kernel-cache` 的 `j:biz` 一致 ✓）。
pub const DEFAULT_CACHE_NAME: &str = "j:biz";
/// 缓存名最长长度 ✓（C02 ✓）。
pub const MAX_CACHE_NAME_LENGTH: usize = 128;
/// 完整键最长长度 ✓（C04 ✓）。
pub const MAX_KEY_LENGTH: usize = 512;
/// 最长有效期（秒 ✓）✓（C05 ✓ —— 30 天 ✓）。
pub const MAX_TTL: i64 = 2592000;

/// **统一错误码集合** ✓（C15 ✓ —— 跨语言完全同名 ✓）。
pub const CODES: [&str; 7] = [
    "OK",
    "INVALID_CACHE_NAME",
    "INVALID_KEY",
    "INVALID_TTL",
    "LOADER_FAILED",
    "SERIALIZE_FAILED",
    "UNAVAILABLE",
];

/// 统一码常量 ✓。
pub const CODE_OK: &str = "OK";
/// 缓存名非法 ✓（C02/C15 ✓）。
pub const CODE_INVALID_CACHE_NAME: &str = "INVALID_CACHE_NAME";
/// 键非法 ✓（C04/C15 ✓）。
pub const CODE_INVALID_KEY: &str = "INVALID_KEY";
/// 加载器失败 ✓（C07/C15 ✓）。
pub const CODE_LOADER_FAILED: &str = "LOADER_FAILED";
/// 序列化失败 ✓（C12/C15 ✓）。
pub const CODE_SERIALIZE_FAILED: &str = "SERIALIZE_FAILED";

/// 校验**缓存名** ✓（C02 ✓）。
///
/// 规则 ✓：非空 ✓ —— **必须含冒号** ✓ —— 允许 `[A-Za-z0-9_:.-]` ✓ ——
/// **不允许空格** ✓ —— 长度 ≤ 128 ✓ —— 大小写**敏感** ✓。
pub fn validate_cache_name(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_CACHE_NAME_LENGTH {
        return false;
    }
    if !name.contains(':') {
        return false;
    }
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':' || c == '.' || c == '-')
}

/// 造**租户模式下的缓存名** ✓（C03 ✓ —— 与 `kernel-cache` 的 `formatCacheName` 一致 ✓）。
pub fn format_cache_name(name: &str, tenant_id: &str) -> String {
    if tenant_id.is_empty() {
        return name.to_string();
    }
    format!("{tenant_id}:{name}")
}

/// 造**完整键** ✓（C04 ✓）。
///
/// 参数
///   - `prefix`：键前缀 ✓（**为空则不加前导冒号** ✓）
///   - `key`：键 ✓（**首尾空白裁掉** ✓ —— **为空非法** ✓）
///
/// 返回
///   - `String`：完整键 ✓ —— 非法返回**空串** ✓
pub fn build_key(prefix: &str, key: &str) -> String {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let full = if prefix.is_empty() {
        trimmed.to_string()
    } else {
        format!("{prefix}:{trimmed}")
    };
    if full.len() > MAX_KEY_LENGTH {
        return String::new();
    }
    full
}

/// 归一化**有效期** ✓（C05 ✓）。
///
/// 规则 ✓：TTL **≤ 0** → **永不过期**（返回 0 ✓）—— 不是报错 ✓ ——
/// **超上限** → **截断**到上限 ✓ —— 不是报错 ✓。
pub fn truncate_ttl(ttl: i64) -> i64 {
    if ttl <= 0 {
        return 0;
    }
    if ttl > MAX_TTL {
        return MAX_TTL;
    }
    ttl
}

/// 判断条目**是否过期** ✓（C05 ✓）。
pub fn expired(expires_at: i64, now_unix: i64) -> bool {
    if expires_at == 0 {
        return false;
    }
    now_unix >= expires_at
}

/// **缓存条目** ✓（C05/C06 ✓）。
#[derive(Debug, Clone)]
pub struct Entry {
    /// 值 ✓ —— **可为 None** ✓（C08 ✓）。
    pub value: Option<String>,
    /// 存储形式 ✓。
    pub stored: Option<String>,
    /// 区分**值存在**与**值为 None** ✓（C08/C16 ✓）。
    pub has_value: bool,
    /// 过期时刻（秒 ✓）✓ —— 0 表示**永不过期** ✓。
    pub expires_at: i64,
}

/// **缓存统计** ✓（C14 ✓）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counters {
    /// 命中次数 ✓。
    pub hits: i64,
    /// 未命中次数 ✓。
    pub misses: i64,
    /// 当前条目数 ✓ —— 不是累计写入数 ✓（C14 ✓）。
    pub size: usize,
}

/// **统一取结果** ✓（C16 ✓）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Result {
    /// 统一码 ✓（C16 ✓ —— 成功时**必须是 `OK`** ✓）。
    pub code: &'static str,
    /// 是否命中 ✓（C16 ✓）。
    pub hit: bool,
    /// 值 ✓ —— 未命中为 **None** ✓（C16 ✓）。
    pub value: Option<String>,
}

impl Result {
    /// 造结果 ✓。
    pub fn of(code: &'static str, hit: bool, value: Option<String>) -> Self {
        Self { code, hit, value }
    }
}

/// **内存 provider** ✓（C01 ✓ —— **零依赖** ✓）。
#[derive(Debug, Default)]
pub struct Memory {
    entries: HashMap<String, HashMap<String, Entry>>,
    order: Vec<String>,
    hits: HashMap<String, i64>,
    misses: HashMap<String, i64>,
    disabled: HashMap<String, bool>,
    capacity: usize,
    now: i64,
    clock_set: bool,
}

impl Memory {
    /// 造 provider ✓。
    pub fn new() -> Self {
        Self::default()
    }

    /// 造 provider ✓（带容量上限 ✓ C13 ✓）。 */
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            ..Self::default()
        }
    }

    /// 注入**时钟** ✓ —— 测试用 ✓。
    pub fn set_clock(&mut self, now_unix: i64) {
        self.now = now_unix;
        self.clock_set = true;
    }

    /// 当前秒级时刻 ✓。
    fn current_time(&self) -> i64 {
        if self.clock_set {
            self.now
        } else {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0)
        }
    }

    /// 设置**禁用标记** ✓（C17 ✓ —— 按缓存生效 ✓）。
    pub fn set_disabled(&mut self, cache_name: &str, disabled: bool) {
        self.disabled.insert(cache_name.to_string(), disabled);
    }

    /// 取值 ✓（C06/C08/C16/C17 ✓）。
    pub fn get(&mut self, cache_name: &str, prefix: &str, key: &str) -> Result {
        if !validate_cache_name(cache_name) {
            return Result::of(CODE_INVALID_CACHE_NAME, false, None);
        }
        let full = build_key(prefix, key);
        if full.is_empty() {
            return Result::of(CODE_INVALID_KEY, false, None);
        }
        if self.disabled.get(cache_name).copied().unwrap_or(false) {
            // 禁用 → **统计不增长** ✓（C17 ✓）
            return Result::of(CODE_OK, false, None);
        }
        let entry = self
            .entries
            .get(cache_name)
            .and_then(|items| items.get(&full))
            .cloned();
        match entry {
            Some(entry) if !expired(entry.expires_at, self.current_time()) => {
                *self.hits.entry(cache_name.to_string()).or_insert(0) += 1;
                Result::of(CODE_OK, true, entry.value)
            }
            Some(_) => {
                // 过期 → **删除该键** ✓（C05 ✓）
                self.remove(cache_name, &full);
                *self.misses.entry(cache_name.to_string()).or_insert(0) += 1;
                Result::of(CODE_OK, false, None)
            }
            None => {
                *self.misses.entry(cache_name.to_string()).or_insert(0) += 1;
                Result::of(CODE_OK, false, None)
            }
        }
    }

    /// 移除条目 ✓。
    fn remove(&mut self, cache_name: &str, full: &str) {
        if let Some(items) = self.entries.get_mut(cache_name) {
            items.remove(full);
        }
        let marker = format!("{cache_name}|{full}");
        if let Some(index) = self.order.iter().position(|item| item == &marker) {
            self.order.remove(index);
        }
    }

    /// 写值 ✓（C05/C13/C17 ✓）。
    pub fn put(
        &mut self,
        cache_name: &str,
        prefix: &str,
        key: &str,
        value: Option<String>,
        ttl: i64,
    ) -> &'static str {
        if !validate_cache_name(cache_name) {
            return CODE_INVALID_CACHE_NAME;
        }
        let full = build_key(prefix, key);
        if full.is_empty() {
            return CODE_INVALID_KEY;
        }
        if self.disabled.get(cache_name).copied().unwrap_or(false) {
            // 禁用 → **不写入** ✓ —— 但**不报错** ✓（C17 ✓）
            return CODE_OK;
        }
        let normalized = truncate_ttl(ttl);
        let expires_at = if normalized > 0 {
            self.current_time() + normalized
        } else {
            0
        };
        let entry = Entry {
            value: value.clone(),
            stored: value,
            has_value: true,
            expires_at,
        };
        self.entries
            .entry(cache_name.to_string())
            .or_default()
            .insert(full.clone(), entry);
        let marker = format!("{cache_name}|{full}");
        if !self.order.contains(&marker) {
            self.order.push(marker);
        }
        self.evict_if_needed(cache_name);
        CODE_OK
    }

    /// 按**容量**淘汰 ✓（C13 ✓ —— 淘汰最旧的一条 ✓）。
    fn evict_if_needed(&mut self, cache_name: &str) {
        if self.capacity == 0 {
            return;
        }
        while self.entries.get(cache_name).map(|i| i.len()).unwrap_or(0) > self.capacity {
            let prefix = format!("{cache_name}|");
            let oldest = self
                .order
                .iter()
                .find(|item| item.starts_with(&prefix))
                .cloned();
            match oldest {
                Some(marker) => {
                    let full = marker[prefix.len()..].to_string();
                    self.remove(cache_name, &full);
                }
                None => return,
            }
        }
    }

    /// 删一个键 ✓（C09 ✓ —— **幂等** ✓ —— 不清统计 ✓）。
    pub fn evict(&mut self, cache_name: &str, prefix: &str, key: &str) -> &'static str {
        if !validate_cache_name(cache_name) {
            return CODE_INVALID_CACHE_NAME;
        }
        let full = build_key(prefix, key);
        if full.is_empty() {
            return CODE_INVALID_KEY;
        }
        if self.disabled.get(cache_name).copied().unwrap_or(false) {
            return CODE_OK;
        }
        self.remove(cache_name, &full);
        CODE_OK
    }

    /// 按**前缀**批量删 ✓（C11 ✓ —— **段边界** ✓ —— 不影响其它前缀 ✓）。
    pub fn evict_by_prefix(&mut self, cache_name: &str, prefix: &str) -> usize {
        if !validate_cache_name(cache_name) {
            return 0;
        }
        if self.disabled.get(cache_name).copied().unwrap_or(false) || prefix.is_empty() {
            return 0;
        }
        let marker = format!("{prefix}:");
        let mut removed = 0;
        if let Some(items) = self.entries.get(cache_name) {
            let keys: Vec<String> = items
                .keys()
                .filter(|full| full.starts_with(&marker))
                .cloned()
                .collect();
            for full in keys {
                self.remove(cache_name, &full);
                removed += 1;
            }
        }
        removed
    }

    /// 清整个缓存 ✓（C10 ✓ —— **幂等** ✓ —— 统计归零 ✓）。
    pub fn clear(&mut self, cache_name: &str) -> &'static str {
        if !validate_cache_name(cache_name) {
            return CODE_INVALID_CACHE_NAME;
        }
        self.entries.insert(cache_name.to_string(), HashMap::new());
        self.hits.insert(cache_name.to_string(), 0);
        self.misses.insert(cache_name.to_string(), 0);
        let prefix = format!("{cache_name}|");
        self.order.retain(|item| !item.starts_with(&prefix));
        CODE_OK
    }

    /// 取统计 ✓（C14 ✓）。
    pub fn stats(&self, cache_name: &str) -> Counters {
        Counters {
            hits: self.hits.get(cache_name).copied().unwrap_or(0),
            misses: self.misses.get(cache_name).copied().unwrap_or(0),
            size: self.entries.get(cache_name).map(|i| i.len()).unwrap_or(0),
        }
    }

    /// 取值，**未命中则加载**并写回 ✓（C07 ✓）。
    ///
    /// 参数
    ///   - `loader`：加载器 ✓ —— 返回 `None` 表示**空值** ✓（C08 ✓）
    pub fn get_or_load(
        &mut self,
        cache_name: &str,
        prefix: &str,
        key: &str,
        loader: Option<&dyn Fn() -> std::result::Result<Option<String>, ()>>,
    ) -> Result {
        let result = self.get(cache_name, prefix, key);
        if result.code != CODE_OK {
            return result;
        }
        if result.hit {
            // 命中 → **不调用加载器** ✓（C07 ✓）
            return result;
        }
        let loader = match loader {
            Some(loader) => loader,
            None => return result,
        };
        let value = match loader() {
            Ok(value) => value,
            Err(_) => {
                // 加载器异常 → **不写回** ✓ —— 映射为 `LOADER_FAILED` ✓（C07/C15 ✓）
                return Result::of(CODE_LOADER_FAILED, false, None);
            }
        };
        // **空值也写回** ✓（C08 ✓ —— 防穿透 ✓）
        self.put(cache_name, prefix, key, value.clone(), 0);
        Result::of(CODE_OK, true, value)
    }
}
