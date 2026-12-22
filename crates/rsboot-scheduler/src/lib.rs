//! **定时任务调度**的跨语言统一抽象 ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/SCHEDULER-BEHAVIOR.md`（H01~H20 ✓）。
//!
//! 设计要点 ✓：
//!   - cron 计算**一律按 UTC** ✓ —— 自实现日期换算 ✓ 零依赖 ✓
//!   - 核心只约定**cron 语义与策略判定** ✓ —— 零第三方依赖 ✓

use std::collections::BTreeMap;

/// **统一结果码** ✓（H20 ✓ —— 字符串值跨语言完全一致 ✓）。
pub type Code = &'static str;

/// 成功 ✓。
pub const CODE_OK: Code = "OK";
/// cron 表达式非法 ✓。
pub const CODE_INVALID_CRON: Code = "INVALID_CRON";
/// 四年内无触发点 ✓。
pub const CODE_NO_NEXT_FIRE: Code = "NO_NEXT_FIRE";
/// 任务 ID 非法 ✓。
pub const CODE_INVALID_TASK_ID: Code = "INVALID_TASK_ID";
/// 任务 ID 超长 ✓。
pub const CODE_TASK_ID_TOO_LONG: Code = "TASK_ID_TOO_LONG";
/// 任务不存在 ✓。
pub const CODE_TASK_NOT_FOUND: Code = "TASK_NOT_FOUND";
/// 分片下标越界 ✓。
pub const CODE_INVALID_SHARD: Code = "INVALID_SHARD";
/// 幂等键超长 ✓。
pub const CODE_IDEMPOTENT_KEY_TOO_LONG: Code = "IDEMPOTENT_KEY_TOO_LONG";
/// 内部错误 ✓。
pub const CODE_INTERNAL: Code = "INTERNAL";

/// 任务 ID 长度上限 ✓。
pub const MAX_TASK_ID_LENGTH: usize = 128;
/// 幂等键长度上限 ✓。
pub const MAX_IDEMPOTENT_KEY_LENGTH: usize = 128;
/// 重试次数上限 ✓。
pub const MAX_RETRIES: i64 = 10;
/// 任务超时上限 ✓。
pub const MAX_TIMEOUT_MS: i64 = 3600000;
/// 分片数上限 ✓。
pub const MAX_SHARD_COUNT: i64 = 1024;
/// cron 搜索年限 ✓。
pub const MAX_CRON_YEARS: i64 = 4;

/// misfire 策略集合 ✓（H08 ✓）。
pub const MISFIRE_POLICIES: [&str; 3] = ["FIRE_ONCE", "SKIP", "FIRE_ALL"];
/// 并发策略集合 ✓（H09 ✓）。
pub const CONCURRENCY_POLICIES: [&str; 3] = ["ALLOW", "DISALLOW", "WAIT"];
/// 任务状态集合 ✓（H10 ✓）。
pub const TASK_STATUSES: [&str; 4] = ["IDLE", "RUNNING", "PAUSED", "COMPLETED"];
/// 敏感键集合 ✓（H19 ✓）。
pub const SENSITIVE_KEYS: [&str; 5] = ["password", "secret", "token", "apikey", "api_key"];

/// 立即执行一次 ✓。
pub const MISFIRE_FIRE_ONCE: &str = "FIRE_ONCE";
/// 跳过 ✓。
pub const MISFIRE_SKIP: &str = "SKIP";
/// 补跑全部 ✓。
pub const MISFIRE_FIRE_ALL: &str = "FIRE_ALL";
/// 允许并发 ✓。
pub const CONCURRENCY_ALLOW: &str = "ALLOW";
/// 禁止并发 ✓。
pub const CONCURRENCY_DISALLOW: &str = "DISALLOW";
/// 等待上次结束 ✓。
pub const CONCURRENCY_WAIT: &str = "WAIT";
/// 空闲 ✓。
pub const STATUS_IDLE: &str = "IDLE";
/// 执行中 ✓。
pub const STATUS_RUNNING: &str = "RUNNING";
/// 已暂停 ✓。
pub const STATUS_PAUSED: &str = "PAUSED";
/// 已完成 ✓。
pub const STATUS_COMPLETED: &str = "COMPLETED";

