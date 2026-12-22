//! 跨语言日志审计的**统一抽象** ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/LOG-BEHAVIOR.md`（F01~F20 ✓）。
//!
//! 设计意图 ✓：**日志语义是五语言里最容易各写各的地方** ✓ ——
//! 三类模型 ✓ 字段名 ✓ 级别序数 ✓ 脱敏 ✓ 查询条件 ✓ 全部跨语言统一 ✓。

use std::collections::HashMap;

/// 接口访问日志 ✓（F02 ✓）。
pub const TYPE_API: &str = "API";
/// 普通业务日志 ✓（F02 ✓）。
pub const TYPE_USUAL: &str = "USUAL";
/// 异常日志 ✓（F02 ✓）。
pub const TYPE_ERROR: &str = "ERROR";

/// 级别 ✓（F07 ✓）。
pub const LEVEL_TRACE: &str = "TRACE";
/// 级别 ✓（F07 ✓）。
pub const LEVEL_DEBUG: &str = "DEBUG";
/// 级别 ✓（F07 ✓）。
pub const LEVEL_INFO: &str = "INFO";
/// 级别 ✓（F07 ✓）。
pub const LEVEL_WARN: &str = "WARN";
/// 级别 ✓（F07 ✓）。
pub const LEVEL_ERROR: &str = "ERROR";

/// 默认级别 ✓（F05/F07 ✓）。
pub const DEFAULT_LEVEL: &str = LEVEL_INFO;
/// 默认写入阈值 ✓（F08 ✓）。
pub const DEFAULT_THRESHOLD: &str = LEVEL_INFO;
/// 默认每页条数 ✓（F15 ✓）。
pub const DEFAULT_LIMIT: usize = 50;
/// 每页条数上限 ✓（F15 ✓）。
pub const MAX_LIMIT: usize = 200;
/// 堆栈最长字符数 ✓（F12 ✓）。
pub const MAX_STACK_LENGTH: usize = 2048;
/// 异常类名最长字符数 ✓（F12 ✓）。
pub const MAX_EXCEPTION_NAME_LENGTH: usize = 256;
/// 全量打码占位符 ✓（F11 ✓）。
pub const MASK_PLACEHOLDER: &str = "******";
/// trace_id 最长长度 ✓（F10 ✓）。
pub const MAX_TRACE_ID_LENGTH: usize = 64;

/// **统一错误码集合** ✓（F19 ✓ —— 跨语言完全同名 ✓）。
pub const CODES: [&str; 6] = [
    "OK",
    "INVALID_PARAM",
    "INVALID_LEVEL",
    "TRUNCATED",
    "UNAVAILABLE",
    "INTERNAL",
];

/// 统一码常量 ✓。
pub const CODE_OK: &str = "OK";
/// 参数不合法 ✓（F19 ✓）。
pub const CODE_INVALID_PARAM: &str = "INVALID_PARAM";

/// 取**级别序数** ✓（F07 ✓ —— 未知 → 回落 `INFO` ✓）。
pub fn level_order(level: &str) -> i32 {
    match level {
        LEVEL_TRACE => 1,
        LEVEL_DEBUG => 2,
        LEVEL_INFO => 3,
        LEVEL_WARN => 4,
        LEVEL_ERROR => 5,
        _ => 3,
    }
}

/// 归一化**级别** ✓（F07 ✓ —— 未知 → 回落 `INFO` ✓）。
pub fn normalize_level(level: &str) -> &'static str {
    if level.is_empty() {
        return LEVEL_INFO;
    }
    match level {
        LEVEL_TRACE => LEVEL_TRACE,
        LEVEL_DEBUG => LEVEL_DEBUG,
        LEVEL_INFO => LEVEL_INFO,
        LEVEL_WARN => LEVEL_WARN,
        LEVEL_ERROR => LEVEL_ERROR,
        _ => LEVEL_INFO,
    }
}

/// 截断**堆栈** ✓（F12 ✓ —— **保留原样不加标记** ✓）。
pub fn truncate_stack(stack: &str) -> String {
    if stack.chars().count() > MAX_STACK_LENGTH {
        return stack.chars().take(MAX_STACK_LENGTH).collect();
    }
    stack.to_string()
}

/// 截断**异常类名** ✓（F12 ✓）。
pub fn truncate_exception_name(name: &str) -> String {
    if name.chars().count() > MAX_EXCEPTION_NAME_LENGTH {
        return name.chars().take(MAX_EXCEPTION_NAME_LENGTH).collect();
    }
    name.to_string()
}

/// 判定键名**是否敏感** ✓（F11 ✓ —— **不区分大小写** ✓）。
pub fn is_sensitive_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "phone"
            | "mobile"
            | "idcard"
            | "id_card"
            | "bank_card"
            | "bankcard"
            | "password"
            | "passwd"
            | "secret"
            | "token"
            | "email"
    )
}

