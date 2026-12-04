//! 配置热加载：mtime 轮询 + 白名单 + 原子换快照。
//!
//! 四条硬性行为：
//!
//! 1. **配置写坏时绝不退出**。重新解析失败 → 打一条 error → 继续用旧配置。
//!    热加载的价值是"改错了不至于把服务搞死"，否则它比没有更危险。
//! 2. **只有白名单里的键会热生效**。其余键变更只记 warning：`需要重启才生效`。
//!    静默半生效是最难排查的故障。
//! 3. **替换是原子的**：一次 `Arc` 交换。读者要么看到整份旧的，要么整份新的。
//! 4. **mtime 轮询，不用 inotify**：零依赖、跨平台一致；配置变更频率极低，
//!    1 秒延迟可接受，换来不用处理"文件被 rename/mv 时事件丢失"这一堆坑。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use crate::config::layered;
use crate::config::Config;

#[path = "ReloadEvent.rs"]
pub mod reload_event;
pub use reload_event::ReloadEvent;
#[path = "ReloadSpec.rs"]
pub mod reload_spec;
pub use reload_spec::ReloadSpec;

/// 配置热更新后要被通知的人。
///
/// 为什么不是"让需要热更的模块每秒自己读一次配置"：那样每个请求都得摸一次
/// `RwLock`；而热更新本来就是很久才来一次的冷事件，让写侧推一次才对。
pub type Subscriber = Arc<dyn Fn(&Config) + Send + Sync>;

/// 持有它就相当于"热加载开着"，`Drop` 即停。
pub struct Watcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Watcher {
    pub fn spawn(slot: Arc<RwLock<Arc<Config>>>, spec: ReloadSpec) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        // 基准时间在**调用方线程**里取，不能等线程跑起来再取：
        // `spawn` 一返回，调用方可能立刻就去改配置文件，而新线程还没开始
        // 第一次轮询——那时它取到的基准已经是"改完之后"的 mtime，这次改动
        // 就永远看不见了。基准先定死，改动才一定落在基准之后。
        let baseline = mtime(&spec.path);
        let handle = std::thread::Builder::new()
            .name("rsboot-config-reload".to_string())
            .spawn(move || run(slot, spec, stop_thread, baseline))?;
        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }

    /// 手动停（不等 Drop）。
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            // 线程最长睡一个 interval，join 阻塞时间有界
            let _ = h.join();
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run(
    slot: Arc<RwLock<Arc<Config>>>,
    spec: ReloadSpec,
    stop: Arc<AtomicBool>,
    mut last: Option<SystemTime>,
) {
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(spec.interval);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let now = mtime(&spec.path);
        if now == last {
            continue;
        }
        // 变了才更新基准时间：失败也更新，否则会每秒重试一次刷屏日志
        last = now;

        match layered::layered(&spec.base, Some(&spec.path), spec.env_prefix.as_deref()) {
            Ok((fresh, _, _)) => {
                let current = read_slot(&slot);
                let (merged, event) = plan(&current, &fresh, &spec.hot);
                // 先报"生效了"，再让订阅方报各自的细节：日志读起来是
                // 一条结论加它的展开，而不是先冒出三条细节再补一句总结。
                report(&event);
                commit(&slot, &spec, merged, &event);
            }
            Err(e) => report(&ReloadEvent::Failed(e.to_string())),
        }
    }
}

/// 换快照并通知订阅方。
///
/// 抽成函数是为了能在单测里直接驱动：轮询线程只能靠"睡一下再看"，
/// 那种断言迟早会偶发失败。
///
/// 先 `write_slot` 再通知：订阅方拿到的就是读者此刻能读到的那一份，
/// 不会出现"缓存按新 TTL 走、而 `ctx.config()` 还是旧值"的窗口。
fn commit(slot: &RwLock<Arc<Config>>, spec: &ReloadSpec, merged: Config, event: &ReloadEvent) {
    let ReloadEvent::Applied(keys) = event else {
        return;
    };
    if keys.is_empty() {
        return;
    }
    let next = Arc::new(merged);
    write_slot(slot, Arc::clone(&next));
    for f in &spec.subscribers {
        f(&next);
    }
}

/// 纯函数：算出"新旧应用后的配置"与"发生了什么事"。
///
/// 只把白名单命中的键写进结果，其余保持旧值——这样"改了但没重启"的键
/// 不会因为一次无关的热更而偷偷生效。
pub fn plan(old: &Config, fresh: &Config, hot: &[String]) -> (Config, ReloadEvent) {
    let mut merged = old.clone();
    let mut applied = Vec::new();
    let mut need_restart = Vec::new();

    let mut keys: Vec<String> = old.keys().into_iter().map(|s| s.to_string()).collect();
    for k in fresh.keys() {
        if !keys.iter().any(|x| x == k) {
            keys.push(k.to_string());
        }
    }
    keys.sort();

    for key in keys {
        if old.get(&key) == fresh.get(&key) {
            continue;
        }
        if hot_match(hot, &key) {
            match fresh.get(&key) {
                Some(v) => merged.insert(key.clone(), v, "热加载"),
                None => merged.remove(&key),
            }
            applied.push(key);
        } else {
            need_restart.push(key);
        }
    }

    if !applied.is_empty() {
        // 两者可能同时存在，优先报"已生效"，重启项另起一条
        (merged, ReloadEvent::Applied(applied))
    } else if !need_restart.is_empty() {
        (merged, ReloadEvent::NeedsRestart(need_restart))
    } else {
        (merged, ReloadEvent::Applied(Vec::new()))
    }
}

