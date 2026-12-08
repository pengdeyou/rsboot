//! 缓存句柄：命名空间、键的拼法、三段式读写。
//!
//! ## 键怎么拼（这是整套东西最容易出错的地方）
//!
//! `<命名空间> \x1f <模板解析结果> \x1f <排序后的查询串> \x1f <vary 头> \x1f <身份>`
//!
//! 每个分隔符都是 `\x1f`（单元分隔符）而不是 `:` 或 `|`。原因很直接：
//! 路径参数和查询值来自客户端，里面可以出现任何可打印字符，用 `:` 拼
//! 就能构造出**跨路由撞键**。`\x1f` 在 URL 里必然被百分号编码，客户端
//! 传不进来，撞键这条路就堵死了。
//!
//! 查询串**排序后再拼**：`?a=1&b=2` 与 `?b=2&a=1` 是同一个资源，
//! 不排序就会把同一份数据缓存成两份，还会让"按前缀清理"永远清不干净。
//!
//! ## 哪些请求根本不查缓存
//!
//! 三件事在这里一刀切掉，且都发生在拼键之前（省一次哈希和一次锁）：
//! - 方法不在允许列表里（默认只有 GET）
//! - 请求带 `cache-control: no-store`（客户端明确说别缓存）
//! - 带 `authorization` / `cookie` 而路由没标 `private`——共享缓存里存
//!   带凭证的响应就是串号事故，这条**没有**配置项可以绕过，只能显式标 `private`
//!
//! 标了 `private` 之后，键里会自动追加凭证的哈希。也就是说"私有"不是
//! 一个信任开关，而是"把身份编进键里"：不同用户的凭证得到不同键，
//! 同一个用户照样命中。这样即便调用方忘了把 `userId` 写进模板，
//! 也不会把 A 的数据发给 B。

use std::collections::HashMap;
use std::hash::Hasher;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::cache::flights::Entry;
use crate::cache::{
    Admission, CacheEntry, CacheStats, CacheStore, FlightGuard, FlightWaiter, Flights, MemoryStore,
};
use crate::config::Config;
use crate::web::http::Method;
use crate::web::request::Request;
use crate::web::response::Response;

/// 键的分隔符。URL 里必须是百分号编码才可能出现，见模块文档。
const SEP: char = '\u{1f}';

pub struct Cache {
    /// 三个热更新旋钮放在原子量里：读侧只是一条 relay 载入，写侧是热加载
    /// 线程，两边都不用建锁。`max_entries` / `coalesce` 不在其中——见
    /// [`Cache::apply_config`] 的说明。
    enabled: AtomicBool,
    /// 默认 TTL 的毫秒数。存整数而不是 `Duration`，因为 `AtomicU64` 塞不下
    /// 一个自带纳秒字段的结构体。
    ttl_ms: AtomicU64,
    max_entries: usize,
    /// 命中时是否加一行 `x-cache: HIT`。默认关：响应头是接口契约的一部分，
    /// 不该因为"开了缓存"就多出一个字段。排查时才打开。
    mark_hits: AtomicBool,
    /// 单飞登记处。`None` = 关掉了回源合并（`cache.coalesce = false`）。
    flights: Option<Arc<Flights>>,
    /// 跟随方最多等多久（拿不到就自己算）。
    coalesce_wait: Duration,
    stats: Arc<CacheStats>,
    stores: Mutex<HashMap<String, Arc<dyn CacheStore>>>,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cache")
            .field("enabled", &self.is_enabled())
            .field("ttl", &self.default_ttl())
            .field("max_entries", &self.max_entries)
            .field("mark", &self.marks_hits())
            .field(
                "namespaces",
                &self.stores.lock().map(|g| g.len()).unwrap_or(0),
            )
            .field("stats", &self.stats)
            .finish()
    }
}