/// 归一 **misfire 策略** ✓（H08 ✓ —— 未知回落 `FIRE_ONCE` ✓）。
pub fn normalize_misfire(policy: &str) -> &'static str {
    match policy.trim().to_uppercase().as_str() {
        MISFIRE_SKIP => MISFIRE_SKIP,
        MISFIRE_FIRE_ALL => MISFIRE_FIRE_ALL,
        _ => MISFIRE_FIRE_ONCE,
    }
}

/// 归一 **并发策略** ✓（H09 ✓ —— 未知回落 `ALLOW` ✓）。
pub fn normalize_concurrency(policy: &str) -> &'static str {
    match policy.trim().to_uppercase().as_str() {
        CONCURRENCY_DISALLOW => CONCURRENCY_DISALLOW,
        CONCURRENCY_WAIT => CONCURRENCY_WAIT,
        _ => CONCURRENCY_ALLOW,
    }
}

/// 归一 **任务状态** ✓（H10 ✓ —— 未知回落 `IDLE` ✓）。
pub fn normalize_status(status: &str) -> &'static str {
    match status.trim().to_uppercase().as_str() {
        STATUS_RUNNING => STATUS_RUNNING,
        STATUS_PAUSED => STATUS_PAUSED,
        STATUS_COMPLETED => STATUS_COMPLETED,
        _ => STATUS_IDLE,
    }
}

/// 归一 **重试次数** ✓（H14 ✓）。
pub fn normalize_retries(retries: i64) -> i64 {
    if retries < 0 {
        return 0;
    }
    retries.min(MAX_RETRIES)
}

/// 归一 **任务超时** ✓（H15 ✓）。
pub fn normalize_timeout(timeout_ms: i64) -> i64 {
    if timeout_ms < 0 {
        return 0;
    }
    timeout_ms.min(MAX_TIMEOUT_MS)
}

/// 归一 **分片数** ✓（H16 ✓）。
pub fn normalize_shard_count(count: i64) -> i64 {
    if count <= 0 {
        return 1;
    }
    count.min(MAX_SHARD_COUNT)
}

/// 校验 **分片下标** ✓（H16 ✓）。
pub fn validate_shard_index(index: i64, count: i64) -> Code {
    if index < 0 || index >= normalize_shard_count(count) {
        return CODE_INVALID_SHARD;
    }
    CODE_OK
}

/// 校验 **任务 ID** ✓（H06 ✓）。
pub fn validate_task_id(task_id: &str) -> Code {
    let trimmed = task_id.trim();
    if trimmed.is_empty() {
        return CODE_INVALID_TASK_ID;
    }
    if trimmed.len() > MAX_TASK_ID_LENGTH {
        return CODE_TASK_ID_TOO_LONG;
    }
    CODE_OK
}

/// 校验 **幂等键** ✓（H18 ✓ —— 空串**允许** ✓）。
pub fn validate_idempotent_key(key: &str) -> Code {
    if key.len() > MAX_IDEMPOTENT_KEY_LENGTH {
        return CODE_IDEMPOTENT_KEY_TOO_LONG;
    }
    CODE_OK
}

/// 判 **键是否敏感** ✓（H19 ✓）。
pub fn is_sensitive_key(key: &str) -> bool {
    let lower = key.trim().to_lowercase();
    SENSITIVE_KEYS.contains(&lower.as_str())
}

/// 渲染 **键值对** ✓（H19 ✓ —— 按**名字典序** ✓）。
pub fn render_params(params: &BTreeMap<String, String>) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(params.len());
    for (key, value) in params {
        let shown = if is_sensitive_key(key) {
            "***".to_string()
        } else {
            value.clone()
        };
        parts.push(format!("{}={}", key, shown));
    }
    parts.join(", ")
}

/// 归一 **星期集合** ✓（H02 ✓ —— `7` → `0` ✓ —— 去重排序 ✓）。
fn normalize_weekdays(values: &[usize]) -> Vec<usize> {
    let mut seen = [false; 7];
    for value in values {
        let normalized = if *value == 7 { 0 } else { *value };
        if normalized <= 6 {
            seen[normalized] = true;
        }
    }
    let mut out: Vec<usize> = Vec::with_capacity(7);
    for (value, flag) in seen.iter().enumerate() {
        if *flag {
            out.push(value);
        }
    }
    out
}

