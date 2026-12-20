# rsboot 路线图（下一步全部方向）

这份文档是"接下来做什么"的唯一清单。性能数字的口径见 [`perf-log.md`](perf-log.md)，代码口径是"核心零第三方依赖、扩展能力一律走 `rsboot-*` 独立 crate"。

状态标记：`[x]` 已完成并验证 / `[ ]` 待做 / `[~]` 部分完成。

---

## 0. 当前站位（作为所有目标的基线）

| 项 | 现状 |
|---|---|
| 核心 | HTTP/1.1，thread-per-core + 协程调度（`server::mn`），零第三方依赖，`src/` 约 16k 行 |
| 核心已内建 | 路由（前缀树）、`Path<T>`/`Query<T>`/`Bearer`/`ApiKey` 提取器、统一 `Res`/`ApiError`/`exception`、CORS/限流/安全头/访问日志中间件、`service` 池+重试+熔断、MySQL 协程化驱动、`config` YAML+分层+**热加载 watcher**、`runtime` module/lifecycle+优雅停机、`web/openapi`(`RouteDoc` + `/openapi.json` + `/docs`)、`web/stats` 钩子 |
| 扩展 crate | `rsboot-ops`、`rsboot-cookie`、`rsboot-form`、`rsboot-static`、`rsboot-view`、`rsboot-sse`、`rsboot-ws`、`rsboot-wss`、`rsboot-claw` |
| 性能 | 4 worker / 客户端 4 线程 p16：rsboot 999.4k，actix-web 4 1033.2k，**落后 3.27%**，胜场 1:19 |
| 流式 | `Response::stream` + `ChunkSink` + chunked 写回；HTTP/1.0 降级为"写完即断" |
| 协议升级 | `Response::on_upgrade` + `Duplex`（`Read + Write`）：核心只交字节流，`101` 之后是什么协议由扩展 crate 决定 |
| 模板 | `{extends}` / `{block}` / `{assign}` / `{if}` / `{foreach}`，编译期展开继承 |
| 测试 | `cargo test --workspace` 535 passed |

任何性能项必须走 `ab5.sh` 两批反序（AB / BA 各 10 轮 × 8s），噪声底 **±0.35%**；单批同向才算收益，两批反向即噪声。

---

## 1. P0 —— 把 3.3% 追回来（唯一有明确对手的目标）

剖面上每请求 2 829–6 287 ns，其中两次 syscall 占 70%，用户态只剩约 1 µs（parse ~275 / build ~145 / handle ~555 ns）。3% ≈ 150 ns，只能从 parse / build / handle 三段的固定动作里抠。

### 1.1 先把 handle 的 555 ns 拆开（测量项，不改代码）

- [ ] 在 `Route.rs` 的 `dispatch` / `finalize` 与 handler 返回处加 1/64 采样（复用 `profile` 已有开关，关闭时零开销）
- [ ] 把 555 ns 分成四段：路由匹配 / 上下文构造 / 用户 handler / 响应构造
- [ ] 产出一张"每段 ns + 占比"表追加进 `perf-log.md`
- 验收：四段之和与 555 ns 的误差 < 10%，且能指出最大的一段

**在这张表出来之前，下面 1.2–1.6 都不许动手**——历史三次"应该会快"的改动全部落在噪声底内或微负。

### 1.2 日期头缓存

- [ ] `Date` 头改成每秒一算：后台协程（或写路径首次调用时）生成 `&'static str`，热路径只做一次指针拷贝
- 依据：每请求都在做 `strftime` 等价工作 + 堆分配，属于"固定动作"里最肥的一块
- 验收：`ab5.sh` 两批同向，均值 ≥ +0.5%
- 风险：秒边界漂移 1 秒（HTTP 允许），注意别让缓存的字符串生命周越过 `write`

### 1.3 状态行与常见响应头静态化

- [ ] `200 OK` / `404 Not Found` / `500 Internal Server Error` 等 reason phrase 换成 `&'static str` 查表，不走 `write!`
- [ ] `server:` / `connection:` 头值预置为静态切片
- 验收：`build` 段 ns 下降，整体两批同向 ≥ +0.3%

