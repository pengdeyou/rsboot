//! rsboot-cloud —— rsboot 的微服务内核。
//!
//! 对齐 gboot 家族的 `gboot-cloud`：**核心包不碰网络** —— 连接池 / 熔断 / 重试
//! 在核心 `rsboot::service` 里，这里只做**多实例编排**：注册发现、负载均衡、
//! 灰度、染色、韧性、幂等、分布式锁、protobuf 编解码。
//!
//! ```
//! use rsboot_cloud::{micro, Instance, MemoryRegistry, Registry};
//! use std::sync::Arc;
//!
//! let reg = Arc::new(MemoryRegistry::new());
//! reg.register(Instance::of("user", "127.0.0.1", 8080));
//! let cloud = micro(reg);
//! assert!(cloud.pick("user").is_some());
//! ```
//!
//! 分层（与核心的边界）：
//! - `rsboot`（核心）：路由 / 绑定 / 校验 / 单服务调用 / HTTP 运行时
//! - `rsboot-cloud`（本包）：注册发现 / 均衡 / 灰度 / 染色 / 韧性 / protobuf
//! - `rsboot-server`（姊妹包）：服务器运行时（排水 / 优雅退出）

pub mod balancer;
pub mod breaker;
pub mod bytes;
pub mod cloud;
pub mod config;
pub mod distributed;
pub mod etcd;
pub mod grpc;
pub mod http2;
pub mod instance;
pub mod protobuf;
pub mod registry;
pub mod resilience;
pub mod traffic;

pub use balancer::{Balancer, Canary, HashRing, LeastConn, Random, RoundRobin, Weighted};
pub use breaker::{Breaker, BreakerOpenError, BreakerState};
pub use bytes::{
    from_base64, from_hex, to_base64, to_hex, unwrap as unwrap_bytes_value, unwrap_bytes,
    unwrap_map as unwrap_bytes_map, utf8 as bytes_utf8, wrap as wrap_bytes_value,
    wrap_map as wrap_bytes_map, Base64Error, BytesValue, HexError, BYTES_MARK,
};
pub use config::{
    config_version, ConfigClient, ConfigEvent, ConfigEventType, ConfigSource, EnvConfigSource,
    MappingConfigSource,
};
pub use distributed::{
    sequence_of, timestamp_of, worker_id_of, ClockBackwards, LockHandle, MemoryLock,
    MemoryTxLog, MemoryWorkerIdAllocator, Saga, SagaState, SagaStep, Snowflake, Tcc,
    TccParticipant, TccResult, TxLog, WorkerIdAllocator,
};
pub use etcd::{EtcdClient, EtcdRegistry, EtcdTransport, H2cTransport};
pub use cloud::{micro, mono, Cloud};
pub use instance::Instance;
pub use protobuf::{
    decode as proto_decode, encode as proto_encode, CONTENT_TYPE as PROTO_CONTENT_TYPE,
    FieldSpec, MessageSpec, ProtoError, Wire,
};
pub use registry::{FuncRegistry, MemoryRegistry, Registry};
pub use resilience::{Bulkhead, Limiter, Policy, Resilience, Retry};
pub use traffic::{TrafficContext, KEY_HEADER, TAG_HEADER, VERSION_HEADER};

/// 版本号。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
