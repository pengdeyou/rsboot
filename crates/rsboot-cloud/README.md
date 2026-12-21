# rsboot-cloud

> rsboot 的**微服务内核** ✓ —— 注册发现 · 负载均衡 · 灰度 · 流量染色 ·
> 熔断限流舱壁重试 · 分布式事务与锁 ✓（零运行时依赖 ✓）。

## 模块一览

| 能力 | 模块 | 说明 |
|---|---|---|
| 注册发现 | `registry` · `etcd` | 内存注册表 ✓ etcd 客户端 ✓ |
| 负载均衡 | `balancer` | 轮询 / 随机 / 最少连接 / 一致性哈希 / 权重 / 灰度 ✓ |
| 流量染色 | `traffic` | 透传标记 ✓ |
| 韧性三件套 | `resilience` · `breaker` | 令牌桶限流 ✓ 舱壁 ✓ 重试 ✓ **熔断器** ✓ |
| 分布式事务 | `distributed` | 分布式锁 ✓ TCC ✓ Saga ✓ 事务日志 ✓ |
| 线格式 | `grpc` · `http2` · `protobuf` | gRPC 帧编解码 ✓ protobuf wire ✓ |

## 分布式事务 / 锁（分布式锁 + TCC + Saga）

`src/distributed/` ✓ —— 与 Go / Java / PHP / Python **同口径** ✓
（家族规范 `gboot-cloud/docs/DISTRIBUTED-BEHAVIOR.md` 的 D01~D20 ✓）。

| 组件 | 类型 | 关键口径 |
|---|---|---|
| 分布式锁 | `MemoryLock` | **不可重入** ✓ · TTL 到期自动释放 ✓ · 释放恰好一次 ✓ · `expire()` 手动推进租约 ✓ |
| TCC | `Tcc` | Try/Confirm/Cancel ✓ · Cancel 逆序 ✓ · 幂等重放 ✓ · 阶段日志 ✓ |
| Saga | `Saga` | 逆序补偿 ✓ · 补偿不完整报 **partial** ✓ · 补偿幂等 ✓ |
| 事务日志 | `MemoryTxLog` | 每个阶段都记 ✓ · 终态也记 ✓ |

```rust
use rsboot_cloud::distributed::{MemoryLock, MemoryTxLog, Tcc, TccParticipant};
use std::sync::Arc;

let lock = Arc::new(MemoryLock::new(std::time::Duration::from_secs(30)));
let handle = lock.try_lock("order:1");   // 拿不到返回 None ✓
```

## 分布式语料对照

`testdata/distributed_corpus/distributed_corpus.json` ✓ —— 23 条用例 ✓ 覆盖 D01~D20 ✓
与 Go / Java / PHP / Python **共用同一份** ✓ —— 阶段序列必须完全一致 ✓。

```bash
cargo test -p rsboot-cloud --test distributed_corpus
```
