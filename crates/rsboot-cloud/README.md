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
| **分布式 ID** | `distributed::snowflake` | 雪花布局 1+41+10+12 ✓ **与 Go / Java / PHP / Python 逐位一致** ✓ · 机器号分配 ✓ · 反解时间 / 机器号 / 序列号 ✓ |
| **配置中心** | `config` | 本地缓存 ✓ 兜底默认值 ✓ 热更新 ✓ 三层优先级 ✓ |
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

## 分布式 ID（雪花算法）

`distributed::snowflake` ✓ —— 与 Go / Java / PHP / Python **逐位一致** ✓
（家族规范 `gboot-cloud/docs/ID-BEHAVIOR.md` 的 Y01~Y20 ✓）。

| 组件 | 类型 | 关键口径 |
|---|---|---|
| 雪花 ID | `Snowflake` | 1+41+10+12 位分配 ✓ · epoch 2024-01-01 ✓ · **回拨 ≤5 秒沿用上次时间戳** ✓ · >5 秒拒绝生成 ✓ · 可注入时钟 ✓ |
| 机器号分配 | `MemoryWorkerIdAllocator` | 同实例稳定 ✓ · 释放可复用 ✓ · 耗尽报错 ✓ |

```rust
use rsboot_cloud::distributed::{MemoryWorkerIdAllocator, Snowflake, WorkerIdAllocator};

let allocator = MemoryWorkerIdAllocator::new();
let worker_id = allocator.allocate("user-service-1").unwrap();   // 0~1023 ✓

let snowflake = Snowflake::new(worker_id);
let id = snowflake.next_id().unwrap();              // i64 ✓
let text = snowflake.next_id_string().unwrap();     // String ✓ —— JSON 数字在 JS 侧会丢精度 ✓

rsboot_cloud::distributed::timestamp_of(id, rsboot_cloud::distributed::EPOCH);   // 反解时间 ✓
rsboot_cloud::distributed::worker_id_of(id);                                     // 反解机器号 ✓
rsboot_cloud::distributed::sequence_of(id);                                     // 反解序列号 ✓
```

## 配置中心

`config` ✓ —— 与 Go / Java / PHP / Python **同语义** ✓
（家族规范 `gboot-cloud/docs/CONFIG-BEHAVIOR.md` 的 X01~X20 ✓）。

| 能力 | 口径 |
|---|---|
| **三层优先级** | 本地 `override_key` > 远端快照 > 启动默认值 ✓ |
| **本地缓存** | `get` **只读内存** ✓ —— 不打网络 ✓ |
| **兜底默认值** | 配置中心挂了也能起 ✓ |
| **热更新** | 值**真变了**才通知 ✓ —— `Added` / `Updated` / `Removed` ✓ 带新旧值 ✓ |
| **删除回落** | 远端删键 → 回落默认值 ✓ |
| **拉取失败保留旧快照** | 网络抖动不该把配置清空 ✓ |
| **推送与轮询并存** | `apply` 直接喂 ✓ `refresh` 定时拉 ✓ 收敛到同一份快照 ✓ |

```rust
use rsboot_cloud::config::{ConfigClient, ConfigEvent, MappingConfigSource};
use std::collections::BTreeMap;
use std::sync::Arc;

let mut values = BTreeMap::new();
values.insert("app.timeout".to_string(), "30".to_string());
let client = ConfigClient::new(Some(Arc::new(MappingConfigSource::new(values))), BTreeMap::new());

// 热更新：改配置不用重启 ✓
client.watch(Some(vec!["app.timeout".to_string()]), |event: ConfigEvent| {
    println!("配置变了 {} = {}", event.key, event.value);
});

client.refresh().unwrap();                                        // 拉一次 ✓
let timeout = client.get_or_default("app.timeout", "30");        // 只读内存 ✓
```

> 源 ✓：`MappingConfigSource`（内存）· `EnvConfigSource`（环境变量）·
> 自定义实现 `ConfigSource` trait 即可接 Nacos / Consul / etcd ✓。