/// 解析 **cron 单段** ✓（H03 ✓ —— 失败返回 None ✓）。
fn parse_field(segment: &str, min_value: usize, max_value: usize) -> Option<Vec<usize>> {
    if segment.is_empty() {
        return None;
    }
    let mut seen = vec![false; max_value + 1];
    for part in segment.split(',') {
        if part.is_empty() {
            return None;
        }
        let values = parse_range(part, min_value, max_value)?;
        for value in values {
            seen[value] = true;
        }
    }
    let mut out: Vec<usize> = Vec::new();
    for value in min_value..=max_value {
        if seen[value] {
            out.push(value);
        }
    }
    Some(out)
}

/// 解析 **一个范围项** ✓（H03 ✓ —— 失败返回 None ✓）。
fn parse_range(part: &str, min_value: usize, max_value: usize) -> Option<Vec<usize>> {
    let mut step: usize = 1;
    let expr: &str = match part.find('/') {
        Some(index) => {
            let parsed = parse_positive_int(&part[index + 1..])?;
            if parsed == 0 {
                return None;
            }
            step = parsed;
            &part[..index]
        }
        None => part,
    };
    let mut start = min_value;
    let mut end = max_value;
    if expr != "*" {
        match expr.find('-') {
            Some(index) => {
                let left = parse_positive_int(&expr[..index])?;
                let right = parse_positive_int(&expr[index + 1..])?;
                if left > right {
                    return None;
                }
                start = left;
                end = right;
            }
            None => {
                let single = parse_positive_int(expr)?;
                start = single;
                // **`a/n`** → **等同 `a-该段最大值`/n** ✓（H03 ✓）
                end = if step == 1 { single } else { max_value };
            }
        }
    }
    if start < min_value || end > max_value {
        return None;
    }
    let mut out: Vec<usize> = Vec::new();
    let mut value = start;
    while value <= end {
        out.push(value);
        value += step;
    }
    Some(out)
}

/// 解析 **非负整数** ✓ —— 失败返回 None ✓。
fn parse_positive_int(raw: &str) -> Option<usize> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse::<usize>().ok()
}

/// **解析后的 cron** ✓（H01~H05 ✓）。
#[derive(Debug, Clone)]
pub struct Cron {
    minutes: Vec<usize>,
    hours: Vec<usize>,
    days: Vec<usize>,
    months: Vec<usize>,
    weekdays: Vec<usize>,
}

impl Cron {
    /// 解析 **cron 表达式** ✓（H01~H03 ✓）。
    pub fn parse(expression: &str) -> (Option<Cron>, Code) {
        let trimmed = expression.trim();
        if trimmed.is_empty() {
            return (None, CODE_INVALID_CRON);
        }
        let segments: Vec<&str> = trimmed.split_whitespace().collect();
        if segments.len() != 5 {
            return (None, CODE_INVALID_CRON);
        }
        let minutes = match parse_field(segments[0], 0, 59) {
            Some(values) => values,
            None => return (None, CODE_INVALID_CRON),
        };
        let hours = match parse_field(segments[1], 0, 23) {
            Some(values) => values,
            None => return (None, CODE_INVALID_CRON),
        };
        let days = match parse_field(segments[2], 1, 31) {
            Some(values) => values,
            None => return (None, CODE_INVALID_CRON),
        };
        let months = match parse_field(segments[3], 1, 12) {
            Some(values) => values,
            None => return (None, CODE_INVALID_CRON),
        };
        let weekdays = match parse_field(segments[4], 0, 7) {
            Some(values) => normalize_weekdays(&values),
            None => return (None, CODE_INVALID_CRON),
        };
        (
            Some(Cron {
                minutes,
                hours,
                days,
                months,
                weekdays,
            }),
            CODE_OK,
        )
    }

    /// 解析 **cron 的单个字段** ✓（H03 ✓）。
    pub fn parse_field_value(field: &str, expr: &str) -> (Option<Vec<usize>>, Code) {
        let name = field.trim().to_lowercase();
        let (min_value, max_value) = match name.as_str() {
            "minute" => (0usize, 59usize),
            "hour" => (0, 23),
            "day" => (1, 31),
            "month" => (1, 12),
            "weekday" => (0, 7),
            _ => return (None, CODE_INVALID_CRON),
        };
        let values = match parse_field(expr, min_value, max_value) {
            Some(values) => values,
            None => return (None, CODE_INVALID_CRON),
        };
        if min_value == 0 && max_value == 7 {
            return (Some(normalize_weekdays(&values)), CODE_OK);
        }
        (Some(values), CODE_OK)
    }

