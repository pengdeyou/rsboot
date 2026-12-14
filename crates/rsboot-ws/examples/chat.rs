//! WebSocket 聊天室：一个房间、一条广播、一份能直接在浏览器里点的页面。
//!
//! ```bash
//! cargo run -p rsboot-ws --example chat
//! open http://127.0.0.1:8000/
//! ```
//!
//! 这个示例想说明三件事：
//!
//! 1. **握手就是普通路由**：`Ws::serve` 返回一个 `101`，别的都不用管。
//! 2. **一条连接一个协程**：`recv_timeout` 让"收客户端消息"和"收广播"能在
//!    同一个循环里做，不需要另起线程，也不需要 `select!`。
//! 3. **广播用 `std::sync::mpsc` 就够**：每条连接一个 `Sender`，发不出去
//!    就说明对端已经走了，顺手摘掉即可。

#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rsboot::{App, Config, Response, Router};
use rsboot_ws::{CloseCode, Error, Ws};

/// 一条连接的"来信地址"。连接关掉后往这里发东西只会失败，正好当成清理信号。
type Peer = std::sync::mpsc::Sender<String>;

/// 房间：连接 id → 发件箱。
#[derive(Default)]
struct Room {
    next_id: u64,
    peers: HashMap<u64, Peer>,
}

impl Room {
    fn join(&mut self, tx: Peer) -> u64 {
        self.next_id += 1;
        self.peers.insert(self.next_id, tx);
        self.next_id
    }

    fn leave(&mut self, id: u64) {
        self.peers.remove(&id);
    }

    /// 发给自己以外的所有人。`retain` 顺手把已经断了的连接摘掉。
    fn broadcast(&mut self, from: u64, text: String) {
        self.peers
            .retain(|id, tx| *id == from || tx.send(text.clone()).is_ok());
    }

    fn size(&self) -> usize {
        self.peers.len()
    }
}

fn main() -> rsboot::Result<()> {
    let config = Config::new()
        .set("app.env", "dev")
        .set("http.bind", "127.0.0.1:8000");

    let mut app = App::builder().config(config).build()?;
    let room = Arc::new(Mutex::new(Room::default()));

    let page_room = Arc::clone(&room);
    let ws_room = Arc::clone(&room);
    let router = Router::new()
        // 首页只嵌了一段内联脚本，不用构建工具
        .get("/", move |_, _| {
            Response::html(page(page_room.lock().unwrap().size()))
        })
        .unwrap()
        .get("/ws", move |req, _| {
            let room = Arc::clone(&ws_room);
            Ws::new()
                // 30 秒心跳在示例里显得慢，调成 10 秒好些：浏览器里能更快发现断线
                .ping_interval(Duration::from_secs(10))
                .serve(req, move |conn| chat(conn, Arc::clone(&room)))
        })
        .unwrap();

    println!("监听 http://127.0.0.1:8000 ，打开两个标签页就能互相对话");
    app.serve(router)
}

/// 一条连接的全部生命周期。
fn chat(conn: &mut rsboot_ws::Conn<'_>, room: Arc<Mutex<Room>>) -> Result<(), Error> {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let id = room.lock().unwrap().join(tx);
    let _ = conn.send_text(format!("你已加入，当前 {id} 号。发消息试试。"));

    let outcome = loop {
        // 100ms 转一圈：既有"收客户端"也有"收广播"，两边都不耽误。
        // 这里能这么写，是因为 `recv_timeout` 超时不会毁掉连接。
        match conn.recv_timeout(Duration::from_millis(100)) {
            Ok(rsboot_ws::Message::Text(text)) => {
                room.lock().unwrap().broadcast(id, format!("#{id}: {text}"));
            }
            Ok(rsboot_ws::Message::Binary(_)) => {
                let _ = conn.close(CloseCode::UNSUPPORTED, "只收文本");
                break Ok(());
            }
            Err(Error::Timeout) => {}
            Err(Error::Closed(_)) => break Ok(()),
            Err(e) => break Err(e),
        }

        // 把攒着的广播发出去
        while let Ok(line) = rx.try_recv() {
            conn.send_text(line)?;
        }
    };

    room.lock().unwrap().leave(id);
    outcome
}

/// 手写一个小页面：不引前端框架，复制出去就能跑。
fn page(n: usize) -> String {
    format!(
        r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>rsboot ws 聊天室</title>
<style>
  body {{ font: 15px/1.6 system-ui, sans-serif; margin: 0; padding: 24px; background: #f6f8ec; color: #262626; }}
  h1 {{ font-size: 18px; margin: 0 0 4px; }}
  .hint {{ color: #666; margin-bottom: 16px; }}
  #log {{ height: 320px; overflow: auto; background: #fff; border: 1px solid #dfe3cf; border-radius: 10px; padding: 12px; }}
  #log div {{ padding: 2px 0; }}
  form {{ display: flex; gap: 8px; margin-top: 12px; }}
  input {{ flex: 1; padding: 8px 10px; border: 1px solid #dfe3cf; border-radius: 8px; }}
  button {{ padding: 8px 16px; border: 0; border-radius: 8px; background: #5f7025; color: #fff; cursor: pointer; }}
</style></head>
<body>
  <h1>rsboot WebSocket 聊天室</h1>
  <div class="hint">在线 {n} 人 · 打开两个标签页就能互相对话</div>
  <div id="log"></div>
  <form id="f"><input id="m" placeholder="说点什么…" autocomplete="off"><button>发送</button></form>
<script>
  const log = document.getElementById('log');
  const ws = new WebSocket((location.protocol === 'https:' ? 'wss://' : 'ws://') + location.host + '/ws');
  const add = (t) => {{ const d = document.createElement('div'); d.textContent = t; log.append(d); log.scrollTop = log.scrollHeight; }};
  ws.onopen = () => add('· 已连接');
  ws.onmessage = (e) => add(e.data);
  ws.onclose = () => add('· 已断开');
  document.getElementById('f').onsubmit = (e) => {{
    e.preventDefault();
    const el = document.getElementById('m');
    if (el.value) {{ ws.send(el.value); el.value = ''; }}
  }};
</script>
</body></html>"#
    )
}
