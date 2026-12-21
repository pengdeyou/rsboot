//! 服务实例：注册发现的最小单位（对齐 gboot-cloud / jboot-cloud 的 ServiceInstance）。
//!
//! 健康状态可变，所以实例用 `Arc` 共享：`RwLock<bool>` 让探针改、均衡器读看到同一份。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// 一个服务实例。
#[derive(Debug)]
pub struct Instance {
    /// 实例标识：`service:host:port`，注销按它来。
    pub id: String,
    /// 服务名。
    pub service: String,
    /// 主机。
    pub host: String,
    /// 端口。
    pub port: u16,
    /// 权重（≤0 视为 1）。
    pub weight: u32,
    /// 附加信息（版本 / 区域 / 标签 —— 染色与灰度从这里取值）。
    pub metadata: HashMap<String, String>,
    healthy: AtomicBool,
}

impl Instance {
    /// 新建实例。weight ≤ 0 视为 1。
    pub fn new(
        service: impl Into<String>,
        host: impl Into<String>,
        port: u16,
        weight: u32,
        metadata: HashMap<String, String>,
    ) -> Arc<Self> {
        let service = service.into();
        let host = host.into();
        let id = format!("{}:{}:{}", service, host, port);
        Arc::new(Self {
            id,
            service,
            host,
            port,
            weight: if weight == 0 { 1 } else { weight },
            metadata,
            healthy: AtomicBool::new(true),
        })
    }

    /// 便捷构造：不带元数据。
    pub fn of(service: &str, host: &str, port: u16) -> Arc<Self> {
        Self::new(service, host, port, 1, HashMap::new())
    }

    /// 实例地址：`http://host:port`。
    pub fn uri(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    /// 健康状态。
    pub fn healthy(&self) -> bool {
        self.healthy.load(Ordering::Relaxed)
    }

    /// 设置健康状态（探针与注册中心用）。
    pub fn set_healthy(&self, healthy: bool) {
        self.healthy.store(healthy, Ordering::Relaxed);
    }

    /// 取元数据项。
    pub fn meta(&self, key: &str) -> Option<&str> {
        self.metadata.get(key).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_uri_and_id() {
        let i = Instance::of("user", "127.0.0.1", 8080);
        assert_eq!(i.uri(), "http://127.0.0.1:8080");
        assert_eq!(i.id, "user:127.0.0.1:8080");
        assert!(i.healthy());
    }

    #[test]
    fn instance_health_is_shared_via_arc() {
        let i = Instance::of("user", "h", 1);
        let clone = i.clone();
        i.set_healthy(false);
        assert!(!clone.healthy());
    }

    #[test]
    fn instance_weight_zero_becomes_one() {
        let i = Instance::new("s", "h", 1, 0, HashMap::new());
        assert_eq!(i.weight, 1);
    }
}
