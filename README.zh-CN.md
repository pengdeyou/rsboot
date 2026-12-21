<p align="center">
  <img src="docs/rsboot-logo.svg" alt="rsboot" width="200">
</p>

# rsboot

> ### 最快的 Rust Web 服务开发方式。
>
> 慢 I/O 负载下快于 axum 与 actix-web——200 并发 / 20 ms 延迟下 **9 687 QPS**，是自己旧同步实现的 **96 倍**。同时是上手最短的一条路：`Cargo.toml` 里一行依赖声明，信号处理、OpenAPI 文档、连接池全部内置，几行代码就能跑通端点。
>
> 但我们**不是裸吞吐冠军**，这份 README 也不装作是：无 I/O 的 JSON 路径上，双方都开 4 个 worker、客户端 pipeline 16 时，actix-web 领先约 **3 %**。下表把每一列都列出来，包括我们输掉的那几列。

扎根 Rust 生态的应用框架——FastAPI 式的声明式路由、类型化提取、自动 OpenAPI。**同步 handler 跑在栈式协程上，底层 socket 全程非阻塞**：慢 I/O 让出 worker，而不是把它占住。HTTP/1.1 协议栈、协程调度与事件循环全部自研——不引 tokio，不引 hyper，不引 axum。

[English](README.md) · [中文](README.zh-CN.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · [العربية](README.ar.md) · [Русский](README.ru.md)

**状态：alpha（`0.1.0-alpha.4`）。** 核心链路——HTTP、路由、提取器、统一响应体、统一异常、OpenAPI、模块生命周期、优雅下线、协程调度、数据库 socket——已实现并有测试覆盖。WebSocket（RFC 6455）以两个扩展 crate 落地，JSON-RPC 2.0 尚未建设。见文末「已知限制」。

`rsboot` 是应用框架，[rsbatis](https://github.com/pengdeyou/rsbatis) 是 ORM。两者独立 crate、独立仓库、独立版本。

## 它要解决的问题

FastAPI 好用，靠的是三件事：声明式路由、类型即校验、文档自动生成。Rust 主流框架各缺一块：

| | handler 写法 | 代价 |
|---|---|---|
| axum / actix-web | `async fn` | `Send + 'static` 约束；不能跨 await 借 `&Request`；异步 DB/HTTP 会把 tokio + hyper + sqlx 一起拖进依赖树 |
| 纯同步框架 | `fn` | worker 数等于核数，吞吐上限是「worker 数 ÷ 阻塞时长」——一个慢依赖就能把整台服务卡死 |

第二行是实测出来的，不是推测：20 ms 下游延迟、200 并发，纯同步实现只有 **99 QPS**，两个 worker 全在等。

rsboot 把问题拆成两层：**连接层事件驱动，请求层跑有栈协程。** handler 保持普通同步签名，慢 I/O 时让出 worker 而不是占住它。

## 性能对比

与 axum、actix-web 同机对比。所有服务在同一时间窗口内逐一轮流压测，路由完全一致，数字为 QPS。**不同窗口的数字不可比**——口径变过，较早的行只保留，因为那批负载至今只有那一次测量。

### 当前口径

- 4 核 Linux 机器，所有服务端**都是 4 个 worker 线程**，客户端 **4 线程**，1 000 条 keep-alive 连接，`pipeline 16`。
- 每档 **10 轮 × 8 秒**，A/B 逐轮交替；再跑第二批、批间反序。合并 20 轮给均值与胜负分布。
- 这台机器的轮间噪声是 **±0.35 %**，胜场在 10:10 到 13:7 之间摆动。小于这个量级的不算收益，且两批必须同向。
- 当前站位，对 actix-web 4（同一窗口，双方 4 worker）：rsboot **999 411** vs actix **1 033 174**，**−3.3 %**，1:19。

每一次改动、它带来的 delta、以及所有测过又回退的东西，都在 [docs/perf-log.md](docs/perf-log.md)。

下面的 `/slow` 与 `/json` 行来自**较早的窗口**（4 核虚拟机，全部 2 worker 线程，轮次更短）。

| 场景 | rsboot | axum | actix-web |
|---|---:|---:|---:|
| `/slow` — 20 ms 延迟，5 并发 | **248** | 236 | 236 |
| `/slow` — 20 ms 延迟，20 并发 | **990** | 944 | 944 |
| `/slow` — 20 ms 延迟，200 并发 | **9 687** | 9 237 | 9 292 |
| `/json` — 4 并发，无阻塞 I/O | **160 006** | 130 504 | 140 917 |
| `/json` — 20 并发，无阻塞 I/O | **198 557** | 153 618 | 194 150 |

两行 `/json` 于 2026-11-26 重测；`/slow` 三行取自同一台机器的前一个窗口（协程路径此后未改动，但请当作另一次运行看，而不是同一份快照）。

这张表说明了什么，包括不替自己遮掩的部分：

- 存在阻塞的负载上，rsboot 三者中最快，但只比 axum/actix 高出几个百分点——因为三者都在「把 worker 占满」，收敛到同一量级。真正有价值的数字是**与自身旧实现的对比**：200 并发下 99 → 9 687 QPS，**96 倍**。协程层存在的全部理由就是这个。
- 纯 JSON 吞吐：当前窗口两档并发都由 rsboot 领先——4 并发比 actix 高 13.5 %、比 axum 高 22.6 %；20 并发比 actix 高 2.3 %、比 axum 高 29.2 %。但 20 并发那 2.3 % **落在噪声内**（这台 4 核机三轮跑了 193 k–210 k），所以那一行应当读成「与 actix 同档」，而不是「赢」。
- 这份 README 原先印过的两个数字都已**作废**。157 730：压测器自身每请求要花掉数微秒（这台测试机上一次 `Instant::now()` 约 1.8 µs，每请求两次），把三个框架拉平成同一个数——上表数字来自重写过的客户端（`rdtsc` 计时、每请求零分配、零系统调用）。131 350：那是在信封重写（916 ns → 102 ns）、响应合并成一次 `writev`、trace id 不再每请求重新分配之前测的。
- **worker 默认取满核数是错的。** 每个 worker 是独立的事件循环线程，accept 线程还要再占一核，`workers = 核数` 就是在 N 核上塞 N+1 个可运行线程。4 核机、1 000 条 keep-alive 连接实测：`WORKERS=1` 123 099、**2 → 196 569 / 190 044 / 191 828**、3 → 177 476、4 → 148 748、6 → 138 460 QPS。默认改成 `核数 - 1`（下限 1），**比旧默认高 25–30%**，热点路径一行没改——纯粹是超订。压测客户端和服务端同机时再减一核给客户端（4 核机上就是 `WORKERS=2`）；服务端独占机器时 `核数 - 1` 是安全值。（上表的扫描是在 `poll` 路径上量的；`epoll` 落地后同机 `WORKERS=2` 是 202 k、`WORKERS=3` 是 172 k。）

- **多连接吞吐**（压测器：单线程、非阻塞 `poll`、N 条 keep-alive 连接、每条连接同时只有一个在途请求——网关的真实形态，也是第一个不被压测客户端拖平的对比）：1 000 连接 `/json`，**rsboot 201 865 / axum 201 624 / actix 212 016**；200 连接 rsboot 195 652 / axum 221 382 / actix 201 002。1 000 连接上我们和 axum 平手、落后 actix 5%；200 连接上还落后 axum 11%。以前拖后腿的不是用户态——每请求 `user` 我们 2.4 µs、axum 2.6 µs——而是内核：**`sys` 每请求 9.8 µs 对 2.8 µs**，而且 200 与 1 000 连接的 QPS 一样（旧 4 worker 默认下都是 139 k），说明这是每请求固定成本，不是 `poll` 的 O(n) 扫描。

- **客户端加一条线程，排名就反过来了。** 上面所有数字都来自单线程客户端，它自己在 200 k QPS 附近就饱和：1 000 连接时三家都被按在这个天花板上，所以"和 axum 打平"里有一半是客户端的上限，不是我们的。给客户端两条线程（各 500 连接）把天花板抬高后：rsboot **221 428 / 219 306**、axum **199 690 / 199 307**、actix **263 162 / 262 465**。也就是说 actix 领先我们 **20%**，axum 在我们后面——和单线程那张表的顺序正好相反。按每请求算：我们 6.5 µs、actix 5.2 µs，其中 `user` 2.7 对 1.9 µs，`sys` 两边一样（同一窗口每 worker 5.9 s），所以 actix 赢在用户态，不在内核。同一窗口也说明了为什么调参不再有收益：`write` 占 6.3 µs 里的 4.0 µs，`read` 1.1 µs，`parse`+`build` 0.46 µs，`handle` 0.5 µs。每请求两次系统调用已经是最少的了，再往下要么批量（io_uring，或一次系统调用写多条响应），要么不动——那不是调参，是改架构。

- **20% 那个差距其实是 worker 默认值造成的。** 上面那张表是手工设了 `WORKERS=2`，为客户端留核——这个设置本身是错的。用双线程客户端在 1 000 连接下扫 worker 数，每轮 15 s：**W=1 123 827 / 125 035，W=2 227 418 / 220 739，W=3 269 438 / 266 476**。三个 worker 比两个高 **19%**，而 4 核机器上库默认就是 `核数 − 1` = 3。原因在于这个负载是**延迟敏感**而不是批量敏感：每条连接只有一个在途请求，单请求约 7 µs，把 1 000 条连接摊到 W 个 worker 上，位图和每轮就绪 fd 都跟着缩小，单请求 RTT 就降下来。只要机器不超订，worker 越多越快，而 3 个 worker + 1 个 accept 线程正好占满 4 核。

- **HTTP/1.1 流水线请求被静默丢弃了——现在还会把答案合并发出。** `BufReader` 在读第一个请求时往往已经把后面的请求一起吞进了自己的缓冲。那块缓冲 `poll` 看不见，于是答完第 1 个请求后连接就挂在那里等一个永远不来的事件：一条连接连发 4 个请求，客户端只收到 **1 个响应**，另外 3 个一直等到超时。`serve_once` 现在只要 `reader.buffer()` 非空就继续处理。接着是第二刀：排队的响应先攒进 `out_buf`，再用**一次** `write` 发出去（攒到 16 KiB 就 flush；body 超过 8 KiB 仍走 `writev` 保持零拷贝；只发一个请求的连接走的还是原来那条直写路径，字节级一致）。双线程客户端、1 000 连接、`/json`、15 s：

  | 流水线 | 之前 | 之后 |
  |---:|---:|---:|
  | 1 | 258 048 / 257 781 | 266 574 / 253 006 |
  | 4 | 374 021（4 个里丢 3 个） | **636 159 / 632 847** |
  | 16 | 516 710（16 个里丢 15 个） | **896 926 / 878 163** |

  同一窗口：actix **1 497 566**（p16）/ 765 326（p4），axum 198 732（p16，hyper 不做流水线）。也就是说客户端真流水线时 actix 还领先约 40%，但我们从**答错**变成了 887 k。

- **流水线下一个请求里，trace id 已经占 12%。** 合批把系统调用摊掉之后，单请求成本从 7.3 µs 降到 **2.55 µs**（read 0.8–1.4、parse 0.25、build 0.24、handle 0.43–1.04、write 0.23）。设 `RSBOOT_NO_TRACE=2` 后，16 深流水线从 884 k 涨到 **1 028 k**：生成 id 并插两次头的成本是 **0.3 µs/请求**。贵在两次 `Headers` 插入和两次 `Arc` 克隆，不是十六进制格式化——这是下一个值得动的地方。

- **trace id 不再分配内存，也不再经过 `Headers`。** profile 显示这一整块要 **198 ns/请求**（`build` 段 238 ns，而 `RSBOOT_NO_TRACE=2` 时只有 40 ns），成本是三处分配加一次 `Headers` 插入（十六进制先 `String`，再包 `Arc<str>`，然后 `insert_shared`）。现在 id 直接格式化进栈缓冲（`write_trace_id(&mut [u8])`），由 `fill_head` 拼进响应头——零分配、零插入。`build` 段从 238 ns 降到 **139 ns**，16 深流水线从 899 k 涨到 **972 137 / 970 340**（+8 %）。`pipeline 1` 不变，255 094 / 258 968。

- **worker 数该按请求形状定，不是按核数定。** 16 深流水线（双线程客户端、1 000 连接、`/json`）下扫 worker：W=2 **874 k**、W=3 **886 k**、W=4 **933 k**、W=6 **1 203 k**、W=8 **1 122 k**、W=12 **1 155 k**、W=16 **1 133 k**。每连接一个在途请求（`pipeline 1`）时：W=3 **256 k**、W=6 **241 k**、W=8 **223 k**。也就是说 `核数 − 1` 对浏览器、普通网关是对的，而客户端真流水线时 **1.5 × 核数** 能高 36%——三个 worker 时流水线客户端每轮有一大段时间在等，六个能把核塞满。W=6 时 `poll` 阻塞占比 9–10%，说明机器已经吃满：**1 188 338** 就是这台 4 核 VM 的上限，那个配置下 profile 是 4.3–5.4 µs/请求（争抢把单请求拖长了，但并行度换回了吞吐）。建议：默认别动，确定客户端会批量时再调 `workers`。

- **读缓冲大小：流水线下没有影响。** 1 KiB 对 8 KiB，1 000 连接两档都测：流水线 16 **952 k vs 956 k**，流水线 1 **260 k vs 260 k**。1 KiB 只装得下约 12 个请求头，16 深确实要读两次——但一次 read 摊到 16 个请求只有约 60 ns，所以从来不构成瓶颈。留了个 `RSBOOT_READ_BUF` 当诊断开关，不是收益。

- **这台 VM 的时钟是冻结的——上面那些数字全是在忙轮询下测的。** `rdtsc` 能过 20 ms 校准（2 596 刻度/µs），然后就彻底不动：2 000 万次背靠背读取返回完全相同的值。后果是静默的：`now_ns()` 变成常量，`wait_fd_until` 的截止点永远不到（读超时、空闲连接回收、协程 deadline 全部失效），worker 的 `poll` 超时被 clamp 到 0——每个 worker 都在空转而不是睡。修法是在运行期检测冻结（连着 64 次换算后的**纳秒**值相同，不是原始刻度——冻结的 TSC 仍会抖几个刻度），检测到就降级用 `Instant`；请求级的 `now_ns()` 改成每 64 次调用才真取一次时钟、其余读线程局部缓存，因为这台机器上 `Instant` 要 1.8 µs。结果：`pipeline 1` 从 **256 k 到 298 k**（+16%），`pipeline 16` 从 1 188 k 掉到 **1 045 k**——**是掉**，因为旧数字是忙轮询从客户端手里抢 CPU 抢出来的。同窗口三方：p1 rsboot **298 327** / actix 276 240 / axum 248 641；p16 actix **1 556 135** / rsboot **1 045 360** / axum 200 116。也就是说真实网关那种形状 rsboot 已经领先 actix 8%，而客户端真流水线时落后 33%。

- **流水线请求剩下那部分花在协程调度上，不在任何一段里。** `[prep]` 现在有 `serve` 段，一轮终于能对平：165 条连接、一轮 6.9 ms，其中 **pump 99.7%**、serve 0.17%、poll 等待 0.1%。每请求五段合计 **1.0 µs**（read 115、parse 225、build 86、handle 346、write 226），而按轮算出来是 **2.8 µs**——缺的 **1.8 µs** 就在 `pump` 内部：spawn、`serve_once` 的边界、`flush_out`、以及 `Request`/`Response`/`Conn` 的析构。这是下一个该装探针的地方，也是唯一还大得足以值得动的地方。

- **响应体在流水线下值 8%。** `/empty`（`Response::new(200)`，无 body 无 JSON）对 `/json`（60 B 走 `Response::json_with`）：**1 126 078 vs 1 045 360**。上一轮 A/B 说"噪声"——那是被污染的窗口；干净窗口里每请求那一次 `to_vec()` 是真金白银。p1 的账在别处：`write` 占 6.8 µs 里的 4.8 µs，其中 `flush` 单是 4.5 µs 纯系统调用时间，用户态改不动。

- **`pump` 不是洞，叫醒才是。** `[prep]` 报 pump 占一轮的 99.7%，但那是个容器：它 resume 协程，协程的服务时间被算在它里面。调度本身的净开销只有 **5.7 ns/连接**。真正花钱的是 `Shared::push` 无条件调 `waker.notify()`——每请求一次 `write(eventfd)`——而 `spawn` 与到期唤醒都发生在 **worker 自己的线程**上，那里根本没人在睡。拆成 `push_quiet`（同线程不叫醒）与 `push`（跨线程才叫醒）：**999 k → 1 063 k（+6.5%）**，最干净那轮 +15%。

- **请求头被抄了两遍。** `BufReader::read_until` 先把字节灌进 `line: Vec<u8>`，再 `push_str` 进 `head: String`——每个字节走两遍，每行还有一次 `clear` + `from_utf8`。`read_head` 改成一次取整个缓冲、在缓冲上扫 `\r\n\r\n`、命中就整段 `extend` 过去；唯一多出来的是缓冲区边界上 1..3 字节的重叠检查，免得跨两次 fill 的结束标记被漏掉。三轮交替 **1 031 k → 1 080 k（+4.7%）**，另有 `Chunked` 测试把 `step` 压到 1..3，逼出 `\r\n\r\n` 的每一种切分。

- **请求行与目标各扫一遍，而不是三遍。** `head.find("\r\n")` 为几十字节处的分隔符跑通用双字节搜索；`request_line.split(' ')` 建迭代器取四次只为确认没有第三个空格；`target.split_once('?')` 之后 `path.contains('#')` 又把目标走了一遍。现在三处都是对字节的单次手扫：一趟定位 CRLF，一趟记下两个空格位置（第三个空格照样 400），一趟同时找 `?` 和 `#`。微基准：极简 3 头请求 **167 → 139 ns**，常见 12 头请求 **641 → 536 ns**（−17% / −16%）。

  端到端这只值 **1%**：`parse` 段从 225 到 214 ns，流水线 QPS 仍在噪声区间（1 045 360 → 1 053 033）。解析只占流水线单请求 2.8 µs 的 8%，省 30 ns 换不来什么。解析路径剩下的是每请求三次分配——`Target { path, query }` 两个 `String`、复制整块 head 的 `Arc<str>`、`Headers` 的元素数组——而这正是 httparse 领先的地方：它一次也不分配，只往调用方持有的缓冲里返回字节区间。要对齐就得把 `path`/`query` 改成区间、让 `Headers` 的生命周期绑到连接缓冲上，那会改变 `Request` 的公开形状。为了 2–3% 不值得，尤其 `pump` 里那 1.8 µs 的黑洞是它的二十倍。

- **请求路径现在一次分配都没有：head 缓冲是借的，不是复制的。** `Headers` 长出了生命周期（`Headers<'a> { raw: Option<Cow<'a, str>> }`），`Target`、`ParsedRequest`、`Request` 全都变成 `<'a>`，`path`/`query` 直接从连接的 head 缓冲里借 `&'a str`。原来每请求三次分配——`Arc::from(head)` 复制整块 head、path 与 query 两个 `String`、外加 `Headers` 的元素数组——前两次现在都没了。`Response` 用 `Headers<'static>`：`Headers::new()` 定义在 `'static` 上，所以没有任何调用方需要写生命周期，`bench/rsboot_serve` 一行没改就编译通过。

  微基准：极简 3 头 **139 → 100 ns**（−28%），常见 12 头 **536 → 477 ns**（−11%）。这个尺寸下已经超过 httparse 的约 120 ns，因为我们连 head 都不复制。端到端同窗口、三轮交替（1 000 连接 / p16 / W=3）：旧 **932 697 / 933 437 / 945 068**（均值 937 k），新 **969 841 / 950 505 / 941 955**（均值 954 k）——**+1.8%**，`parse` 段 181 ns（原 214）。上限没变：解析现在只占流水线单请求 2.8 µs 的 6%，就算解析免费也追不平和 actix 的差距。

  手工构造 `Request` 的人需要知道：字面量会推断成 `'static`，所以测试和示例照旧能跑；只有要把缓冲借得比一条语句更久时，才需要写出生命周期。


  一个需要知道的行为变化：服务端生成的 id 现在**只出现在响应头**。`req.request_id()` 仍返回客户端发来的那个值，但 `req.headers` 里不再有服务端生成的副本。如果某个 handler 用 `req.request_id()` 打日志、再拿它去和响应头对账，那么客户端没带 id 的请求现在会拿到 `None`。



- **同一窗口、三方都用各自默认配置：** 1 000 连接 rsboot **268 163 / 269 438**、actix **260 051 / 261 986**、axum **217 062 / 196 272**——rsboot **领先 actix 2.6%**、领先 axum 23%。200 连接：rsboot 269 566 / 271 213、actix 275 465 / 275 556、axum 200 650 / 203 006——**落后 actix 1.9%**。所以之前那句"actix 领先 20%"是手工设 worker 数造成的假象，不是哪个服务端的天性。200 连接持平，1 000 连接小胜。


- **fd 被复用后，epoll 事件会静默丢失。** 这是 `epoll` 后端带进来的回归，被短连接 A/B 抓出来。`close(2)` 会在我们背后把这个 fd 从 epoll 集合里删掉，而位图还以为"已注册"——下一条拿到同一 fd 号的连接于是**永远收不到读事件**，只能干等 500 ms 兜底超时。空闲 keep-alive 看不出来，短连接立刻暴露：20 线程 `--close`，P99 从 1.1 ms / max 2.3 ms 变成 **P99 24 ms / max 167 s**。现在 `Conn` 实现了 `Drop`，把 fd 记进一个无锁的 thread-local 队列，下一轮开头统一发 `EPOLL_CTL_DEL`；周期性全量重建保留做第二道保险。修完同一窗口：P99 **1.16 ms**、max 2.9 ms。

- **响应头改成预分配。** `Headers::new()` 一起手就留 4 格，解析出来的请求头表多留一格给 `x-request-id`。这两处原来是 0 起步，等于每请求在最热的路径上 2–3 次 `realloc`。效果：**+2.5%**（双线程客户端 221 k → 226 k），注入 trace id 的成本从 6.3% 降到 3.7%。这个拆分是用 `RSBOOT_NO_TRACE=1`（固定 id、仍插两次头）和 `=2`（完全不插）量出来的：id 生成本身几乎免费，贵的是那两次插头。

- **写次数计数器其实在把两个 worker 混在一起算。** `WRITE_CALLS` 是进程级的 `AtomicU64`，而它被除的那个请求数是线程局部的——于是每个 worker 那一行都是拿**两个 worker 的总写入**去除**自己的**采样请求数。之前那个 `wr 1.80/req` 与 `wr 0.32/req` 就是这么来的：一个真实总量被劈成两份，不是真的多了一次系统调用。改成线程局部后，两个 worker 都稳定打印 **wr 1.00/req、eagain 0.00**——每个响应正好一次 `write`，从不在背压上让出。双线程客户端实测（1 000 连接、`WORKERS=2`）：read 1.2–1.3 µs、parse 0.27、build 0.21–0.23、handle 0.55、write 4.9–5.7 µs，加压下每请求合计 7.2–8.0 µs。

- **把套接字缓冲调小：没有收益。** 默认 `SO_SNDBUF` 会自动调优，能涨到几 MB，而一个 260 字节的响应用不上那么长的队列。新加的 `RSBOOT_SNDBUF` / `RSBOOT_RCVBUF`（opt-in、仅 Linux、不设等于行为完全不变）把两头钉到 4 KiB。三轮交替：默认 228 179 / 223 861 / 221 611，4 KiB 225 005 / 223 228 / 225 172——**−0.04 %，在噪声里**。这个开关留着当诊断用，不是收益；写在这里是为了别有人再跑一遍同样的实验还指望它能涨。


- 空闲的 keep-alive 连接不再每条占 8 KiB。`BufReader::new` 会立刻预留默认缓冲，1 000 条挂着的连接实测 15.6 MB RSS；改成 1 KiB 起点 + 空闲时 `shrink_to`（只在安静满一个 `io_timeout` 之后做），同样 1 000 条落到 6.7 MB——**每条空闲连接省 9.2 KB**，同窗口压测吞吐无变化。请求体读取不受影响：剩余长度超过容量时 `read_exact` 会绕过缓冲直读。

- 请求头解析**只扫一遍**：一次字节扫描切行、顺带校验 CR/LF（孤立的 `\r`/`\n` 直接 400，那是值里做 CRLF 注入的入口）、记住冒号位置、算出 OWS 边界。token 校验查 256 项静态表，`Headers` 一笔分配装完，`Connection` 在解析时就按 token 比好，不再事后重扫一遍头、也不再整条 `to_lowercase()`。微基准：3 头请求 **346 ns → 205 ns**，真实 12 头 **1 260 ns → 680 ns**。3 头时端到端省 140 ns（总量约 11 µs），落在噪声里；它兑现的地方是浏览器/网关那种头多的流量，不是我们自己的压测客户端。

- 路由分派是**段级前缀树**，不是扫描。同在 `/api/v1/...` 下挂 200 条路由时，早先的按首段分桶会把它们塞进同一个桶，于是每个请求都扫一遍：命中最末一条静态路由要 8 947 ns、参数路由 15 576 ns。现在分派成本是 O(段数)——同样 200 条的最坏情况 218 ns / 291 ns，4 条路由的普通表 247 ns，顺带消掉三笔每请求分配。这些全是微基准；4–8 条路由时端到端看不出来，这也正是当初它没被我们的压测发现的原因。

- 响应头缓冲现在**按连接分配，而不是每请求分配**（`fill_head` 微基准：每条响应 163 ns → 109 ns）。端到端它消失在噪声里——同窗口 A/B 中位 230 200 对 232 270 QPS，波动 ±25 %——所以只为「稳态零分配」记这笔功，不当卖点。顺带把两件事钉住：`poll` 阻塞占 worker 时间 14 %，小响应本就一次 `writev` 发出，剩余差距不在这两处。
- 一条连接只占**一个 fd**，不是两个。早先 `Conn` 既存 `TcpStream`，又为 `BufReader` 存一份 `try_clone`：每连接一次 `dup(2)`、两个 fd、两次 `close`。现在写响应直接取 reader 里那个 fd。同窗口实测，accept 线程每连接成本 **6.6 µs → 6.2 µs**（该线程 −4.6 %），三轮交替 A/B 的 QPS 从 55.4 k 到 56.6 k（+1.4 %，噪声边缘）。留下的理由是那次系统调用和 fd 配额，不是这个百分比。

- 剩下的时间到底花在哪。`RSBOOT_PROFILE=1` 在这台机器上给出的每请求分解是：read 1.5–2.4 µs、parse 约 0.4 µs、build 约 0.4 µs、handle 约 0.8 µs、**write 14–18 µs**——一次 `write` 系统调用占了每个请求的约 80 %。同样 60 字节写到一对安静的 loopback 上只要 **3.1 µs**；20 客户端压测下要 14–17 µs，中间那 11 µs 是内核去唤醒同机另一个核上的客户端线程的调度账，不是这个服务端做的事。计数器是 `wr 1.00/req, eagain 0.00`：写路径每条响应恰好一次系统调用、从不因反压让出。所以 `/json` 已经贴在 IO 下沿——再抠 handler、解析器或路由，动的是 17 µs 里的个位数百分比。

- 下游调用：40 并发 × 20 ms 依赖，协程档 **655 QPS / P99 62 ms**，阻塞档 **33 QPS / P99 2 323 ms**——只差一个开关（`RSBOOT_BLOCKING_IO`），20 倍差距。

这些数字会随机器漂移。只在同一次运行内横向比较，不要跨机器比，也不要跟别人的博客比绝对值。

### 测过、实测否决的改动

写在这里，是为了让后来的人不必再跑一遍同一个实验。口径同上；负 delta 表示**变慢**。

| 改动 | 结果 | 为什么没用 |
|---|---|---|
| 名字字段三趟扫描合成一趟（取冒号 + 尾部 OWS + token 校验） | −0.06 %，13:7 | 中性。解析器的耗时不在"扫几趟字节" |
| `Hdr` 从 64 字节压到 32 字节（偏移表 + 外挂切片） | −0.59 %，9:11，两批反向 | 每次访问头多一层间接寻址 |
| parse 热循环用 `get_unchecked` 去边界检查 | **−1.69 %**，14:6 | 边界检查本来就不贵，`unsafe` 反而挡住了别的优化 |
| 响应头的 CRLF 检测改手写字节循环 | −1.36 %，12:8 | `str::contains` 走的是向量化 memchr |
| `slice()` 改 `from_utf8_unchecked` | −0.99 %，12:8 | 同上，检查不在耗时处 |
| 响应头 `Vec` 的线程本地池化 | −0.35 %，12:8 | 给 `Headers` 加 `Drop` 会破坏 `serve_once` 里的借用 |
| `-C target-cpu=x86-64-v3` / `native` | +0.9 %，但 AB −0.4 % / BA +2.3 % | 两批方向相反，就是噪声 |
| `Headers` 内联 12 槽省一次 malloc | −8.3 % | 12 × 64 字节的 memset 比一次分配还贵 |
| 所有响应攒进 `out_buf` 合并写（去掉每响应直写） | −4.3 % | 客户端在途请求摊薄了 RTT，服务端基本只见一个请求 |
| `SO_REUSEPORT` / 每 worker 自己 accept | 无变化 | accept 线程稳态每 5 ms 才醒一次 |
| 调小 `SO_SNDBUF` / `SO_RCVBUF` | −0.04 % | 在噪声内 |
| 读缓冲默认 4 KiB | +0.8 %，不显著 | 1 KiB 已能装约 12 个请求头 |
| 内置 tcache 分配器（feature `tc-alloc`） | +0.36 % | 天花板约 0.5 %，默认关闭 |

给想继续追那 3 % 的人：剖面上两次系统调用占 70 %（5 µs 里的 3.5–4 µs），用户态只有约 1 µs（`parse` 275 ns、`build` 145、`handle` 555）。所以差距约 150 ns，只能在那三段里——但三次针对 `parse` 的结构性改动全部落在噪声内，说明那 275 ns 是每请求的固定动作（条目构造、`Vec` 记账、偏移入库、收尾校验），不是扫描宽度。下一步该做的是给 `handle` 自己加 1/64 采样，把 555 ns 拆成路由、上下文、用户 handler、响应构造四段，而不是再猜一次。

## 统一响应

`Res` 给出 JSON API 真正需要的形状，一行一个，不用搭 builder 链，也不用 `Ok(...)`：

| 调用 | 返回 | 状态码 | 响应体 |
|---|---|---|---|
| `Res::success("ok")` | `Response` | 200 | `{"code":200,"message":"ok"}` |
| `Res::data(payload)` | `Response` | 200 | `{"code":200,"message":"success","data":<payload>}` |
| `Res::fail("库存不足")` | `Response` | 400 | `{"code":400,"message":"库存不足"}` |
| `Res::fail_with(Status::CONFLICT, "...")` | `Response` | 按给定 | 同形状，`code` 就是状态码 |
| `Res::err("...")` | `ApiError` | 400 | 同上形状，供 `Err(...)` / `?` |
| `Res::err_with(status, "...")` | `ApiError` | 按给定 | 同上 |

最省心的写法是让 handler 直接返回 `Response`，成功失败都不用包 `Ok`：

```rust
fn ping(_: &mut Request, _: &Context) -> Response {
    Res::success("ok")
}

fn detail(_: &mut Request, _: &Context) -> Response {
    if miss() {
        return Res::fail("没有这条记录");   // 400 + 统一形状
    }
    Res::data(row)
}
```

需要 `?` 传播、或者要复用别的返回 `ApiError` 的调用时，才用 `Result` 签名，配 `Res::err`：

```rust
fn detail(_: &mut Request, _: &Context) -> Result<Response, ApiError> {
    let row = load_row()?;                       // ? 照常可用
    if row.is_empty() {
        return Err(Res::err("没有这条记录"));     // ApiError，能进 Err
    }
    Ok(Res::data(row))
}
```

四点值得知道：

- `code` 是 **HTTP 状态码数字**（200 / 400 / 404 / 500），不是另一套字符串业务码。语义本来就由状态码承载，再发明一套码只会让两套码打架。
- 没有数据就不写 `data` 字段，而不是写 `null`——`{"code":200,"message":"ok"}` 一句提示就够，客户端判断"有没有 `data`"比判断"`data` 是不是 null"少一层分支。
- `fail` 和 `err` 是两个名字，因为 Rust 一个函数只有一个返回类型：`fail` 返回 `Response`（可直接 `return`），`err` 返回 `ApiError`（能放进 `Err(...)`）。同一件事，配合两种 handler 签名。
- 这几种调用**一定**是统一形状，不依赖 `http.envelope` 开关。你显式要来的形状，不该被全局开关再改一遍。
- `data` 直接序列化进同一个缓冲（中间不建 `serde_json::Value` 树），字段顺序与 `http.envelope` 产出的逐字节一致，所以打开那个开关不会改变这些响应的任何一个字节。

## 错误码

`code` 是 4 位数字：**前 3 位就是 HTTP 状态码，后 1 位是细分序号**。网关按状态码决定重试、缓存、告警；业务按细分码决定提示哪句话、走哪个分支。一张表同时服务两边，不用维护两套码互相翻译。

| 码 | 状态 | 含义 |
|---|---|---|
| `200` | 200 | 成功 |
| `4000` | 400 | 参数错误（通用） |
| `4001`–`4009` | 400 | 业务自定义（`4001` 库存不足、`4002` 余额不足……） |
| `4010` | 401 | 未认证 |
| `4030` | 403 | 无权限 |
| `4040` | 404 | 资源不存在 |
| `4090` | 409 | 冲突 |
| `4220` | 422 | 参数校验失败 |
| `4290` | 429 | 限流 |
| `5000` | 500 | 服务异常（通用） |
| `5001` | 500 | 下游 / 第三方服务异常 |
| `5002` | 500 | 数据库异常 |
| `5003` | 500 | 超时 |
| `5010` | 501 | 方法未实现 |
| `5050` | 505 | 协议版本不支持 |

`status_of` 只取前三位，所以码表往后加位数也不会破：`5001` → 500，`4220` → 422，`200` → 200。常量表在 `rsboot::web::code`。

```rust
// 业务错误：自己分配 4xx 段
Res::fail(4002, "余额不足");          // 400 {"code":4002,"message":"余额不足"}

// 服务异常：5xx 段
Res::fail(5001, "下游服务不可用");     // 500 {"code":5001,"message":"下游服务不可用"}
Err(Res::err(5002, "库存服务异常"))    // 同上，给 Result 签名的 handler
ApiError::upstream("第三方超时")       // 等价于 code = 5001
```

**协议层的早失败走同一套形状**。400（畸形请求）、413（body 超限）、414（请求行过长）、431（头部过大）、501（未知方法）、505（版本不支持）都由解析器直接拒绝，响应体同样是 `{"code":<码>,"message":"..."}` 并带 `connection: close`——客户端不需要为"还没进 handler 的错误"准备第二套解析。

## 扩展模块

核心只放协议、路由、提取器、错误这四件事。运维端点、Cookie、表单这类
“有人用、有人不用”的能力做成独立子 crate（同一 workspace），不用就不编译：

| crate | 能力 | 依赖 |
| --- | --- | --- |
| `rsboot-ops` | `/healthz`、`/readyz`（带依赖明细）、`/metrics`（Prometheus 文本） | `serde_json` |
| `rsboot-cookie` | Cookie 读取、`Set-Cookie`（`SameSite` / `HttpOnly` / `Secure` / `Max-Age`） | 无 |
| `rsboot-form` | `Form<T>`：`application/x-www-form-urlencoded` 提取器 | `serde_urlencoded` |
| `rsboot-static` | 静态文件：ETag / 304 / 单区间 206 / 穿越防护 / index | 无 |
| `rsboot-view` | Smarty 风格模板引擎：`{$x}`、`{if}`、带 `@index`/`@first` 的 `{foreach}`、`{for}`、`{capture}`、带参 `{include}` 与 `./`/`../` 相对引用、`{extends}`/`{block}`、`{cycle}`、`{html_select}`、20+ 修饰符、默认自动转义、`$smarty.*` 请求上下文、热重载、`.tplc` AST 缓存 | `serde`、`serde_json` |
| `rsboot-sse` | Server-Sent Events：`Event` 编解码（多行 `data`、`id`/`event` 防拆帧）+ 可配心跳，基于核心 `ChunkSink` | 无 |
| `rsboot-ws` | WebSocket：RFC 6455 握手 + 帧编解码（掩码、分片、ping/pong、关闭），基于核心的升级通道 | 无 |
| `rsboot-wss` | WebSocket 服务端层：房间、广播、慢消费者淘汰、在线统计，基于 `rsboot-ws` | 无 |
| `rsboot-claw` | 爬虫：per-host frontier + 去重 + 深度、RFC 9309 robots、零依赖 HTML 扫描、带 keep-alive 的 HTTP/1.1 客户端 | 无 |
| `rsboot-cloud` | **微服务内核**：注册发现 / 均衡（轮询·随机·加权·最少连接·一致性哈希）/ 灰度 / 染色 / 韧性（限流·隔离舱·重试）/ protobuf 零依赖编解码 / etcd v3 原生 gRPC | `serde`、`serde_json` |
| `rsboot-server` | **服务器运行时**：启动钩子 → 就绪 → 阻塞运行 → 排水（readyz 变 false）→ 停止钩子逆序，薄壳包在核心 `Server` 之上 | 无 |

```rust,ignore
use rsboot_ops as ops;
use rsboot_cookie::{self as cookie, SetCookie, SameSite};
use rsboot_form::Form;

ops::Metrics::install();          // 想在 /metrics 看请求数与时延才装，不装则热路径零成本

let r = Router::new()
    .get("/healthz", |_, _| ops::healthz())?
    .get("/readyz", |_, ctx: &Context| ops::readyz(ctx))?
    .get("/metrics", |_, _| ops::Metrics::scrape())?
    .post("/login", |req: &mut Request, _| {
        let mut resp = Res::success("ok");
        SetCookie::new("sid", "abc").path("/").http_only().same_site(SameSite::Lax).apply(&mut resp);
        resp
    })?;
```

核心侧只留两个**通用**钩子给它们用：`Headers::append`（`Set-Cookie` 允许重名
多条）和 `web::stats`（`fn(u16, u64)` 观察者，默认不装、装了才读时钟）。

### 流式响应与 SSE

`Response` 平时带的是物化好的 `body: Vec<u8>`。响应体大小要到生成时才知道的场合，
改用 `Response::stream` 直接写进连接：

```rust,ignore
use rsboot::web::http::Status;
use rsboot::web::response::Response;

let r = Response::stream(Status::OK, |sink| {
    sink.send(b"first\n")?;   // 每次 send 一块
    sink.send(b"second\n")?;
    Ok(())
});
```

写回层会自动切到 `transfer-encoding: chunked`、去掉 `content-length`，
而且不会把 body 物化进输出缓冲——handler 第一次 `send` 发生，字节就往外走。
HTTP/1.0 没有 chunked，流式在那里降级为「写完即断」，靠 EOF 界定 body。

`rsboot-sse` 把它包成 Server-Sent Events：

```rust,ignore
use rsboot_sse::{Event, Sse};

let (tx, rx) = std::sync::mpsc::channel::<Event>();
tx.send(Event::new("tick"))?;   // 任意线程都能发：抓取任务、数据库变更流、别的 worker

let r = Sse::new().heartbeat(std::time::Duration::from_secs(15)).stream(rx);
```

心跳是 `try_recv` + 50 ms 的让出式轮询，不是阻塞的 `recv_timeout`：
空转的流必须把 worker 让出来，而不是把它冻到下一个事件到来。

### WebSocket

流式响应仍然只是「一次请求一个 body」。WebSocket 是另一种形状：`101 Switching
Protocols` 之后，同一根 socket 双向走帧，直到一方关掉，请求/响应那套机制完全退出。

核心对这件事保持协议无关。`Response::on_upgrade(f)` 的意思是「把这个头写完，然后把
原始字节流交给 `f`」——`f` 只看得见 `Read + Write`，所以 `101` 可以承载 SMTP、数据库
协议，也可以承载 WebSocket。RFC 6455 的形状由 `rsboot-ws` 补上：

```rust,ignore
use rsboot_ws::{Message, Ws};

let r = Router::new().get("/ws", |req, _| {
    Ws::new()
        .max_message(64 * 1024)
        .ping_interval(Duration::from_secs(15))
        .serve(req, |conn| loop {
            let msg = conn.recv()?;   // 等的时候把 worker 让出来
            conn.send(&msg)?;
        })
})?;
```

握手校验（方法、`Upgrade` / `Connection` 的 token、`Sec-WebSocket-Key` 必须是 16 字节、
版本必须是 `13`、子协议协商）都在那边，掩码、分片重组、分片中间夹控制帧、文本帧的
UTF-8 校验、ping/pong、关闭握手也都在那边。`max_message` 是**先判后分配**，超限不会
为它分配内存。

`rsboot-wss` 是再往上的多连接层：房间、广播、慢消费者淘汰、在线统计。它存在是因为
「一条连接一个协程」的模型下有三处很容易写错——四条断开路径都要清理、别的线程想往
一根 socket 发东西、一个慢客户端把整个房间拖住。`Peer` 在 `Drop` 里注销，四条路径就
合成一条；广播走每连接一个有界队列，队列满了要么丢这一条，要么把它标记成「跟不上」，
由它自己的循环关掉（`Conn` 刻意不是 `Sync`：别的线程碰不到一条连接的 I/O）：

```rust,ignore
use rsboot_wss::{Control, Event, Hub};

let hub = Arc::new(Hub::new().capacity(64));
let r = Router::new().get("/ws", move |req, _| {
    let hub = Arc::clone(&hub);
    hub.serve(req, "lobby", |_, peer, event| {
        if let Event::Said(Message::Text(text)) = event {
            peer.say(format!("#{}: {text}", peer.id()));   // 发给同房间除自己以外的人
        }
        Control::Continue
    })
})?;
```

没有内置 TLS 服务端，所以 `wss://` 在入口终止（nginx、Caddy）——要带 `proxy_http_version
1.1` 与 `Upgrade` / `Connection` 两个头，否则代理会把请求降级，握手根本到不了这里。

### 静态文件

`Static` 拿 `Arc<OnceLock<Option<PathBuf>>>` 存根目录，`clone` 只加一个引用计数，
直接往路由上挂就行：

```rust,ignore
use rsboot_static::Static;

let assets = Static::dir("public").max_age(3600).immutable();
let files  = Static::dir("uploads").index("index.html");

let r = Router::new()
    .get("/assets/*path", {
        let s = assets.clone();
        move |req: &mut Request, _| s.serve_or_404(req)
    })?
    .fallback(files.clone().fallback());
```

要点：`If-None-Match` 优先于 `If-Modified-Since`（`*` 也算命中）；多区间 `Range`
直接忽略回 200（拼接分段的实现成本远大于收益）；路径逐段 `percent_decode` 后
拒绝 `.` / `..` / 含分隔符 / NUL 的段，`canonicalize` 之后还要 `starts_with(root)`，
软链指向外面一样拒绝。`not` 部分命中不了就 **404**，不返回 `None`——"拒绝"与
"不归我管"是两件事，混在一起会让上层误判。

### 模板引擎

`rsboot-view` 的架构照 minijinja（不建 token 流、边读边解析、AST 编译一次渲染多次），
语法照 Smarty。**不引第三方引擎**的理由很直接：引 `minijinja` / `tera` 就打破了
零依赖承诺，而它们说的是 Jinja 语法，跟 `{$x}` 不是一回事。

```rust,ignore
use std::sync::Arc;
use rsboot_view::Engine;

// 启动期编译一次，放 Arc 里跨 worker 共享；渲染期只查表，不加锁。
let view = Arc::new(Engine::new().add_dir("templates")?);

let r = Router::new().get("/orders", {
    let v = view.clone();
    move |req: &mut Request, _| {
        let data = serde_json::json!({ "title": "订单", "items": list });
        match v.render("orders.tpl", &data) {
            Ok(html) => Response::html(html),
            Err(e) => e.to_api_error().into_response(),
        }
    }
})?;
```

| 写法 | 含义 |
| --- | --- |
| `{$name}` `{$user.name}` `{$list[0]}` | 取值，点与下标可混用 |
| `{if $a > 1}…{elseif $b}…{else}…{/if}` | 条件，`and` / `or` / `not` |
| `{foreach $list as $it}` `as $k => $v` `{foreachelse}` | 迭代数组或对象 |
| `{$x\|escape}` `\|raw` `\|upper` `\|lower` `\|trim` `\|default:"-"` `\|length` `\|truncate:20` `\|json` `\|join:", "` `\|nl2br` | 修饰符，可链式 |
| `{include "x.tpl"}` / `{include file="x.tpl"}` | 引入子模板，共享父作用域 |
| `{literal}…{/literal}` `{* … *}` | 原样输出 / 注释 |
| `{extends "layout.tpl"}` | 继承父模板，编译期展开；环形继承报 `a → b → a` |
| `{block name="content"}…{/block}` | 具名可覆盖区；子模板的同名 block 替换父模板该区域 |
| `{assign var="x" value=$expr}` | 写入最内层作用域 |
| `{myfunc a=$x}` | 调 `Engine::func` 注册的函数 |

两处与 Smarty 有意不同：**默认开自动转义**（Smarty 默认关），因为忘记
`|escape` 的代价是 XSS，忘记 `|raw` 只是看到一个 `&lt;div&gt;`；`|json`
会把 `< > & '` 转成 `\uXXXX`，这样塞进 `<script>` 或 `data-*` 都不会提前
闭合标签。`include` 有 32 层上限，环形 include 报明确的错，而不是把 worker 栈打爆。

## 微服务分层（对齐 gboot 家族）

家族里各语言的微服务能力分层一致，Rust 侧用同一 workspace 的两个子 crate 落地：

| 层 | Go（gboot） | Rust（rsboot） | 职责 |
| --- | --- | --- | --- |
| 框架核心 | `gboot-core` | `rsboot`（根 crate） | 路由 / 绑定 / 校验 / 单服务调用 / HTTP 运行时 |
| 微服务内核 | `gboot-cloud` | `rsboot-cloud` | 注册发现 / 均衡 / 灰度 / 染色 / 韧性 / protobuf / etcd gRPC |
| 服务器运行时 | `gboot-server` | `rsboot-server` | 启动钩子 / 就绪 / 排水 / 优雅退出 |

`rsboot-cloud` 的边界：**核心包不碰网络** —— 连接池 / 熔断 / 单服务重试在核心
`rsboot::service` 里，cloud 只做**多实例编排**（按服务名挑实例）。protobuf 编解码
与 etcd v3 客户端都是零依赖自研（不引 prost / tonic / etcd-client），字节与
gboot-cloud 的 `ProtoCodec` / etcd 消息完全兼容。

```rust,ignore
use rsboot_cloud::{micro, Instance, MemoryRegistry, Registry};
use std::sync::Arc;

let reg = Arc::new(MemoryRegistry::new());
reg.register(Instance::of("user", "127.0.0.1", 8080));
let cloud = micro(reg);
assert!(cloud.pick("user").is_some());   // 按服务名挑实例
```

etcd 走原生 gRPC（h2c + 手写帧 + protobuf schema），直连内网 etcd 不引任何 gRPC 库：

```rust,ignore
use rsboot_cloud::{EtcdClient, EtcdRegistry};

let client = EtcdClient::connect("127.0.0.1", 2379);
let registry = EtcdRegistry::new(client);   // 实现同一个 Registry trait
```

## 源码文件命名

文件名 = 它的**模块名**，一律 snake_case：

```rust
pub mod extract;   // src/web/extract.rs
pub mod path;      // src/web/extract/path.rs
```

Rust 本身就是"文件即模块"（`mod x;` 找 `x.rs` 或 `x/mod.rs`），所以不需要 `#[path]`，
也不会踩 rustc 的 `non_snake_case` 警告——官方命名约定里模块和文件都是 snake_case，
PascalCase 只留给类型名。

好处不只是"合规"：文件名必须和模块名逐字符相等之后，区分大小写的文件系统
（Linux、CI 容器）上的编译结果与 macOS 一致，不会出现"本地能编、推上去 E0583"。

一类一文件：每个 public 类型单独一个文件，同目录并列；子模块按 rustc 默认规则住进
同名子目录（`src/web/extract/`、`src/config/watcher/`），父模块 `pub use` 回原路径，
`web::extract::FromRequest` 与 `web::extract::Path` 仍挂在同一个模块下。

集成测试与示例同样 snake_case：`tests/co.rs`、`tests/serve_e2e.rs`、`examples/hello.rs`
，即 `cargo test --test co`、`cargo run --example hello`。

这条约定不是口头约定：`scripts/check_file_names.py` 会检查文件名是否 snake_case、
文件名与模块名是否一致、`mod x;` 是否找到精确大小写的 `x.rs` 或 `x/`、一个文件里
有没有多个 `pub` 类型、有没有残留 `#[path]`，CI 里当失败项跑。
`server/poll.rs`（poll 集合与 Waker/Event/Session 同处一文件）在脚本里带理由白名单。

## 设计亮点

1. **零第三方运行时。** HTTP/1.1 解析、keep-alive 连接管理、`writev` 批量写、poll 循环、M:N 调度器全部在仓库内。依赖层级是 serde 级，不是 tokio 级。少一层活动部件，也不用把版本绑在某个异步运行时的内部实现上。

2. **handler 保持同步，却不阻塞服务。** handler 就是 `fn(&mut Request, &Context) -> Result<Response, ApiError>`。有栈协程让状态活在真实栈上，`&mut Request` 可以跨让出点持有——这是编译器生成状态机做不到的事，不然就得在生命周期上打一堆补丁。

3. **两层刻意分开。** 连接由事件循环多路复用，请求跑在协程里。协程数量对应的是**正在处理的请求**，不是打开的连接——所以 keep-alive 连接每条只花几十字节，而不是 64 KB 栈。

4. **数据库 socket 会让出。** `mysql+co://…` 让 MySQL 驱动走协程 socket，慢查询把请求挂起，而不是焊死一个 worker。钩子是进程级、模式是线程局部，所以同一进程里的两个引擎不会互相污染。

5. **下游调用也让出。** `ctx.service("name")` 自带连接池、重试、熔断；socket 读是协程感知的，一个慢依赖只拖慢一个端点，不会拖垮整台服务。

6. **一个响应体，一个错误类型。** `Api(...)` 把成功和失败包成同一形状；`ApiError` 是 handler 唯一会返回的错误类型，状态码映射由它负责。SQL 原文和内部路径进日志，绝不回给客户端。

7. **安全在启动期失败，不在运行期失败。** CORS 配置写错就起不来，而不是静默放行一切。令牌桶限流、安全响应头、连接串密码脱敏都是内置的。

8. **生命周期与优雅下线是一等公民。** 模块实现 `init / start / stop / drain` 四钩子，逆序关闭。收到 SIGTERM 先进跛鸭期（`http.drain_secs`），此时 `/ready` 返 503，让负载均衡在连接被硬断之前把流量摘走；关闭期新请求返 503，而不是连接被重置。

9. **OpenAPI 是长出来的，不是贴上去的。** `RouteDoc` 挂在路由定义上，`/openapi.json` 与 `/docs` 和 handler 共用同一个事实来源。

10. **配置分层、dev/prod 分离、支持热加载。** YAML / ini / env 三层，`app.env` 切换行为，文件监听器让你改配置不用重启。

## 快速开始

```bash
cargo run --example Hello
curl -i http://127.0.0.1:8000/api/hello/rsboot
```

最小形态：

```rust
use rsboot::{ApiError, App, Config, FromRequest, Path, Response, Router};

fn main() -> rsboot::Result<()> {
    let config = Config::new()
        .set("app.env", "dev")
        .set("http.bind", "127.0.0.1:8000")
        .set("http.docs", "true");

    let mut app = App::builder()
        .config(config)
        .database("default", "sqlite:///hello.db")
        .build()?;

    let router = Router::new()
        .get("/", |_, _| Response::text("rsboot is running\n"))?
        .get("/api/hello/{name}", |req, _| -> Result<String, ApiError> {
            let Path(name) = Path::<String>::from_request(req)?;
            Ok(format!("hello, {name}"))
        })?;

    app.serve(router)
}
```

`serve` 自带信号处理：停止 accept、等 worker 收尾、逆序关模块，不需要在外面再叠一套。

## 已知限制

如实列出，因为一个藏起短板的框架比一个写明短板的框架更糟：

- JSON-RPC 2.0 尚未实现（规划中的 S12–S13）
- 没有内置 TLS 服务端：`https://` / `wss://` 由前置反向代理终止
- gRPC 明确不做：它要 HTTP/2，等于把 `h2` 拉进来，与「零第三方运行时依赖」冲突
- 认证只到 `Bearer` / `ApiKey` 两个提取器，没有完整的角色与权限体系
- 协程栈固定 64 KB，1 万并发约需 640 MB 栈内存
- 客户端**建连**仍是阻塞的，连接建立之后的读写才走协程
- 主路径上读请求头与请求体仍可能阻塞 worker

## 路线图

下一步全部方向——P0 追平 actix-web 剩下的 3.3%、P1 稳定性与长跑、P2 能力补齐，
以及「哪些已经测过、别再试」的清单——都记在 [`docs/ROADMAP.md`](docs/ROADMAP.md)。
性能数字与测量协议见 [`docs/perf-log.md`](docs/perf-log.md)。

## 许可

MIT OR Apache-2.0，任选其一。
