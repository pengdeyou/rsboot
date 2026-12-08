/// 等待方向。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaitKind {
    Read,
    Write,
}
