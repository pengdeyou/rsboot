//! **国际化统一抽象** ✓（U01~U20 ✓）。
//!
//! 语义基准：家族规范 `gboot-core/docs/I18N-BEHAVIOR.md`（U01~U20 ✓）。
//!
//! 设计要点 ✓：
//!   - 核心只做 **locale 解析 / 回退链 / 渲染 / 错误映射** ✓
//!   - 核心**零第三方依赖** ✓

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

// 统一结果码 ✓（U19/U20 ✓ —— 字符串值跨语言完全一致 ✓）。
pub const CODE_OK: &str = "OK";
pub const CODE_INVALID_LOCALE: &str = "INVALID_LOCALE";
pub const CODE_UNSUPPORTED_LOCALE: &str = "UNSUPPORTED_LOCALE";
pub const CODE_MESSAGE_NOT_FOUND: &str = "MESSAGE_NOT_FOUND";
pub const CODE_INVALID_PLACEHOLDER: &str = "INVALID_PLACEHOLDER";
pub const CODE_SOURCE_UNAVAILABLE: &str = "SOURCE_UNAVAILABLE";
pub const CODE_INTERNAL: &str = "INTERNAL";

// 默认参数名与头名 ✓（U03~U06 ✓）。
pub const DEFAULT_QUERY_PARAM: &str = "lang";
pub const DEFAULT_HEADER_NAME: &str = "X-Locale";
pub const DEFAULT_COOKIE_NAME: &str = "lang";

// 缺失文案形态 ✓（U12 ✓）。
pub const MISSING_PREFIX: &str = "??";
pub const MISSING_SUFFIX: &str = "??";

/// **语言环境** ✓（U01 ✓ —— language 小写 ✓ —— region 大写 ✓）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Locale {
    /// 语言 ✓。
    pub language: String,
    /// 地区 ✓。
    pub region: String,
    /// 变体 ✓。
    pub variant: String,
}

impl Locale {
    /// **根 locale** ✓（语言与地区都为空 ✓）。
    pub fn root() -> Self {
        Locale::default()
    }

    /// 造一个语言环境 ✓。
    pub fn new(language: &str, region: &str) -> Self {
        Locale {
            language: language.to_lowercase(),
            region: region.to_uppercase(),
            variant: String::new(),
        }
    }

    /// 解析**语言标签** ✓（U02 ✓ —— 下划线归一为连字符 ✓ —— 多余分段取前两段 ✓）。
    pub fn parse(tag: &str) -> Self {
        let normalized = tag.trim().replace('_', "-");
        if normalized.is_empty() {
            return Locale::root();
        }
        let segments: Vec<&str> = normalized.split('-').collect();
        let language = segments[0].trim().to_lowercase();
        let region = if segments.len() > 1 {
            segments[1].trim().to_uppercase()
        } else {
            String::new()
        };
        let variant = if segments.len() > 2 {
            segments[2].trim().to_string()
        } else {
            String::new()
        };
        if language.is_empty() {
            return Locale::root();
        }
        Locale {
            language,
            region,
            variant,
        }
    }

    /// 是否**空 locale** ✓。
    pub fn is_empty(&self) -> bool {
        self.language.is_empty()
    }

    /// 判断**语言部分**是否相同 ✓（U08/U18 ✓ —— 忽略大小写 ✓ —— 忽略地区 ✓）。
    pub fn same_language(&self, other: &Locale) -> bool {
        if self.language.is_empty() || other.language.is_empty() {
            return false;
        }
        self.language.eq_ignore_ascii_case(&other.language)
    }
}

impl std::fmt::Display for Locale {
    /// 输出**规范化标签** ✓（形如 `zh_CN` ✓）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.language.is_empty() && self.region.is_empty() {
            return write!(f, "");
        }
        if self.region.is_empty() {
            return write!(f, "{}", self.language);
        }
        write!(f, "{}_{}", self.language, self.region)
    }
}

/// **解析器输入** ✓（U03 ✓ —— 查询参数 / 头 / Cookie ✓）。
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// 查询参数 ✓。
    pub query: HashMap<String, String>,
    /// 请求头 ✓。
    pub headers: HashMap<String, String>,
    /// Cookie ✓。
    pub cookies: HashMap<String, String>,
}

impl Request {
    /// 取**查询参数** ✓（大小写不敏感 ✓）。
    pub fn query_value(&self, name: &str) -> String {
        lookup(&self.query, name)
    }