### 1.4 请求头容器容量复用

- [ ] 核实 `Headers` 的 `Vec` 是否每请求 `clear()` 后重新增长到 12–16 槽（模板 `perf-log` 已证"内联 20 槽"是 −8.3%，但**跨请求复用容量**是另一件事，没试过）
- [ ] 做法：连接对象上挂 `Vec<Hdr>` 池，`serve_once` 里 `split_off` 交给请求、请求 Drop 时退回
- 验收：两批同向 ≥ +0.3%；若为负，记入"已否决"

### 1.5 路由匹配内联

- [ ] 前缀树首层按首字节做 256 项分派表（`path[0]` 直接定位到子树），省掉首层线性比较
- [ ] 静态段（无 `:` 参数）走"整段 memcmp"而非逐字节；参数段才回退到扫描
- 依据：路由表 20 条内影响可忽略，200 条以上才显现；本例只有 `/json`、`/plaintext` 等少数路由，**收益预期低**
- 验收：两批同向 ≥ +0.3%，否则不做（防止为了"架构好看"付性能账）

### 1.6 写路径 syscall 摊薄（唯一能碰到 70% 的地方）

- [ ] 试 `MSG_MORE` / `TCP_CORK`：把 head 与 body 两次 `write` 合成一次内核可见的段（Linux 专属，需 `cfg`）
- [ ] 试 per-worker 的 `sendmsg` + `iovec[2]`（head/body 分离的不连续写），与现有 writev 分支对比
- 说明：`SO_REUSEPORT`、`io_uring`、攒批、关协程、`SNDBUF` 调整都已测过无效或更差，**不要重试**
- 验收：`wr/req` 从 1.00 降到 0.5 才有意义；只降 syscall 次数不降时间的不算

### 1.7 单请求栈与 `mn` 调度开销

- [ ] 量一次 `serve_once` 协程切换成本（`yield`/`resume` 的 ns）
- [ ] 若 > 100 ns，试"同一协程连跑 2 个请求再让出"（历史测过"连跑多请求"是 −12%，但那是"每连接常驻 task"的重构，不是这个最小改动；若复测仍负，记入已否决）

---

## 2. P1 —— 稳定性、抖动、长跑

Mac 本机交替 5 轮 A/B（加流式前后）落在 57k–73k QPS、同代码自身波动 ±13%，**该机不能做判定**，只能做冒烟。真实判定必须在 4 核云主机上按协议跑。

- [ ] **抖动归因**：在云主机上跑 10 轮 × 8s，记录每轮的 QPS、P99、`/proc/interrupts` 增量、CPU 频率、`steal` 时间，判断抖动来自中断合并、频率调节还是同机邻居
- [ ] **Soak test**：连续 1h + 24h，采样 RSS / fd 数 / P999，画曲线；RSS 单调上升即为泄漏
- [ ] **空闲连接读缓冲瘦身**：keep-alive 空闲期把读缓冲降到 1 KiB 以下（现在是常驻大 buffer），N 个空闲连接 × 8 KiB 是实打实的内存账
- [ ] **慢客户端背压**：写侧 `EAGAIN` 时协程让出并记录水位；单连接积压超过阈值直接断开（防 slow-read 占满 worker）
- [ ] **流式健壮性**：客户端提前断开（`EPIPE`）必须终止生成器；SSE 单 worker 连接数配额，防止一个 worker 被 100 个空转流吃满
- [ ] **HTTP/1.0 流式策略**：当前"写完即断"，评估"小于阈值时物化后带 `content-length`"是否更优
- [ ] **请求走私防护**：`Content-Length` 与 `Transfer-Encoding` 同时出现、重复 `Content-Length`、`TE: chunked, chunked` 一律 400
- [ ] **慢速攻击**：读头阶段总超时（slowloris），按 worker 连接数上限
- [ ] **压测回归脚本**：`benches/ab5.sh` 固化进仓库，参数从环境变量读，避免每轮手敲

### 2.8 并发内存与阻塞点（README 自己列的 limitation，逐条消）

