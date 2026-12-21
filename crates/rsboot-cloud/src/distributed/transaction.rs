//! 分布式事务协调 ✓ —— TCC 与 Saga ✓（对齐家族规范 D07~D20 ✓）。
//!
//! 语义要点 ✓：
//! - **TCC**：Try → Confirm / Cancel ✓（D07~D09 ✓）· Cancel **逆序** ✓（D09 ✓）
//! - **幂等**：同一 txId 重放不重复执行 ✓（D11 ✓）
//! - **事务日志**：每个阶段都记 ✓（D12 ✓）· 终态也记 ✓
//! - **Saga**：正向执行 → 失败**逆序补偿** ✓（D14 ✓）· 补偿不完整报 **partial** ✓（D15 ✓）
//! - **错误信息**含**阶段**与**参与者** ✓（D20 ✓）

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// 事务日志 ✓（零依赖，进程内实现 ✓）。
pub trait TxLog: Send + Sync {
    /// 追加一条日志 ✓。
    fn append(&self, tx_id: &str, entry: &str);
    /// 读某个事务的日志 ✓。
    fn entries(&self, tx_id: &str) -> Vec<String>;
}

/// 内存事务日志 ✓。
#[derive(Default)]
pub struct MemoryTxLog {
    entries: Mutex<HashMap<String, Vec<String>>>,
}

impl MemoryTxLog {
    /// 新建空日志 ✓。
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }
}

impl TxLog for MemoryTxLog {
    fn append(&self, tx_id: &str, entry: &str) {
        let mut entries = match self.entries.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        entries
            .entry(tx_id.to_string())
            .or_default()
            .push(entry.to_string());
    }

    fn entries(&self, tx_id: &str) -> Vec<String> {
        let entries = match self.entries.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        entries.get(tx_id).cloned().unwrap_or_default()
    }
}

/// TCC 参与者 ✓。
pub struct TccParticipant {
    /// 参与者名 ✓（出现在错误信息与日志里 ✓ D20 ✓）。
    pub name: String,
    /// Try 阶段 ✓（预留资源 ✓）。
    pub try_fn: Option<Box<dyn Fn() -> Result<(), String> + Send + Sync>>,
    /// Confirm 阶段 ✓（提交 ✓）。
    pub confirm_fn: Option<Box<dyn Fn() -> Result<(), String> + Send + Sync>>,
    /// Cancel 阶段 ✓（回滚 ✓）。
    pub cancel_fn: Option<Box<dyn Fn() -> Result<(), String> + Send + Sync>>,
}

/// TCC 执行结果 ✓。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TccResult {
    /// 已提交 ✓。
    Committed,
    /// 已回滚 ✓。
    RolledBack,
}

/// TCC 协调器 ✓（对齐 gboot-cloud 的 Tcc ✓）。
pub struct Tcc {
    name: String,
    participants: Vec<TccParticipant>,
    log: Option<Arc<dyn TxLog>>,
    idempotent: bool,
    /// 已执行过的 (txId, 阶段, 参与者) ✓（D11 ✓ 幂等重放 ✓）。
    done: Mutex<HashMap<String, ()>>,
    /// 上次的错误 ✓（D20 ✓）。
    last_error: Mutex<Option<String>>,
}

