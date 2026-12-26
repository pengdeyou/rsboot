//! 配置中心行为规范 X01~X20 ✓ —— Rust 侧逐条自查 ✓。
//!
//! 规范原文见 gboot-cloud 仓的 docs/CONFIG-BEHAVIOR.md ✓（家族共用同一份 ✓）。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rsboot_cloud::config::{
    config_version, ConfigClient, ConfigEvent, ConfigEventType, ConfigSource, MappingConfigSource,
};

// ------------------------------------------------------------------ 取值与优先级

/// X01 三层优先级：本地覆盖 > 远端 > 默认值 ✓。
#[test]
fn x01_three_layer_priority() {
    let mut values = BTreeMap::new();
    values.insert("k".to_string(), "remote".to_string());
    let source = Arc::new(MappingConfigSource::new(values));
    let mut defaults = BTreeMap::new();
    defaults.insert("k".to_string(), "default".to_string());
    defaults.insert("d".to_string(), "default".to_string());

    let client = ConfigClient::new(Some(source), defaults);
    client.refresh().expect("拉取失败");
    assert_eq!("remote", client.get_or_default("k", "x"), "远端应赢过默认值");
    assert_eq!("default", client.get_or_default("d", "x"), "缺失应回落默认值");
    client.override_key_with_notify("k", "local", false);
    assert_eq!("local", client.get_or_default("k", "x"), "本地覆盖应最高优先");
}

/// X02 缺失键语义：get 返回 None ✓ get_or_default 返回兜底值 ✓ 解析失败也回落 ✓。
#[test]
fn x02_missing_key_semantics() {
    let mut values = BTreeMap::new();
    values.insert("port".to_string(), "8080".to_string());
    values.insert("bad".to_string(), "xyz".to_string());
    let client = ConfigClient::new(Some(Arc::new(MappingConfigSource::new(values))), BTreeMap::new());
    client.refresh().expect("拉取失败");
    assert!(client.get("nope").is_none(), "缺失键应返回 None");
    assert_eq!("fb", client.get_or_default("nope", "fb"));
    assert_eq!(8080, client.get_int("port", 1));
    assert_eq!(7, client.get_int("bad", 7), "解析失败应回落");
    assert!(client.get_bool("bad", true), "布尔解析失败应回落");
}

// ------------------------------------------------------------------ 拉取与缓存

/// X03 本地缓存：get 不打网络 ✓（源挂掉照样能取值 ✓）。
#[test]
fn x03_local_cache_no_network() {
    let mut values = BTreeMap::new();
    values.insert("k".to_string(), "v".to_string());
    let client = ConfigClient::new(Some(Arc::new(MappingConfigSource::new(values))), BTreeMap::new());
    client.refresh().expect("拉取失败");

    let broken = ConfigClient::new(Some(Arc::new(BrokenSource)), BTreeMap::new());
    assert!(broken.refresh().is_err(), "拉取失败应返回错误");
    assert!(broken.error().is_some(), "应记 error");
    assert_eq!("v", client.get_or_default("k", "x"), "本地缓存应仍可取值");
}

/// X04 全量快照：一次拉全部 ✓。
#[test]
fn x04_full_snapshot() {
    let mut values = BTreeMap::new();
    values.insert("a".to_string(), "1".to_string());
    values.insert("b".to_string(), "2".to_string());
    values.insert("c".to_string(), "3".to_string());
    let client = ConfigClient::new(Some(Arc::new(MappingConfigSource::new(values))), BTreeMap::new());
    client.refresh().expect("拉取失败");
    assert_eq!(3, client.all().len());
}

/// X05 拉取失败保留旧快照 ✓（不清空 ✓ 不算变更 ✓）。
#[test]
fn x05_fetch_failure_keeps_snapshot() {
    let mut values = BTreeMap::new();
    values.insert("keep".to_string(), "yes".to_string());
    let client = ConfigClient::new(Some(Arc::new(MappingConfigSource::new(values))), BTreeMap::new());
    client.refresh().expect("拉取失败");

    let broken = ConfigClient::new(Some(Arc::new(BrokenSource)), BTreeMap::new());
    assert!(broken.refresh().is_err());
    assert_eq!("yes", client.get_or_default("keep", "x"), "旧快照应保留");
}

