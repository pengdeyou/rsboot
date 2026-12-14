//! 一条已登记连接的句柄：它就是"我在这个房间里"这件事本身。

use std::sync::mpsc::Receiver;
use std::sync::Arc;

use rsboot_ws::Message;

use crate::event::Event;
use crate::hub::Hub;

/// 一条已经加入房间的连接。
///
/// 由 `Hub::join` 造出来，**Drop 即退房**：处理器返回、连接断开、协程被
/// 收掉，这三种情况下 `Peer` 都会跟着析构，房间表里不会留下幽灵连接。
/// 所以业务代码里不需要写"记得把我摘掉"。
///
/// 处理器只拿到 `&Peer`：广播（[`say`](Peer::say)）是 `&self`，收别人消息靠
/// [`Hub::serve`] 的循环，这里没有需要 `&mut` 的东西。
pub struct Peer {
    hub: Arc<Hub>,
    id: u64,
    room: String,
    rx: Receiver<Event>,
}

impl Peer {
    pub(crate) fn new(hub: Arc<Hub>, id: u64, room: String, rx: Receiver<Event>) -> Self {
        Peer { hub, id, room, rx }
    }

    /// 本连接在当前 Hub 里的唯一 id（从 1 开始，`0` 留给服务端）。
    pub fn id(&self) -> u64 {
        self.id
    }

    /// 所在房间名。
    pub fn room(&self) -> &str {
        &self.room
    }

    /// 把一条文本广播给**同房间的其他人**（不含自己）。
    ///
    /// 返回成功排进多少人队列。已经断掉或者积压超限的连接不计入。
    ///
    /// 不回给自己是刻意的：自己的消息本地渲染最省事，也省一次往返。
    pub fn say(&self, text: impl Into<String>) -> usize {
        self.send(&Message::Text(text.into()))
    }

    /// 同 [`say`](Peer::say)，但可以发二进制。
    pub fn send(&self, msg: &Message) -> usize {
        self.hub.send_to_room(&self.room, Some(self.id), msg)
    }

    /// 别人发来、还没送出去的消息。`Hub::serve` 的循环每轮都会把它排空。
    pub(crate) fn try_next(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }

    /// 是否已经被判定为"跟不上"（见 [`Overflow`](crate::Overflow)）。
    pub(crate) fn evicted(&self) -> bool {
        self.hub.is_slow(&self.room, self.id)
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.hub.leave(&self.room, self.id);
    }
}

impl std::fmt::Debug for Peer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Peer")
            .field("id", &self.id)
            .field("room", &self.room)
            .finish_non_exhaustive()
    }
}