    /// 判 **某时刻是否命中** ✓（H05 ✓ —— 秒部分**忽略** ✓）。
    pub fn matches(&self, now_epoch_second: i64) -> bool {
        let days = now_epoch_second.div_euclid(86400);
        let second_of_day = now_epoch_second.rem_euclid(86400);
        let (_, month_raw, day_raw) = civil_from_days(days);
        let month = month_raw as usize;
        let day = day_raw as usize;
        let hour = (second_of_day / 3600) as usize;
        let minute = ((second_of_day % 3600) / 60) as usize;
        self.minutes.contains(&minute)
            && self.hours.contains(&hour)
            && self.days.contains(&day)
            && self.months.contains(&month)
            && self.weekdays.contains(&weekday_of(days))
    }

    /// 取 **下一次触发时刻** ✓（H04 ✓ —— 四年内无解返回 0 ✓）。
    pub fn next(&self, now_epoch_second: i64) -> i64 {
        // **起点**：now 向上取整到分钟再加一分钟 ✓（严格大于 now ✓）
        let start = (now_epoch_second.div_euclid(60) + 1) * 60;
        let limit = start + 366 * MAX_CRON_YEARS * 86400;
        let mut moment = start;
        while moment < limit {
            let days = moment.div_euclid(86400);
            let _second_of_day = moment.rem_euclid(86400);
            let (year, month_raw, day_raw) = civil_from_days(days);
            let month = month_raw as usize;
            let day = day_raw as usize;
            if !self.months.contains(&month) {
                // 跳到**下个月 1 号零点** ✓
                let (next_year, next_month) = if month == 12 {
                    (year + 1, 1i64)
                } else {
                    (year, month as i64 + 1)
                };
                moment = days_from_civil(next_year, next_month, 1) * 86400;
                continue;
            }
            if !self.days.contains(&day) || !self.weekdays.contains(&weekday_of(days)) {
                // 跳到**次日零点** ✓
                moment = (days + 1) * 86400;
                continue;
            }
            let day_base = days * 86400;
            let mut found = 0;
            for hour in &self.hours {
                let hour_start = day_base + (*hour as i64) * 3600;
                // 注 ✓：**整个小时已过**才跳过 ✓ —— 当前小时内的**后续分钟**仍要检查 ✓
                if hour_start + 3600 <= now_epoch_second {
                    continue;
                }
                for minute in &self.minutes {
                    let candidate = hour_start + (*minute as i64) * 60;
                    if candidate > now_epoch_second {
                        found = candidate;
                        break;
                    }
                }
                if found != 0 {
                    break;
                }
            }
            if found != 0 {
                return found;
            }
            // 当天已无候选 → 跳到次日零点 ✓
            moment = (days + 1) * 86400;
        }
        0
    }
}

/// 取 **星期序号** ✓（H05 ✓ —— **周日 = 0** ✓ —— 1970-01-01 是星期四 ✓）。
fn weekday_of(days: i64) -> usize {
    (((days % 7) + 7 + 4) % 7) as usize
}

/// **公历 → 天数** ✓（Howard Hinnant 算法 ✓ —— 零依赖 ✓）。
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_position = (month + 9) % 12;
    let day_of_year = (153 * month_position + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

/// **天数 → 公历** ✓（Howard Hinnant 算法 ✓ —— 零依赖 ✓）。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146096
    } / 146097;
    let day_of_era = shifted - era * 146097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_position = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_position + 2) / 5 + 1;
    let month = if month_position < 10 {
        month_position + 3
    } else {
        month_position - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

/// **任务定义** ✓（H06 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Task {
    /// 任务唯一标识 ✓。
    pub task_id: String,
    /// cron 表达式 ✓。
    pub cron: String,
    /// misfire 策略 ✓。
    pub misfire: String,
    /// 并发策略 ✓。
    pub concurrency: String,
    /// 重试次数 ✓。
    pub retries: i64,
    /// 超时（毫秒 ✓）✓。
    pub timeout_ms: i64,
    /// 分片数 ✓。
    pub shard_count: i64,
    /// 分片下标 ✓。
    pub shard_index: i64,
    /// 幂等键 ✓。
    pub idempotent_key: String,
    /// 任务参数 ✓。
    pub params: BTreeMap<String, String>,
    /// 任务状态 ✓。
    pub status: String,
    /// 上次执行时刻（Unix 秒 ✓）✓ —— 未执行过为 0 ✓。
    pub last_fire: i64,
    /// 下次执行时刻（Unix 秒 ✓）✓ —— 未执行过为 0 ✓。
    pub next_fire: i64,
    /// 上次耗时（毫秒 ✓）✓ —— 未执行过为 0 ✓。
    pub duration_ms: i64,
}