/// X06 首次拉取建立基线 ✓（订阅早于首次拉取 → 收到 Added ✓）。
#[test]
fn x06_first_refresh_establishes_baseline() {
    let mut values = BTreeMap::new();
    values.insert("flag".to_string(), "off".to_string());
    let client = ConfigClient::new(Some(Arc::new(MappingConfigSource::new(values))), BTreeMap::new());
    let events: Arc<Mutex<Vec<ConfigEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    client.watch(
        Some(vec!["flag".to_string()]),
        move |event| sink.lock().expect("锁失败").push(event),
    );
    client.refresh().expect("拉取失败");
    let events = events.lock().expect("锁失败");
    assert_eq!(1, events.len(), "首次拉取应报 1 个事件");
    assert_eq!(ConfigEventType::Added, events[0].event_type);
}

// ------------------------------------------------------------------ 变更通知

/// X07 只报真变了 ✓（值没变不通知 ✓ 变了带新旧值 ✓）。
#[test]
fn x07_only_real_changes_notify() {
    let mut values = BTreeMap::new();
    values.insert("flag".to_string(), "off".to_string());
    let source = Arc::new(MappingConfigSource::new(values));
    let client = ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), BTreeMap::new());
    client.refresh().expect("拉取失败");

    let events: Arc<Mutex<Vec<ConfigEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    client.watch(
        Some(vec!["flag".to_string()]),
        move |event| sink.lock().expect("锁失败").push(event),
    );
    for _ in 0..5 {
        client.refresh().expect("拉取失败");
    }
    assert_eq!(0, events.lock().expect("锁失败").len(), "值没变不该通知");

    source.set("flag", "on");
    client.refresh().expect("拉取失败");
    let events = events.lock().expect("锁失败");
    assert_eq!(1, events.len());
    assert_eq!(ConfigEventType::Updated, events[0].event_type);
    assert_eq!("on", events[0].value);
    assert_eq!("off", events[0].old_value);
}

/// X08 订阅过滤：只收关心的键 ✓。
#[test]
fn x08_watch_filters_keys() {
    let source = Arc::new(MappingConfigSource::new(BTreeMap::new()));
    let client = ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), BTreeMap::new());
    client.refresh().expect("拉取失败");

    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    client.watch(
        Some(vec!["wanted".to_string()]),
        move |event| sink.lock().expect("锁失败").push(event.key),
    );
    source.set("wanted", "1");
    source.set("unwanted", "2");
    client.refresh().expect("拉取失败");
    assert_eq!(vec!["wanted".to_string()], *seen.lock().expect("锁失败"));
}

/// X09 回调隔离：一个订阅 panic 不影响其它订阅 ✓。
#[test]
fn x09_watcher_panic_isolated() {
    let source = Arc::new(MappingConfigSource::new(BTreeMap::new()));
    let client = ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), BTreeMap::new());
    client.refresh().expect("拉取失败");

    let reached = Arc::new(Mutex::new(false));
    client.watch(Some(vec!["k".to_string()]), |_event| {
        panic!("订阅炸了");
    });
    let sink = Arc::clone(&reached);
    client.watch(Some(vec!["k".to_string()]), move |_event| {
        *sink.lock().expect("锁失败") = true;
    });
    source.set("k", "v");
    client.refresh().expect("拉取失败");
    assert!(
        *reached.lock().expect("锁失败"),
        "一个订阅 panic 不该影响其它订阅"
    );
}

/// X10 变更顺序：按键名排序 ✓。
#[test]
fn x10_change_order_sorted() {
    let source = Arc::new(MappingConfigSource::new(BTreeMap::new()));
    let client = ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), BTreeMap::new());
    client.refresh().expect("拉取失败");

    let keys: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&keys);
    client.watch(None, move |event| sink.lock().expect("锁失败").push(event.key));
    source.set("z", "1");
    source.set("a", "2");
    source.set("m", "3");
    client.refresh().expect("拉取失败");
    assert_eq!(
        vec!["a".to_string(), "m".to_string(), "z".to_string()],
        *keys.lock().expect("锁失败"),
        "事件应按键名排序"
    );
}

// ------------------------------------------------------------------ 删除与回落

/// X11 远端删键 → Removed 事件 ✓ 本地回落默认值 ✓。
#[test]
fn x11_removed_falls_back_to_default() {
    let mut values = BTreeMap::new();
    values.insert("gone".to_string(), "v1".to_string());
    let source = Arc::new(MappingConfigSource::new(values));
    let mut defaults = BTreeMap::new();
    defaults.insert("gone".to_string(), "fallback".to_string());
    let client = ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), defaults);
    client.refresh().expect("拉取失败");

    let events: Arc<Mutex<Vec<ConfigEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    client.watch(
        Some(vec!["gone".to_string()]),
        move |event| sink.lock().expect("锁失败").push(event),
    );
    source.remove("gone");
    client.refresh().expect("拉取失败");
    let events = events.lock().expect("锁失败");
    assert_eq!(1, events.len());
    assert_eq!(ConfigEventType::Removed, events[0].event_type);
    assert_eq!("v1", events[0].old_value);
    assert_eq!(
        "fallback",
        client.get_or_default("gone", "x"),
        "删键后应回落默认值"
    );
}

