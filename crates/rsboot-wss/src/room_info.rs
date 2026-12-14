//! 房间快照：给状态页 / 指标用的只读视图。

/// 一个房间当前的规模。
///
/// 空房间不会被留在这里：最后一个人走了，房间就从 [`Hub::rooms`](crate::Hub::rooms)
/// 里消失，所以 `size` 永远 ≥ 1。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomInfo {
    /// 房间名。
    pub name: String,
    /// 在线连接数。
    pub size: usize,
}

impl RoomInfo {
    pub(crate) fn new(name: String, size: usize) -> Self {
        RoomInfo { name, size }
    }
}