- [ ] **协程栈**：`mn/Co.rs` 的 `STACK_SIZE = 64 KiB` 是固定值，10k 并发 ≈ 640 MB 栈。已有 `take_stack`/`give_stack` 栈池，但池只解决复用、不解决峰值。可选方向：按路由分级栈（轻请求 16 KiB / 重请求 64 KiB）、栈按需增长（guard page + grow），先量一次 `10k` 并发下的 RSS 再决定
- [ ] **客户端 connect 仍阻塞**：`service` 的建连走阻塞 `connect`，慢 DNS/慢握手会钉住 worker；改成协程化 `connect`（`coio` 已有写侧经验）
- [ ] **主路径读头/读体可能阻塞**：确认 `serve_once` 里 `read` 何时让出（`EAGAIN` 后），慢客户端粘包时是否会把整个 worker 拖在同一个 fd 上
- [ ] **10k 并发实测**：按协议跑 10k 连接 p1，观察 RSS、P999、`EAGAIN` 次数，作为上面三条的判定基线

---

## 3. P2 —— 能力补齐（对标 actix / axum / Spring Boot）

原则：每个能力一个独立 crate，核心不新增依赖；crate 之间可以互相依赖，但不许反向污染核心。

### 3.1 协议与传输（核心的真空白在这里）

- [ ] `rsboot-compress`：**当前完全没有响应压缩**（`src` 里没有 `content-encoding`），大 JSON 走网络全是白扔的字节。按 `Accept-Encoding` 与 `content-type` 白名单、按体积阈值（< 1 KiB 不压）；流式响应支持边压边发
- [x] `rsboot-ws`：RFC 6455 握手 + 帧编解码（掩码、分片、ping/pong、close）。
  **没有复用 `ChunkSink`**：流式响应是「一次请求一个 body」，而升级之后请求/响应那套机制就退场了，
  只剩「能读能写」。核心给的是 `Response::on_upgrade(f)` + `Duplex` 这个协议无关的通道，
  `rsboot-ws` 在上面实现 RFC 6455（含 `max_message` 先判后分配）。
- [x] `rsboot-wss`：多连接层——房间、广播、慢消费者淘汰、在线统计。`Peer` 在 `Drop` 里注销，
  四条断开路径（对端断、心跳超时、处理器返回、优雅下线）合成一条清理路径；广播走每连接有界队列，
  满了丢一条或标记淘汰，由该连接自己的循环关掉。
- [ ] `rsboot-multipart`：流式解析 `multipart/form-data`，小文件进内存、超阈值落临时文件，支持进度回调（现在 `rsboot-form` 只吃 urlencoded）
- [ ] `rsboot-tls`：`rustls` 封装，feature-gated；`App` 增加 `serve_tls_with`。**核心零依赖不变**，TLS 只是可选 crate。
  在此之前 `wss://` 由前置 nginx / Caddy 终止（需要 `proxy_http_version 1.1` + `Upgrade`/`Connection` 两个头）
- `rsboot-h2`：**不做**。README 已声明 gRPC out of scope，理由是 HTTP/2 要拉 `h2` 进来、等于放弃零运行时依赖；h2c 同理，收益（连接复用）在 keep-alive 已经够用的场景里换不回这笔账

### 3.2 校验与人体工学（提取器与体积上限都已有）

已有：`Path<T>` / `Query<T>` / `Json<T>`（错误形状对齐 FastAPI 422）/ `Form<T>`（`rsboot-form`）/ `Bearer` / `ApiKey`；
`http.max_body_bytes` 已在 `config` 里（dev 1 MiB、prod 10 MiB）并接到 `limits.max_body`。

- [ ] `rsboot-validate`：声明式字段校验（`#[derive(Validate)]` + `len/min/max/regex/oneof`），错误聚合成 `{"code":4003,"message":"...","fields":{...}}`。**这是唯一真缺口**，现在每个 handler 都要手写 if
- [ ] `content-type` 强校验：`Json<T>` 现在只凭 body 解析，`text/plain` 里塞 JSON 也能过；按 `Accept` 协商返回形状（`application/json` vs `text/html` 错误页）
- [ ] `rsboot-macros`：`#[get("/x")]` 路由糖、`#[derive(Extract)]`、`routes![...]` 批量注册
- 不做：完整 RBAC（README 已明说认证停在 Bearer/ApiKey），要做也是独立 crate，不进核心