/// `log.*` 匹配 `log.level`；`*` 匹配全部；无通配则精确相等。
pub fn hot_match(patterns: &[String], key: &str) -> bool {
    patterns.iter().any(|p| match p.strip_suffix('*') {
        Some(prefix) => key.starts_with(prefix),
        None => p == key,
    })
}

fn report(event: &ReloadEvent) {
    // 暂时直接写 stderr：日志层（可替换 Logger）在 S4 落地后改为走它。
    match event {
        ReloadEvent::Applied(keys) if keys.is_empty() => {}
        ReloadEvent::Applied(keys) => {
            eprintln!("[rsboot] 配置已热加载：{}", keys.join("、"))
        }
        ReloadEvent::NeedsRestart(keys) => eprintln!(
            "[rsboot] 配置项 {} 已变更，但需要重启才生效",
            keys.join("、")
        ),
        ReloadEvent::Failed(e) => {
            eprintln!("[rsboot] 配置重新加载失败，继续使用旧配置：{e}")
        }
    }
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn read_slot(slot: &RwLock<Arc<Config>>) -> Arc<Config> {
    match slot.read() {
        Ok(g) => Arc::clone(&g),
        Err(e) => Arc::clone(&e.into_inner()),
    }
}

fn write_slot(slot: &RwLock<Arc<Config>>, next: Arc<Config>) {
    match slot.write() {
        Ok(mut g) => *g = next,
        Err(e) => *e.into_inner() = next,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(pairs: &[(&str, &str)]) -> Config {
        let mut c = Config::new();
        for (k, v) in pairs {
            c = c.set(*k, *v);
        }
        c
    }

    /// 订阅方在换快照之后被叫到，且拿到的是**新的那一份**。
    #[test]
    fn subscribers_see_the_snapshot_that_was_installed() {
        let old = cfg(&[("cache.ttl", "60")]);
        let slot = RwLock::new(Arc::new(old));
        let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));

        let mut spec = ReloadSpec::new("nope.yaml");
        spec.hot = vec!["cache.*".to_string()];
        let probe = Arc::clone(&seen);
        spec.subscribers.push(Arc::new(move |c: &Config| {
            probe
                .lock()
                .unwrap()
                .push(c.get("cache.ttl").unwrap_or("-").to_string());
        }));

        let fresh = cfg(&[("cache.ttl", "5")]);
        let (merged, event) = plan(&slot.read().unwrap(), &fresh, &spec.hot);
        commit(&slot, &spec, merged, &event);

        assert_eq!(slot.read().unwrap().get("cache.ttl"), Some("5"));
        assert_eq!(*seen.lock().unwrap(), vec!["5".to_string()]);
    }

    /// 没有键真正生效时不许打扰订阅方（也不需要换快照）。
    #[test]
    fn subscribers_are_not_called_when_nothing_applied() {
        let old = cfg(&[("cache.ttl", "60")]);
        let slot = RwLock::new(Arc::new(old));
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));

        let mut spec = ReloadSpec::new("nope.yaml");
        spec.hot = vec!["log.*".to_string()];
        let counter = Arc::clone(&hits);
        spec.subscribers.push(Arc::new(move |_: &Config| {
            counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }));

        let fresh = cfg(&[("cache.ttl", "5")]); // 不在白名单
        let (merged, event) = plan(&slot.read().unwrap(), &fresh, &spec.hot);
        commit(&slot, &spec, merged, &event);

        assert_eq!(slot.read().unwrap().get("cache.ttl"), Some("60"));
        assert_eq!(hits.load(std::sync::atomic::Ordering::Relaxed), 0);
    }

    #[test]
    fn only_whitelisted_keys_are_applied() {
        let old = cfg(&[("log.level", "info"), ("database.default", "a")]);
        let fresh = cfg(&[("log.level", "debug"), ("database.default", "b")]);
        let (merged, ev) = plan(&old, &fresh, &["log.*".to_string()]);
        assert_eq!(merged.get("log.level"), Some("debug"));
        assert_eq!(
            merged.get("database.default"),
            Some("a"),
            "未进白名单的键必须保持旧值"
        );
        assert_eq!(ev, ReloadEvent::Applied(vec!["log.level".to_string()]));
    }

    #[test]
    fn non_whitelisted_change_is_reported_as_needs_restart() {
        let old = cfg(&[("database.default", "a")]);
        let fresh = cfg(&[("database.default", "b")]);
        let (merged, ev) = plan(&old, &fresh, &["log.*".to_string()]);
        assert_eq!(merged.get("database.default"), Some("a"));
        assert_eq!(
            ev,
            ReloadEvent::NeedsRestart(vec!["database.default".to_string()])
        );
    }

    #[test]
    fn no_change_produces_empty_event() {
        let c = cfg(&[("a.b", "1")]);
        let (_, ev) = plan(&c, &c, &["*".to_string()]);
        assert_eq!(ev, ReloadEvent::Applied(vec![]));
    }

    #[test]
    fn removed_key_in_whitelist_disappears() {
        let old = cfg(&[("log.level", "info")]);
        let fresh = Config::new();
        let (merged, _) = plan(&old, &fresh, &["log.*".to_string()]);
        assert!(merged.get("log.level").is_none());
    }

    #[test]
    fn hot_match_semantics() {
        let hot = vec!["log.*".to_string(), "http.cors.allow_origin".to_string()];
        assert!(hot_match(&hot, "log.level"));
        assert!(hot_match(&hot, "http.cors.allow_origin"));
        assert!(!hot_match(&hot, "http.bind"));
        assert!(
            !hot_match(&hot, "logs.level"),
            "前缀必须按段边界，不是纯字符串前缀"
        );
        assert!(hot_match(&["*".to_string()], "anything"));
        assert!(!hot_match(&[], "anything"));
    }
}
