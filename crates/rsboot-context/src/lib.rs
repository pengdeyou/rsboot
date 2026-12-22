//! **请求上下文**的跨语言统一抽象 ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/CONTEXT-BEHAVIOR.md`（E01~E20 ✓）。
//!
//! 设计要点 ✓：
//!   - 上下文是**显式对象** ✓ —— 不依赖隐式线程本地 ✓（Rust 无 thread-local ✓）
//!   - 跨线程传递靠**快照** ✓ —— 捕获 → 恢复 → 结束后还原 ✓
//!   - 核心**零第三方依赖** ✓（仅官方随机源 ✓）

use std::collections::BTreeMap;

/// **统一结果码** ✓（E18 ✓ —— 字符串值跨语言完全一致 ✓）。
pub type Code = &'static str;

/// 成功 ✓。
pub const CODE_OK: Code = "OK";
/// 键为空 / 全空白 ✓。
pub const CODE_INVALID_KEY: Code = "INVALID_KEY";
/// 键超长 ✓。
pub const CODE_KEY_TOO_LONG: Code = "KEY_TOO_LONG";
/// 内部错误 ✓。
pub const CODE_INTERNAL: Code = "INTERNAL";

/// 键长度上限 ✓ —— **按字节数** ✓。
pub const MAX_KEY_LENGTH: usize = 64;
/// 值长度上限 ✓ —— **超限截断** ✓（不报错 ✓）。
pub const MAX_VALUE_LENGTH: usize = 4096;
/// 敏感值的渲染占位 ✓（E19 ✓）。
pub const MASK_PLACEHOLDER: &str = "***";
/// 渲染分隔符 ✓（E20 ✓）。
pub const RENDER_SEPARATOR: &str = ", ";
/// 渲染赋值符 ✓（E20 ✓）。
pub const RENDER_ASSIGN: &str = "=";

/// 请求 ID 的专用键 ✓（E04 ✓）。
pub const REQUEST_ID_KEY: &str = "request_id";
/// 账户 ID 的专用键 ✓（E05 ✓）。
pub const ACCOUNT_ID_KEY: &str = "account_id";
/// 租户 ID 的专用键 ✓（E05 ✓）。
pub const TENANT_ID_KEY: &str = "tenant_id";

/// **敏感键集合** ✓（E19 ✓ —— 判定**不区分大小写** ✓）。
pub const SENSITIVE_KEYS: [&str; 8] = [
    "password",
    "passwd",
    "pwd",
    "secret",
    "token",
    "apikey",
    "api_key",
    "authorization",
];

/// 判**键是否敏感** ✓（E19 ✓ —— **不区分大小写** ✓）。
pub fn is_sensitive_key(key: &str) -> bool {
    let lower = key.trim().to_lowercase();
    SENSITIVE_KEYS.contains(&lower.as_str())
}

/// 规范化**键** ✓（E02 ✓）。
pub fn normalize_key(key: &str) -> (String, Code) {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return (String::new(), CODE_INVALID_KEY);
    }
    if trimmed.len() > MAX_KEY_LENGTH {
        return (String::new(), CODE_KEY_TOO_LONG);
    }
    (trimmed.to_string(), CODE_OK)
}

/// 规范化**值** ✓（E03 ✓ —— **超限截断** ✓ 不报错 ✓）。
pub fn normalize_value(value: &str) -> String {
    if value.len() <= MAX_VALUE_LENGTH {
        return value.to_string();
    }
    // **末尾回退到 UTF-8 字符边界** ✓ —— 不切出半个字符 ✓（E03 ✓）
    let mut end = MAX_VALUE_LENGTH;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_string()
}

/// 解析十进制整数 ✓（E08 ✓ —— **失败返回 None** ✓ 不抛 ✓）。
pub fn parse_int_strict(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let body = trimmed.strip_prefix('+').unwrap_or(trimmed);
    let digits = body.strip_prefix('-').unwrap_or(body);
    if digits.is_empty() {
        return None;
    }
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    body.parse::<i64>().ok()
}

