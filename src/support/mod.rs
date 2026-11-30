//! 支撑工具：不依赖任何其他模块的叶子工具。
//!
//! 放在这里的东西必须满足两条：不 use `web`/`runtime`，且**不是**业务概念。
//! 它是依赖图的最底层，谁都可以用，它不依赖谁。

#[path = "Redact.rs"]

pub mod redact;
#[cfg(feature = "tc-alloc")]
#[path = "TcAlloc.rs"]
pub mod tcache;