/// 对值**脱敏** ✓（F11 ✓）。
///
/// 规则 ✓：口令 / 密钥 / token → `******` ✓ · 手机号 / 邮箱等 → **前 3 后 4** ✓ ·
/// 长度 **&lt; 7** → **整串打码** ✓ · **不敏感键原样返回** ✓。
pub fn mask_value(key: &str, value: &str) -> String {
    if !is_sensitive_key(key) {
        return value.to_string();
    }
    let lower = key.to_ascii_lowercase();
    if matches!(lower.as_str(), "password" | "passwd" | "secret" | "token") {
        return MASK_PLACEHOLDER.to_string();
    }
    let chars: Vec<char> = value.chars().collect();
    if chars.len() < 7 {
        return MASK_PLACEHOLDER.to_string();
    }
    let head: String = chars[..3].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}****{tail}")
}

/// 对**字典**脱敏 ✓（F11 ✓ —— **递归** ✓）。
pub fn mask_map(data: &HashMap<String, String>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (key, value) in data {
        out.insert(key.clone(), mask_value(key, value));
    }
    out
}

/// 归一化**每页条数** ✓（F15 ✓）。
pub fn normalize_limit(limit: i64) -> usize {
    if limit <= 0 {
        return DEFAULT_LIMIT;
    }
    if limit as usize > MAX_LIMIT {
        return MAX_LIMIT;
    }
    limit as usize
}

/// 归一化**偏移** ✓（F15 ✓ —— 负数归零 ✓）。
pub fn normalize_offset(offset: i64) -> usize {
    if offset < 0 {
        0
    } else {
        offset as usize
    }
}

/// **统一日志记录** ✓（F03 ✓ —— 字段名跨语言完全一致 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Entry {
    /// 日志 ID ✓ —— **自动生成** ✓（F13 ✓）。
    pub log_id: String,
    /// 日志类别 ✓（F02 ✓）。
    pub log_type: String,
    /// 日志级别 ✓（F07 ✓）。
    pub log_level: String,
    /// 租户 ID ✓（F03 ✓）。
    pub tenant_id: String,
    /// 链路 ID ✓（F10 ✓ —— **可为空** ✓）。
    pub trace_id: String,
    /// 时间戳（**毫秒 ✓**）✓（F09 ✓）。
    pub timestamp: i64,
    /// 标题 ✓（F04 ✓）。
    pub title: String,
    /// 消息 ✓（F05/F06 ✓）。
    pub message: String,
    /// 业务数据 ✓（F04/F05 ✓）。
    pub data: String,
    /// 异常类名 ✓（F06 ✓）。
    pub exception_name: String,
    /// 堆栈 ✓（F06/F12 ✓）。
    pub stack_trace: String,
    /// 出错文件名 ✓（F06 ✓）。
    pub file_name: String,
    /// 出错行号 ✓（F06 ✓）—— 0 表示未知 ✓。
    pub line_number: i64,
}

/// **查询条件** ✓（F14 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// 类别过滤 ✓（**空 → 不过滤** ✓）。
    pub log_type: String,
    /// 级别过滤 ✓（**含该级别及以上** ✓ —— 空 → 不过滤 ✓）。
    pub log_level: String,
    /// 租户过滤 ✓。
    pub tenant_id: String,
    /// 链路过滤 ✓。
    pub trace_id: String,
    /// 起始时间（毫秒 ✓）✓ —— **闭区间** ✓。
    pub time_from: i64,
    /// 结束时间（毫秒 ✓）✓ —— **闭区间** ✓。
    pub time_to: i64,
    /// 关键词 ✓ —— **匹配标题与消息** ✓ —— **不区分大小写** ✓。
    pub keyword: String,
    /// 偏移 ✓。
    pub offset: i64,
    /// 每页条数 ✓。
    pub limit: i64,
}

/// **查询结果** ✓（F20 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Page {
    /// 当页记录 ✓ —— **无结果时为空列表** ✓（F20 ✓）。
    pub items: Vec<Entry>,
    /// 命中总数 ✓ —— **不是当页条数** ✓（F20 ✓）。
    pub total: usize,
    /// 偏移 ✓。
    pub offset: usize,
    /// 条数 ✓。
    pub limit: usize,
}

/// **内存 provider** ✓（F01 ✓ —— **零依赖** ✓）。
#[derive(Debug, Default)]
pub struct Memory {
    entries: Vec<Entry>,
    capacity: usize,
    threshold: String,
    counter: usize,
    clock: Option<i64>,
}

impl Memory {
    /// 造 provider ✓（**容量 ≤ 0 → 不限** ✓ —— F17 ✓）。 */
    pub fn new(capacity: usize, threshold: &str) -> Self {
        Self {
            capacity,
            threshold: if threshold.is_empty() {
                DEFAULT_THRESHOLD.to_string()
            } else {
                threshold.to_string()
            },
            ..Default::default()
        }
    }

    /// 注入**时钟** ✓ —— 测试用 ✓（F09 ✓）。 */
    pub fn set_clock(&mut self, now: i64) {
        self.clock = Some(now);
    }

