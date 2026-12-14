//! 一条连接收到的"事"：要么是客户端说的，要么是别人广播过来的。
//!
//! 处理器只看到这两种，没有第三种——**连接本身的状态**（连接、断开、心跳）
//! 由 [`Hub::serve`](crate::Hub::serve) 内部的循环负责，写业务的人不用管。

use rsboot_ws::Message;

/// 处理器收到的单个事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 本连接自己的客户端发来的消息。
    Said(Message),
    /// 同房间的其他人（或服务端自己）广播来的消息。
    Heard {
        /// 发送者的连接 id。`0` 表示服务端自己发的（[`Hub::announce`](crate::Hub::announce)）。
        from: u64,
        /// 消息本体。
        message: Message,
    },
}

impl Event {
    /// 事件里的消息本体，不管它是"客户端说的"还是"别人广播来的"。
    pub fn message(&self) -> &Message {
        match self {
            Event::Said(message) => message,
            Event::Heard { message, .. } => message,
        }
    }
}
