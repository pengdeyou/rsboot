//! 缓存里的东西：**一整条响应**，不是"业务值"。
//!
//! ## 为什么缓存响应而不是 `Value`
//!
//! Spring 的 `@Cacheable` 缓存的是方法返回值，序列化在缓存之外做。这在
//! Rust 里行不通：`serde_json::Value` 能装下 JSON，但装不下"这条接口还要
//! 加一个 `x-total-count` 头"，也装不下 4xx 的错误文案。缓存响应本体
//! 就没有这些损失：命中时原样吐回去，字节与冷路径完全一致。
//!
//! 代价是 body 必须可复制。流式响应（[`Response::stream`]）明确不缓存——
//! 它的字节还没算出来，缓存等于先把流跑完，那就不是缓存了。

use crate::web::http::{Headers, Status};
use crate::web::response::Response;

#[derive(Debug, Clone)]
pub struct CacheEntry {
    pub status: Status,
    pub headers: Headers<'static>,
    pub body: Vec<u8>,
}

impl CacheEntry {
    /// 从响应里取一份可缓存的快照。返回 `None` 表示**这条响应不该进缓存**。
    ///
    /// 拒绝的四种情况都在这里，且都只认响应自己说的话：
    /// - 流式 body（还没有字节）
    /// - 非 2xx（错误是瞬时的，缓存住会把故障固化成"正常响应"）
    /// - 带 `set-cookie`（那是给某个浏览器的，给别人就是串号）
    /// - `cache-control: no-store` / `no-cache` / `private`（handler 主动拒绝）
    pub fn of(resp: &Response) -> Option<Self> {
        if resp.stream.is_some() {
            return None;
        }
        if !resp.status.is_success() {
            return None;
        }
        if resp.headers.contains("set-cookie") {
            return None;
        }
        if let Some(cc) = resp.headers.get("cache-control") {
            let cc = cc.to_ascii_lowercase();
            if cc.contains("no-store") || cc.contains("no-cache") || cc.contains("private") {
                return None;
            }
        }
        Some(Self {
            status: resp.status,
            headers: resp.headers.clone(),
            body: resp.body.clone(),
        })
    }

    /// 还原成可以直接写回去的响应。
    ///
    /// `api_error` 刻意清空：能进缓存的只有 2xx，而 2xx 的响应不会带
    /// `api_error`（那个字段只服务于统一响应体包装的错误分支）。留着它
    /// 反而会让"命中"这条路径走到错误包装逻辑里去。
    pub fn into_response(self) -> Response {
        Response {
            status: self.status,
            headers: self.headers,
            body: self.body,
            api_error: None,
            stream: None,
            // 能进缓存的响应本来就带不了连接：`101` 不是 2xx，`of` 会直接拒掉
            upgrade: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::http::Status;

    fn ok(body: &str) -> Response {
        Response::json_with(body.as_bytes(), Status::OK)
    }

    #[test]
    fn takes_a_plain_200() {
        let e = CacheEntry::of(&ok("{\"a\":1}")).expect("200 应该可缓存");
        let r = e.into_response();
        assert_eq!(r.body, b"{\"a\":1}");
        assert_eq!(r.status, Status::OK);
    }

    #[test]
    fn refuses_errors() {
        let mut r = ok("{}");
        r.status = Status(503);
        assert!(CacheEntry::of(&r).is_none());
    }

    #[test]
    fn refuses_set_cookie() {
        let mut r = ok("{}");
        r.headers.insert("set-cookie", "sid=1");
        assert!(CacheEntry::of(&r).is_none());
    }

    #[test]
    fn refuses_no_store() {
        let mut r = ok("{}");
        r.headers.insert("cache-control", "no-store");
        assert!(CacheEntry::of(&r).is_none());
    }

    #[test]
    fn refuses_stream() {
        let mut r = ok("{}");
        r.stream = Some(crate::web::response::StreamBody::new(|_| Ok(())));
        assert!(CacheEntry::of(&r).is_none());
    }
}
