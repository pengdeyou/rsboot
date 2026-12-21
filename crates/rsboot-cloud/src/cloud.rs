//! 装配门面：Cloud.mono() / Cloud.micro(registry)（对齐 gboot-cloud 的 cloud.go）。
//!
//! 上层调用方式一致 —— 单体与微服务只差「注册中心 + 均衡策略」这一层。
//! 传输复用核心 `rsboot::Service`（连接池 + 熔断 + 重试都在那里），这里不重造 HTTP 栈。

use crate::balancer::{Balancer, RoundRobin};
use crate::instance::Instance;
use crate::registry::{MemoryRegistry, Registry};
use crate::resilience::Resilience;
use rsboot::{Answer, Service, ServiceConfig, ServiceError};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// 单调装配：所有实例都是本地地址（进程内直连语义，用地址解析）。
pub fn mono() -> Cloud {
    Cloud::new(Arc::new(MemoryRegistry::new()))
}

/// 微服务装配：给定注册中心。
pub fn micro(registry: Arc<dyn Registry>) -> Cloud {
    Cloud::new(registry)
}

/// 云门面。
pub struct Cloud {
    registry: Arc<dyn Registry>,
    balancer: Box<dyn Balancer>,
    resilience: Option<Arc<Resilience>>,
    // 服务名 -> 已解析的 Service（连接池复用）
    services: std::sync::Mutex<HashMap<String, Arc<Service>>>,
    timeout: Duration,
}

impl Cloud {
    pub fn new(registry: Arc<dyn Registry>) -> Self {
        Self {
            registry,
            balancer: Box::new(RoundRobin::default()),
            resilience: None,
            services: std::sync::Mutex::new(HashMap::new()),
            timeout: Duration::from_secs(3),
        }
    }

    pub fn with_balancer(mut self, b: impl Balancer + 'static) -> Self {
        self.balancer = Box::new(b);
        self
    }

    pub fn with_resilience(mut self, r: Arc<Resilience>) -> Self {
        self.resilience = Some(r);
        self
    }

    pub fn with_timeout(mut self, d: Duration) -> Self {
        self.timeout = d;
        self
    }

    pub fn registry(&self) -> &Arc<dyn Registry> {
        &self.registry
    }

    /// 按服务名挑一个健康实例。
    pub fn pick(&self, service: &str) -> Option<Arc<Instance>> {
        let instances = self.registry.instances(service);
        self.balancer.pick(&instances)
    }

    /// 拿一个 Service（连接池按实例地址缓存）。
    fn service_for(&self, instance: &Instance) -> Arc<Service> {
        let mut services = self.services.lock().unwrap();
        if let Some(svc) = services.get(&instance.id) {
            return svc.clone();
        }
        let mut cfg = ServiceConfig::from_url(&instance.service, &instance.uri())
            .expect("实例地址一定是合法 http://host:port");
        cfg.timeout = self.timeout;
        let svc = Service::new(cfg);
        services.insert(instance.id.clone(), svc.clone());
        svc
    }

    /// 发一次调用：选实例 → 拼路径 → 走核心 Service。
    /// 韧性套件按服务名套上去（限流 / 隔离 / 重试）。
    pub fn call(
        &self,
        method: &str,
        service: &str,
        path: &str,
        body: Option<&[u8]>,
        headers: &[(String, String)],
    ) -> Result<Answer, ServiceError> {
        let run = || -> Result<Answer, ServiceError> {
            let instance = self
                .pick(service)
                .ok_or_else(|| ServiceError::Config(format!("服务 {} 没有健康实例", service)))?;
            let svc = self.service_for(&instance);
            let mut call = match method.to_ascii_uppercase().as_str() {
                "GET" => svc.get(path),
                "POST" => svc.post(path),
                "PUT" => svc.put(path),
                "PATCH" => svc.patch(path),
                "DELETE" => svc.delete(path),
                other => {
                    return Err(ServiceError::Config(format!("不支持的方法: {other}")));
                }
            };
            for (k, v) in headers {
                call = call.header(k, v);
            }
            if let Some(b) = body {
                call = call.text_body(String::from_utf8_lossy(b));
            }
            call.send()
        };

        if let Some(resilience) = &self.resilience {
            // 韧性套件：限流 / 隔离 / 重试。被拒时返回 Config 错误。
            resilience.call_simple(service, run, |reason| {
                ServiceError::Config(format!("服务 {} 被韧性策略拒绝: {}", service, reason))
            })
        } else {
            run()
        }
    }

    /// 便捷 GET（JSON 反序列化）。
    pub fn get<T: serde::de::DeserializeOwned>(
        &self,
        service: &str,
        path: &str,
    ) -> Result<T, ServiceError> {
        self.call("GET", service, path, None, &[])?.json()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::Instance;

    #[test]
    fn mono_pick_round_robin() {
        let cloud = mono();
        cloud.registry().register(Instance::of("user", "h1", 1));
        cloud.registry().register(Instance::of("user", "h2", 2));
        let a = cloud.pick("user").unwrap().host.clone();
        let b = cloud.pick("user").unwrap().host.clone();
        assert_ne!(a, b);
    }

    #[test]
    fn pick_empty_service_is_none() {
        let cloud = mono();
        assert!(cloud.pick("missing").is_none());
    }

    #[test]
    fn call_on_empty_returns_config_error() {
        let cloud = mono();
        let err = cloud.call("GET", "missing", "/", None, &[]).unwrap_err();
        assert!(matches!(err, ServiceError::Config(_)));
    }
}
