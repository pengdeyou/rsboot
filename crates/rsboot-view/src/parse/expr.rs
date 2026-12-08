use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Expr {
    Lit(Value),
    /// 双引号字符串里的变量插值：`"row-{$i}.tpl"` → `Concat([Lit("row-"), Var(i), Lit(".tpl")])`。
    /// 单引号字符串永远不插值——这是 PHP/Smarty 的既有约定，也方便写"原样"文本。
    Concat(Vec<Expr>),
    Var(Vec<Access>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    /// `$x|upper` / `$x|truncate:20`。修饰符可以链式出现。
    Mod {
        base: Box<Expr>,
        name: String,
        args: Vec<Expr>,
    },
}
