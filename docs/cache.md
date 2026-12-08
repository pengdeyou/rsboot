# 接口缓存

`#[cacheable]` / `#[cache_evict]`：用属性标注路由，而不是在 handler 里手写查表。

```rust
use rsboot::cacheable;

#[cacheable(name = "users", ttl = 30)]
fn list(_req: &mut Request, ctx: &Context) -> Response {
    Res::data(ctx.with_db(|db| db.query::<User>(())).unwrap_or_default())
}
```

展开后是三段式，原函数体一个字节都不改：

```
算键 → 命中有就返回 → 没有就跑原函数 → 按规则决定写不写回
```

原函数的签名、`#[doc]`、可见性、`?` 与 `return` 的语义全部保持。原函数被改名成
`__cacheable_xxx`，外面套一层同名函数——用闭包包 body 的写法会改变 `return`/`?`
的落点，而且 `async` 根本包不了。

## 和 Spring 的对应

| Spring Boot | rsboot |
| --- | --- |
| `@Cacheable(value = "users", key = "#id")` | `#[cacheable(name = "users", key = "user:{id}")]` |
| `@Cacheable(condition = "#id > 0")` | `#[cacheable(condition = "req.param(\"id\").is_some()")]` |
| `@Cacheable(unless = "#result == null")` | `#[cacheable(unless = "resp.body.is_empty()")]` |
| `@CacheEvict(value = "users", allEntries = true)` | `#[cache_evict(name = "users", all = true)]` |
| `@CacheEvict(value = "users", key = "#id")` | `#[cache_evict(name = "users", keys = ["user:{id}"])]` |
| `@CacheEvict(beforeInvocation = true)` | `#[cache_evict(keys = [...], before = true)]` |
| `@CacheConfig(cacheNames = "users")` | 每条路由都写 `name = "users"`（没有类级配置，Rust 没有"类"） |
| `spring.cache.type = redis` | `Cache::with_store("users", 你的 CacheStore)` |

`condition` / `unless` 收的是**一段 Rust 表达式源码**，编译期解析后直接嵌进函数体，
作用域里固定有 `req`、`ctx`，`unless` 里还多一个 `resp`。不做 SpEL 那样的自研表达式
解释器：Rust 里那东西既不可能完整、出错也没法定位，直接编译进去才是对的。

一个刻意的差别：Spring 缓存**方法返回值**，这里缓存**整条响应**（状态 + 头 + body）。
`serde_json::Value` 装得下 JSON，装不下"这条接口还要回一个 `x-total-count`"，也装不下
错误文案；缓存响应本体，命中路径吐出的字节与冷路径逐字节一致。

## 键是怎么拼的

```
<命名空间> \x1f <key 模板 / 请求路径> \x1f <排序后的查询串> \x1f <vary 头> \x1f <凭证哈希>
```

- 分隔符是 `\x1f`（单元分隔符），不是 `:` 或 `|`。路径参数与查询值来自客户端，
  用可打印字符拼接就能构造**跨路由撞键**；`\x1f` 在 URL 里必然被百分号编码，传不进来。
- 查询串**排序后**再拼。`?a=1&b=2` 与 `?b=2&a=1` 是同一个资源，不排序会缓存成两份，
  还会让"按前缀清理"永远清不干净。`ignore = ["_"]` 可以把埋点参数排除掉。
- **不写 `key` 时用请求路径**。路径天然包含全部路径参数（`/users/7` 与 `/users/8` 是两个值），
  所以裸写 `#[cacheable]` 也是安全的，不会出现"不同 id 撞一条缓存"。
- 只有需要**跨路由聚合**（`PUT /users/{id}` 之后要清掉 `GET /users/{id}` 的缓存）时才写模板。
  `{id}` 先查路径参数、再查同名查询参数。

## 默认就拒绝的请求

这些判断都在拼键之前（省一次哈希和一次锁），不需要任何配置：

| 情况 | 原因 |
| --- | --- |
| 非 GET | 缓存 POST 等于把"下单"变成"第一次真下单，之后返回同一张订单"；要缓就显式写 `methods = ["post"]` |
| `cache-control: no-store` | 客户端明确说了别缓存 |
| 带 `authorization` / `cookie` | 共享缓存里存带凭证的响应就是串号事故 |
| 非 2xx | 错误是瞬时的，缓存住会把一次故障固化成"正常响应" |
| 流式 body | 字节还没算出来，缓存等于先把流跑完 |
| 带 `set-cookie` | 那条 cookie 只属于某个浏览器 |
| 响应带 `cache-control: no-store` / `no-cache` / `private` | handler 主动拒绝 |

要缓存按用户区分的响应，标 `private = true`。它不是"信任开关"：此时凭证哈希会被
编进键里，不同用户得到不同键、同一个用户照常命中。**"私有不等于共享"这件事不靠
文档提醒，靠键的构造成立。**

## 失效

```rust
#[cache_evict(name = "users", keys = ["user:{id}"], prefix = "users")]
fn rename(...) -> Response { ... }
```

- `keys`：按模板清某条资源的**全部变体**（不同查询串、不同 vary 头、不同用户凭证）。
  写接口根本不知道读接口当时带了什么查询串，所以只能"按前缀清"。段尾带分隔符，
  所以 `user:1` 不会误伤 `user:10`。
- `prefix`：清某个命名空间下以它开头的所有键。列表接口按查询串分了很多变体，
  写接口不可能逐个知道，用这个。
- `all = true`：整个命名空间清空。
- `before = true`：执行前清（默认在 2xx 之后清——写失败了还把缓存清空，只会白让
  一波请求回源）。

宁粗勿细：漏删的后果是"写完读到旧数据"，过删的后果只是"下一次多查一次库"。

