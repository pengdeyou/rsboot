//! 跨语言消息队列的**统一抽象** ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/MQ-BEHAVIOR.md`（Q01~Q20 ✓）。
//!
//! 设计意图 ✓：**消息语义是五语言里最容易各写各的地方** ✓ ——
//! 消息模型七字段 ✓ 三档投递等级 ✓ 可靠消息落库 ✓ 状态机 ✓ 重试 ✓ 全部跨语言统一 ✓。

use std::collections::{HashMap, HashSet};

/// **统一错误码集合** ✓（Q17 ✓ —— 跨语言完全同名 ✓）。
pub const CODES: [&str; 9] = [
    "OK",
    "INVALID_PARAM",
    "INVALID_TOPIC",
    "INVALID_MESSAGE_TYPE",
    "SERIALIZE_FAILED",
    "DELIVERY_FAILED",
    "QUOTA_EXCEEDED",
    "UNAVAILABLE",
    "INTERNAL",
];

/// 统一码常量 ✓。
pub const CODE_OK: &str = "OK";
/// 参数不合法 ✓（Q17 ✓）。
pub const CODE_INVALID_PARAM: &str = "INVALID_PARAM";
/// 主题非法 ✓（Q04/Q17 ✓）。
pub const CODE_INVALID_TOPIC: &str = "INVALID_TOPIC";
/// 投递等级非法 ✓（Q02/Q17 ✓）。
pub const CODE_INVALID_MESSAGE_TYPE: &str = "INVALID_MESSAGE_TYPE";
/// 投递失败 ✓（Q17 ✓）。
pub const CODE_DELIVERY_FAILED: &str = "DELIVERY_FAILED";
/// 配额 / 限流 ✓（Q17/Q20 ✓）。
pub const CODE_QUOTA_EXCEEDED: &str = "QUOTA_EXCEEDED";

/// 迅速消息 ✓（Q02 ✓）。
pub const TYPE_RAPID: &str = "0";
/// 确认消息 ✓（Q02 ✓）。
pub const TYPE_CONFIRM: &str = "1";
/// 可靠性消息 ✓（Q02 ✓）。
pub const TYPE_RELIANT: &str = "2";

/// 最长延迟（毫秒 ✓）✓（Q08 ✓ —— 7 天 ✓）。
pub const MAX_DELAY_MILLS: i64 = 604800000;
/// 批量上限 ✓（Q11 ✓）。
pub const MAX_BATCH_SIZE: usize = 100;
/// 附加属性上限 ✓（Q07 ✓）。
pub const MAX_ATTRS: usize = 32;
/// 最大重试次数 ✓（Q15 ✓）。
pub const MAX_RETRY: usize = 5;
/// 消息 ID 最长长度 ✓（Q03 ✓）。
pub const MAX_MESSAGE_ID_LENGTH: usize = 64;
/// 主题 / 路由键 / 标签最长长度 ✓（Q04/Q05/Q06 ✓）。
pub const MAX_TOPIC_LENGTH: usize = 128;

/// 待投递 ✓（Q14 ✓）。
pub const STATUS_PENDING: &str = "PENDING";
/// 已投递 ✓（Q14 ✓ —— **终态** ✓）。
pub const STATUS_SENT: &str = "SENT";
/// 投递失败 ✓（Q14 ✓）。
pub const STATUS_FAILED: &str = "FAILED";

/// 取**投递等级的序数** ✓（Q02 ✓ —— 未知 → -1 ✓）。
pub fn message_type_level(message_type: &str) -> i32 {
    match message_type {
        TYPE_RAPID => 0,
        TYPE_CONFIRM => 1,
        TYPE_RELIANT => 2,
        _ => -1,
    }
}

/// 归一化**投递等级** ✓（Q02 ✓ —— **空 → 默认 `RAPID`** ✓）。
pub fn normalize_message_type(message_type: &str) -> &'static str {
    if message_type.is_empty() {
        return TYPE_RAPID;
    }
    match message_type_level(message_type) {
        -1 => "",
        _ => match message_type {
            TYPE_RAPID => TYPE_RAPID,
            TYPE_CONFIRM => TYPE_CONFIRM,
            _ => TYPE_RELIANT,
        },
    }
}

/// 归一化**延迟毫秒数** ✓（Q08 ✓ —— **超上限截断** ✓）。
pub fn truncate_delay(delay_mills: i64) -> i64 {
    if delay_mills <= 0 {
        return 0;
    }
    if delay_mills > MAX_DELAY_MILLS {
        return MAX_DELAY_MILLS;
    }
    delay_mills
}

