//! 分布式事务与锁 ✓ —— 对齐家族规范 D01~D20 ✓。
//!
//! - [`lock`]：分布式锁 ✓（不可重入 ✓ 租约过期 ✓ 释放恰好一次 ✓）
//! - [`transaction`]：TCC 与 Saga ✓（阶段日志 ✓ 幂等 ✓ 逆序补偿 ✓）
//! - [`snowflake`]：分布式 ID ✓（逐位一致 ✓ 回拨容忍 5 秒 ✓ 机器号分配 ✓）

pub mod lock;
pub mod snowflake;
pub mod transaction;

pub use lock::{LockHandle, MemoryLock};
pub use snowflake::{
    sequence_of, timestamp_of, worker_id_of, Clock, ClockBackwards, MemoryWorkerIdAllocator,
    Snowflake, SystemClock, WorkerIdAllocator, EPOCH, MAX_BACKWARDS_MS, MAX_SEQUENCE, MAX_WORKER,
    SEQUENCE_BITS, WORKER_BITS,
};
pub use transaction::{MemoryTxLog, Saga, SagaState, SagaStep, Tcc, TccParticipant, TccResult, TxLog};
