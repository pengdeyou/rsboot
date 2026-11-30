/// `push` 的结果。重复和超深都要能区分出来，统计里是两栏。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Push {
    Accepted,
    Duplicate,
    TooDeep,
}
