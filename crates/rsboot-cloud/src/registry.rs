//! 注册中心：按服务名发现实例（对齐 gboot-cloud 的 Registry / MemoryRegistry / FuncRegistry）。
//!
//! `Registry` 是 trait：`MemoryRegistry` 内存实现，`FuncRegistry` 接外部注册中心的口子
//! （Nacos / Consul / etcd 可以在外面实现这个 trait 接进来）。

use crate::instance::Instance;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::RwLock;

/// 注册中心契约。
pub trait Registry: Send + Sync {
    /// 注册一个实例。
    fn register(&self, instance: Arc<Instance>);
    /// 按 ID 注销。
    fn deregister(&self, id: &str);
    /// 健康实例（均衡器用这个）。
    fn instances(&self, service: &str) -> Vec<Arc<Instance>>;
    /// 全部实例（含不健康 —— 运维排障用）。
    fn all_instances(&self, service: &str) -> Vec<Arc<Instance>>;
    /// 按 ID 查单个实例。
    fn instance(&self, id: &str) -> Option<Arc<Instance>>;
    /// 所有服务名。
    fn services(&self) -> Vec<String>;
    /// 改健康状态。
    fn health(&self, id: &str, healthy: bool);
}

/// 内存注册中心。
pub struct MemoryRegistry {
    // service -> id -> instance
    services: RwLock<HashMap<String, HashMap<String, Arc<Instance>>>>,
}

impl MemoryRegistry {
    pub fn new() -> Self {
        Self {
            services: RwLock::new(HashMap::new()),
        }
    }

    /// 从初始表构造（对齐 Go 的 `NewMemoryRegistry(map[string][]*Instance)`）。
    pub fn with(initial: HashMap<String, Vec<Arc<Instance>>>) -> Self {
        let r = Self::new();
        for (service, instances) in initial {
            for instance in instances {
                r.register(instance);
            }
        }
        r
    }
}

impl Default for MemoryRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl Registry for MemoryRegistry {
    fn register(&self, instance: Arc<Instance>) {
        let mut all = self.services.write().unwrap();
        all.entry(instance.service.clone())
            .or_default()
            .insert(instance.id.clone(), instance);
    }

    fn deregister(&self, id: &str) {
        let mut all = self.services.write().unwrap();
        let mut empty_service = None;
        for (service, instances) in all.iter_mut() {
            if instances.remove(id).is_some() {
                if instances.is_empty() {
                    empty_service = Some(service.clone());
                }
                break;
            }
        }
        if let Some(service) = empty_service {
            all.remove(&service);
        }
    }

    fn instances(&self, service: &str) -> Vec<Arc<Instance>> {
        let all = self.services.read().unwrap();
        match all.get(service) {
            None => Vec::new(),
            Some(instances) => instances
                .values()
                .filter(|i| i.healthy())
                .cloned()
                .collect(),
        }
    }

    fn all_instances(&self, service: &str) -> Vec<Arc<Instance>> {
        let all = self.services.read().unwrap();
        all.get(service)
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default()
    }

    fn instance(&self, id: &str) -> Option<Arc<Instance>> {
        let all = self.services.read().unwrap();
        all.values()
            .flat_map(|m| m.values())
            .find(|i| i.id == id)
            .cloned()
    }

    fn services(&self) -> Vec<String> {
        let all = self.services.read().unwrap();
        let mut names: Vec<String> = all.keys().cloned().collect();
        names.sort();
        names
    }

    fn health(&self, id: &str, healthy: bool) {
        if let Some(instance) = self.instance(id) {
            instance.set_healthy(healthy);
        }
    }
}

/// 函数式注册中心：把外部注册中心的解析函数接进来。
pub struct FuncRegistry {
    resolver: Box<dyn Fn(&str) -> Vec<Arc<Instance>> + Send + Sync>,
}

impl FuncRegistry {
    pub fn new<F>(resolver: F) -> Self
    where
        F: Fn(&str) -> Vec<Arc<Instance>> + Send + Sync + 'static,
    {
        Self {
            resolver: Box::new(resolver),
        }
    }
}

impl Registry for FuncRegistry {
    fn register(&self, _instance: Arc<Instance>) {}
    fn deregister(&self, _id: &str) {}
    fn instances(&self, service: &str) -> Vec<Arc<Instance>> {
        (self.resolver)(service)
            .into_iter()
            .filter(|i| i.healthy())
            .collect()
    }
    fn all_instances(&self, service: &str) -> Vec<Arc<Instance>> {
        (self.resolver)(service)
    }
    fn instance(&self, _id: &str) -> Option<Arc<Instance>> {
        None
    }
    fn services(&self) -> Vec<String> {
        Vec::new()
    }
    fn health(&self, _id: &str, _healthy: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_discover_and_health() {
        let r = MemoryRegistry::new();
        r.register(Instance::of("user", "h1", 1));
        r.register(Instance::of("user", "h2", 2));
        assert_eq!(r.instances("user").len(), 2);
        assert_eq!(r.services(), vec!["user"]);

        let id = Instance::of("user", "h1", 1).id.clone();
        r.health(&id, false);
        assert_eq!(r.instances("user").len(), 1);
        assert_eq!(r.all_instances("user").len(), 2);

        r.deregister(&id);
        assert_eq!(r.all_instances("user").len(), 1);
    }

    #[test]
    fn func_registry_filters_unhealthy() {
        let r = FuncRegistry::new(|_| {
            vec![
                Instance::of("s", "up", 1),
                {
                    let i = Instance::of("s", "down", 2);
                    i.set_healthy(false);
                    i
                },
            ]
        });
        assert_eq!(r.instances("s").len(), 1);
        assert_eq!(r.all_instances("s").len(), 2);
    }
}
