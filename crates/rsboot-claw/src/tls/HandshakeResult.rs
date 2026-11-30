use super::*;

// ---------------------------------------------------------------- 主流程

pub struct HandshakeResult {
    pub read: Key12,
    pub write: Key12,
    /// 服务端 Finished 之后的下一个 seq（应用数据从这里开始）
    pub read_seq: u64,
    pub write_seq: u64,
}