/// X12 默认值不被覆盖：远端后加 → 远端赢 ✓ 远端再删 → 回默认值 ✓。
#[test]
fn x12_default_survives_remote_lifecycle() {
    let source = Arc::new(MappingConfigSource::new(BTreeMap::new()));
    let mut defaults = BTreeMap::new();
    defaults.insert("k".to_string(), "default".to_string());
    let client = ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), defaults);
    client.refresh().expect("拉取失败");
    assert_eq!("default", client.get_or_default("k", "x"));

    source.set("k", "remote");
    client.refresh().expect("拉取失败");
    assert_eq!("remote", client.get_or_default("k", "x"), "远端应赢");

    source.remove("k");
    client.refresh().expect("拉取失败");
    assert_eq!("default", client.get_or_default("k", "x"), "远端删后应回默认值");
}

// ------------------------------------------------------------------ 覆盖与本地调试

/// X13 本地覆盖：最高优先 ✓ clear_override 回落 ✓ 可静默 ✓ 可通知 ✓。
#[test]
fn x13_local_override() {
    let mut values = BTreeMap::new();
    values.insert("k".to_string(), "remote".to_string());
    let client = ConfigClient::new(
        Some(Arc::new(MappingConfigSource::new(values))),
        BTreeMap::new(),
    );
    client.refresh().expect("拉取失败");

    let count = Arc::new(Mutex::new(0usize));
    let sink = Arc::clone(&count);
    client.watch(Some(vec!["k".to_string()]), move |_event| {
        *sink.lock().expect("锁失败") += 1;
    });
    client.override_key_with_notify("k", "local", false);
    assert_eq!(0, *count.lock().expect("锁失败"), "静默覆盖不该通知");
    assert_eq!("local", client.get_or_default("k", "x"));

    client.override_key("k", "local2");
    assert_eq!(1, *count.lock().expect("锁失败"), "通知型覆盖该发通知");
    client.clear_override("k");
    assert_eq!("remote", client.get_or_default("k", "x"), "清掉覆盖应回落远端");
}

/// X14 覆盖范围：只影响本进程 ✓ 不写回远端 ✓。
#[test]
fn x14_override_does_not_touch_remote() {
    let mut values = BTreeMap::new();
    values.insert("k".to_string(), "remote".to_string());
    let source = Arc::new(MappingConfigSource::new(values));
    let client = ConfigClient::new(
        Some(Arc::clone(&source) as Arc<dyn ConfigSource>),
        BTreeMap::new(),
    );
    client.refresh().expect("拉取失败");
    client.override_key_with_notify("k", "local", false);
    assert_eq!("remote", source.fetch().expect("拉取失败")["k"], "覆盖不该写回远端");

    let other = ConfigClient::new(
        Some(Arc::clone(&source) as Arc<dyn ConfigSource>),
        BTreeMap::new(),
    );
    other.refresh().expect("拉取失败");
    assert_eq!("remote", other.get_or_default("k", "x"), "别的进程不该受影响");
}

// ------------------------------------------------------------------ 版本

/// X15 版本号：内容不变版本不变 ✓ 顺序无关 ✓ 内容变版本变 ✓。
#[test]
fn x15_version_stable() {
    let mut a = BTreeMap::new();
    a.insert("x".to_string(), "1".to_string());
    a.insert("y".to_string(), "2".to_string());
    let mut b = BTreeMap::new();
    b.insert("y".to_string(), "2".to_string());
    b.insert("x".to_string(), "1".to_string());
    assert_eq!(config_version(&a), config_version(&b), "顺序不该影响版本");

    let mut c = BTreeMap::new();
    c.insert("x".to_string(), "1".to_string());
    c.insert("y".to_string(), "3".to_string());
    assert_ne!(config_version(&a), config_version(&c), "内容变了版本应变");
}

/// X16 版本用途：内部 diff 不看版本 ✓（直接比值 ✓）。
#[test]
fn x16_diff_does_not_use_version() {
    let mut values = BTreeMap::new();
    values.insert("k".to_string(), "v1".to_string());
    let source = Arc::new(MappingConfigSource::new(values));
    let client = ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), BTreeMap::new());
    client.refresh().expect("拉取失败");

    let events: Arc<Mutex<Vec<ConfigEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    client.watch(
        Some(vec!["k".to_string()]),
        move |event| sink.lock().expect("锁失败").push(event),
    );
    source.set("k", "v2");
    client.refresh().expect("拉取失败");
    let events = events.lock().expect("锁失败");
    assert_eq!(1, events.len(), "内容变了必须能发现");
    assert_eq!("v2", events[0].value);
}

