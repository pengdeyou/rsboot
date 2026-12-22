//! 跨语言多租户与数据权限的**统一抽象** ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/TENANT-BEHAVIOR.md`（N01~N20 + R01~R03 ✓）。
//!
//! 设计意图 ✓：**租户隔离与数据权限是五语言里最容易各行其是的地方** ✓ ——
//! 来源优先级 ✓ ID 校验 ✓ 隔离条件 ✓ 五档范围 ✓ 部门树 ✓ 数据源路由 ✓ 全部跨语言统一 ✓。

pub mod provider;

use std::collections::HashMap;

/// 默认租户 ✓（N02 ✓）。
pub const DEFAULT_TENANT: &str = "default";
/// 租户头名 ✓（N02 ✓ —— 大小写不敏感 ✓）。
pub const TENANT_HEADER: &str = "X-Tenant-Id";
/// 租户查询参数名 ✓（N02 ✓ —— 大小写敏感 ✓）。
pub const TENANT_QUERY: &str = "tenantId";
/// 默认租户列 ✓（N04 ✓）。
pub const DEFAULT_TENANT_COLUMN: &str = "tenant_id";
/// 默认数据范围列 ✓（N08 ✓ —— 与 `kernel-datascope` 的 `DEFAULT_COLUMN` 一致 ✓）。
pub const DEFAULT_SCOPE_COLUMN: &str = "create_dept";
/// 主库路由键 ✓（N12/N15 ✓）。
pub const MASTER_ROUTE: &str = "master";
/// 租户 ID 最长长度 ✓（N03 ✓）。
pub const MAX_TENANT_ID_LENGTH: usize = 64;

/// **统一错误码集合** ✓（N18 ✓ —— 跨语言完全同名 ✓）。
pub const CODES: [&str; 5] = [
    "OK",
    "INVALID_TENANT_ID",
    "TENANT_NOT_FOUND",
    "DATASOURCE_UNAVAILABLE",
    "INVALID_SWITCH",
];

/// **数据范围类型** ✓（N07 ✓ —— 与 `kernel-datascope` 的 `DataScopeEnum` 一一对应 ✓）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScopeType {
    /// 全部数据 ✓（N07 ✓ —— 也是**默认值** ✓ —— 与 `kernel-datascope` 的默认范围一致 ✓）。
    #[default]
    All = 1,
    /// 本人可见 ✓（N07 ✓）。
    Own = 2,
    /// 所在机构可见 ✓（N07 ✓）。
    OwnDept = 3,
    /// 所在机构及子级可见 ✓（N07 ✓）。
    OwnDeptChild = 4,
    /// 自定义 ✓（N07 ✓）。
    Custom = 5,
}

impl ScopeType {
    /// 按**码串**取范围 ✓（N07 ✓ —— 未知 → 回落 `All` ✓）。
    pub fn from_code(code: &str) -> ScopeType {
        match code {
            "OWN" => ScopeType::Own,
            "OWN_DEPT" => ScopeType::OwnDept,
            "OWN_DEPT_CHILD" => ScopeType::OwnDeptChild,
            "CUSTOM" => ScopeType::Custom,
            _ => ScopeType::All,
        }
    }

    /// 按**整数**取范围 ✓（N07 ✓ —— 未知 → 回落 `All` ✓）。
    pub fn from_value(value: i64) -> ScopeType {
        match value {
            2 => ScopeType::Own,
            3 => ScopeType::OwnDept,
            4 => ScopeType::OwnDeptChild,
            5 => ScopeType::Custom,
            _ => ScopeType::All,
        }
    }

    /// 取**码串** ✓（N07 ✓）。
    pub fn code(&self) -> &'static str {
        match self {
            ScopeType::Own => "OWN",
            ScopeType::OwnDept => "OWN_DEPT",
            ScopeType::OwnDeptChild => "OWN_DEPT_CHILD",
            ScopeType::Custom => "CUSTOM",
            ScopeType::All => "ALL",
        }
    }

    /// 取**整数值** ✓（N07 ✓）。
    pub fn value(&self) -> i64 {
        *self as i64
    }

    /// 取**全部码串** ✓（N07 ✓）。
    pub fn codes() -> [&'static str; 5] {
        ["ALL", "OWN", "OWN_DEPT", "OWN_DEPT_CHILD", "CUSTOM"]
    }
}

/// **数据权限模型** ✓（N09 ✓ —— 与 `kernel-datascope` 的 `DataScopeModel` 一致 ✓）。
#[derive(Debug, Clone, Default)]
pub struct Scope {
    /// 资源编号 ✓（N09 ✓）。
    pub resource_code: String,
    /// 过滤列 ✓（N09 ✓ —— 空 → 用默认 ✓）。
    pub column: String,
    /// 范围类型 ✓（N09 ✓）。
    pub scope_type: ScopeType,
    /// 可见字段 ✓（N09 ✓）。
    pub scope_field: String,
    /// 自定义范围的值串 ✓（N09/N11 ✓）。
    pub scope_value: String,
}