### 3.3 数据与状态（已有 `service` 池 / 重试 / 熔断 / MySQL 协程化驱动）

- [ ] `rsboot-redis`：手写 RESP2/RESP3 客户端 + 连接池 + pipeline，socket 走 `coio`（和 MySQL 驱动同一套让出机制）
- [ ] `rsboot-cache`：进程内 LRU + TTL（分片锁，避免全局 mutex），可切到 redis 后端；`Res` 层加 `Cache-Control` 糖
- [ ] `rsboot-job`：`@Scheduled` 风格定时任务 + 一次性延迟任务，挂在 `mn` 调度上（现在完全没有，`cron`/`scheduled` 在 `src` 里零命中）
- [ ] `rsboot-queue`：进程内任务队列 + 并发 worker + 重试/退避
- [ ] 只读副本 / 分库路由：`service` 已有连接池，缺"按读写选池"的声明式配置

### 3.4 可观测性与运维（健康检查 / `/metrics` / 优雅停机 / 热加载 均已内建）

- [ ] 结构化访问日志：`web/middleware/log.rs` 现在是文本行，补 JSON 行 + `traceparent` 透传（跨服务追踪）
- [ ] 慢请求日志：阈值可配，记录路由、耗时、状态码、trace id，不落敏感头
- [ ] `/metrics` 补运行时指标：协程数、栈池命中率、连接数/idle、写侧 `EAGAIN` 次数、路由级 QPS/延迟直方图（现在只有通用计数）
- [ ] 采样剖面做成运维开关：`--features prof` 编译 + `RSBOOT_PROFILE=1`，线上排障用，默认零开销
- [ ] 优雅停机补指标与超时：drain 期间的剩余连接数、超时强制关闭计数
- 不做：另起 `rsboot-metrics` crate（`rsboot-ops` 已有 `/metrics`，重复建设）

### 3.5 静态资源与模板增强（已有 ETag / 304 / 单段 206 / 穿越防护 / index）

- [ ] `rsboot-static`：Linux `sendfile`（大文件零拷贝）+ 预压缩旁路（`.gz` / `.br` 存在就直接发，配 `content-encoding`）
- [ ] `rsboot-static`：`Vary: Accept-Encoding`、`If-Modified-Since` 与 `If-None-Match` 并存时的优先级、目录列表默认关闭的显式参数
- [x] `rsboot-view` v1.9：`{cache}` 键加"入口模板"维度（同一片段被不同页面 include 不共享），`ttl` 支持表达式，`{break}` 在 cache/nocache 内的语义补测
- [x] `rsboot-view` v1.8：`{nocache}`（`{cache}` 内按段切分，静态段各自缓存、动态段每次执行），`Stats` 增渲染次数/累计微秒，对象数字下标按字符串键查
- [x] `rsboot-view` v1.7：`{cache name= ttl=}` 片段缓存（重建即失效），双引号字符串变量插值，`Stats` 增片段命中计数，`CACHE_FORMAT` 2
- [x] `rsboot-view` v1.6：`Engine::error_page` / `render_error`（HTML 错误页 + JSON 兜底），`Stats` 增加 `.tplc` 命中/未命中，`{foreach}` 迭代对象按 key 排序
- [x] `rsboot-view` v1.5：`$smarty.post`/`cookies`/`server` 请求上下文，`|escape:"url"|"js"|"attr"` 三种模式，多级 `{extends}` 覆盖链测试，`Engine::stats()` 运维快照
- [x] `rsboot-view` v1.4：`{section}` 兼容（`$i` 绑下标 + `$smarty.section.i.*` 全套属性，`start`/`step`/`max`/`{sectionelse}`），参数支持裸词，`Engine::dependencies()` / `template_names()` 出 `{include}` 依赖图
- [x] `rsboot-view` v1.3：`{strip}` 空白压缩（块内逐行 trim 再拼接，正文段落别包）、`|date` 时区（`Engine::timezone(8.0)` 默认 + 修饰符第二参数 `"+9"`/`"-5:30"` 覆盖，`$smarty.now_date` 跟随，`now` 仍是 unix 秒）
- [x] `rsboot-view` v1.2：`{while}` + `{break}` / `{continue}`（控制流用 `Flow` 返回值逐层传递，循环消化、容器透传；`{break}` 在非循环体是编译错误，`while` 有 100 万次上限）
- [x] `rsboot-view` v1.1（含 v1.0）：`{for}`/`{capture}`/循环属性（`$it@index` 等）/带参 `include`/`{cycle}`/`{html_select}`/`globals`/`render_response`，修饰符补 `|date` `|number_format` `|substr` `|replace` `|split` `|pad` `|repeat` `|capitalize` `|urlencode` `|strip_tags`，运行期错误带 `模板:行`
- [x] `rsboot-view` v1.1：内建变量 `$smarty.now`/`now_date`/`tpl`/`version`，请求上下文 `$smarty.get`/`params`/`path`/`method`（`render_request` + `request_context`，query 百分号解码）
- [x] `rsboot-view` v1.1：模板热重载（按间隔 `stat` 目录 + 增量重建 + 快照整体替换，重建失败保留旧快照并记 `reload_error`）
- [x] `rsboot-view` v1.1：`.tplc` AST 缓存落盘（mtime+size → 内容指纹 → 重新解析三级复用，tmp+rename）
- [x] `rsboot-view` v1.1：模板引用模板——`{include}`/`{extends}` 的 `./`、`../` 相对当前模板解析，编译期校验"存在 + 不成环"，运行期只一次哈希查找（不内联子 AST）

