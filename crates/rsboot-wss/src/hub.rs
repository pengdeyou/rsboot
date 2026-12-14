//! `Hub`：进程内的房间表。谁在线、往哪发、谁已经跟不上。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rsboot::{ApiError, Request, Response};
use rsboot_ws::{CloseCode, Conn, Error, Message, Ws};

use crate::control::Control;
use crate::event::Event;
use crate::overflow::Overflow;
use crate::peer::Peer;
use crate::room_info::RoomInfo;

/// 房间里的一个位置：一个发件箱 + "跟不上"的标记。
struct Slot {
    tx: SyncSender<Event>,
    slow: bool,
}

#[derive(Default)]
struct State {
    next_id: u64,
    rooms: HashMap<String, HashMap<u64, Slot>>,
}

/// 进程内的 WebSocket 房间表。
///
/// `rsboot-ws` 只管**一条**连接的帧；多条连接之间怎么互相看见，是这里的事：
/// 登记、退房、广播、慢消费者淘汰、在线统计。
///
/// 用 `Arc<Hub>` 在路由之间共享，`serve` 直接当路由返回值用：
///
/// ```ignore
/// let hub = Arc::new(Hub::new().capacity(64));
///
/// let h = Arc::clone(&hub);
/// let router = Router::new()
///     .get("/ws", move |req, _| {
///         h.serve(req, "lobby", |conn, peer, ev| {
///             if let Event::Said(Message::Text(text)) = ev {
///                 peer.say(format!("#{}: {text}", peer.id()));
///             }
///             Control::Continue
///         })
///     })
///     .unwrap();
/// ```
///
/// ## 并发模型
///
/// 表是 `Mutex`，锁里只做"往 `SyncSender` 里塞一条"，**没有任何 I/O**，
/// 所以持锁时间是常数级。真正的发送发生在每个连接自己的协程里——别的线程
/// 碰不到一条连接的 I/O（`Conn` 不是 `Sync`，这是刻意的）。
///
/// ## 慢消费者
///
/// 每条连接一个容量 `capacity` 的队列。满了按 [`Overflow`] 处理：丢一条，或者
/// 把这条连接标记成"跟不上"，由**它自己的循环**在下一次醒来时关掉它
/// （`1008`）。标记而不直接关，是因为跨线程关不了。
pub struct Hub {
    state: Mutex<State>,
    capacity: usize,
    overflow: Overflow,
    tick: Duration,
    ws: Ws,
    dropped: AtomicU64,
    delivered: AtomicU64,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

impl Hub {
    /// 默认策略：每条连接积压上限 32、满了就断开、循环节拍 50ms、WS 用
    /// [`Ws::new`] 的默认值。
    pub fn new() -> Self {
        Hub {
            state: Mutex::new(State::default()),
            capacity: 32,
            overflow: Overflow::default(),
            tick: Duration::from_millis(50),
            ws: Ws::new(),
            dropped: AtomicU64::new(0),
            delivered: AtomicU64::new(0),
        }
    }

    /// 每条连接允许积压多少条还没送出去的消息（最小 1）。
    ///
    /// 这个值乘"每房间人数"就是广播时最坏的内存占用：一条消息要被每个
    /// 收件人各克隆一份。聊天够用的量级是 16～64。
    pub fn capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity.max(1);
        self
    }