/// 校验**消息 ID** ✓（Q03 ✓）。
pub fn validate_message_id(message_id: &str) -> bool {
    if message_id.is_empty() || message_id.len() > MAX_MESSAGE_ID_LENGTH {
        return false;
    }
    message_id
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// 校验**主题 / 路由键 / 标签** ✓（Q04/Q05/Q06 ✓）。
fn validate_name_segment(value: &str) -> bool {
    if value.len() > MAX_TOPIC_LENGTH {
        return false;
    }
    value.chars().all(|c| {
        c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == ':' || c == '-'
    })
}

/// **统一消息模型** ✓（Q01 ✓ —— 字段名跨语言完全一致 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Message {
    /// 消息 ID ✓ —— **不传则自动生成** ✓（Q03 ✓）。
    pub message_id: String,
    /// 主题 ✓ —— **必填** ✓（Q04 ✓）。
    pub topic: String,
    /// 路由键 ✓ —— **可为空** ✓（Q05 ✓）。
    pub routing_key: String,
    /// 标签 ✓ —— **可为空** ✓（Q06 ✓）。
    pub tag: String,
    /// 附加属性 ✓ —— **可为空** ✓（Q07 ✓）。
    pub attrs: HashMap<String, String>,
    /// 延迟毫秒数 ✓（Q08 ✓）。
    pub delay_mills: i64,
    /// 投递等级 ✓（Q02 ✓ —— `0` ✓ `1` ✓ `2` ✓）。
    pub message_type: String,
}

impl Message {
    /// 造消息 ✓。
    pub fn new(topic: &str) -> Self {
        Self {
            topic: topic.to_string(),
            message_type: TYPE_RAPID.to_string(),
            ..Default::default()
        }
    }
}

/// 校验**消息** ✓（Q02/Q04/Q05/Q06/Q07 ✓）。
pub fn validate(message: Option<&Message>) -> &'static str {
    let message = match message {
        Some(message) => message,
        None => return CODE_INVALID_PARAM,
    };
    if message.topic.is_empty() {
        return CODE_INVALID_TOPIC;
    }
    if !validate_name_segment(&message.topic) {
        return CODE_INVALID_TOPIC;
    }
    if !validate_name_segment(&message.routing_key) {
        return CODE_INVALID_PARAM;
    }
    if !validate_name_segment(&message.tag) {
        return CODE_INVALID_PARAM;
    }
    if message_type_level(&message.message_type) < 0 {
        return CODE_INVALID_MESSAGE_TYPE;
    }
    if message.attrs.len() > MAX_ATTRS {
        return CODE_INVALID_PARAM;
    }
    for (key, value) in &message.attrs {
        if key.is_empty() || key.len() > 64 || value.len() > 512 {
            return CODE_INVALID_PARAM;
        }
    }
    CODE_OK
}

/// 校验**批量条数** ✓（Q11 ✓）。
pub fn normalize_batch_size(count: usize) -> bool {
    count > 0 && count <= MAX_BATCH_SIZE
}

/// 判断状态**能否流转** ✓（Q14 ✓）。
///
/// 规则 ✓：`PENDING` → `SENT` ✓ `PENDING` → `FAILED` ✓ `FAILED` → `PENDING` ✓ ——
/// `SENT` 是**终态** ✓ 不可再变 ✓。
pub fn can_transit(from_status: &str, to_status: &str) -> bool {
    match from_status {
        STATUS_PENDING => to_status == STATUS_SENT || to_status == STATUS_FAILED,
        STATUS_FAILED => to_status == STATUS_PENDING,
        _ => false,
    }
}

/// 落库的可靠消息 ✓（Q13/Q14/Q15 ✓）。
#[derive(Debug, Clone)]
struct Stored {
    message: Message,
    status: &'static str,
    try_count: usize,
}

/// **内存 provider** ✓（Q01 ✓ —— **零依赖** ✓）。
#[derive(Debug, Default)]
pub struct Memory {
    queue: Vec<Message>,
    stored: HashMap<String, Stored>,
    acked: HashSet<String>,
    seen: HashSet<String>,
    capacity: usize,
    counter: usize,
}

