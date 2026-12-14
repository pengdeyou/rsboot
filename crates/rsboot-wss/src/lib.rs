//! `rsboot-wss`：WebSocket **服务端层**——房间、广播、慢消费者、在线统计。
//!
//! 两个 crate 分工很清楚：
//!
//! | crate | 管什么 |
//! | --- | --- |
//! | [`rsboot_ws`] | 一条连接：握手、帧编解码、分片、ping/pong、关闭 |
//! | `rsboot-wss`（本 crate） | 多条连接：谁在哪个房间、广播给谁、谁跟不上、在线上几个人 |
//!
//! 单条连接的协议细节一个字都不在这里。这里只有一张 `Hub` 表，加上一条
//! "每条连接一个协程，队列进、队列出"的循环。
//!
//! # 最小用法
//!
//! ```ignore
//! use std::sync::Arc;
//! use rsboot::{App, Config, Router};
//! use rsboot_ws::{Message, Ws};
//! use rsboot_wss::{Control, Event, Hub};
//!
//! let hub = Arc::new(Hub::new().capacity(64).ws(Ws::new().ping_interval(Duration::from_secs(15))));
//!
//! let h = Arc::clone(&hub);
//! let router = Router::new()
//!     .get("/ws", move |req, _| {
//!         h.serve(req, "lobby", |conn, peer, event| {
//!             if let Event::Said(Message::Text(text)) = event {
//!                 peer.say(format!("#{}: {text}", peer.id()));   // 广播给同房间其他人
//!             }
//!             Control::Continue
//!         })
//!     })
//!     .unwrap();
//!
//! App::new(Config::new()).serve(router);   // 略
//! ```
//!
//! # 为什么要有这个 crate
//!
//! 聊天室那种代码抄一遍不难，难在三处：
//!
//! 1. **断线清理**：连接是协程，可能因为对端拔线、心跳超时、处理器返回、
//!    进程优雅退出而结束。四处的清理逻辑写四遍，总有一处漏。这里用 `Peer`
//!    的 `Drop` 兜住，只有一条路径。
//! 2. **跨线程发消息**：一条连接的 socket 只有它自己的协程能写（`Conn` 不是
//!    `Sync`）。别的线程想发东西只能排队。`Hub` 就是那排队的入口。
//! 3. **慢消费者**：一间房里 100 个人，1 个在用 2G 网络。要么所有人都被它拖住，
//!    要么给它一个上限。这里是后者：队列满了就标记淘汰，由它自己的循环关掉它。
//!
//! # 和 `rsboot` 的关系
//!
//! 和 `rsboot-ws` 一样，`wss://` 只是"外面套了 TLS 的 `ws://`"，本 crate 不碰
//! TLS。**当前 `rsboot` 还没有内置 TLS 服务端**，`wss://` 的生产做法是前面挂
//! nginx / Caddy 终止 TLS，反代配置见 [`rsboot_ws`] 的 crate 文档。
//!
//! # 已知边界
//!
//! - **房间表在本进程内**。多进程/多机要自己接一个总线（Redis pub/sub、MQTT），
//!   或者按房间做一致性哈希把连接落到同一台机器上。
//! - **没有鉴权**。谁该进哪个房间，在调用 `serve` 之前用普通中间件/提取器判断，
//!   判断不过就别返回 `Hub::serve` 的结果（返回 401 更合适）。
//! - **没有消息持久化**。没送到就是没送到，`dropped()` 是唯一的外部信号。

#![deny(missing_docs)]
// `ApiError`（144 字节）是核心的公开错误类型，`serve` 必须原样返回它才能
// 让握手失败变成一个正常的 400/426 响应。
#![allow(clippy::result_large_err)]

mod control;
mod event;
mod hub;
mod overflow;
mod peer;
mod room_info;

pub use control::Control;
pub use event::Event;
pub use hub::Hub;
pub use overflow::Overflow;
pub use peer::Peer;
pub use room_info::RoomInfo;