    /// 队列满了怎么办，默认 [`Overflow::Close`]。
    pub fn overflow(mut self, overflow: Overflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// 循环的节拍：最长多久检查一次"有没有别人发来的消息"。
    ///
    /// 它同时也是消息的最大排队延迟。50ms 对人眼无感；想要更低就调小，
    /// 代价是空闲连接每个节拍醒一次（`rsboot` 的协程让出很便宜，但不是零）。
    pub fn tick(mut self, tick: Duration) -> Self {
        self.tick = tick;
        self
    }

    /// 换掉底层的握手策略（消息上限、心跳、子协议）——原样透传给 [`Ws`]。
    pub fn ws(mut self, ws: Ws) -> Self {
        self.ws = ws;
        self
    }

    /// 处理一个升级请求：握手 → 登记 → 跑循环 → 退房。
    ///
    /// 返回值和 [`Ws::serve`] 一样是个 `Response`（`101`），路由直接返回它。
    ///
    /// `room` 是房间名，连接期间不变（要换房间就断开重连）。`handler` 是这条
    /// 连接的处理器，每个事件调一次；它拿到的 `&Peer` 在返回后依然有效，
    /// 但它**不该被存起来**——连接结束 `Peer` 就析构了。
    pub fn serve<F>(
        self: &Arc<Self>,
        req: &Request<'_>,
        room: &str,
        handler: F,
    ) -> Result<Response, ApiError>
    where
        F: FnMut(&mut Conn, &Peer, Event) -> Control + Send + 'static,
    {
        let hub = Arc::clone(self);
        let ws = self.ws.clone();
        let room = room.to_string();
        // `Ws::serve` 的回调是 `Fn`（响应可克隆），而处理器是 `FnMut`。
        // 一条连接只会进来一次，用 `Mutex` 让编译器满意，也顺手处理了重入。
        let gate = Mutex::new(handler);
        ws.serve(req, move |conn| {
            let peer = hub.join(&room);
            let mut handler = gate.lock().unwrap_or_else(|e| e.into_inner());
            hub.run(&peer, conn, &mut *handler)
        })
    }

    /// 把一条消息广播给房间里的所有人（不含 `from` 那个连接）。
    ///
    /// `from` 为 `Some(id)` 时发给"除他以外的"人（[`Peer::say`] 用的就是这个），
    /// 为 `None` 时发给房间里的每个人（[`announce`](Hub::announce) 用它）。
    ///
    /// 返回成功排进队列的条数；断开或积压超限的不计入。
    pub fn send_to_room(&self, room: &str, from: Option<u64>, msg: &Message) -> usize {
        let from_id = from.unwrap_or(0);
        let mut st = self.lock();
        let Some(peers) = st.rooms.get_mut(room) else {
            return 0;
        };
        let mut queued = 0usize;
        for (id, slot) in peers.iter_mut() {
            if from_id != 0 && *id == from_id {
                continue;
            }
            let event = Event::Heard {
                from: from_id,
                message: msg.clone(),
            };
            match slot.tx.try_send(event) {
                Ok(()) => queued += 1,
                Err(TrySendError::Full(_)) => {
                    self.dropped.fetch_add(1, Ordering::Relaxed);
                    if self.overflow == Overflow::Close {
                        slot.slow = true;
                    }
                }
                // 收件人已经走了但还没走到 Drop：标一下，让它尽快收尾。
                Err(TrySendError::Disconnected(_)) => slot.slow = true,
            }
        }
        self.delivered.fetch_add(queued as u64, Ordering::Relaxed);
        queued
    }

    /// 服务端自己往房间发一条（`Event::Heard { from: 0 }`），发给所有人。
    ///
    /// 定时公告、系统提示用它；它不需要有连接在场，空房间就是没人收。
    pub fn announce(&self, room: &str, msg: &Message) -> usize {
        self.send_to_room(room, None, msg)
    }

    /// 全进程在线连接数。
    pub fn online(&self) -> usize {
        self.lock().rooms.values().map(HashMap::len).sum()
    }

    /// 当前有人的房间，按名字排序（空房间不在里面）。
    pub fn rooms(&self) -> Vec<RoomInfo> {
        let st = self.lock();
        let mut out: Vec<RoomInfo> = st
            .rooms
            .iter()
            .map(|(name, peers)| RoomInfo::new(name.clone(), peers.len()))
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// 因为积压被丢掉的**消息条数**（`Overflow::Drop` 与 `Close` 都算）。
    ///
    /// 它是"这个房间有人在掉队"的唯一信号，接监控时盯这个。
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// 成功排进过队列的消息总数（每个收件人算一条）。
    pub fn delivered(&self) -> u64 {
        self.delivered.load(Ordering::Relaxed)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // 处理器 panic 不该让整个 Hub 永久毒化：表本身没被破坏，
        // 最坏情况是某个 Slot 的数据不一致，而那个连接随后就会退房。
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn join(self: &Arc<Self>, room: &str) -> Peer {
        let (tx, rx) = sync_channel(self.capacity);
        let mut st = self.lock();
        st.next_id += 1;
        let id = st.next_id;
        st.rooms
            .entry(room.to_string())
            .or_default()
            .insert(id, Slot { tx, slow: false });
        drop(st);
        Peer::new(Arc::clone(self), id, room.to_string(), rx)
    }

    pub(crate) fn leave(&self, room: &str, id: u64) {
        let mut st = self.lock();
        let mut empty = false;
        if let Some(peers) = st.rooms.get_mut(room) {
            peers.remove(&id);
            empty = peers.is_empty();
        }
        if empty {
            st.rooms.remove(room);
        }
    }

    pub(crate) fn is_slow(&self, room: &str, id: u64) -> bool {
        self.lock()
            .rooms
            .get(room)
            .and_then(|peers| peers.get(&id))
            .is_some_and(|slot| slot.slow)
    }

    /// 一条连接的一生：先排空别人发来的，再等客户端，超时就再看一眼。
    fn run<F>(&self, peer: &Peer, conn: &mut Conn, handler: &mut F) -> Result<(), Error>
    where
        F: FnMut(&mut Conn, &Peer, Event) -> Control,
    {
        loop {
            if peer.evicted() {
                // 关帧发不出去也无所谓：对端已经不读了，断开就是结果。
                let _ = conn.close(CloseCode::POLICY_VIOLATION, "消息积压，跟不上广播");
                return Ok(());
            }
            // 房间的广播先送出去。`conn.send` 是真写 socket（会等待可写），
            // 所以这里没有"积压"——积压只出现在 Hub 的队列里。
            while let Some(event) = peer.try_next() {
                conn.send(event.message())?;
            }
            match conn.recv_timeout(self.tick) {
                Ok(msg) => match handler(conn, peer, Event::Said(msg)) {
                    Control::Continue => {}
                    Control::Close(code, reason) => {
                        let _ = conn.close(code, reason);
                        return Ok(());
                    }
                },
                // 这一拍没人说话：回到循环头，看有没有广播、有没有被淘汰。
                Err(Error::Timeout) => {}
                Err(err) => return Err(err),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hub() -> Arc<Hub> {
        Arc::new(Hub::new())
    }

    #[test]
    fn join_and_leave_move_the_counters() {
        let hub = hub();
        assert_eq!(hub.online(), 0);
        let a = hub.join("lobby");
        let b = hub.join("lobby");
        let c = hub.join("other");
        assert_eq!(hub.online(), 3);
        assert_eq!(
            hub.rooms(),
            vec![
                RoomInfo::new("lobby".into(), 2),
                RoomInfo::new("other".into(), 1),
            ]
        );

        drop(b);
        assert_eq!(hub.online(), 2);
        drop(a);
        drop(c);
        // 空房间不留在表里：状态页不该显示"0 人的房间"
        assert_eq!(hub.online(), 0);
        assert!(hub.rooms().is_empty());
    }

    #[test]
    fn broadcast_skips_the_sender_and_other_rooms() {
        let hub = hub();
        let a = hub.join("lobby");
        let b = hub.join("lobby");
        let c = hub.join("other");

        assert_eq!(a.say("hi"), 1, "同房间只有 b 收到");
        assert_eq!(
            b.try_next(),
            Some(Event::Heard {
                from: a.id(),
                message: Message::Text("hi".into()),
            })
        );
        assert_eq!(a.try_next(), None, "不回给自己");
        assert_eq!(c.try_next(), None, "别的房间收不到");

        // 服务端公告发给房间里每个人
        assert_eq!(hub.announce("lobby", &Message::Text("boot".into())), 2);
        assert!(matches!(a.try_next(), Some(Event::Heard { from: 0, .. })));
    }

    #[test]
    fn slow_consumer_is_marked_when_queue_is_full() {
        let hub = Arc::new(Hub::new().capacity(1));
        let a = hub.join("lobby");
        let b = hub.join("lobby");
        // b 不排空队列：第一条进队列，后面全满
        assert_eq!(a.say("1"), 1);
        assert_eq!(a.say("2"), 0);
        assert_eq!(a.say("3"), 0);
        assert!(hub.dropped() >= 2);
        assert!(b.evicted(), "默认 Close：满了就标记淘汰");

        // 排空之后仍然是被淘汰状态——它是"跟不上"的事实，不会自愈
        let _ = b.try_next();
        assert!(b.evicted());
    }

    #[test]
    fn drop_overflow_keeps_the_peer_alive() {
        let hub = Arc::new(Hub::new().capacity(1).overflow(Overflow::Drop));
        let a = hub.join("lobby");
        let b = hub.join("lobby");
        assert_eq!(a.say("1"), 1);
        assert_eq!(a.say("2"), 0);
        assert!(!b.evicted(), "Drop：丢消息但连接留着");
        assert_eq!(hub.dropped(), 1);
    }

    #[test]
    fn capacity_never_zero() {
        let hub = Arc::new(Hub::new().capacity(0));
        let a = hub.join("lobby");
        let b = hub.join("lobby");
        assert_eq!(a.say("1"), 1, "容量为 0 会被抬到 1");
        assert!(b.try_next().is_some());
    }

    #[test]
    fn delivery_counter_counts_recipients() {
        let hub = hub();
        let a = hub.join("lobby");
        let _b = hub.join("lobby");
        let _c = hub.join("lobby");
        a.say("once");
        assert_eq!(hub.delivered(), 2);
    }
}