impl Memory {
    /// 造 provider ✓（**容量 ≤ 0 → 不限** ✓ —— Q20 ✓）。
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            ..Default::default()
        }
    }

    /// 造**消息 ID** ✓（Q03 ✓ —— 非空 ✓）。
    fn new_message_id(&mut self) -> String {
        self.counter += 1;
        format!("msg-{}", self.counter)
    }

    /// 发一条 ✓（Q10/Q13/Q16/Q20 ✓）。
    pub fn send(&mut self, message: Option<&Message>) -> (bool, &'static str, String) {
        let source = match message {
            Some(message) => message,
            None => return (false, CODE_INVALID_PARAM, String::new()),
        };
        let mut normalized = source.clone();
        normalized.delay_mills = truncate_delay(normalized.delay_mills);
        normalized.message_type = normalize_message_type(&normalized.message_type).to_string();
        if normalized.message_id.is_empty() {
            normalized.message_id = self.new_message_id();
        }
        let code = validate(Some(&normalized));
        if code != CODE_OK {
            return (false, code, normalized.message_id.clone());
        }
        // **幂等投递** ✓（Q16 ✓）
        if self.seen.contains(&normalized.message_id) {
            return (true, CODE_OK, normalized.message_id.clone());
        }
        if self.capacity > 0 && self.queue.len() >= self.capacity {
            return (false, CODE_QUOTA_EXCEEDED, normalized.message_id.clone());
        }
        // **可靠消息先落库** ✓（Q13 ✓）
        if normalized.message_type == TYPE_RELIANT {
            self.stored.insert(
                normalized.message_id.clone(),
                Stored {
                    message: normalized.clone(),
                    status: STATUS_PENDING,
                    try_count: 0,
                },
            );
        }
        self.queue.push(normalized.clone());
        self.seen.insert(normalized.message_id.clone());
        if normalized.message_type == TYPE_RELIANT {
            if let Some(entry) = self.stored.get_mut(&normalized.message_id) {
                entry.status = STATUS_SENT;
            }
        }
        (true, CODE_OK, normalized.message_id)
    }

    /// 批量发 ✓（Q11 ✓）。
    pub fn send_batch(&mut self, messages: &[Message]) -> (bool, &'static str, Vec<String>, Vec<String>) {
        if !normalize_batch_size(messages.len()) {
            return (false, CODE_INVALID_PARAM, Vec::new(), Vec::new());
        }
        let mut ids = Vec::new();
        let mut failed = Vec::new();
        let mut code = CODE_OK;
        for message in messages {
            let (success, send_code, message_id) = self.send(Some(message));
            if !success {
                code = send_code;
                failed.push(message_id);
                continue;
            }
            ids.push(message_id);
        }
        (code == CODE_OK, code, ids, failed)
    }

    /// 消费 ✓（Q12 ✓）。
    pub fn consume(&mut self, topic: &str, routing_key: &str, tag: &str) -> Vec<Message> {
        let mut out = Vec::new();
        let mut kept = Vec::new();
        for message in self.queue.drain(..) {
            let matched = (topic.is_empty() || message.topic == topic)
                && (routing_key.is_empty() || message.routing_key == routing_key)
                && (tag.is_empty() || message.tag == tag);
            if !matched {
                kept.push(message);
                continue;
            }
            if self.acked.contains(&message.message_id) {
                // 已确认 → **不再重复消费** ✓（Q19 ✓）
                continue;
            }
            out.push(message);
        }
        self.queue = kept;
        out
    }

    /// 确认 ✓（Q19 ✓ —— **幂等** ✓）。
    pub fn ack(&mut self, message_id: &str) -> &'static str {
        self.acked.insert(message_id.to_string());
        CODE_OK
    }

    /// 重试 ✓（Q15/Q14 ✓）。
    pub fn retry(&mut self, message_id: &str) -> &'static str {
        let entry = match self.stored.get_mut(message_id) {
            Some(entry) => entry,
            None => return CODE_INVALID_PARAM,
        };
        if entry.try_count >= MAX_RETRY {
            return CODE_DELIVERY_FAILED;
        }
        entry.try_count += 1;
        if can_transit(entry.status, STATUS_PENDING) {
            entry.status = STATUS_PENDING;
        }
        // 重试**不生成新消息 ID** ✓（Q15 ✓）
        let message = entry.message.clone();
        self.queue.push(message);
        CODE_OK
    }

    /// 取**落库那一刻的状态** ✓（Q13/Q14 ✓ —— 恒为 `PENDING` ✓）。
    pub fn initial_status(&self, message_id: &str) -> Option<&'static str> {
        if self.stored.contains_key(message_id) {
            Some(STATUS_PENDING)
        } else {
            None
        }
    }

    /// 取**当前状态** ✓（Q14 ✓）。
    pub fn status(&self, message_id: &str) -> Option<&'static str> {
        self.stored.get(message_id).map(|entry| entry.status)
    }

    /// 取**队列长度** ✓（Q20 ✓）。
    pub fn queue_size(&self) -> usize {
        self.queue.len()
    }
}