### 3.6 接口契约与国际化（`web/openapi` 已有 `RouteDoc` + `/openapi.json` + `/docs`）

- [ ] OpenAPI 补严格度：请求/响应体 JSON Schema、`oneOf` 错误体、按 module 分组 tag、鉴权 scheme 声明
- [ ] `rsboot-i18n`：`Accept-Language` 协商 + 消息目录（TOML/JSON）+ `Res::success` 自动本地化（`src` 里零命中，全空白）

### 3.7 测试与开发体验

- [ ] `rsboot-test`：`TestClient`（不起真实端口，直接喂字节进 `serve_once`）+ 断言宏 + 临时服务 helper
- [ ] `examples/` 补齐：CRUD、SSE 推送、上传、模板站
- [x] `examples/`：WebSocket 聊天（`rsboot-ws/examples/chat.rs`，单房间手写广播）
  与多房间服务端层（`rsboot-wss/examples/lobby.rs`，房间列表 / 在线人数 / 换房重连）
- [ ] `cargo rsboot new` 脚手架（独立 bin crate，模板内置）

### 3.8 `rsboot-claw` 爬虫（v0.1 已落地）

v0.1 的定位是"能独立跑起来、礼貌、可测"，架构 fork Scrapy 的分层（Scheduler / Downloader / Parser / Policy），但落到同步模型，不引 tokio。

