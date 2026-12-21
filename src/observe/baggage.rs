//! 跨服务携带的业务上下文 ✓ —— 行为规范 T19 ✓。
//!
//! 格式：`key1=value1,key2=value2` ✓。
//!
//! **只放安全信息** ✓ —— baggage 会出现在**每一个**下游请求里 ✓。

use std::collections::BTreeMap;

/// baggage 头名 ✓（T19 ✓）。
pub const BAGGAGE_HEADER: &str = "baggage";

/// 跨服务携带的业务上下文 ✓（T19 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Baggage {
    values: BTreeMap<String, String>,
}

impl Baggage {
    /// 新建一份 baggage ✓（T19 ✓）。
    pub fn new() -> Self {
        Baggage {
            values: BTreeMap::new(),
        }
    }

    /// 设置一项 ✓（T19 ✓）—— 空键忽略 ✓（T20 ✓ 同口径 ✓）。
    pub fn set(&mut self, key: &str, value: &str) -> &mut Self {
        if key.is_empty() {
            return self;
        }
        self.values.insert(key.to_string(), value.to_string());
        self
    }

    /// 取一项 ✓（T19 ✓）。
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(|value| value.as_str())
    }

    /// 复制一份 ✓（T19 ✓ 透传时不能改到原对象 ✓）。
    pub fn copy(&self) -> Baggage {
        Baggage {
            values: self.values.clone(),
        }
    }

    /// 拼成头 ✓（T19 ✓）—— 按 key 排序 ✓ 输出要确定性 ✓。
    pub fn format(&self) -> String {
        self.values
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<String>>()
            .join(",")
    }

    /// 解析 baggage 头 ✓（T19 ✓）。
    pub fn parse(header: &str) -> Baggage {
        let mut out = Baggage::new();
        for pair in header.split(',') {
            let pair = pair.trim();
            if pair.is_empty() {
                continue;
            }
            match pair.find('=') {
                Some(index) if index > 0 => {
                    let key = pair[..index].trim();
                    if key.is_empty() {
                        continue;
                    }
                    let value = pair[index + 1..].trim();
                    out.values.insert(key.to_string(), value.to_string());
                }
                _ => continue,
            }
        }
        out
    }
}
