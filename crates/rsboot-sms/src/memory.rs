//! 内存 provider ✓（S01 ✓ —— 开发与测试用 ✓ 不连真实网关 ✓）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::{
    code_cache_key, constant_time_equal, generate_code, normalize_phones, validate_code_request,
    validate_phone, validate_request, Code, Provider, SmsCodeInfo, SmsError, SmsRequest, SmsResult,
    DEFAULT_CODE_LENGTH, DEFAULT_CODE_TTL, DEFAULT_MAX_ATTEMPTS, DEFAULT_RESEND_COOLDOWN,
};

struct Entry {
    code: String,
    attempts: i32,
    expire_at: i64,
    sent_at: i64,
}

/// 内存实现 ✓（S01 ✓）。
pub struct MemoryProvider {
    codes: Arc<Mutex<HashMap<String, Entry>>>,
    seq: Arc<Mutex<u64>>,
    /// 最大错误次数 ✓（S12 ✓ —— 0 取默认 ✓）。
    pub max_attempts: i32,
    /// 重发冷却（秒 ✓）✓（S13 ✓ —— 0 取默认 ✓）。
    pub cooldown: i64,
    /// 实际发送钩子 ✓ —— 供测试模拟部分失败 ✓（S18 ✓）。
    pub send_func: Option<Box<dyn Fn(&SmsRequest) -> Vec<String> + Send + Sync>>,
    /// 时钟 ✓ —— 供测试固定时间 ✓（与 Go / Python / PHP / Java 同口径 ✓）。
    clock: Arc<Mutex<Box<dyn Fn() -> i64 + Send + Sync>>>,
}

impl Default for MemoryProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryProvider {
    /// 新建内存实现 ✓。
    pub fn new() -> Self {
        Self {
            codes: Arc::new(Mutex::new(HashMap::new())),
            seq: Arc::new(Mutex::new(0)),
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            cooldown: DEFAULT_RESEND_COOLDOWN,
            send_func: None,
            clock: Arc::new(Mutex::new(Box::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|value| value.as_secs() as i64)
                    .unwrap_or(0)
            }))),
        }
    }

    /// 替换时钟 ✓ —— 供测试固定时间 ✓。
    pub fn set_clock(&mut self, clock: Box<dyn Fn() -> i64 + Send + Sync>) {
        self.clock = Arc::new(Mutex::new(clock));
    }

    /// 当前 unix 秒 ✓（可注入 ✓）。
    fn now(&self) -> i64 {
        let clock = self.clock.lock().expect("锁中毒");
        clock()
    }
}

impl Provider for MemoryProvider {
    fn send(&self, request: &SmsRequest) -> SmsResult {
        let code = validate_request(request);
        if code != Code::Ok {
            return SmsResult {
                success: false,
                code: Some(code),
                message: "请求参数不合法".to_string(),
                request_id: String::new(),
                failed_phones: Vec::new(),
            };
        }
        // S07：去重后发送 ✓（保持首次出现顺序 ✓）
        let mut normalized = request.clone();
        normalized.phones = normalize_phones(&request.phones);
        let failed = match &self.send_func {
            Some(func) => func(&normalized),
            None => Vec::new(),
        };
        let request_id = {
            let mut seq = self.seq.lock().expect("锁中毒");
            *seq += 1;
            format!("mem-{seq}")
        };
        if !failed.is_empty() {
            // S18：统一码取**第一个失败原因** ✓
            return SmsResult {
                success: false,
                code: Some(Code::Unavailable),
                message: "部分号码发送失败".to_string(),
                request_id,
                failed_phones: failed,
            };
        }
        SmsResult {
            success: true,
            code: Some(Code::Ok),
            message: "发送成功".to_string(),
            request_id,
            failed_phones: Vec::new(),
        }
    }