- [x] `frontier`：per-host 分桶的待抓队列、URL 归一化去重（`http://a.com` == `http://a.com/` == `:80`）、深度限制、per-host 限速（robots 的 `Crawl-delay` 会抬高该站）
- [x] `http`：HTTP/1.1 GET、keep-alive 复用、复用死连接自动重连一次、`Content-Length`/`chunked`/读到 EOF 三种 body、3xx 跟随 ≤5 跳、body 上限
- [x] `html`：一趟扫描不建树，链接 / `rel=nofollow` / `<base>` / `<title>` / `meta description` / `link rel=canonical` / `h1–h6` / 可见文本，跳过 `script`/`style`/注释
- [x] `robots`（RFC 9309）：最长匹配、等长 Allow 胜、`*` 通配与 `$` 锚定、按 UA 前缀选组
- [x] `Crawler`：`std::thread::scope` 多 worker 抢一把 `Mutex<Frontier>`，handler 同步调用，`Stats` 汇总（页数/字节/错误分类/robots 拦截/去重/超深）
- [x] e2e：用 rsboot 自己起站点再爬它（robots 拦截、重定向归属、回环去重、`max_pages`、连不上不挂死）
- [x] v0.2 `sitemap.xml`：`sitemap::parse` 解 `<urlset>` / `<sitemapindex>`；`.sitemap(true)` 把 robots 的 `Sitemap:` + `/sitemap.xml` 当种子，index 往下两层；`.xml.gz` 不支持（解 gzip 要引库）
- [x] v0.2 Pipeline：`Sink` trait（`on_page` / `on_error`）+ `JsonlSink`（一行一页，手写 JSON 转义）+ `CollectSink`；`Crawler::sink(Arc<dyn Sink>)` 走旁路，不影响调度
- [x] v0.2 Middleware：`Middleware` trait 三钩子（`before` / `after` / `on_error`）返回 `Continue`/`Retry`/`Skip`；`RetryPolicy`（`408`/`429`/`5xx` + 网络错误）、`RotateUserAgent`（确定性轮转）、`StaticHeaders`。重试硬上限 5 次，退避由 `Crawler::retry_backoff` 统一控制
- [x] `Client::get_with`：中间件能带额外请求头；`user-agent` 覆盖、`host`/`connection`/`accept-encoding` 忽略（否则改出协议错误）、含 CR/LF 的头直接丢（防请求头注入）
- [x] v0.4 代理：明文 http 代理（absolute-form 请求行 + `Proxy-Authorization: Basic`，零依赖手写 base64）；池键带代理地址，换代理不复用旧连接。不做 `CONNECT` 隧道（那是给 TLS 的，claw 不做 TLS）
- [x] v0.4 断点续爬：`.checkpoint("crawl.wal")`，WAL 记 `+ 深度 key` / `- key`；恢复时 `seen` 取所有 `+`、pending 取"有 `+` 无 `-`"按原序重放。**只记 `seen` 是错的**——中断时"已入队没抓"的 URL 会丢，而种子在 `seen` 里会让恢复后的队列直接空掉
- [x] v0.5 per-host 并发：`.max_per_host(n)` 限"同时几发"（`delay` 限的是"隔多久"），名额由 `Drop` 归还，handler panic 也还。顺手修掉一个真 bug：worker 见到 `Empty` 就退出，但队列常空在"还有几发在路上、抓完会推新链接"的那一刻——单站场景下并发会退化成 1，尾部整段丢掉；现在只有"队列没活 **且** 在飞为 0"才报 `Empty`
- [x] v0.5 内容去重：`.avoid_duplicate_content(true)`，正文 64 位 FNV-1a 指纹，不同 URL 同正文只交付一次；命中页仍抽站内链接继续走。碰撞后果是"少交一页"，不会混页
- [x] v0.6 优先级调度：`.priority_fn(|u| …)` 给 URL 打分，同站内大的先抓、同分保持 FIFO；`.seed_with(url, p)` 给种子带分。跨站**不比较**——按 host 轮转是礼貌的一部分，让高分站插队会饿死慢站。为什么不改 handler 签名为 `-> Vec<(String, i32)>`：v0.1 定的签名，而"哪类 URL 要紧"通常只看地址本身
- [x] v0.7 URL 过滤：`.deny("*.pdf")` / `.allow("/docs/*")`，匹配对象 `path?query`，`*` 是唯一通配符、整串匹配、deny 优先、allow 非空即白名单。被拒的链接不入队不发请求。**`?` 不能兼作通配符**：一开始支持过"任意单字符"，撞上真实写法 `"?page=*"` 会静默不匹配，直接删掉
- [x] v0.8 会话 cookie：`cookies` 模块（per-host jar，RFC 6265 里真正会被爬虫撞上的部分：`Domain`/`Path`/`Secure`/`Max-Age`/`Expires`，RFC 1123 日期手写解析，`days_from_civil` 处理闰年）。域名校验双向——别人给本域塞 cookie 不收；`Path` 前缀匹配要求后紧跟 `/`（`/docs` 匹配 `/docs/x`，不匹配 `/docsomething`）；`Secure` 在 http 下不发。默认开，每 worker 一个 jar。**Headers 里的显式 `Cookie` 优先**，两条 cookie 头同时发没有意义
- [x] ~~v0.9 HTTPS 走可选 `tls` feature（`rustls` + `webpki-roots`）~~ 已放弃：开了这个 feature 就不是零依赖了，与 "fork 架构不 fork 代码" 的定位冲突
- [x] v1.0 HTTPS 自研 TLS 1.3（零依赖）：`src/tls/` 手写 x25519、ChaCha20-Poly1305、AES-128/256-GCM、SHA-256/384/512、HMAC/HKDF、DER/X.509、RSA（PKCS#1 v1.5 + PSS）、ECDSA（P-256/SHA-256、P-384/SHA-384）、Montgomery 大数、链校验、握手状态机。根证书读系统 bundle（`SSL_CERT_FILE` 或常见路径），另留 `trust_roots()` 注入私有 CA
- [x] v1.0 链校验的两个真实世界坑：① 服务端发来的根常是「被旧根交叉签过」的形态（`SSL.com TLS ECC Root CA 2022` ← `AAA Certificate Services`），而系统根里是自签形态 —— 只按名字取第一个签发者会走进死路，改成多路径 DFS；② 名字比较必须按 RFC 5280 比属性内容，不能比字节（同一 CN 在不同证书里可能一个是 PrintableString、一个是 UTF8String）
- [x] v1.0 密码学调试方法论：密钥调度用 RFC 8448 §3 的 early/derived/handshake/s hs 中间值逐段核对，再和本地 `openssl s_server` 的 keylog 逐字节比对；`maskedDB` 左位检查必须在「异或解开前」做（写错位置会导致只在某些模数上失败，本地向量还测不出来）
- [x] v1.1 TLS 1.2（老站点兼容，零依赖）：`src/tls/Tls12.rs` 只做 ECDHE + AEAD 四套件（ECDHE-ECDSA/RSA × AES-128-GCM / ChaCha20-Poly1305），CBC/重协商/会话复用/客户端证书/有限域 DHE 全不做；`ClientHello` 用 `[1.3, 1.2]` 双版本 + 混排套件，一个 hello 直接协商出结果，没有 retry 回退。实测 `www.baidu.com`（只认 1.2）HTTP 200，此前是 alert 70
- 不做：SSLv3 / TLS 1.0 / TLS 1.1（RFC 8996 判死，且只有 CBC 套件）、DTLS/QUIC、P-521/Ed25519 证书（系统根里约 30% 是这两类，但真实站点 leaf/中间证书基本不用）、`CONNECT` 隧道（https 走明文代理还是明确报错）
- 不做：JS 渲染（要 headless browser）、gzip 解压（请求侧直接 `identity`）、分布式调度（单机爬虫不做分布式协调）

