//! **动态数据源路由** ✓（N12/R01/R02/R03 ✓）+ **租户切换栈** ✓（N13 ✓）。

use std::collections::HashMap;

use crate::{validate_tenant_id, MASTER_ROUTE};

/// 数据源注册表 ✓（N12/R01/R03 ✓）。
pub trait DataSourceRegistry {
    /// 判断租户**是否有专属数据源** ✓（R03 ✓）。
    fn has(&self, tenant_id: &str) -> bool;
    /// 加载租户数据源 ✓（R01 ✓ —— 返回 `None` 表示失败 ✓）。
    fn load(&self, tenant_id: &str) -> Option<String>;
}

/// **动态数据源路由** ✓（N12/R01/R03 ✓）。
pub struct Router {
    registry: Option<Box<dyn DataSourceRegistry + Send + Sync>>,
    loaded: HashMap<String, String>,
    load_counts: HashMap<String, usize>,
    exist_queries: HashMap<String, usize>,
    master_route: String,
}

impl Router {
    /// 造路由 ✓。
    pub fn new(registry: Option<Box<dyn DataSourceRegistry + Send + Sync>>) -> Self {
        Self::with_master(registry, MASTER_ROUTE)
    }

    /// 造路由 ✓。
    pub fn with_master(
        registry: Option<Box<dyn DataSourceRegistry + Send + Sync>>,
        master_route: &str,
    ) -> Self {
        Self {
            registry,
            loaded: HashMap::new(),
            load_counts: HashMap::new(),
            exist_queries: HashMap::new(),
            master_route: master_route.to_string(),
        }
    }

    /// 取租户的**数据源路由** ✓（N12/R01/R03 ✓）。
    ///
    /// 规则 ✓：有专属数据源 → 路由到**自己** ✓ · 没有 → 回落**主库** ✓ ·
    /// 已加载 → **直接复用** ✓ —— **不重复加载** ✓ · 加载失败 → **回落主库** ✓。
    pub fn route(&mut self, tenant_id: &str) -> String {
        if let Some(route) = self.loaded.get(tenant_id) {
            return route.clone();
        }
        *self.load_counts.entry(tenant_id.to_string()).or_insert(0) += 1;
        let has = match &self.registry {
            Some(registry) => registry.has(tenant_id),
            None => false,
        };
        // **不存在也要计数** ✓ —— 防缓存击穿 ✓（R03 ✓）
        *self.exist_queries.entry(tenant_id.to_string()).or_insert(0) += 1;
        if !has {
            self.loaded
                .insert(tenant_id.to_string(), self.master_route.clone());
            return self.master_route.clone();
        }
        let route = self
            .registry
            .as_ref()
            .and_then(|registry| registry.load(tenant_id))
            .filter(|route| !route.is_empty())
            .unwrap_or_else(|| self.master_route.clone());
        self.loaded.insert(tenant_id.to_string(), route.clone());
        route
    }

    /// 取租户的**加载次数** ✓（R01 ✓）。
    pub fn load_count(&self, tenant_id: &str) -> usize {
        self.load_counts.get(tenant_id).copied().unwrap_or(0)
    }

    /// 取租户的**存在性查询次数** ✓（R03 ✓）。
    pub fn existence_query_count(&self, tenant_id: &str) -> usize {
        self.exist_queries.get(tenant_id).copied().unwrap_or(0)
    }
}

/// **租户切换栈** ✓（N13 ✓ —— 栈式 ✓ 退出恢复上一个 ✓）。
#[derive(Debug, Clone)]
pub struct ContextStack {
    base: String,
    stack: Vec<String>,
}

impl ContextStack {
    /// 造栈 ✓。
    pub fn new(base: &str) -> Self {
        Self {
            base: base.to_string(),
            stack: Vec::new(),
        }
    }

    /// 当前租户 ✓（N13 ✓）。
    pub fn current(&self) -> String {
        self.stack.last().cloned().unwrap_or_else(|| self.base.clone())
    }

    /// 切换到**指定租户** ✓（N13 ✓ —— **空租户非法** ✓）。
    ///
    /// :return: 统一码 ✓ —— 非法 → `INVALID_SWITCH` ✓
    pub fn switch_to(&mut self, tenant_id: &str) -> &'static str {
        if !validate_tenant_id(tenant_id) {
            return "INVALID_SWITCH";
        }
        self.stack.push(tenant_id.to_string());
        "OK"
    }

    /// 退出**一层切换** ✓（N13 ✓）。
    pub fn pop(&mut self) {
        self.stack.pop();
    }

    /// 当前嵌套层数 ✓（N13 ✓）。
    pub fn depth(&self) -> usize {
        self.stack.len()
    }
}