    fn send_code(
        &self,
        phone: &str,
        scene: &str,
        length: usize,
        ttl: i64,
    ) -> Result<SmsCodeInfo, SmsError> {
        let code = validate_code_request(phone, scene, length, ttl);
        if code != Code::Ok {
            return Err(SmsError::new(code, "验证码请求参数不合法"));
        }
        let length = if length == 0 {
            DEFAULT_CODE_LENGTH
        } else {
            length
        };
        let ttl = if ttl == 0 { DEFAULT_CODE_TTL } else { ttl };
        let value = generate_code(length)?;
        let key = code_cache_key(scene, phone);
        let now = self.now();

        let mut codes = self.codes.lock().expect("锁中毒");
        if let Some(existing) = codes.get(&key) {
            if self.cooldown > 0 && now - existing.sent_at < self.cooldown {
                // S13：冷却期内 → CODE_COOLDOWN ✓ **不重新生成** ✓
                return Err(SmsError::new(Code::CodeCooldown, "重发冷却中"));
            }
        }
        // S12：重发 → **计数重置** ✓
        codes.insert(
            key,
            Entry {
                code: value.clone(),
                attempts: 0,
                expire_at: now + ttl,
                sent_at: now,
            },
        );
        Ok(SmsCodeInfo {
            scene: scene.to_string(),
            phone: phone.to_string(),
            code: value,
            ttl,
            expires_at: now + ttl,
        })
    }

    fn verify_code(&self, phone: &str, scene: &str, code: &str) -> SmsResult {
        if !validate_phone(phone) {
            return SmsResult {
                success: false,
                code: Some(Code::InvalidPhone),
                message: "手机号非法".to_string(),
                request_id: String::new(),
                failed_phones: Vec::new(),
            };
        }
        if scene.is_empty() {
            return SmsResult {
                success: false,
                code: Some(Code::InvalidParam),
                message: "场景不能为空".to_string(),
                request_id: String::new(),
                failed_phones: Vec::new(),
            };
        }
        let key = code_cache_key(scene, phone);
        let now = self.now();
        let mut codes = self.codes.lock().expect("锁中毒");
        let entry = match codes.get_mut(&key) {
            Some(found) => found,
            None => {
                // S15：缓存里没有 → CODE_NOT_FOUND ✓（**不是** CODE_INVALID ✓）
                return SmsResult {
                    success: false,
                    code: Some(Code::CodeNotFound),
                    message: "验证码不存在".to_string(),
                    request_id: String::new(),
                    failed_phones: Vec::new(),
                };
            }
        };
        if now > entry.expire_at {
            // S11/S15：过期 → 顺手清掉 ✓
            codes.remove(&key);
            return SmsResult {
                success: false,
                code: Some(Code::CodeExpired),
                message: "验证码已过期".to_string(),
                request_id: String::new(),
                failed_phones: Vec::new(),
            };
        }
        if !constant_time_equal(&entry.code, code) {
            // S11：失败 → **保留** ✓ 还能继续试 ✓
            entry.attempts += 1;
            let limit = if self.max_attempts > 0 {
                self.max_attempts
            } else {
                DEFAULT_MAX_ATTEMPTS
            };
            if entry.attempts >= limit {
                // S12：超限 → 锁定并删除 ✓
                codes.remove(&key);
                return SmsResult {
                    success: false,
                    code: Some(Code::CodeLocked),
                    message: "错误次数超限".to_string(),
                    request_id: String::new(),
                    failed_phones: Vec::new(),
                };
            }
            return SmsResult {
                success: false,
                code: Some(Code::CodeInvalid),
                message: "验证码不匹配".to_string(),
                request_id: String::new(),
                failed_phones: Vec::new(),
            };
        }
        // S11：成功 → **立即删除** ✓（一次性 ✓）
        codes.remove(&key);
        SmsResult {
            success: true,
            code: Some(Code::Ok),
            message: "发送成功".to_string(),
            request_id: String::new(),
            failed_phones: Vec::new(),
        }
    }
}