---

## 4. P1/P2 —— 工程与发布

- [ ] **README 补齐**（英文主版 + `zh-CN` / `ar` / `de` / `fr` / `ru` 五语言同步）：
  - `Extension crates` 表补 `rsboot-sse` / `rsboot-ws` / `rsboot-wss` 行
  - 新增「Streaming / chunked / SSE」章节（含 `Response::stream` 用法与 HTTP/1.0 降级说明）
  - [x] 新增「WebSocket」小节（升级通道、`rsboot-ws` / `rsboot-wss` 分工、无内置 TLS 说明），英/中两版已补
  - `rsboot-view` 语法表补 `{extends}` / `{block}` / `{assign}`
  - 文末链接本 `ROADMAP.md`
- [x] ~~已知 flaky~~ 已修（v0.9 顺手）：根因就是 `TempDir` 撞名——`pid + 当前纳秒` 在 macOS 上时钟粒度粗，两条测试线程会算出同一个目录，其中一个 `Drop` 时把另一个的目录删了，于是偶发 404。改成 `pid + 进程内 AtomicU64 计数器`，连跑三次全量 452/452/452 无一失败
- [ ] **CI**（GitHub Actions）：`cargo test --workspace` + `cargo clippy -D warnings` + 交叉编译 `x86_64-unknown-linux-gnu` / `musl` / `aarch64` + 保留 `benches/*` 独立 workspace 的构建检查
- [ ] **benches 独立化**：已给 `benches/{load,rsboot_serve,micro,slow_down}/Cargo.toml` 尾部加空 `[workspace]`，并在根 `Cargo.toml` 加 `exclude`；两处需在 CI 里各跑一遍防止回归
- [ ] **发布节奏**：crates.io 先发核心，再按依赖序发 `rsboot-*`；遵守"每天最多一版"
- [ ] **版本号策略**：`0.x` 期间 minor 升位即允许破坏性变更，写进 README 的 `Known limitations`
- [ ] **兼容性冒烟矩阵**：`curl`（1.0/1.1、HEAD、Expect: 100-continue）、`wrk`、`ab`、Chrome DevTools，脚本化