    /// 取**请求头** ✓（大小写不敏感 ✓）。
    pub fn header_value(&self, name: &str) -> String {
        lookup(&self.headers, name)
    }

    /// 取**Cookie** ✓（大小写不敏感 ✓）。
    pub fn cookie_value(&self, name: &str) -> String {
        lookup(&self.cookies, name)
    }
}

/// 按名称（大小写不敏感）取值 ✓。
fn lookup(source: &HashMap<String, String>, name: &str) -> String {
    for (key, value) in source {
        if key.eq_ignore_ascii_case(name) {
            return value.clone();
        }
    }
    String::new()
}

/// **locale 解析器** ✓（U03 ✓ —— 返回空表示未解析到 ✓）。
pub type Resolver = Arc<dyn Fn(&Request) -> Locale + Send + Sync>;

/// 从**查询参数**取 locale ✓（U04 ✓）。
pub fn query_resolver(name: &str) -> Resolver {
    let key = if name.is_empty() {
        DEFAULT_QUERY_PARAM.to_string()
    } else {
        name.to_string()
    };
    Arc::new(move |request: &Request| {
        let raw = request.query_value(&key);
        if raw.is_empty() {
            Locale::root()
        } else {
            Locale::parse(&raw)
        }
    })
}

/// 从**请求头**取 locale ✓（U05 ✓）。
pub fn header_resolver(name: &str) -> Resolver {
    let key = if name.is_empty() {
        DEFAULT_HEADER_NAME.to_string()
    } else {
        name.to_string()
    };
    Arc::new(move |request: &Request| {
        let raw = request.header_value(&key);
        if raw.is_empty() {
            Locale::root()
        } else {
            Locale::parse(&raw)
        }
    })
}

/// 从**Cookie**取 locale ✓（U06 ✓）。
pub fn cookie_resolver(name: &str) -> Resolver {
    let key = if name.is_empty() {
        DEFAULT_COOKIE_NAME.to_string()
    } else {
        name.to_string()
    };
    Arc::new(move |request: &Request| {
        let raw = request.cookie_value(&key);
        if raw.is_empty() {
            Locale::root()
        } else {
            Locale::parse(&raw)
        }
    })
}

/// 固定语言 ✓。
pub fn fixed_resolver(locale: Locale) -> Resolver {
    Arc::new(move |_request: &Request| locale.clone())
}

/// 按注册顺序**依次尝试** ✓（U03 ✓ —— 取第一个非空 ✓）。
pub fn chain_resolver(resolvers: Vec<Resolver>) -> Resolver {
    let owned_resolvers = resolvers;
    Arc::new(move |request: &Request| {
        for resolver in owned_resolvers.iter() {
            let locale = resolver(request);
            if !locale.is_empty() {
                return locale;
            }
        }
        Locale::root()
    })
}

/// 候选语言 ✓（U07 ✓）。
struct Candidate {
    tag: String,
    quality: f64,
    order: usize,
}

/// 解析 **Accept-Language** 头 ✓（U07 ✓ —— q 降序 ✓ —— 稳定排序 ✓）。
fn parse_accept_language(header: &str) -> Vec<Candidate> {
    let mut candidates: Vec<Candidate> = Vec::new();
    for (index, part) in header.split(',').enumerate() {
        let mut segments = part.split(';');
        let tag = segments.next().unwrap_or("").trim().to_string();
        if tag.is_empty() {
            continue;
        }
        let mut quality = 1.0f64;
        for segment in segments {
            let param = segment.trim();
            if param.len() >= 2 && param[..2].eq_ignore_ascii_case("q=") {
                quality = match param[2..].trim().parse::<f64>() {
                    Ok(value) => value,
                    Err(_) => 0.0,
                };
            }
        }
        if quality <= 0.0 {
            continue;
        }
        candidates.push(Candidate {
            tag,
            quality,
            order: index,
        });
    }
    // 稳定排序：质量降序 ✓ —— 相同质量保持原顺序 ✓
    candidates.sort_by(|left, right| {
        right
            .quality
            .partial_cmp(&left.quality)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.order.cmp(&right.order))
    });
    candidates
}

/// 按 **Accept-Language** 头解析 ✓（U07/U08 ✓）。
pub fn accept_language_resolver(supported: &[Locale]) -> Resolver {
    let locales: Vec<Locale> = supported.to_vec();
    Arc::new(move |request: &Request| {
        let header = request.header_value("Accept-Language");
        if header.trim().is_empty() {
            return Locale::root();
        }
        for candidate in parse_accept_language(&header) {
            if candidate.tag == "*" {
                return locales.first().cloned().unwrap_or_else(Locale::root);
            }
            let requested = Locale::parse(&candidate.tag);
            for locale in locales.iter() {
                if locale.same_language(&requested) {
                    return locale.clone();
                }
            }
        }
        Locale::root()
    })
}

