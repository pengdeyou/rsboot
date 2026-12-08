use super::*;

/// 变量访问的一段：`$user.name` → `[Key("user"), Key("name")]`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Access {
    Key(String),
    Index(Box<Expr>),
    /// `$it@index`：`foreach` 的循环属性（index/iteration/first/last/total/key）。
    /// 不是在数据里取字段，而是渲染时临时插进迭代作用域的同名键。
    Prop(String),
}
