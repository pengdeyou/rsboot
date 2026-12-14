//! 错误类型。

use std::io;

use crate::close_code::CloseCode;

/// 收发帧时可能出的错。
///
/// 分四类，是因为**处理方式完全不同**：`Closed` 是正常收尾（别记错误日志），
/// `Timeout` 是配置的读超时到了（业务可能想继续等），`Protocol` 是对端违约
/// （该回 `1002` 再断），`Io` 是连接本身没了。
#[derive(Debug)]
pub enum Error {
    /// 底层 I/O 失败。
    Io(io::Error),
    /// 对端关闭了连接。带对端给的关闭码（没给就是 `None`）。
    ///
    /// 正常业务里这是**成功路径**：`while let Ok(msg) = conn.recv()` 靠它退出。
    Closed(Option<CloseCode>),
    /// 对端违反了 RFC 6455：没掩码、RSV 非零、控制帧分片、分片顺序错……
    Protocol(&'static str),
    /// 消息超过 `max_message`。解析器不会为它先分配内存，直接拒。
    TooBig(usize),
    /// `recv_timeout` 的时限到了，连接无事可做（仍可用）。
    Timeout,
}

impl Error {
    pub(crate) fn protocol(msg: &'static str) -> Self {
        Error::Protocol(msg)
    }

    pub(crate) fn too_big(limit: usize) -> Self {
        Error::TooBig(limit)
    }

    /// 转成 `io::Error`：升级之后服务端只能靠"断开"表达失败。
    pub(crate) fn into_io(self) -> io::Error {
        match self {
            Error::Io(e) => e,
            other => io::Error::other(other.to_string()),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O 失败：{e}"),
            Error::Closed(Some(code)) => write!(f, "对端关闭连接（{code}）"),
            Error::Closed(None) => f.write_str("对端关闭连接（未给状态码）"),
            Error::Protocol(m) => write!(f, "协议错误：{m}"),
            Error::TooBig(n) => write!(f, "消息超过上限 {n} 字节"),
            Error::Timeout => f.write_str("读超时"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}