impl Cache {
    pub fn new(enabled: bool, ttl: Duration, max_entries: usize) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
            ttl_ms: AtomicU64::new(ttl.as_millis() as u64),
            max_entries: max_entries.max(1),
            mark_hits: AtomicBool::new(false),
            flights: Some(Flights::new()),
            coalesce_wait: Duration::from_millis(2000),
            stats: Arc::new(CacheStats::default()),
            stores: Mutex::new(HashMap::new()),
        }
    }

    /// 从配置建。全部有默认值，**一个键都不写也能用**——`#[cacheable]`
    /// 本身就是显式选择，不该再要求先配一段 YAML 才生效。
    ///
    /// 可配：`cache.enabled`、`cache.ttl`（默认 TTL，秒）、`cache.max_entries`、
    /// `cache.mark`（命中时加 `x-cache: HIT`）、`cache.coalesce`、
    /// `cache.coalesce_wait_ms`。
    pub fn from_config(config: &Config) -> Self {
        let s = Settings::of(config);
        let mut c = Self::new(s.enabled, s.ttl, s.max_entries);
        c.mark_hits.store(s.mark, Ordering::Relaxed);
        // 回源合并默认开：它省的是"同一毫秒的一批重复查询"，代价只是一张
        // 登记表。真出问题时用 `cache.coalesce = false` 关掉。
        if !s.coalesce {
            c.flights = None;
        }
        c.coalesce_wait = s.coalesce_wait;
        c
    }

    /// 热加载：把 `cache.enabled` / `cache.ttl` / `cache.mark` 换成新的，
    /// 返回人话差异（`cache.ttl 30s → 60s`）给调用方去写日志。
    ///
    /// **只动这三个**。`max_entries` 决定已经建好的命名空间的容量，`coalesce`
    /// 决定登记表存不存在——中途换容量或拆表，等于让正在飞的请求撞上"结构
    /// 突然变了"，收益远不如重启一次。它们仍然只在启动期读，改了框架会照
    /// 常提示"需要重启"。
    ///
    /// 改 TTL 只影响**之后**写进来的条目：已经存着的条目各有自己的到期
    /// 时间，把 TTL 调短不会立刻清空旧数据。想立即生效用 `cache.clear()`。
    pub fn apply_config(&self, config: &Config) -> Vec<String> {
        let s = Settings::of(config);
        let mut changed = Vec::new();

        let old = self.enabled.swap(s.enabled, Ordering::Relaxed);
        if old != s.enabled {
            changed.push(format!("cache.enabled {old} → {}", s.enabled));
        }
        let new_ms = s.ttl.as_millis() as u64;
        let old = self.ttl_ms.swap(new_ms, Ordering::Relaxed);
        if old != new_ms {
            changed.push(format!("cache.ttl {}s → {}s", old / 1000, new_ms / 1000));
        }
        let old = self.mark_hits.swap(s.mark, Ordering::Relaxed);
        if old != s.mark {
            changed.push(format!("cache.mark {old} → {}", s.mark));
        }
        changed
    }

    /// 打一个回源登记。返回 `None` 表示这次不参与合并（功能关掉 / 缓存关掉）。
    ///
    /// **顺序是"先 `get` 再 `enter`"**：命中根本不该登记，否则一次命中也要
    /// 摸一次全局 map 的锁。
    pub fn enter(&self, name: &str, key: &str) -> Option<Admission> {
        let flights = self.flights.as_ref()?;
        match flights.enter(key) {
            Entry::Led(f) => Some(Admission::Leader(FlightGuard::new(
                Arc::clone(flights),
                key,
                f,
            ))),
            Entry::Joined(f) => {
                self.stats.record_waited();
                Some(Admission::Follower(FlightWaiter::new(
                    f,
                    key,
                    self.store(name),
                    Arc::clone(&self.stats),
                    self.coalesce_wait,
                )))
            }
        }
    }

    /// 跟随方等结果。等到就按"命中"处理（带 `x-cache` 标记与计数）。
    pub fn wait(&self, waiter: FlightWaiter) -> Option<Response> {
        let entry = waiter.wait()?;
        self.stats.record_hit();
        let mut r = entry.into_response();
        if self.marks_hits() {
            r.headers.insert_static("x-cache", "HIT");
        }
        Some(r)
    }

    /// 领头方收尾：`resp = Some` 就写回并唤醒等待者，`None` 直接放手。
    ///
    /// 传 `None` 是有意义的：算出来是 500、或者是流式响应时，等待者必须
    /// 被唤醒去自己算，而不是跟着一起吃这个错误。
    pub fn finish(
        &self,
        guard: FlightGuard,
        name: &str,
        key: &str,
        resp: Option<&Response>,
        ttl: Option<Duration>,
    ) {
        if let Some(resp) = resp {
            self.put(name, key, resp, ttl);
        }
        guard.finish();
    }

    pub fn disabled() -> Self {
        Self::new(false, Duration::from_secs(60), 4096)
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// 当前默认 TTL。热更新后立刻变——`#[cacheable]` 不写 `ttl` 的走这个。
    pub fn default_ttl(&self) -> Duration {
        Duration::from_millis(self.ttl_ms.load(Ordering::Relaxed))
    }

    /// 命中时是否加 `x-cache: HIT`。
    pub fn marks_hits(&self) -> bool {
        self.mark_hits.load(Ordering::Relaxed)
    }

    pub fn stats(&self) -> &CacheStats {
        &self.stats
    }

    /// 往命名空间里塞一个自定义后端（Redis 之类）。同名覆盖。
    pub fn with_store(&self, name: &str, store: Arc<dyn CacheStore>) {
        self.lock_stores().insert(name.to_string(), store);
    }

    /// 取命名空间的后端，没有就按配置建一个内存实现。
    pub fn store(&self, name: &str) -> Arc<dyn CacheStore> {
        let mut map = self.lock_stores();
        if let Some(s) = map.get(name) {
            return Arc::clone(s);
        }
        let s: Arc<dyn CacheStore> = Arc::new(MemoryStore::new(
            name,
            self.max_entries,
            Arc::clone(&self.stats),
        ));
        map.insert(name.to_string(), Arc::clone(&s));
        s
    }

    fn lock_stores(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<dyn CacheStore>>> {
        self.stores.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 算键。返回 `None` = **这条请求不该查缓存**（原因见模块文档）。
    #[allow(clippy::too_many_arguments)]
    pub fn key(
        &self,
        req: &Request<'_>,
        name: &str,
        template: &str,
        vary: &[&str],
        ignore: &[&str],
        private: bool,
        methods: &[Method],
    ) -> Option<String> {
        if !self.is_enabled() {
            return None;
        }
        if !methods.contains(&req.method) {
            self.stats.record_skip();
            return None;
        }
        if let Some(cc) = req.header("cache-control") {
            if cc.to_ascii_lowercase().contains("no-store") {
                self.stats.record_skip();
                return None;
            }
        }
        let credentials = credential_hash(req);
        if credentials.is_some() && !private {
            self.stats.record_skip();
            return None;
        }
        Some(self.build_key(req, name, template, vary, ignore, credentials))
    }

    fn build_key(
        &self,
        req: &Request<'_>,
        name: &str,
        template: &str,
        vary: &[&str],
        ignore: &[&str],
        credentials: Option<u64>,
    ) -> String {
        let mut out = String::with_capacity(name.len() + template.len() + req.query.len() + 24);
        out.push_str(name);
        out.push(SEP);
        // 模板为空 → 用请求路径当这一段。路径天然包含全部路径参数
        // （`/users/7` 与 `/users/8` 是两个值），所以"什么都没写"也是安全的：
        // 不会出现不同 id 撞键。只有需要跨路由聚合（PUT 之后清 GET 的缓存）
        // 时才手写模板。
        if template.is_empty() {
            out.push_str(req.path);
        } else {
            expand_template(&mut out, req, template);
        }
        out.push(SEP);
        // 查询串排序：同一个资源的不同写法必须落在同一个键上。
        let mut pairs: Vec<&str> = req
            .query
            .split('&')
            .filter(|p| !p.is_empty())
            .filter(|p| {
                let k = p.split('=').next().unwrap_or("");
                !ignore.contains(&k)
            })
            .collect();
        pairs.sort_unstable();
        out.push_str(&pairs.join("&"));
        out.push(SEP);
        for h in vary {
            out.push_str(h);
            out.push('=');
            out.push_str(req.header(h).unwrap_or("-"));
            out.push(SEP);
        }
        if let Some(h) = credentials {
            out.push_str("u=");
            out.push_str(&format!("{h:016x}"));
        }
        out
    }

    /// 命中返回整条响应（含状态与头），未命中返回 `None`。
    pub fn get(&self, name: &str, key: &str) -> Option<Response> {
        match self.store(name).get(key) {
            Some(e) => {
                self.stats.record_hit();
                let mut r = e.into_response();
                if self.marks_hits() {
                    r.headers.insert_static("x-cache", "HIT");
                }
                Some(r)
            }
            None => {
                self.stats.record_miss();
                None
            }
        }
    }

    /// 把响应写进缓存。返回 `false` 表示这条响应按规则不该缓存（已在
    /// [`CacheEntry::of`] 里判定），调用方不需要区分原因。
    pub fn put(&self, name: &str, key: &str, resp: &Response, ttl: Option<Duration>) -> bool {
        match CacheEntry::of(resp) {
            Some(e) => {
                self.store(name)
                    .set(key, e, ttl.unwrap_or_else(|| self.default_ttl()));
                self.stats.record_put();
                true
            }
            None => {
                self.stats.record_skip();
                false
            }
        }
    }

    /// 按段前缀删：`user:{id}` 会删掉这条资源的**全部变体**（不同查询串、
    /// 不同 vary 头、不同用户凭证），而不是只删一次调用的那一条。
    ///
    /// 语义上比"精确删一条"更粗，但这是唯一正确的粗法：写接口（`PUT
    /// /users/{id}`）根本不知道读接口当时带了什么查询串。漏删的后果是
    /// 写完之后读到旧数据，过删的后果只是下一次多查一次库。
    ///
    /// 段尾带一个分隔符，所以 `user:1` 不会误伤 `user:10`。
    pub fn evict(&self, name: &str, req: &Request<'_>, template: &str) {
        let mut seg = String::new();
        if template.is_empty() {
            seg.push_str(req.path);
        } else {
            expand_template(&mut seg, req, template);
        }
        self.store(name)
            .remove_prefix(&format!("{name}{SEP}{seg}{SEP}"));
    }

    /// 删掉命名空间里以 `prefix` 开头的所有键（"改了一条，整组列表失效"）。
    pub fn evict_prefix(&self, name: &str, prefix: &str) {
        self.store(name)
            .remove_prefix(&format!("{name}{SEP}{prefix}"));
    }

    /// `name = None` 清全部命名空间。
    pub fn clear(&self, name: Option<&str>) {
        match name {
            Some(n) => self.store(n).clear(),
            None => {
                for s in self.lock_stores().values() {
                    s.clear();
                }
            }
        }
    }
}

/// 凭证哈希。`None` = 这条请求没带凭证。
///
/// 把 `authorization` 和 `cookie` 混在一起算：两者任一变化都应该换键，
/// 而分开算会多出一段"只有 cookie 变了"的分支要维护。
fn credential_hash(req: &Request<'_>) -> Option<u64> {
    let auth = req.header("authorization");
    let cookie = req.header("cookie");
    if auth.is_none() && cookie.is_none() {
        return None;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(auth.unwrap_or("-").as_bytes());
    h.write(b"\x1f");
    h.write(cookie.unwrap_or("-").as_bytes());
    Some(h.finish())
}

/// `users:{id}:{page}` → `users:7:2`。缺参数就写一个分隔符占位：
/// 占位必须与"参数值是空串"区分开，否则 `/users//` 会和 `/users/?id=` 撞键。
fn expand_template(out: &mut String, req: &Request<'_>, template: &str) {
    let mut rest = template;
    loop {
        let Some(open) = rest.find('{') else {
            out.push_str(rest);
            return;
        };
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            // 没有右括号：当成普通文本，别把整条模板吃掉。
            out.push_str(&rest[open..]);
            return;
        };
        let param = &after[..close];
        match lookup(req, param) {
            Some(v) => out.push_str(v),
            None => out.push(SEP),
        }
        rest = &after[close + 1..];
    }
}

/// 先路径参数，再查询参数。两层都要查：`/users/{id}` 的 id 在参数里，
/// `/search?q=x` 的 q 只在查询串里，标注时不该逼用户记住它在哪一层。
fn lookup<'a>(req: &'a Request<'_>, param: &str) -> Option<&'a str> {
    if let Some(v) = req.param(param) {
        return Some(v);
    }
    req.query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| *k == param)
        .map(|(_, v)| v)
}

/// 配置里那几个旋钮的一次读取结果。
///
/// `from_config` 与 `apply_config` 共用这一份解析：像"0 算不算合法 TTL"、
/// "没配时默认多少"这类判断只写一次，两处就不会跑偏。
struct Settings {
    enabled: bool,
    ttl: Duration,
    max_entries: usize,
    mark: bool,
    coalesce: bool,
    coalesce_wait: Duration,
}

impl Settings {
    fn of(config: &Config) -> Self {
        Self {
            enabled: config
                .get_bool("cache.enabled")
                .ok()
                .flatten()
                .unwrap_or(true),
            ttl: config
                .get_int("cache.ttl")
                .ok()
                .flatten()
                .filter(|n| *n > 0)
                .map(|n| Duration::from_secs(n as u64))
                .unwrap_or(Duration::from_secs(60)),
            max_entries: config
                .get_int("cache.max_entries")
                .ok()
                .flatten()
                .filter(|n| *n > 0)
                .unwrap_or(4096) as usize,
            mark: config
                .get_bool("cache.mark")
                .ok()
                .flatten()
                .unwrap_or(false),
            coalesce: config
                .get_bool("cache.coalesce")
                .ok()
                .flatten()
                .unwrap_or(true),
            coalesce_wait: config
                .get_int("cache.coalesce_wait_ms")
                .ok()
                .flatten()
                .filter(|n| *n > 0)
                .map(|n| Duration::from_millis(n as u64))
                .unwrap_or(Duration::from_millis(2000)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::http::{Method, Status};

    fn req(path: &'static str, query: &'static str) -> Request<'static> {
        Request::new(Method::Get, path).with_query(query)
    }

    fn cache() -> Cache {
        Cache::new(true, Duration::from_secs(60), 256)
    }

    fn cfg(pairs: &[(&str, &str)]) -> Config {
        let mut c = Config::new();
        for (k, v) in pairs {
            c = c.set(*k, *v);
        }
        c
    }

    /// 热加载改 TTL：读侧立刻看到新值，且不用重建 `Cache`。
    ///
    /// "立刻"很关键——把 `ttl` 放在 `AtomicU64` 里而不是 `Mutex<Duration>`
    /// 就是为了这条路径上不出现锁。
    #[test]
    fn apply_config_switches_ttl_and_records_the_delta() {
        let c = cache();
        assert_eq!(c.default_ttl(), Duration::from_secs(60));

        let changed = c.apply_config(&cfg(&[("cache.ttl", "5")]));
        assert_eq!(c.default_ttl(), Duration::from_secs(5));
        assert_eq!(changed, vec!["cache.ttl 60s → 5s".to_string()]);

        // 值没变就不该报告差异，否则每次热更都刷一条假日志。
        assert!(c.apply_config(&cfg(&[("cache.ttl", "5")])).is_empty());
    }

    /// 关掉缓存后 `key()` 直接返回 `None`：请求连拼键都不做。
    #[test]
    fn apply_config_can_turn_the_cache_off() {
        let c = cache();
        let r = req("/u", "");
        let methods = [Method::Get];
        assert!(
            c.key(&r, "ns", "u", &[], &[], false, &methods).is_some(),
            "默认开着"
        );

        c.apply_config(&cfg(&[("cache.enabled", "false")]));
        assert!(!c.is_enabled());
        assert!(
            c.key(&r, "ns", "u", &[], &[], false, &methods).is_none(),
            "关掉之后不该再查缓存"
        );

        c.apply_config(&cfg(&[("cache.enabled", "true")]));
        assert!(c.is_enabled());
    }

    /// `cache.mark` 热更后，命中立刻开始带 `x-cache` ——不用重启。
    #[test]
    fn apply_config_turns_on_the_hit_header() {
        let c = cache();
        c.put("ns", "k", &Response::json_with(b"{}", Status::OK), None);
        assert!(
            c.get("ns", "k").unwrap().headers.get("x-cache").is_none(),
            "默认不打标记"
        );

        c.apply_config(&cfg(&[("cache.mark", "true")]));
        assert_eq!(
            c.get("ns", "k").unwrap().headers.get("x-cache"),
            Some("HIT")
        );
    }

    /// 不在热更范围内的旋钮不许被悄悄改掉。
    #[test]
    fn apply_config_leaves_structural_settings_alone() {
        let c = cache();
        // 配置文件把 max_entries 写小，运行中的命名空间容量不该变。
        c.apply_config(&cfg(&[("cache.max_entries", "2")]));
        for i in 0..5 {
            c.put(
                "ns",
                &format!("k{i}"),
                &Response::json_with(b"{}", Status::OK),
                None,
            );
        }
        assert_eq!(c.store("ns").len(), 5, "容量仍是最初的 256");
    }

    #[test]
    fn query_order_does_not_split_the_key() {
        let c = cache();
        let a = c.key(
            &req("/u", "a=1&b=2"),
            "ns",
            "u",
            &[],
            &[],
            false,
            &[Method::Get],
        );
        let b = c.key(
            &req("/u", "b=2&a=1"),
            "ns",
            "u",
            &[],
            &[],
            false,
            &[Method::Get],
        );
        assert_eq!(a, b);
    }

    #[test]
    fn missing_template_param_differs_from_empty() {
        let c = cache();
        let mut r = Request::new(Method::Get, "/u/");
        r.params.push(("id".into(), String::new()));
        let empty = c
            .key(&r, "ns", "u:{id}", &[], &[], false, &[Method::Get])
            .unwrap();
        let missing = c
            .key(
                &req("/u", ""),
                "ns",
                "u:{id}",
                &[],
                &[],
                false,
                &[Method::Get],
            )
            .unwrap();
        assert_ne!(empty, missing);
    }

    #[test]
    fn non_get_is_not_cached() {
        let c = cache();
        let mut r = req("/u", "");
        r.method = Method::Post;
        assert!(c
            .key(&r, "ns", "u", &[], &[], false, &[Method::Get])
            .is_none());
    }

    #[test]
    fn credentials_are_refused_unless_private() {
        let c = cache();
        let mut r = req("/u", "");
        r.headers.insert("authorization", "Bearer t");
        assert!(c
            .key(&r, "ns", "u", &[], &[], false, &[Method::Get])
            .is_none());
        let k = c
            .key(&r, "ns", "u", &[], &[], true, &[Method::Get])
            .expect("private 应该允许");
        // 换一个凭证必须换键：否则 A 的响应会发给 B。
        let mut r2 = req("/u", "");
        r2.headers.insert("authorization", "Bearer other");
        let k2 = c
            .key(&r2, "ns", "u", &[], &[], true, &[Method::Get])
            .unwrap();
        assert_ne!(k, k2);
    }

    #[test]
    fn ignored_query_keys_drop_out() {
        let c = cache();
        let a = c
            .key(
                &req("/u", "_=1&a=1"),
                "ns",
                "u",
                &[],
                &["_"],
                false,
                &[Method::Get],
            )
            .unwrap();
        let b = c
            .key(
                &req("/u", "a=1"),
                "ns",
                "u",
                &[],
                &["_"],
                false,
                &[Method::Get],
            )
            .unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn put_then_get_roundtrips_bytes() {
        let c = cache();
        let mut r = Response::json_with(b"{\"n\":1}", crate::web::http::Status::OK);
        r.headers.insert("x-total", "1");
        assert!(c.put("ns", "k", &r, Some(Duration::from_secs(30))));
        let hit = c.get("ns", "k").expect("刚写进去的应该命中");
        assert_eq!(hit.body, b"{\"n\":1}");
        assert_eq!(hit.headers.get("x-total"), Some("1"));
        assert_eq!(c.stats().hits(), 1);
    }

    #[test]
    fn evict_removes_all_variants_of_a_segment() {
        let c = cache();
        let mut r = req("/u/7", "");
        r.params.push(("id".into(), "7".into()));
        let a = c
            .key(&r, "ns", "u:{id}", &[], &[], false, &[Method::Get])
            .unwrap();
        let mut r2 = req("/u/7", "page=2");
        r2.params.push(("id".into(), "7".into()));
        let b = c
            .key(&r2, "ns", "u:{id}", &[], &[], false, &[Method::Get])
            .unwrap();
        let resp = Response::json_with(b"{}", crate::web::http::Status::OK);
        c.put("ns", &a, &resp, None);
        c.put("ns", &b, &resp, None);
        assert_eq!(c.store("ns").len(), 2);
        c.evict("ns", &r, "u:{id}");
        // 两个变体一起失效：写接口不知道读接口带了什么查询串。
        assert_eq!(c.store("ns").len(), 0);
    }

    #[test]
    fn evict_does_not_touch_sibling_ids() {
        let c = cache();
        for (id, body) in [("1", "one"), ("10", "ten")] {
            let mut r = req("/u/x", "");
            r.params.push(("id".into(), id.into()));
            let k = c
                .key(&r, "ns", "u:{id}", &[], &[], false, &[Method::Get])
                .unwrap();
            let resp = Response::json_with(body.as_bytes(), crate::web::http::Status::OK);
            c.put("ns", &k, &resp, None);
        }
        let mut r = req("/u/1", "");
        r.params.push(("id".into(), "1".into()));
        c.evict("ns", &r, "u:{id}");
        assert_eq!(c.store("ns").len(), 1);
    }

    #[test]
    fn disabled_cache_never_keys() {
        let c = Cache::disabled();
        assert!(c
            .key(&req("/u", ""), "ns", "u", &[], &[], false, &[Method::Get])
            .is_none());
    }
}