/// 解析布尔 ✓（E08 ✓ —— 仅 `true` / `false`（**忽略大小写** ✓）✓ 其余**一律失败** ✓）。
pub fn parse_bool_strict(raw: &str) -> Option<bool> {
    match raw.trim().to_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// **子作用域** ✓（E16 ✓ —— 继承父键 ✓ —— 写入**不影响父** ✓）。
#[derive(Debug, Clone, Default)]
pub struct Scope {
    data: BTreeMap<String, String>,
}

impl Scope {
    /// 用快照构造 ✓。
    pub fn new(snapshot: &[(String, String)]) -> Self {
        let mut data = BTreeMap::new();
        for (key, value) in snapshot {
            data.insert(key.clone(), value.clone());
        }
        Scope { data }
    }

    /// 取值 ✓（E06 ✓ —— 不存在返回空串 ✓）。
    pub fn get(&self, key: &str) -> String {
        let (normalized, code) = normalize_key(key);
        if code != CODE_OK {
            return String::new();
        }
        self.data.get(&normalized).cloned().unwrap_or_default()
    }

    /// 写入 ✓（E09 ✓ —— 覆盖 ✓）。
    pub fn set(&mut self, key: &str, value: &str) -> Code {
        let (normalized, code) = normalize_key(key);
        if code != CODE_OK {
            return code;
        }
        self.data.insert(normalized, normalize_value(value));
        CODE_OK
    }

    /// 渲染 ✓（E20 ✓ —— 键**字典序** ✓ —— 敏感键打码 ✓）。
    pub fn render(&self) -> String {
        render_map(&self.data)
    }
}

/// 渲染**有序键值对列表** ✓（E20 ✓）。
fn render_map(data: &BTreeMap<String, String>) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(data.len());
    for (key, value) in data {
        let shown = if is_sensitive_key(key) {
            MASK_PLACEHOLDER.to_string()
        } else {
            value.clone()
        };
        parts.push(format!("{}{}{}", key, RENDER_ASSIGN, shown));
    }
    parts.join(RENDER_SEPARATOR)
}

/// **上下文容器** ✓（E01 ✓ —— 键值对 ✓ 后写覆盖先写 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Context {
    data: BTreeMap<String, String>,
}

impl Context {
    /// 造**空上下文** ✓。
    pub fn new() -> Self {
        Context {
            data: BTreeMap::new(),
        }
    }

    /// 写一个键 ✓（E09 ✓ —— 覆盖 ✓）。
    pub fn set(&mut self, key: &str, value: &str) -> Code {
        let (normalized, code) = normalize_key(key);
        if code != CODE_OK {
            return code;
        }
        self.data.insert(normalized, normalize_value(value));
        CODE_OK
    }

    /// 取值 ✓（E06 ✓ —— **不存在返回空串** ✓ 不报错 ✓）。
    pub fn get(&self, key: &str) -> String {
        let (normalized, code) = normalize_key(key);
        if code != CODE_OK {
            return String::new();
        }
        self.data.get(&normalized).cloned().unwrap_or_default()
    }

    /// 取值（带默认值）✓（E07 ✓）。
    pub fn get_or(&self, key: &str, fallback: &str) -> String {
        let (normalized, code) = normalize_key(key);
        if code != CODE_OK {
            return fallback.to_string();
        }
        self.data
            .get(&normalized)
            .cloned()
            .unwrap_or_else(|| fallback.to_string())
    }

    /// 取值并转 int ✓（E08 ✓ —— **转换失败返回默认值** ✓ 不抛错 ✓）。
    pub fn get_int(&self, key: &str, fallback: i64) -> i64 {
        let (normalized, code) = normalize_key(key);
        if code != CODE_OK {
            return fallback;
        }
        match self.data.get(&normalized) {
            Some(raw) => parse_int_strict(raw).unwrap_or(fallback),
            None => fallback,
        }
    }

    /// 取值并转 bool ✓（E08 ✓）。
    pub fn get_bool(&self, key: &str, fallback: bool) -> bool {
        let (normalized, code) = normalize_key(key);
        if code != CODE_OK {
            return fallback;
        }
        match self.data.get(&normalized) {
            Some(raw) => parse_bool_strict(raw).unwrap_or(fallback),
            None => fallback,
        }
    }

