use super::*;

/// `Response::stream` 的 body 工厂。
///
/// 用 `Fn` 而不是 `FnOnce`：`Response` 是 `Clone`（中间件到处在克隆），
/// `FnOnce` 会让它编不过。代价是内部状态得自己拿 `Mutex` 包起来——反正
/// 一条流只写一次，那把锁永远不竞争。
/// 流的写出闭包：`Fn` 可反复克隆，内部状态由实现方自己加锁。
type ChunkFn = dyn Fn(&mut dyn ChunkSink) -> std::io::Result<()> + Send + Sync;

#[derive(Clone)]
pub struct StreamBody(std::sync::Arc<ChunkFn>);

impl std::fmt::Debug for StreamBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StreamBody")
    }
}

impl StreamBody {
    pub fn new<F>(f: F) -> Self
    where
        F: Fn(&mut dyn ChunkSink) -> std::io::Result<()> + Send + Sync + 'static,
    {
        Self(std::sync::Arc::new(f))
    }

    pub fn send(&self, sink: &mut dyn ChunkSink) -> std::io::Result<()> {
        (self.0)(sink)
    }
}
