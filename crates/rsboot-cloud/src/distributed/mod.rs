//! 分布式事务与锁 ✓ —— 对齐家族规范 D01~D20 ✓。
//!
//! - [`lock`]：分布式锁 ✓（不可重入 ✓ 租约过期 ✓ 释放恰好一次 ✓）
//! - [`transaction`]：TCC 与 Saga ✓（阶段日志 ✓ 幂等 ✓ 逆序补偿 ✓）

pub mod lock;
pub mod transaction;

pub use lock::{LockHandle, MemoryLock};
pub use transaction::{MemoryTxLog, Saga, SagaState, SagaStep, Tcc, TccParticipant, TccResult, TxLog};