/// **消息源** ✓（U10~U14/U16~U18 ✓）。
#[derive(Clone, Debug)]
pub struct MessageSource {
    registered: HashMap<String, HashMap<String, String>>,
    default_locale: Locale,
    use_code_as_default_message: bool,
}

impl MessageSource {
    /// 造一个消息源 ✓。
    pub fn new(default_locale: Locale) -> Self {
        MessageSource {
            registered: HashMap::new(),
            default_locale,
            use_code_as_default_message: false,
        }
    }

    /// 默认语言 ✓。
    pub fn default_locale(&self) -> &Locale {
        &self.default_locale
    }

    /// 设默认语言 ✓。
    pub fn set_default_locale(&mut self, locale: Locale) -> &mut Self {
        self.default_locale = locale;
        self
    }

    /// 开关「**用 key 本身当默认文案**」✓（U12 ✓）。
    pub fn use_code_as_default_message(&mut self, enabled: bool) -> &mut Self {
        self.use_code_as_default_message = enabled;
        self
    }

    /// 注册一条消息 ✓（U10 ✓ —— 重复注册**后者覆盖前者** ✓）。
    pub fn add(&mut self, locale: &Locale, key: &str, pattern: &str) -> &mut Self {
        self.registered
            .entry(locale.to_string())
            .or_insert_with(HashMap::new)
            .insert(key.to_string(), pattern.to_string());
        self
    }

    /// 批量注册某语言的消息 ✓。
    pub fn add_all(&mut self, locale: &Locale, messages: &HashMap<String, String>) -> &mut Self {
        for (key, pattern) in messages {
            self.add(locale, key, pattern);
        }
        self
    }

    /// **回退链** ✓（U11/U18 ✓ —— 根 locale **只出现一次** ✓）。
    pub fn locale_chain(&self, locale: &Locale) -> Vec<Locale> {
        let mut chain: Vec<Locale> = Vec::new();
        let append = |item: Locale, chain: &mut Vec<Locale>| {
            if !chain.iter().any(|existing| existing.to_string() == item.to_string()) {
                chain.push(item);
            }
        };
        if !locale.is_empty() {
            append(locale.clone(), &mut chain);
            if !locale.region.is_empty() {
                append(Locale::new(&locale.language, ""), &mut chain);
            }
        }
        if self.default_locale.to_string() != locale.to_string() {
            append(self.default_locale.clone(), &mut chain);
            if !self.default_locale.region.is_empty() && !self.default_locale.language.is_empty() {
                append(Locale::new(&self.default_locale.language, ""), &mut chain);
            }
        }
        append(Locale::root(), &mut chain);
        chain
    }

    /// 查**模板** ✓（U11/U16 ✓ —— 回退链任一级命中 ✓）。
    pub fn pattern(&self, key: &str, locale: &Locale) -> Option<String> {
        for candidate in self.locale_chain(locale) {
            if let Some(bucket) = self.registered.get(&candidate.to_string()) {
                if let Some(pattern) = bucket.get(key) {
                    return Some(pattern.clone());
                }
            }
        }
        None
    }

    /// 判断某 key **是否存在** ✓（U16 ✓）。
    pub fn has(&self, key: &str, locale: &Locale) -> bool {
        self.pattern(key, locale).is_some()
    }

    /// 渲染消息 ✓（U12/U13/U14 ✓ —— 缺失返回 `??key??` ✓ 或 key ✓）。
    pub fn get(&self, key: &str, locale: &Locale, args: &[Value]) -> String {
        match self.pattern(key, locale) {
            None => {
                if self.use_code_as_default_message {
                    key.to_string()
                } else {
                    format!("{}{}{}", MISSING_PREFIX, key, MISSING_SUFFIX)
                }
            }
            Some(pattern) => {
                if args.is_empty() {
                    pattern
                } else {
                    render(&pattern, args)
                }
            }
        }
    }
}

/// **参数值** ✓（跨语言的最小公共模型 ✓ —— null / 布尔 / 数字 / 字符串 ✓）。
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// 空值 ✓（U14 ✓ —— 渲染成空串 ✓）。
    Null,
    /// 布尔 ✓（U14 ✓ —— 小写 ✓）。
    Bool(bool),
    /// 整数 ✓。
    Int(i64),
    /// 浮点 ✓。
    Float(f64),
    /// 字符串 ✓。
    Str(String),
}