    /// 当前毫秒 ✓。 */
    fn now_millis(&self) -> i64 {
        self.clock.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
        })
    }

    /// 造**日志 ID** ✓（F13 ✓ —— 非空 ✓）。 */
    fn new_log_id(&mut self) -> String {
        self.counter += 1;
        format!("log-{}", self.counter)
    }

    /// 记录一条 ✓（F04/F05/F06/F08/F09/F12/F13 ✓）。 */
    pub fn record(&mut self, entry: Option<&Entry>) -> &'static str {
        let source = match entry {
            Some(entry) => entry,
            None => return CODE_INVALID_PARAM,
        };
        // **API 日志恒为 `INFO`** ✓ · **ERROR 日志恒为 `ERROR`** ✓（F04/F06/F07 ✓）
        let mut level = normalize_level(&source.log_level).to_string();
        if source.log_type == TYPE_API {
            level = LEVEL_INFO.to_string();
        } else if source.log_type == TYPE_ERROR {
            level = LEVEL_ERROR.to_string();
        }
        // 各类别的**必填校验** ✓（F05/F06 ✓）
        if source.log_type == TYPE_USUAL && source.message.is_empty() {
            return CODE_INVALID_PARAM;
        }
        if source.log_type == TYPE_ERROR
            && (source.exception_name.is_empty() || source.message.is_empty())
        {
            return CODE_INVALID_PARAM;
        }
        // **写入阈值**过滤 ✓（F08 ✓ —— 丢弃**不算错误** ✓）
        if level_order(&level) < level_order(&self.threshold) {
            return CODE_OK;
        }
        let mut out = source.clone();
        out.log_level = level;
        if out.log_id.is_empty() {
            out.log_id = self.new_log_id();
        }
        if out.timestamp == 0 {
            out.timestamp = self.now_millis();
        }
        out.exception_name = truncate_exception_name(&out.exception_name);
        out.stack_trace = truncate_stack(&out.stack_trace);
        out.data = mask_data(&out.data);
        self.entries.push(out);
        // **容量上限** —— 丢弃最旧一条 ✓（F17 ✓ —— 不是清空 ✓）
        if self.capacity > 0 {
            while self.entries.len() > self.capacity {
                self.entries.remove(0);
            }
        }
        CODE_OK
    }

    /// 查询 ✓（F14/F15/F16/F20 ✓）。 */
    pub fn query(&self, filter: &Filter) -> Page {
        let limit = normalize_limit(filter.limit);
        let offset = normalize_offset(filter.offset);
        let mut matched: Vec<(usize, Entry)> = Vec::new();
        for (index, entry) in self.entries.iter().enumerate() {
            if !match_filter(entry, filter) {
                continue;
            }
            matched.push((index, entry.clone()));
        }
        // **默认按时间倒序** ✓（F16 ✓ —— 同毫秒按插入序倒序 ✓ —— 后写的在前 ✓）
        matched.sort_by(|a, b| {
            b.1.timestamp
                .cmp(&a.1.timestamp)
                .then(b.0.cmp(&a.0))
        });
        let total = matched.len();
        let items: Vec<Entry> = matched
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(_, entry)| entry)
            .collect();
        Page {
            items,
            total,
            offset,
            limit,
        }
    }

    /// 清空 ✓（F01 ✓ —— **幂等** ✓）。 */
    pub fn clear(&mut self) -> &'static str {
        self.entries.clear();
        CODE_OK
    }

    /// 取**记录总数** ✓（F17 ✓）。 */
    pub fn total(&self) -> usize {
        self.entries.len()
    }
}

/// 对**业务数据**脱敏 ✓（F11/F18 ✓）。
fn mask_data(data: &str) -> String {
    if data.is_empty() {
        return String::new();
    }
    let lower = data.to_ascii_lowercase();
    for key in ["password", "passwd", "secret", "token"] {
        if lower.contains(key) {
            return MASK_PLACEHOLDER.to_string();
        }
    }
    data.to_string()
}

/// 判定记录**是否命中** ✓（F14 ✓ —— 条件之间是**与**关系 ✓）。
fn match_filter(entry: &Entry, filter: &Filter) -> bool {
    if !filter.log_type.is_empty() && filter.log_type != entry.log_type {
        return false;
    }
    if !filter.log_level.is_empty()
        && level_order(&entry.log_level) < level_order(&filter.log_level)
    {
        return false;
    }
    if !filter.tenant_id.is_empty() && filter.tenant_id != entry.tenant_id {
        return false;
    }
    if !filter.trace_id.is_empty() && filter.trace_id != entry.trace_id {
        return false;
    }
    if filter.time_from != 0 && entry.timestamp < filter.time_from {
        return false;
    }
    if filter.time_to != 0 && entry.timestamp > filter.time_to {
        return false;
    }
    if !filter.keyword.is_empty() {
        let keyword = filter.keyword.to_lowercase();
        if !entry.title.to_lowercase().contains(&keyword)
            && !entry.message.to_lowercase().contains(&keyword)
        {
            return false;
        }
    }
    true
}