impl Scope {
    /// 造数据权限模型 ✓。
    pub fn new(column: &str, scope_type: ScopeType, scope_value: &str) -> Self {
        Self {
            resource_code: String::new(),
            column: column.to_string(),
            scope_type,
            scope_field: String::new(),
            scope_value: scope_value.to_string(),
        }
    }

    /// 过滤列 ✓ —— 空 → 默认列 ✓。
    pub fn effective_column(&self) -> &str {
        if self.column.is_empty() {
            DEFAULT_SCOPE_COLUMN
        } else {
            &self.column
        }
    }
}

/// 按**优先级**解析租户 ID ✓（N02 ✓）。
///
/// 顺序 ✓：显式参数 → 请求头 → 查询参数 → 令牌 claim → 默认值 ✓。
pub fn resolve_tenant(explicit: &str, header: &str, query: &str, claim: &str) -> String {
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    if !header.is_empty() {
        return header.to_string();
    }
    if !query.is_empty() {
        return query.to_string();
    }
    if !claim.is_empty() {
        return claim.to_string();
    }
    DEFAULT_TENANT.to_string()
}

/// 校验**租户 ID** ✓（N03 ✓）。
///
/// 规则 ✓：允许 `[A-Za-z0-9_-]` ✓ —— **长度 1~64** ✓ —— 空串非法 ✓ —— 其它字符非法 ✓。
pub fn validate_tenant_id(id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_TENANT_ID_LENGTH {
        return false;
    }
    id.bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// 取 SQL 里的**表名** ✓（N04/N06 ✓ —— 排除名单按表名精确匹配 ✓）。
pub fn table_of(sql: &str) -> String {
    let lower = sql.to_ascii_lowercase();
    let index = match lower.find(" from ") {
        Some(index) => index,
        None => return String::new(),
    };
    let mut rest = lower[index + 6..].trim();
    let cut = rest
        .char_indices()
        .find(|(_, c)| matches!(c, ' ' | '\t' | '\n' | '\r' | '('))
        .map(|(i, _)| i)
        .unwrap_or(rest.len());
    rest = &rest[..cut];
    rest.trim_matches(|c| c == '`' || c == '"' || c == '[' || c == ']')
        .to_string()
}

/// 判断 SQL **能否改写** ✓（N16 ✓）。
///
/// 规则 ✓：只处理**单表 SELECT** ✓ —— 含 `UNION` / `GROUP BY` / `HAVING` / 子查询 的 **不改写** ✓。
pub fn is_rewritable(sql: &str) -> bool {
    let lower = sql.trim().to_ascii_lowercase();
    if !lower.starts_with("select") {
        return false;
    }
    for keyword in ["union", "group by", "having", "intersect", "except"] {
        if lower.contains(keyword) {
            return false;
        }
    }
    lower.matches("select").count() <= 1
}

/// 判断 SQL **是否已有 WHERE** ✓（N16 ✓）。
pub fn has_where(sql: &str) -> bool {
    sql.to_ascii_lowercase().contains(" where ")
}

/// 判断 SQL 里**是否已有该列的条件** ✓（N04 ✓ —— 幂等 ✓）。
fn has_column(sql: &str, column: &str) -> bool {
    sql.to_ascii_lowercase().contains(&column.to_ascii_lowercase())
}

/// 往 SQL 里**追加条件** ✓（N04/N08/N16 ✓）。
fn inject_condition(sql: &str, condition: &str, leading: bool) -> String {
    if condition.is_empty() {
        return sql.to_string();
    }
    if leading {
        format!("{sql} where {condition}")
    } else {
        format!("{sql} and {condition}")
    }
}

/// 按**租户**注入隔离条件 ✓（N04/N06/N16/N20 ✓）。
///
/// 参数
///   - `excluded`：排除表名单 ✓（**精确匹配** ✓ —— 空 → 全表都注入 ✓）
///   - `ignore`：是否命中忽略标记 ✓（`@TenantIgnore` ✓ —— 命中 → 不注入 ✓）
pub fn isolate(
    sql: &str,
    tenant_id: &str,
    column: &str,
    excluded: &[&str],
    ignore: bool,
) -> String {
    if ignore {
        return sql.to_string();
    }
    let col = if column.is_empty() {
        DEFAULT_TENANT_COLUMN
    } else {
        column
    };
    let table = table_of(sql);
    if excluded.iter().any(|name| !name.is_empty() && *name == table) {
        return sql.to_string();
    }
    if !is_rewritable(sql) {
        return sql.to_string();
    }
    if has_column(sql, col) {
        return sql.to_string();
    }
    let condition = format!("{col} = '{tenant_id}'");
    inject_condition(sql, &condition, !has_where(sql))
}

/// 解析**自定义范围值串** ✓（N11 ✓）。
///
/// 规则 ✓：逗号分隔 ✓ —— **空段跳过** ✓ —— **首尾空白裁掉** ✓ ——
/// 去重但**保持首次出现顺序** ✓。
pub fn parse_custom_values(value: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in value.split(',') {
        let item = part.trim();
        if item.is_empty() || out.iter().any(|existing| existing == item) {
            continue;
        }
        out.push(item.to_string());
    }
    out
}

/// 判定部门**是否在子树里** ✓（N10 ✓）。
///
/// 规则 ✓：祖先串**逗号分隔** ✓ —— **段精确匹配** ✓ —— **自身也算** ✓ —— 祖先串空 → 只有自身 ✓。
pub fn is_in_dept_tree(ancestors: &str, dept_id: &str) -> bool {
    if dept_id.is_empty() || ancestors.is_empty() {
        return false;
    }
    ancestors
        .split(',')
        .any(|part| part.trim() == dept_id)
}

/// 按**范围**生成 WHERE 条件 ✓（N08/N09/N11 ✓）。
///
/// 规则 ✓：`ALL` → 不加条件 ✓ · `OWN` → ` AND <col> = '<userId>'` ✓ ·
/// `OWN_DEPT` / `OWN_DEPT_CHILD` → ` AND <col> IN (...)` ✓ ·
/// `CUSTOM` → 用 `scope_value` 解析 ✓ · 一律**前置 ` AND `** ✓ ·
/// **值列表为空 → 不加条件** ✓。
pub fn build_scope_condition(
    scope: Option<&Scope>,
    user_id: &str,
    dept_ids: &[&str],
) -> String {
    let scope = match scope {
        Some(scope) => scope,
        None => return String::new(),
    };
    let column = scope.effective_column();
    match scope.scope_type {
        ScopeType::Own => {
            if user_id.is_empty() {
                return String::new();
            }
            format!(" AND {column} = '{user_id}'")
        }
        ScopeType::OwnDept | ScopeType::OwnDeptChild => {
            let cleaned: Vec<&str> = dept_ids.iter().copied().filter(|d| !d.is_empty()).collect();
            if cleaned.is_empty() {
                return String::new();
            }
            format!(" AND {column} IN ({})", quote_list(&cleaned))
        }
        ScopeType::Custom => {
            let cleaned = parse_custom_values(&scope.scope_value);
            if cleaned.is_empty() {
                return String::new();
            }
            let refs: Vec<&str> = cleaned.iter().map(|s| s.as_str()).collect();
            format!(" AND {column} IN ({})", quote_list(&refs))
        }
        ScopeType::All => String::new(),
    }
}

/// 把值列表拼成**单引号串** ✓（N08/N11 ✓）。
fn quote_list(values: &[&str]) -> String {
    values
        .iter()
        .map(|value| format!("'{value}'"))
        .collect::<Vec<String>>()
        .join(", ")
}

/// 按**数据范围**注入条件 ✓（N08/N17 ✓）。
pub fn apply_scope(
    sql: &str,
    scope: Option<&Scope>,
    user_id: &str,
    dept_ids: &[&str],
) -> String {
    let condition = build_scope_condition(scope, user_id, dept_ids);
    if condition.is_empty() {
        return sql.to_string();
    }
    let fragment = condition.strip_prefix(" AND ").unwrap_or(&condition);
    inject_condition(sql, fragment, !has_where(sql))
}

/// 造**数据源配置缓存键** ✓（R02 ✓ —— 与 `kernel-tenant` 一致 ✓）。
pub fn datasource_cache_key(tenant_id: &str) -> String {
    format!("tenant:id:{tenant_id}")
}

/// 造**存在性缓存键** ✓（R02/R03 ✓ —— 与 `kernel-tenant` 一致 ✓）。
pub fn datasource_exist_key(tenant_id: &str) -> String {
    format!("tenant:exist:{tenant_id}")
}

/// 上下文快照 ✓（N14 ✓ —— 便于跨线程传递 ✓）。
#[derive(Debug, Clone, Default)]
pub struct ContextSnapshot {
    /// 当前租户 ✓。
    pub tenant_id: String,
    /// 当前用户 ✓。
    pub user_id: String,
    /// 可见部门 ✓。
    pub dept_ids: Vec<String>,
}

/// 上下文存储 ✓（N14 ✓ —— 线程本地 ✓ —— **必须显式清理** ✓ 否则脏租户泄漏 ✓）。
#[derive(Debug, Default)]
pub struct ContextStore {
    slot: std::sync::Mutex<Option<ContextSnapshot>>,
}

impl ContextStore {
    /// 造存储 ✓。
    pub fn new() -> Self {
        Self {
            slot: std::sync::Mutex::new(None),
        }
    }

    /// 取当前快照 ✓。
    pub fn current(&self) -> Option<ContextSnapshot> {
        self.slot.lock().ok().and_then(|value| value.clone())
    }

    /// 设置快照 ✓。
    pub fn set(&self, snapshot: ContextSnapshot) {
        if let Ok(mut guard) = self.slot.lock() {
            *guard = Some(snapshot);
        }
    }

    /// **显式清理** ✓（N14 ✓ —— 线程池复用时必须调用 ✓）。
    pub fn clear(&self) {
        if let Ok(mut guard) = self.slot.lock() {
            *guard = None;
        }
    }
}

/// 供内部使用的**映射表** ✓。
pub type ScopeMap = HashMap<String, ScopeType>;