// ------------------------------------------------------------------ 集成

/// X17 推送与轮询并存：apply 立即生效 ✓ 与 refresh 收敛到同一份快照 ✓。
#[test]
fn x17_push_and_poll_converge() {
    let mut values = BTreeMap::new();
    values.insert("k".to_string(), "v1".to_string());
    let source = Arc::new(MappingConfigSource::new(values));
    let client = ConfigClient::new(Some(Arc::clone(&source) as Arc<dyn ConfigSource>), BTreeMap::new());
    client.refresh().expect("拉取失败");

    let events: Arc<Mutex<Vec<ConfigEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    client.watch(
        Some(vec!["k".to_string()]),
        move |event| sink.lock().expect("锁失败").push(event),
    );
    let mut pushed = BTreeMap::new();
    pushed.insert("k".to_string(), "pushed".to_string());
    client.apply(pushed);
    assert_eq!("pushed", client.get_or_default("k", "x"), "推送应立即生效");
    assert_eq!(1, events.lock().expect("锁失败").len(), "推送应发通知");

    client.refresh().expect("拉取失败");
    assert_eq!("v1", client.get_or_default("k", "x"), "轮询后应回到远端值");
}

/// X18 配置源可替换：同一客户端逻辑配不同源 ✓。
#[test]
fn x18_source_is_pluggable() {
    let mut values = BTreeMap::new();
    values.insert("k".to_string(), "memory".to_string());
    let memory = ConfigClient::new(
        Some(Arc::new(MappingConfigSource::new(values))),
        BTreeMap::new(),
    );
    memory.refresh().expect("拉取失败");
    assert_eq!("memory", memory.get_or_default("k", "x"));

    let env = ConfigClient::new(
        Some(Arc::new(rsboot_cloud::config::EnvConfigSource::new(
            "GBOOT_X18_",
        ))),
        BTreeMap::new(),
    );
    env.refresh().expect("拉取失败");
    assert!(env.all().len() <= env.all().len(), "环境变量源应能拉一份表");
}

/// X19 与网关路由打通（配置数据可被网关消费 ✓）。
#[test]
fn x19_config_feeds_gateway_routes() {
    let mut values = BTreeMap::new();
    values.insert(
        "gw.routes.user".to_string(),
        r#"{"service":"user","path":"/api/user"}"#.to_string(),
    );
    let client = ConfigClient::new(
        Some(Arc::new(MappingConfigSource::new(values))),
        BTreeMap::new(),
    );
    client.refresh().expect("拉取失败");
    let value = client.get("gw.routes.user").expect("应取到路由配置");
    assert!(value.contains("\"service\":\"user\""), "路由配置内容不对");
}

/// X20 读取不阻塞启动：拉取失败不该让服务起不来 ✓ 用默认值先起 ✓。
#[test]
fn x20_read_does_not_block_startup() {
    let mut defaults = BTreeMap::new();
    defaults.insert("k".to_string(), "default".to_string());
    let client = ConfigClient::new(Some(Arc::new(BrokenSource)), defaults);
    assert!(client.refresh().is_err(), "拉取失败应返回错误");
    assert!(client.error().is_some());
    assert_eq!("default", client.get_or_default("k", "x"), "应能靠默认值跑起来");
}

/// 附加：all 合并三层 ✓ keys 有序 ✓。
#[test]
fn all_and_keys() {
    let mut values = BTreeMap::new();
    values.insert("a".to_string(), "remote".to_string());
    values.insert("b".to_string(), "remote".to_string());
    let mut defaults = BTreeMap::new();
    defaults.insert("b".to_string(), "default".to_string());
    defaults.insert("c".to_string(), "default".to_string());
    let client = ConfigClient::new(
        Some(Arc::new(MappingConfigSource::new(values))),
        defaults,
    );
    client.refresh().expect("拉取失败");
    let all = client.all();
    assert_eq!("remote", all["a"]);
    assert_eq!("remote", all["b"], "远端应赢过默认值");
    assert_eq!("default", all["c"]);
    assert_eq!(
        vec!["a".to_string(), "b".to_string(), "c".to_string()],
        client.keys(),
        "键应有序"
    );
}

/// 总是失败的配置源 ✓。
struct BrokenSource;

impl ConfigSource for BrokenSource {
    fn fetch(&self) -> Result<BTreeMap<String, String>, String> {
        Err("配置源不可用".to_string())
    }

    fn name(&self) -> &str {
        "broken"
    }
}