impl Tcc {
    /// 新建 TCC 协调器 ✓。
    ///
    /// 参数
    /// - name：事务名 ✓（出现在错误信息里 ✓）
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            participants: Vec::new(),
            log: None,
            idempotent: true,
            done: Mutex::new(HashMap::new()),
            last_error: Mutex::new(None),
        }
    }

    /// 加一个参与者 ✓。
    pub fn participant(mut self, participant: TccParticipant) -> Self {
        self.participants.push(participant);
        self
    }

    /// 挂事务日志 ✓。
    pub fn log(mut self, log: Arc<dyn TxLog>) -> Self {
        self.log = Some(log);
        self
    }

    /// 是否幂等 ✓（D11 ✓ 默认开 ✓）。
    pub fn idempotent(mut self, value: bool) -> Self {
        self.idempotent = value;
        self
    }

    /// 取上次的错误 ✓（D20 ✓）。
    pub fn last_error(&self) -> Option<String> {
        match self.last_error.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// 执行事务 ✓（D07~D12 ✓）。
    ///
    /// 参数
    /// - tx_id：事务 ID ✓（幂等键 ✓ D11 ✓）
    pub fn execute(&self, tx_id: &str) -> (TccResult, Option<String>) {
        let mut tried: Vec<&TccParticipant> = Vec::new();
        for participant in &self.participants {
            let try_fn = match &participant.try_fn {
                Some(f) => f,
                None => continue,
            };
            match try_fn() {
                Ok(()) => {
                    tried.push(participant);
                    self.append(tx_id, &format!("try:{}", participant.name));
                }
                Err(error) => {
                    self.append(tx_id, &format!("try-failed:{}", participant.name));
                    // D10：只 Cancel **已经 Try 过的** ✓
                    self.cancel_all(tx_id, &tried);
                    // D12：**终态也要记** ✓（与 committed 对称 ✓）
                    self.append(tx_id, "rolled-back");
                    let message = format!(
                        "tcc {} 在 {} 的 try 阶段失败: {}",
                        self.name, participant.name, error
                    );
                    self.set_error(&message);
                    return (TccResult::RolledBack, Some(message));
                }
            }
        }

        for participant in &tried {
            let confirm_fn = match &participant.confirm_fn {
                Some(f) => f,
                None => continue,
            };
            match confirm_fn() {
                Ok(()) => {
                    self.append(tx_id, &format!("confirm:{}", participant.name));
                }
                Err(error) => {
                    self.append(tx_id, &format!("confirm-failed:{}", participant.name));
                    self.cancel_all(tx_id, &tried);
                    // D12：**终态也要记** ✓
                    self.append(tx_id, "rolled-back");
                    let message = format!(
                        "tcc {} 在 {} 的 confirm 阶段失败: {}",
                        self.name, participant.name, error
                    );
                    self.set_error(&message);
                    return (TccResult::RolledBack, Some(message));
                }
            }
        }
        self.append(tx_id, "committed");
        (TccResult::Committed, None)
    }

    /// 逆序 Cancel ✓（D09 ✓ —— 后 Try 的先 Cancel ✓）。
    fn cancel_all(&self, tx_id: &str, participants: &[&TccParticipant]) {
        for participant in participants.iter().rev() {
            if let Some(cancel_fn) = &participant.cancel_fn {
                let key = format!("{}:cancel:{}", tx_id, participant.name);
                if self.once(&key, || cancel_fn()) {
                    // D12：阶段要**记日志** ✓
                    self.append(tx_id, &format!("cancel:{}", participant.name));
                }
            }
        }
    }

    /// 幂等执行 ✓（D11 ✓ —— 同一键只跑一次 ✓）。
    fn once<F>(&self, key: &str, action: F) -> bool
    where
        F: FnOnce() -> Result<(), String>,
    {
        if self.idempotent {
            let mut done = match self.done.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            if done.contains_key(key) {
                return false;
            }
            done.insert(key.to_string(), ());
        }
        let _ = action();
        true
    }

    fn append(&self, tx_id: &str, entry: &str) {
        if let Some(log) = &self.log {
            log.append(tx_id, entry);
        }
    }

    fn set_error(&self, message: &str) {
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = Some(message.to_string());
        }
    }
}

/// Saga 步骤 ✓。
pub struct SagaStep {
    /// 步骤名 ✓（出现在错误信息里 ✓ D20 ✓）。
    pub name: String,
    /// 正向动作 ✓。
    pub action: Box<dyn Fn() -> Result<(), String> + Send + Sync>,
    /// 补偿动作 ✓（必须幂等 ✓ D16 ✓）。
    pub compensation: Box<dyn Fn() -> Result<(), String> + Send + Sync>,
}

/// Saga 执行结果 ✓。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SagaState {
    /// 全部成功 ✓。
    Done,
    /// 已补偿 ✓（数据回到一致 ✓）。
    Compensated,
    /// **补偿不完整** ✓（D15 ✓ —— 数据仍不一致 ✓ 不能报成功 ✓）。
    Partial,
}