---

## 5. 明确不做（已测过，别重复投入）

来自 `perf-log.md` 的"已否决"表，此处只列结论：

- `Hdr` 压缩到 32 字节（−0.59%，拆表多一次间接寻址）
- parse 热循环 `get_unchecked`（−1.69%）
- 响应头跳过名单首字节预筛 / 手写 CRLF 扫描（−1.36%，`memchr` 更快）
- `from_utf8_unchecked`（−0.99%）
- 响应头 `Vec` 线程本地池化（−0.35%，借用到函数末编译不过）
- `target-cpu=v3/native`（两批反向 = 噪声）
- `Headers` 内联 12 槽（−8.3%，memset 比 malloc 贵）
- 自研 tcache 分配器默认开启（+0.36%，天花板 0.5%，保持 feature 关闭）
- 全攒进 `out_buf` 合并写（−4.3%）
- 读侧统计探针（−2.3%）
- 每连接常驻 task / 同协程连跑多请求（−12%）
- `SO_REUSEPORT` 每 worker 自 accept（稳态无收益）
- 关协程、io_uring 批量化、调小 `SNDBUF`/`RCVBUF`（更差或无收益）
- 读缓冲默认 4 KiB（+0.8%，不显著）
- **解析器结构性重构**：三次结构性改动全部落在噪声底内，275 ns 不在"扫几趟"

另外三条是产品层面的决定，不是性能实验：

- **HTTP/2 / gRPC**：README 已声明 out of scope，要拉 `h2` 进来、等于放弃零运行时依赖
- **另起 `rsboot-metrics` / `rsboot-openapi` crate**：`rsboot-ops` 与 `web/openapi` 已有，重复建设
- **核心内建完整 RBAC**：认证停在 Bearer/ApiKey，权限体系属于业务层

---

## 6. 里程碑

| 里程碑 | 内容 | 出口条件 |
|---|---|---|
| **M1**（近期） | 1.1 剖面 → 1.2 日期头 → 1.3 静态头 → `rsboot-validate` | 剖面表进 `perf-log.md`；至少一项 P0 改动两批同向 ≥ +0.5%；`Validate` 能聚合多字段错误 |
| **M2** | `rsboot-compress`（真空白，优先）+ ~~`rsboot-ws`~~（已完成）+ static 的 sendfile/预压缩 + 2.8 的 10k 并发基线 | 压缩有 e2e 与体积对比；~~WS 跑通 ping/pong 与广播~~（`rsboot-ws` 5 例 e2e + `rsboot-wss` 3 例 e2e 已覆盖）；10k 连接 RSS 与 P999 有数 |
| **M3** | `rsboot-tls` + `rsboot-redis`/`rsboot-cache` + `rsboot-job`/`rsboot-queue` + OpenAPI 严格度 | TLS 起来后 HTTPS 与 h1 并存；redis pipeline 可用；定时任务有 cron 用例 |

排期不写死日期：每个方向按"测量 → 改动 → 两批反序验证 → 记账"走，没通过 `ab5.sh` 的一律回退并写进已否决表。

## 已完成（2026-12-20）

- **Web 层行为规范 W01~W24 逐条自查**（`tests/web_behavior.rs` ✓ 12 项 ✓）：
  路由（静态优先 ✓ 路径参数 ✓ 405 ✓ 404 ✓）· 响应与错误（统一外壳 ✓ 4 位码映射 ✓
  内部错误不泄漏 ✓）· 中间件与生命周期（顺序 ✓ 覆盖 404 ✓ 模块逆序停止 ✓）·
  限流 ✓ 跨域 ✓ —— 规范原文见 gboot 仓库的 `docs/WEB-BEHAVIOR.md` ✓
