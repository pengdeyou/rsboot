//! 多房间聊天室：`Hub` 的正确用法示范。
//!
//! ```bash
//! cargo run -p rsboot-wss --example lobby
//! open http://127.0.0.1:8000/
//! ```
//!
//! 和 `rsboot-ws` 的 `chat` 示例比，这里不再自己写房间表：
//!
//! - 房间、广播、退房清理、在线统计都在 `Hub` 里；
//! - 处理器只写"收到一条话怎么处理"这一件事，连接循环由 `Hub::serve` 负责；
//! - 断线（拔网线、关标签页、心跳超时、进程退出）走同一条路：`Peer` 析构。
//!
//! 页面里换房间就是换个 `?room=`，连接期间房间不变——想换房间请重连，
//! 这样"在线人数"永远和连接一一对应。

#![allow(clippy::result_large_err)]

use std::sync::Arc;
use std::time::Duration;

use rsboot::{App, Config, Response, Router};
use rsboot_ws::{Message, Ws};
use rsboot_wss::{Control, Event, Hub};

fn room_of(query: &str) -> String {
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix("room="))
        .unwrap_or("lobby")
        .to_string()
}

fn main() -> rsboot::Result<()> {
    let config = Config::new()
        .set("app.env", "dev")
        .set("http.bind", "127.0.0.1:8000");

    let mut app = App::builder().config(config).build()?;

    // 积压 64 条：聊天的量级远远用不满，但足够吸收一次页面卡顿。
    // 心跳 10 秒（默认 30 秒对浏览器页面太长，关标签页后要半分钟才发现）。
    let hub = Arc::new(
        Hub::new()
            .capacity(64)
            .ws(Ws::new().ping_interval(Duration::from_secs(10))),
    );

    let page = Arc::clone(&hub);
    let stats = Arc::clone(&hub);
    let ws = Arc::clone(&hub);
    let router = Router::new()
        .get("/", move |_, _| Response::html(page_html(page.online())))
        .unwrap()
        .get("/ws", move |req, _| {
            let hub = Arc::clone(&ws);
            let room = room_of(req.query);
            hub.serve(req, &room, move |conn, peer, event| {
                match event {
                    // 客户端说的话：广播给同房间的其他人，自己不回（页面本地渲染）
                    Event::Said(Message::Text(text)) => {
                        peer.say(format!("#{}: {text}", peer.id()));
                    }
                    // 只做文本聊天，二进制帧直接请对方换个协议
                    Event::Said(Message::Binary(_)) => {
                        return Control::Close(rsboot_ws::CloseCode::UNSUPPORTED, "只收文本");
                    }
                    // 别人说的话、服务端的公告，Hub 的循环已经替我们写进连接了，
                    // 处理器这边只需要拦"不该出现的消息"——这里没有。
                    Event::Heard { .. } => {}
                }
                let _ = conn; // 需要时可以用 conn 单独给某个人发东西
                Control::Continue
            })
        })
        .unwrap()
        // 状态页用它：返回房间与人数，页面每 2 秒拉一次
        .get("/stats", move |_, _| {
            let rooms: Vec<String> = stats
                .rooms()
                .into_iter()
                .map(|r| format!("{{\"name\":\"{}\",\"size\":{}}}", r.name, r.size))
                .collect();
            Response::text(format!(
                "{{\"online\":{},\"dropped\":{},\"rooms\":[{}]}}",
                stats.online(),
                stats.dropped(),
                rooms.join(",")
            ))
        })
        .unwrap();

    println!("监听 http://127.0.0.1:8000 ，开两个标签页、换着房间说话");
    app.serve(router)
}

fn page_html(online: usize) -> String {
    format!(
        r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>rsboot-wss 多房间</title>
<style>
  body {{ font: 15px/1.6 system-ui, sans-serif; margin: 0; padding: 24px; background: #f6f8ec; color: #262626; }}
  h1 {{ font-size: 18px; margin: 0 0 4px; }}
  .hint {{ color: #666; margin-bottom: 16px; }}
  .bar {{ display: flex; gap: 8px; align-items: center; margin-bottom: 12px; }}
  .rooms {{ display: flex; gap: 6px; flex-wrap: wrap; }}
  .room {{ padding: 6px 12px; border: 1px solid #dfe3cf; border-radius: 999px; background: #fff; cursor: pointer; }}
  .room.on {{ background: #5f7025; border-color: #5f7025; color: #fff; }}
  .room b {{ font-weight: 600; }}
  #log {{ height: 320px; overflow: auto; background: #fff; border: 1px solid #dfe3cf; border-radius: 10px; padding: 12px; }}
  #log div {{ padding: 2px 0; }}
  form {{ display: flex; gap: 8px; margin-top: 12px; }}
  input {{ flex: 1; padding: 8px 10px; border: 1px solid #dfe3cf; border-radius: 8px; }}
  button {{ padding: 8px 16px; border: 0; border-radius: 8px; background: #5f7025; color: #fff; cursor: pointer; }}
</style></head>
<body>
  <h1>rsboot-wss · 多房间聊天室</h1>
  <div class="hint">在线 {online} 人 · 换房间等于重连，人数和连接一一对应</div>
  <div class="bar"><div class="rooms" id="rooms"></div></div>
  <div id="log"></div>
  <form id="f"><input id="m" placeholder="说点什么…" autocomplete="off"><button>发送</button></form>
<script>
  const log = document.getElementById('log');
  const roomsEl = document.getElementById('rooms');
  const add = (t) => {{ const d = document.createElement('div'); d.textContent = t; log.append(d); log.scrollTop = log.scrollHeight; }};

  let ws = null, room = new URL(location.href).searchParams.get('room') || 'lobby';

  function connect() {{
    if (ws) ws.close();
    log.textContent = '';
    ws = new WebSocket((location.protocol === 'https:' ? 'wss://' : 'ws://') + location.host + '/ws?room=' + encodeURIComponent(room));
    ws.onopen = () => add('· 已进入 ' + room);
    ws.onmessage = (e) => add(e.data);
    ws.onclose = () => add('· 已断开');
  }}

  document.getElementById('f').onsubmit = (e) => {{
    e.preventDefault();
    const el = document.getElementById('m');
    if (el.value && ws && ws.readyState === 1) {{
      add('我: ' + el.value);          // 自己那条本地渲染，服务端不回给发送者
      ws.send(el.value);
      el.value = '';
    }}
  }};

  async function tick() {{
    try {{
      const s = await (await fetch('/stats')).json();
      const list = new Map(s.rooms.map(r => [r.name, r.size]));
      if (!list.has(room)) list.set(room, 0);
      roomsEl.innerHTML = '';
      for (const [name, size] of list) {{
        const el = document.createElement('div');
        el.className = 'room' + (name === room ? ' on' : '');
        el.innerHTML = name + ' <b>' + size + '</b>';
        el.onclick = () => {{ room = name; history.replaceState(null, '', '?room=' + name); connect(); tick(); }};
        roomsEl.append(el);
      }}
      document.querySelector('.hint').textContent =
        '在线 ' + s.online + ' 人 · 累计丢弃 ' + s.dropped + ' 条（慢客户端）';
    }} catch (_) {{}}
  }}

  connect();
  tick();
  setInterval(tick, 2000);
</script>
</body></html>"#
    )
}