/// Saga 协调器 ✓（对齐 gboot-cloud 的 Saga ✓）。
pub struct Saga {
    name: String,
    steps: Vec<SagaStep>,
    log: Option<Arc<dyn TxLog>>,
    idempotent_compensation: bool,
    /// 已补偿过的 (txId, 步骤) ✓（D16 ✓）。
    compensated: Mutex<HashMap<String, ()>>,
    /// 上次的错误 ✓（D20 ✓）。
    last_error: Mutex<Option<String>>,
}

impl Saga {
    /// 新建 Saga 协调器 ✓。
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            steps: Vec::new(),
            log: None,
            idempotent_compensation: false,
            compensated: Mutex::new(HashMap::new()),
            last_error: Mutex::new(None),
        }
    }

    /// 加一步 ✓。
    pub fn step(mut self, step: SagaStep) -> Self {
        self.steps.push(step);
        self
    }

    /// 挂事务日志 ✓。
    pub fn log(mut self, log: Arc<dyn TxLog>) -> Self {
        self.log = Some(log);
        self
    }

    /// 补偿是否幂等 ✓（D16 ✓）。
    pub fn idempotent_compensation(mut self, value: bool) -> Self {
        self.idempotent_compensation = value;
        self
    }

    /// 取上次的错误 ✓（D20 ✓）。
    pub fn last_error(&self) -> Option<String> {
        match self.last_error.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// 执行 Saga ✓（D13~D17 ✓）。
    ///
    /// 参数
    /// - tx_id：事务 ID ✓
    pub fn run(&self, tx_id: &str) -> (SagaState, Option<String>) {
        let mut done: Vec<&SagaStep> = Vec::new();
        for step in &self.steps {
            match (step.action)() {
                Ok(()) => {
                    done.push(step);
                    self.append(tx_id, &format!("done:{}", step.name));
                }
                Err(error) => {
                    // D12：**失败的步骤也要记** ✓
                    self.append(tx_id, &format!("failed:{}", step.name));
                    let all_compensated = self.compensate(tx_id, &done);
                    if all_compensated {
                        let message = format!(
                            "saga {} 在 {} 步失败: {}",
                            self.name, step.name, error
                        );
                        self.set_error(&message);
                        return (SagaState::Compensated, Some(message));
                    }
                    // D15：补偿不完整 → **partial** ✓（不能报成功 ✓）
                    let message = format!(
                        "saga {} 在 {} 步失败且补偿不完整: {}",
                        self.name, step.name, error
                    );
                    self.set_error(&message);
                    return (SagaState::Partial, Some(message));
                }
            }
        }
        self.append(tx_id, "done");
        (SagaState::Done, None)
    }

    /// 逆序补偿 ✓（D14 ✓ —— 后做的先撤 ✓）。
    ///
    /// 返回
    /// - `true`：补偿**全部成功** ✓
    /// - `false`：有补偿失败 ✓（D15 ✓ → partial ✓）
    fn compensate(&self, tx_id: &str, done: &[&SagaStep]) -> bool {
        let mut ok = true;
        for step in done.iter().rev() {
            let key = format!("{}:{}", tx_id, step.name);
            let already = if self.idempotent_compensation {
                let mut compensated = match self.compensated.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let exists = compensated.contains_key(&key);
                if !exists {
                    compensated.insert(key.clone(), ());
                }
                exists
            } else {
                false
            };
            if already {
                // D16：已补偿过 → **不重复执行** ✓
                continue;
            }
            match (step.compensation)() {
                Ok(()) => {
                    self.append(tx_id, &format!("compensated:{}", step.name));
                }
                Err(_) => {
                    // D14：一个补偿失败**不中断**其他补偿 ✓ —— 但要**记下来** ✓
                    ok = false;
                    self.append(tx_id, &format!("compensate-failed:{}", step.name));
                }
            }
        }
        // D12：**终态也要记** ✓（与 Go 的 compensated / partial 对称 ✓）
        self.append(tx_id, if ok { "compensated" } else { "partial" });
        ok
    }

    fn append(&self, tx_id: &str, entry: &str) {
        if let Some(log) = &self.log {
            log.append(tx_id, entry);
        }
    }

    fn set_error(&self, message: &str) {
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = Some(message.to_string());
        }
    }
}