/// **执行结果** ✓（H13/H17 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Execution {
    /// 错误信息 ✓ —— **非空表示失败** ✓。
    pub error: String,
    /// 耗时（毫秒 ✓）✓。
    pub duration_ms: i64,
    /// 触发时刻（Unix 秒 ✓）✓。
    pub fired_at: i64,
}

/// **任务注册表** ✓（H06/H07/H10~H13 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Registry {
    tasks: BTreeMap<String, Task>,
}

impl Registry {
    /// 造**空注册表** ✓。
    pub fn new() -> Self {
        Registry::default()
    }

    /// 注册任务 ✓（H06/H07 ✓ —— 重复注册**覆盖** ✓ —— 不报错 ✓）。
    pub fn register(&mut self, mut task: Task) -> Code {
        task.task_id = task.task_id.trim().to_string();
        let id_code = validate_task_id(&task.task_id);
        if id_code != CODE_OK {
            return id_code;
        }
        let key_code = validate_idempotent_key(&task.idempotent_key);
        if key_code != CODE_OK {
            return key_code;
        }
        let (_, cron_code) = Cron::parse(&task.cron);
        if cron_code != CODE_OK {
            return cron_code;
        }
        task.misfire = normalize_misfire(&task.misfire).to_string();
        task.concurrency = normalize_concurrency(&task.concurrency).to_string();
        task.retries = normalize_retries(task.retries);
        task.timeout_ms = normalize_timeout(task.timeout_ms);
        task.shard_count = normalize_shard_count(task.shard_count);
        let shard_code = validate_shard_index(task.shard_index, task.shard_count);
        if shard_code != CODE_OK {
            return shard_code;
        }
        task.status = normalize_status(&task.status).to_string();
        self.tasks.insert(task.task_id.clone(), task);
        CODE_OK
    }

    /// 取任务 ✓ —— 不存在为 None ✓。
    pub fn get(&self, task_id: &str) -> Option<&Task> {
        self.tasks.get(task_id.trim())
    }

    /// 暂停任务 ✓（H12 ✓ —— 重复暂停**幂等** ✓）。
    pub fn pause(&mut self, task_id: &str) -> Code {
        match self.tasks.get_mut(task_id.trim()) {
            Some(task) => {
                task.status = STATUS_PAUSED.to_string();
                CODE_OK
            }
            None => CODE_TASK_NOT_FOUND,
        }
    }

    /// 恢复任务 ✓（H12 ✓）。
    pub fn resume(&mut self, task_id: &str) -> Code {
        match self.tasks.get_mut(task_id.trim()) {
            Some(task) => {
                task.status = STATUS_IDLE.to_string();
                CODE_OK
            }
            None => CODE_TASK_NOT_FOUND,
        }
    }

    /// 手动触发任务 ✓（H11 ✓ —— 暂停中**仍执行** ✓ —— 异常**不冒泡** ✓）。
    pub fn trigger<F>(&mut self, task_id: &str, body: Option<F>) -> Option<Execution>
    where
        F: FnOnce() -> Result<(), String>,
    {
        let started = std::time::Instant::now();
        let fired_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs() as i64)
            .unwrap_or(0);
        let mut execution = Execution {
            error: String::new(),
            duration_ms: 0,
            fired_at,
        };
        if let Some(body) = body {
            if let Err(error) = body() {
                // **异常隔离** ✓ —— 记入结果 ✓ —— **不冒泡** ✓
                execution.error = error;
            }
        }
        execution.duration_ms = started.elapsed().as_millis() as i64;
        if let Some(task) = self.tasks.get_mut(task_id.trim()) {
            task.last_fire = execution.fired_at;
            task.duration_ms = execution.duration_ms;
        }
        Some(execution)
    }

    /// 取 **下次触发时刻** ✓（H04/H10 ✓ —— 暂停中返回 0 ✓）。
    pub fn next_fire_of(&self, task_id: &str, now_epoch_second: i64) -> i64 {
        let task = match self.tasks.get(task_id.trim()) {
            Some(value) => value,
            None => return 0,
        };
        if task.status == STATUS_PAUSED {
            return 0;
        }
        let (cron, code) = Cron::parse(&task.cron);
        match cron {
            Some(value) if code == CODE_OK => value.next(now_epoch_second),
            _ => 0,
        }
    }
}
