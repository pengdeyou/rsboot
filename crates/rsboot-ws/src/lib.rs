//! `rsboot-ws`：WebSocket（RFC 6455）。
//!
//! 握手还是 HTTP：路由照常注册，handler 照常返回 `Response`，只是这个响应
//! 是 `101`，并且把连接交了出去——`rsboot` 核心的 `Response::on_upgrade`
//! 负责"头写完就把字节流递过去"。之后的一切（帧、掩码、分片、心跳、关闭）
//! 都在这个 crate 里，核心不需要知道 WebSocket 长什么样。
//!
//! ```ignore
//! use rsboot::Router;
//! use rsboot_ws::{Message, Ws};
//!
//! let router = Router::new()
//!     .get("/ws", |req, _| {
//!         Ws::new().serve(req, |conn| {
//!             // 一条连接的全部生命周期就写在这个循环里
//!             loop {
//!                 let msg = conn.recv()?;          // 阻塞（协程让出），直到收到一条消息
//!                 conn.send(&msg)?;                // 回显
//!             }
//!         })
//!     })
//!     .unwrap();
//! ```
//!
//! ## 为什么握手必须在这里校验
//!
//! 浏览器不会因为服务端"没看头"就降级：它拿到 `101` 就开跑。少校验一项
//! 的后果是——代理能用一个随便构造的 GET 把一条连接永久占住，而服务端
//! 以为自己升级成功了。所以 `Upgrade` / `Connection` / `Sec-WebSocket-Key`
//! / `Sec-WebSocket-Version` 四项逐条查，失败一律在升级**之前**回 400。
//!
//! ## 与核心的分工
//!
//! - 核心：写完 `101` 头 → 把 `&mut dyn Duplex` 递给闭包 → 闭包返回即关连接
//! - 本 crate：帧编解码、掩码校验、分片重组、`ping`/`pong`、关闭握手、上限
//!
//! 没有 `permessage-deflate`：那需要把 `Sec-WebSocket-Extensions` 原样回显
//! 并按 RSV1 解压，等于给核心塞一个 inflate。这里不协商，客户端也不会用。
//!
//! ## 反向代理
//!
//! nginx 默认不转发 `Upgrade`，必须显式：
//!
//! ```nginx
//! proxy_http_version 1.1;
//! proxy_set_header Upgrade $http_upgrade;
//! proxy_set_header Connection "upgrade";
//! proxy_read_timeout 3600s;   # 比 ping_interval 大，否则空闲连接被代理掐掉
//! ```
//!
//! 本 crate 默认每 30 秒发一次 `ping`，空闲连接不会在代理的 60 秒阈值上被断。

#![deny(missing_docs)]
// `ApiError` 是核心的公开错误类型，144 字节的形状不归这个 crate 改；
// 握手失败本就该带着完整错误信息返回给 `rsboot` 的响应层。
#![allow(clippy::result_large_err)]

mod base64;
mod close_code;
mod config;
mod conn;
mod error;
mod frame;
mod handshake;
mod message;
mod opcode;
mod sha1;
mod ws;

pub use close_code::CloseCode;
pub use conn::Conn;
pub use error::Error;
pub use frame::Frame;
pub use handshake::Handshake;
pub use message::Message;
pub use opcode::OpCode;
pub use ws::Ws;
