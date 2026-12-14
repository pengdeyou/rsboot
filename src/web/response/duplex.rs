//! 协议升级之后的那条字节流。
//!
//! 升级（WebSocket 的 `101`）之后，连接上跑的已经不是 HTTP：没有请求行、
//! 没有响应头，只有两端各自约定的帧。框架能给的也就只剩"能读能写"这一个
//! 契约，所以这里是一个 `Read + Write` 的组合 trait，而不是一个有方法的
//! 连接类型——帧长什么样是 `rsboot-ws` 的事，核心不该知道。
//!
//! ## 为什么不是 `TcpStream`
//!
//! 这条流必须仍然挂在协程调度上：读要能被 `poll` 唤醒而不是把 worker 焊死，
//! 写遇到 `EAGAIN` 要让出。具体实现由 `server` 层提供，这里只要 trait。

use std::io::{Read, Write};

/// 一条双向字节流（升级后的连接）。
///
/// 实现方保证读写都经过框架的让出式 I/O：读阻塞时协程挂起，worker 去服务
/// 别的连接，所以长连接不会按 worker 数把并发卡死。
///
/// 任何满足 `Read + Write` 的类型都自动实现它——测试里可以用 `Vec<u8>` 或
/// 管道来替代真连接。
pub trait Duplex: Read + Write {}

impl<T: Read + Write> Duplex for T {}