## 后端

`CacheStore` 是 trait（`get` / `set` / `remove` / `remove_prefix` / `clear` / `len`），
默认实现是进程内 `MemoryStore`：

- 按键哈希分 8 片，`Mutex<HashMap>`。热点键本来就该串行，不同键基本不互相等。
- 没有清理线程。过期条目读时判掉，写满时顺手扫一遍；多一个线程意味着多一条退出路径，
  而收益只是"进程 RSS 早几秒降下来"。
- 淘汰按**最早到期**，不是严格 LRU：LRU 每次读都要动链表、要拿写锁，命中路径会被写操作污染。
  接口缓存里最早到期的通常就是最旧的。

换 Redis：`Cache::with_store("users", Arc::new(RedisStore::new(...)))`，handler 一行都不用改。

## 配置

全部有默认值，一个键都不写也能用（`#[cacheable]` 本身就是显式选择）：

| 键 | 默认 | 热更 | 含义 |
| --- | --- | --- | --- |
| `cache.enabled` | `true` | 是 | 总开关。关掉后宏里的查表全部短路 |
| `cache.ttl` | `60` | 是 | 默认 TTL（秒）。属性里写 `ttl` 会覆盖 |
| `cache.mark` | `false` | 是 | 命中时加 `x-cache: HIT`。默认关：响应头是接口契约的一部分 |
| `cache.max_entries` | `4096` | 否 | 每个命名空间的条目上限 |
| `cache.coalesce` | `true` | 否 | 回源合并（单飞）开关 |
| `cache.coalesce_wait_ms` | `2000` | 否 | 跟随方最多等多久，超时自己去算 |

前三个跟着配置热加载走，**不用重启**。另外三个不行，理由不是"懒得做"：
`max_entries` 决定已经建好的命名空间的容量，`coalesce` 决定登记表存不存在，
中途换容量或拆表等于让正在飞的请求撞上"结构突然变了"。它们改了会被框架
照常提示"需要重启"。

热更是**推送**而不是轮询：`Watcher` 换上新的配置快照后，把新的一份交给
订阅者（`ReloadSpec.subscribers`），缓存就在那次回调里改掉自己那几个原子量。
反过来做（每个请求自己去读配置）意味着每次查缓存都要摸一次 `RwLock`，
而配置变更本来就是很久才来一次的事。

TTL 调短不会立刻清空旧条目：已经存着的那批各带自己的到期时间，新 TTL 只
作用于之后写进来的。想当场生效就 `cache.clear(None)`。

缓存句柄是**进程级**的：`App` 建一份，各 worker 指向同一份存储。不这么做的话命中率
会按 worker 数除以 N，看起来像"时灵时不灵"。

`App::cache()` 与 `Cache::stats()` 给出 `hits / misses / puts / skips / evictions /
expired / waited / coalesced / abandoned`，`rsboot_ops::Metrics::scrape_with(ctx)`
会把它们出成 `rsboot_cache_events_total{event=...}` 与 `rsboot_cache_hit_ratio`
（没有样本时不输出命中率：0 和"还没请求"是两件事）。

## 回源合并（单飞）

缓存没命中时，一百个并发会让同一毫秒打一百次数据库——TTL 再长也挡不住"刚失效
/ 刚重启"那一波。所以冷路径是有登记的：

1. `Cache::get` 未命中后 `Cache::enter(key)` 抢占登记：抢到的当**领头方**去跑 handler，
   抢不到的是**跟随方**。
2. 领头方算完 `Cache::finish(...)` 把响应写进缓存，然后标 done、摘登记。
3. 跟随方**睡 1ms 再看一眼**（`rsboot::sleep` 在协程里只让出执行权，不焊线程），
   醒来先看缓存再看 done：有值就直接拿走，没值说明领头方那条响应本身不该缓存
   （5xx / 流式 / `set-cookie`），跟随方各自去算。

为什么不在 `Mutex`/`Condvar` 上等：这个进程的 handler 跑在协程上，worker 线程
只有几条。阻塞等待会把整条线程焊死，一个 50ms 的慢查询就能让所有并发请求一起变慢。

三条兜底：

- 领头方 panic 也安全：收尾靠 `Drop`，栈展开同样会跑，跟随方不会一直挂着。
- `cache.coalesce_wait_ms`（默认 2000）到点就放人：宁可重复算一次，也不让请求无限等。
- 跟随方各自回源时不再登记，避免"等待超时 → 全员又各自登记"的雪崩。

跨进程不合并：两个实例各自登记，这是 Redis 后端也解决不了的（那需要分布式锁）。
所以单飞省的是**单机内的重复查询**，多实例下每个实例各算一次。

## 明确不做

饿汉式预热（没有"启动时把热点灌进缓存"的机制）。真需要就写个 `init` 阶段把
handler 逻辑跑一遍再塞进去；框架层加这个等于替你决定"哪些是热点"。

## 测试

`tests/registry.rs` 断言的是"第二次没有再进 handler"，而不是"响应字节一样"——后者在
缓存整条链路都没生效时也会绿（handler 自己返回的当然一样），等于安慰剂。
覆盖：命中、路径参数分条、查询串分条、`condition` 短路、非 2xx 不缓存、
写后失效、带凭证不缓存、`no-store` 绕过、没装缓存时行为不变；热加载另有一组：
改文件里的 `cache.ttl` 后运行中的缓存真的变了（走 `App::builder().file(...)`
+ `start()`，把 `Builder` 的白名单和 `Lifecycle` 的订阅接线一起覆盖到）；
单飞单独测：
6 个跟随方共享领头方一次查询（`coalesced` = 6），以及领头方放弃缓存时
跟随方必须被放走（`abandoned` = 3，而不是一直等到超时）。