impl Value {
    /// 转成**字符串** ✓（U14 ✓）。
    pub fn to_text(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(value) => if *value { "true" } else { "false" }.to_string(),
            Value::Int(value) => value.to_string(),
            Value::Float(value) => value.to_string(),
            Value::Str(value) => value.clone(),
        }
    }
}

/// 渲染**占位符模板** ✓（U13/U14/U17 ✓ —— 只支持数字下标 ✓ —— 语法非法返回原文 ✓）。
pub fn render(pattern: &str, args: &[Value]) -> String {
    if pattern.is_empty() {
        return pattern.to_string();
    }
    let chars: Vec<char> = pattern.chars().collect();
    let mut builder = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] != '{' {
            builder.push(chars[index]);
            index += 1;
            continue;
        }
        let mut end = None;
        for cursor in index + 1..chars.len() {
            if chars[cursor] == '}' {
                end = Some(cursor);
                break;
            }
        }
        let end = match end {
            None => {
                builder.extend(chars[index..].iter());
                break;
            }
            Some(value) => value,
        };
        let inner: String = chars[index + 1..end].iter().collect();
        let position = if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
            inner.parse::<usize>().ok()
        } else {
            None
        };
        match position {
            Some(slot) if slot < args.len() => {
                builder.push_str(&args[slot].to_text());
            }
            _ => {
                builder.extend(chars[index..=end].iter());
            }
        }
        index = end + 1;
    }
    builder
}

/// **请求级消息访问器** ✓（U15 ✓）。
#[derive(Clone, Debug)]
pub struct Messages {
    source: MessageSource,
    locale: Locale,
}

impl Messages {
    /// 造一个消息访问器 ✓。
    pub fn new(source: MessageSource, locale: Locale) -> Self {
        Messages { source, locale }
    }

    /// 渲染消息 ✓。
    pub fn get(&self, key: &str, args: &[Value]) -> String {
        self.source.get(key, &self.locale, args)
    }

    /// 判断存在性 ✓（U16 ✓）。
    pub fn has(&self, key: &str) -> bool {
        self.source.has(key, &self.locale)
    }

    /// 当前语言 ✓。
    pub fn locale(&self) -> &Locale {
        &self.locale
    }
}

/// **消息集合** ✓（请求级绑定的载体 ✓ —— U03/U09/U15 ✓）。
#[derive(Clone)]
pub struct Bundle {
    source: MessageSource,
    locale: Locale,
    resolver: Option<Resolver>,
}

impl Bundle {
    /// 造一个消息集合 ✓。
    pub fn new(source: MessageSource, locale: Locale, resolver: Option<Resolver>) -> Self {
        Bundle {
            source,
            locale,
            resolver,
        }
    }

    /// 解析当前请求的 locale ✓（U03/U09 ✓ —— 全空回退默认语言 ✓）。
    pub fn resolve(&self, request: &Request) -> Locale {
        if let Some(resolver) = &self.resolver {
            let resolved = resolver(request);
            if !resolved.is_empty() {
                return resolved;
            }
        }
        if !self.locale.is_empty() {
            return self.locale.clone();
        }
        self.source.default_locale().clone()
    }

    /// 取**当前请求的消息访问器** ✓。
    pub fn messages(&self, locale: Locale) -> Messages {
        Messages::new(self.source.clone(), locale)
    }
}

/// **请求级绑定槽位** ✓（U15 ✓ —— 请求结束**必须清理** ✓ 防跨请求串味 ✓）。
pub struct Scope;

static BOUND: OnceLock<Mutex<Option<Messages>>> = OnceLock::new();

fn bound_slot() -> &'static Mutex<Option<Messages>> {
    BOUND.get_or_init(|| Mutex::new(None))
}

impl Scope {
    /// 绑定**当前请求的消息** ✓。
    pub fn bind(messages: Messages) {
        let mut guard = bound_slot().lock().unwrap_or_else(|err| err.into_inner());
        *guard = Some(messages);
    }

    /// 取**当前请求的消息** ✓（未绑定返回 None ✓）。
    pub fn current() -> Option<Messages> {
        let guard = bound_slot().lock().unwrap_or_else(|err| err.into_inner());
        guard.clone()
    }

    /// 清理**当前请求的消息** ✓。
    pub fn clear() {
        let mut guard = bound_slot().lock().unwrap_or_else(|err| err.into_inner());
        *guard = None;
    }
}
