/// 分块输出的落点。要写一块就 `send` 一次，不要自己攒「反正最后一起发」——
/// 攒起来就等于回到一次性 body，`content-length` 又没法给了。
pub trait ChunkSink {
    fn send(&mut self, chunk: &[u8]) -> std::io::Result<()>;
}