    /// 删除一个键 ✓（E10 ✓ —— **幂等** ✓）。
    pub fn remove(&mut self, key: &str) -> Code {
        let (normalized, code) = normalize_key(key);
        if code != CODE_OK {
            return code;
        }
        self.data.remove(&normalized);
        CODE_OK
    }

    /// 清空**全部**键 ✓（E11 ✓）。
    pub fn clear(&mut self) -> Code {
        self.data.clear();
        CODE_OK
    }

    /// 取**不可变快照** ✓（E12 ✓）。
    pub fn snapshot(&self) -> Vec<(String, String)> {
        self.data
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }

    /// 恢复快照 ✓（E13 ✓ —— **整体覆盖** ✓）。
    pub fn restore(&mut self, snapshot: &[(String, String)]) -> Code {
        self.data.clear();
        for (key, value) in snapshot {
            self.data.insert(key.clone(), value.clone());
        }
        CODE_OK
    }

    /// 取**请求 ID** ✓（E04 ✓ —— 未设置时**自动生成** ✓）。
    pub fn request_id(&mut self) -> String {
        if let Some(value) = self.data.get(REQUEST_ID_KEY) {
            return value.clone();
        }
        let generated = new_request_id();
        self.data.insert(REQUEST_ID_KEY.to_string(), generated.clone());
        generated
    }

    /// 显式设置**请求 ID** ✓（E04 ✓ —— **原样保留** ✓）。
    pub fn set_request_id(&mut self, request_id: &str) -> Code {
        self.set(REQUEST_ID_KEY, request_id)
    }

    /// 取**账户 ID** ✓（E05 ✓）。
    pub fn account_id(&self) -> String {
        self.get(ACCOUNT_ID_KEY)
    }

    /// 取**租户 ID** ✓（E05 ✓）。
    pub fn tenant_id(&self) -> String {
        self.get(TENANT_ID_KEY)
    }

    /// 渲染**有序键值对列表** ✓（E20 ✓ —— 键**字典序** ✓）。
    pub fn render(&self) -> String {
        render_map(&self.data)
    }

    /// 开一个**子作用域** ✓（E16 ✓ —— 继承父键 ✓ —— 写入不影响父 ✓）。
    pub fn scope(&self) -> Scope {
        Scope::new(&self.snapshot())
    }

    /// 包一个**任务** ✓（E14/E15 ✓）。
    ///
    /// 语义 ✓：
    ///   - 构造时**捕获快照** ✓（E14 ✓）
    ///   - 执行时**先恢复再执行** ✓（E14 ✓）
    ///   - 结束（**含 panic** ✓）**恢复为包装前的上下文** ✓（E15 ✓）
    pub fn wrap<F>(&self, body: F) -> Wrapper<F>
    where
        F: FnOnce(&mut Context),
    {
        Wrapper {
            captured: self.snapshot(),
            body,
        }
    }
}

/// **跨线程包装器** ✓（E14/E15 ✓ —— **不借用上下文** ✓ 便于并发传递 ✓）。
pub struct Wrapper<F> {
    captured: Vec<(String, String)>,
    body: F,
}

impl<F> Wrapper<F>
where
    F: FnOnce(&mut Context),
{
    /// 执行 ✓（E14/E15 ✓）。
    pub fn run(self, ctx: &mut Context) {
        let captured = self.captured;
        let before = ctx.snapshot();
        ctx.restore(&captured);
        let body = self.body;
        // **panic 也要清理** ✓（E15 ✓）—— 用 catch_unwind ✓ 再上抛 ✓
        // 注 ✓：`&mut *ctx` 是**重借用** ✓ —— 不 move 上下文本身 ✓（清理后还要用 ✓）
        let result = {
            let ctx_ref: &mut Context = &mut *ctx;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || body(ctx_ref)))
        };
        ctx.restore(&before);
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
    }
}

/// 生成 **32 位小写十六进制** 的请求 ID ✓（E04 ✓）。
fn new_request_id() -> String {
    let mut buffer = [0u8; 16];
    getrandom::getrandom(&mut buffer).expect("取随机字节失败");
    let mut out = String::with_capacity(32);
    for byte in buffer.iter() {
        out.push_str(&format!("{:02x}", byte));
    }
    out
}
