//! 解析：文本/标签切分 → 表达式 → 语句树。
//!
//! 分层结构照 minijinja（Rust 生态里公认最干净的模板引擎）：**不做 token 流**，
//! 边读边解析。模板里文本占九成以上，先切 token 再消费等于每个字符过两遍。
//!
//! 语法层换成 Smarty 的：`{$var}`、`{if}`、`{foreach}`、`|escape`。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 模板语法错误。`line` 从 1 起。
#[derive(Debug, Clone)]
pub struct SyntaxError {
    pub line: usize,
    pub msg: String,
}

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.line, self.msg)
    }
}

impl SyntaxError {
    fn new(line: usize, msg: impl Into<String>) -> Self {
        Self {
            line,
            msg: msg.into(),
        }
    }
}

/// 变量访问的一段：`$user.name` → `[Key("user"), Key("name")]`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Access {
    Key(String),
    Index(Box<Expr>),
    /// `$it@index`：`foreach` 的循环属性（index/iteration/first/last/total/key）。
    /// 不是在数据里取字段，而是渲染时临时插进迭代作用域的同名键。
    Prop(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    And,
    Or,
}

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Stmt {
    Text(String),
    /// 行号标记。不输出任何东西，只在执行到时把 `Rt` 的当前行号更新掉，
    /// 这样运行期错误（除零、找不到模板、修饰符参数错）也能报出 `模板:行`。
    ///
    /// 为什么不给每个 Stmt 加 `line` 字段：那会让所有变体多一层解构，
    /// 而标记节点只是多一次 `match` 分支，`Vec` 里多几个 `usize`，
    /// 编译期一次性的开销，渲染期是一句赋值。
    At(usize),
    Print(Expr),
    If {
        arms: Vec<(Expr, Vec<Stmt>)>,
        else_: Vec<Stmt>,
    },
    /// `{for $i=1 to 5 step 2}`。数字区间循环，Smarty 的写法。
    For {
        var: String,
        start: Expr,
        end: Expr,
        step: Option<Expr>,
        body: Vec<Stmt>,
        else_: Vec<Stmt>,
    },
    ForEach {
        iter: Expr,
        key: Option<String>,
        val: String,
        body: Vec<Stmt>,
        else_: Vec<Stmt>,
    },
    /// `{capture name="x"}…{/capture}`：把渲染出的片段存进变量。
    Capture {
        name: String,
        append: bool,
        body: Vec<Stmt>,
    },
    /// `{section name=i loop=$list start=0 step=1 max=9}…{sectionelse}…{/section}`
    ///
    /// Smarty 2 的另一种循环写法。这里有两个刻意的差别：下标用 `$i` 而不是裸
    /// `i`（`{$list[$i]}`，和 `$var[...]` 的既有语义一致，不用给解析器开特例），
    /// 并且每轮把 `$i` 直接绑进作用域，省得非写 `$smarty.section.i.index` 不可。
    Section {
        name: String,
        iter: Expr,
        start: Option<Expr>,
        step: Option<Expr>,
        max: Option<Expr>,
        body: Vec<Stmt>,
        else_: Vec<Stmt>,
    },
    /// `{cache name="x" ttl=60}…{/cache}`：片段缓存。`ttl` 是秒，0/不写表示
    /// 只随模板重载失效。键是"模板名 + name 求值结果"，所以想让缓存跟着数据
    /// 变，就把数据拼进 name（如 `name="row-{$id}"`）。
    Cache {
        name: Expr,
        ttl: Option<Expr>,
        body: Vec<Stmt>,
    },
    /// `{nocache}…{/nocache}`：在 `{cache}` 块内标记"这段每次都重算"。
    /// 单独使用时是个透明容器。
    Nocache(Vec<Stmt>),
    /// `{strip}…{/strip}`：把块内的换行与行首行尾空白清掉，再把各行接起来。
    /// HTML 渲染期的空白无关紧要，但一个 `{foreach}` 生成的表格能因此小一截。
    Strip(Vec<Stmt>),
    /// `{while $cond}…{/while}`。和 `for` 一样属于"可能写不停"的结构，
    /// 渲染期有 100 万次上限兜底。
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    /// `{break}`：跳出最内层循环。
    Break,
    /// `{continue}`：跳过本轮剩下的语句，进下一轮。
    Continue,
    /// `{include file="row.tpl" item=$it}`：模板名 + 传进子模板的参数。
    Include {
        tpl: Expr,
        params: Vec<(String, Expr)>,
    },
    /// 注册进来的自定义函数：`{url path="/a" id=$id}`。
    Call {
        name: String,
        args: Vec<(String, Expr)>,
    },
    /// `{literal}` 里原样输出。
    Literal(String),
    /// `{extends "layout.tpl"}`：本模板只负责提供 `{block}` 覆盖，
    /// 节点在编译期就被父模板展开掉了，渲染期不会见到它。
    Extends(Expr),
    /// `{block name="x"}…{/block}`。父模板里是**默认内容**，子模板里是**覆盖**；
    /// 没有 `{extends}` 时它只是个透明的容器，渲染自己的 body。
    Block {
        name: String,
        body: Vec<Stmt>,
    },
    /// `{assign var="x" value=$y}`：往当前（最内层）作用域写一个变量。
    Assign {
        name: String,
        expr: Expr,
    },
    /// `{cycle values="odd,even"}`：同一次渲染里按出现次序轮转取值，
    /// 典型用途是表格斑马纹和 `col-md-6` 左右分栏。
    Cycle {
        name: Option<Expr>,
        values: Expr,
        reset: bool,
    },
    /// `{html_select name="city" options=$cities selected=$cur}`。
    /// 这类表单控件在后台模板里出现频率极高，与其到处 include 一个小片段，
    /// 不如让引擎直接产出——省模板、也省得每个项目各写一份转义。
    HtmlSelect {
        name: Expr,
        options: Expr,
        selected: Option<Expr>,
        empty: Option<Expr>,
    },
}

/// 相邻文本合成一个节点：注释、`{literal}` 前后很容易切出碎片，
/// 合并后渲染期少一次 `push_str` 分派，也少几百字节的 `Vec` 容量。
fn push_text(out: &mut Vec<Stmt>, t: String) {
    if t.is_empty() {
        return;
    }
    if let Some(Stmt::Text(prev)) = out.last_mut() {
        prev.push_str(&t);
        return;
    }
    out.push(Stmt::Text(t));
}

/// 解析整份模板。
pub fn parse(src: &str) -> Result<Vec<Stmt>, SyntaxError> {
    let mut p = P {
        s: src.as_bytes(),
        src,
        i: 0,
        line: 1,
        loops: 0,
    };
    let (nodes, term) = p.nodes(&[])?;
    if let Some((name, _)) = term {
        return Err(SyntaxError::new(p.line, format!("意外的标签 {{{name}}}")));
    }
    Ok(nodes)
}

struct P<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    line: usize,
    /// 当前嵌套在几个循环体里。`{break}`/`{continue}` 只在 >0 时合法——
    /// 写成编译期错误，比渲染时抛一个"控制流跑到模板外面"的怪错好。
    loops: usize,
}

/// 结束一个块时遇到的标签：`{elseif $x}` 或 `{/if}`。
type Term = Option<(String, String)>;

impl<'a> P<'a> {
    fn at_end(&self) -> bool {
        self.i >= self.s.len()
    }

    fn bump(&mut self, n: usize) {
        for k in 0..n {
            if self.s[self.i + k] == b'\n' {
                self.line += 1;
            }
        }
        self.i += n;
    }

    /// 读到 `stop` 里的任一标签（或文件末尾）。
    ///
    /// 返回节点列表与**那个标签**。把"遇到谁"作为返回值而不是塞一个哨兵
    /// 语句进列表，是因为哨兵要先入列表再弹出，中间任何一层忘了弹都是 bug。
    fn nodes(&mut self, stop: &[&str]) -> Result<(Vec<Stmt>, Term), SyntaxError> {
        let mut out = Vec::<Stmt>::new();
        let mut text_start = self.i;
        loop {
            if self.at_end() {
                if text_start < self.i {
                    push_text(&mut out, self.src[text_start..self.i].to_string());
                }
                // 没遇到结束标签就到底了：把"缺了什么"交给上层报，
                // 上层才知道这是 `{if}` 还是 `{foreach}`，也才能给出开工那行的行号。
                return Ok((out, None));
            }
            let Some(tag_i) = self.s[self.i..].iter().position(|&b| b == b'{') else {
                self.bump(self.s.len() - self.i);
                push_text(&mut out, self.src[text_start..self.i].to_string());
                return Ok((out, None));
            };
            let tag_start = self.i + tag_i;
            // `{` 后面不是标签起步字符就当文本：CSS/JS 里 `{` 满天飞，
            // 要求每个 `{` 都是标签会让模板根本没法写。
            let next = self.s.get(tag_start + 1).copied();
            let is_tag = matches!(next, Some(b'$') | Some(b'*') | Some(b'/') | Some(b'!'))
                || next.map(|b| b.is_ascii_alphabetic()).unwrap_or(false);
            if !is_tag {
                self.bump(tag_i + 1);
                continue;
            }
            if tag_start > text_start {
                push_text(&mut out, self.src[text_start..tag_start].to_string());
            }
            // 跳过 `{` 本身：`tag()` 从标签内容第一个字符开始读。
            self.bump(tag_i + 1);
            let line = self.line;
            match self.tag()? {
                Tag::Comment => {}
                Tag::Print(body) => {
                    out.push(Stmt::At(line));
                    out.push(Stmt::Print(parse_expr(&body, line)?));
                }
                Tag::Close(name) => {
                    // 结束标签统一按 `{/if}` 这种带斜杠的形式交给上层比对，
                    // 免得 `if` 与 `/if` 两种拼法在 `stop` 里各写一遍。
                    let key = format!("/{name}");
                    if stop.contains(&key.as_str()) {
                        return Ok((out, Some((key, String::new()))));
                    }
                    return Err(SyntaxError::new(
                        line,
                        format!("意外的结束标签 {{/{name}}}"),
                    ));
                }
                Tag::Mid(name, rest) => {
                    if stop.contains(&name.as_str()) {
                        return Ok((out, Some((name, rest))));
                    }
                    return Err(SyntaxError::new(line, format!("意外的标签 {{{name}}}")));
                }
                Tag::Open(name, rest) => {
                    out.push(Stmt::At(line));
                    out.push(self.block(&name, &rest, line)?);
                }
            }
            text_start = self.i;
        }
    }

    fn block(&mut self, name: &str, rest: &str, line: usize) -> Result<Stmt, SyntaxError> {
        match name {
            "if" => {
                let cond = parse_expr(rest, line)?;
                let (body, mut term) = self.nodes(&["/if", "elseif", "else"])?;
                let mut arms = vec![(cond, body)];
                let mut else_ = Vec::new();
                loop {
                    let Some((kind, args)) = term else {
                        return Err(SyntaxError::new(line, "if 缺少 `{/if}`"));
                    };
                    match kind.as_str() {
                        "elseif" => {
                            let c = parse_expr(&args, line)?;
                            let (b, t) = self.nodes(&["/if", "elseif", "else"])?;
                            arms.push((c, b));
                            term = t;
                        }
                        "else" => {
                            let (b, t) = self.nodes(&["/if"])?;
                            else_ = b;
                            term = t;
                        }
                        "/if" => break,
                        _ => return Err(SyntaxError::new(line, "if 块结构异常")),
                    }
                }
                Ok(Stmt::If { arms, else_ })
            }
            "for" => self.for_loop(rest, line),
            "foreach" => self.foreach(rest, line),
            "section" => {
                let mut name = None;
                let mut iter = None;
                let mut start = None;
                let mut step = None;
                let mut max = None;
                for (k, e) in parse_args(rest, line)? {
                    match k.as_str() {
                        "name" => match e {
                            Expr::Lit(Value::String(s)) => name = Some(s),
                            _ => {
                                return Err(SyntaxError::new(
                                    line,
                                    "section 的 `name` 需要字符串字面量",
                                ))
                            }
                        },
                        "loop" => iter = Some(e),
                        "start" => start = Some(e),
                        "step" => step = Some(e),
                        "max" => max = Some(e),
                        other => {
                            return Err(SyntaxError::new(
                                line,
                                format!("section 不认识的参数 `{other}`"),
                            ))
                        }
                    }
                }
                let name =
                    name.ok_or_else(|| SyntaxError::new(line, "section 缺少 `name=\"…\"`"))?;
                let iter =
                    iter.ok_or_else(|| SyntaxError::new(line, "section 缺少 `loop=$…`"))?;
                self.loops += 1;
                let r = self.nodes(&["/section", "sectionelse"]);
                self.loops -= 1;
                let (body, mut term) = r?;
                let mut else_ = Vec::new();
                loop {
                    let Some((kind, _)) = term else {
                        return Err(SyntaxError::new(line, "section 缺少 `{/section}`"));
                    };
                    match kind.as_str() {
                        "sectionelse" => {
                            let (b, t) = self.nodes(&["/section"])?;
                            else_ = b;
                            term = t;
                        }
                        "/section" => break,
                        _ => return Err(SyntaxError::new(line, "section 块结构异常")),
                    }
                }
                Ok(Stmt::Section {
                    name,
                    iter,
                    start,
                    step,
                    max,
                    body,
                    else_,
                })
            }
            "cache" => {
                let args = parse_args(rest, line)?;
                let name = args
                    .iter()
                    .find(|(k, _)| k == "name")
                    .map(|(_, e)| e.clone())
                    .ok_or_else(|| SyntaxError::new(line, "`{cache}` 需要 `name=` 参数"))?;
                let ttl = args
                    .iter()
                    .find(|(k, _)| k == "ttl")
                    .map(|(_, e)| e.clone());
                let (body, term) = self.nodes(&["/cache"])?;
                if term.is_none() {
                    return Err(SyntaxError::new(line, "cache 缺少 `{/cache}`"));
                }
                Ok(Stmt::Cache { name, ttl, body })
            }
            "nocache" => {
                let (body, term) = self.nodes(&["/nocache"])?;
                if term.is_none() {
                    return Err(SyntaxError::new(line, "nocache 缺少 `{/nocache}`"));
                }
                Ok(Stmt::Nocache(body))
            }
            "strip" => {
                let (body, term) = self.nodes(&["/strip"])?;
                if term.is_none() {
                    return Err(SyntaxError::new(line, "strip 缺少 `{/strip}`"));
                }
                Ok(Stmt::Strip(body))
            }
            "while" => {
                let cond = parse_expr(rest, line)?;
                self.loops += 1;
                let r = self.nodes(&["/while"]);
                self.loops -= 1;
                let (body, term) = r?;
                if term.is_none() {
                    return Err(SyntaxError::new(line, "while 缺少 `{/while}`"));
                }
                Ok(Stmt::While { cond, body })
            }
            "break" | "continue" => {
                if !rest.trim().is_empty() {
                    return Err(SyntaxError::new(
                        line,
                        format!("`{{{name}}}` 不带参数"),
                    ));
                }
                if self.loops == 0 {
                    return Err(SyntaxError::new(
                        line,
                        format!("`{{{name}}}` 只能在循环体里用"),
                    ));
                }
                Ok(if name == "break" {
                    Stmt::Break
                } else {
                    Stmt::Continue
                })
            }
            "capture" => {
                let mut name = None;
                let mut append = false;
                for (k, e) in parse_args(rest, line)? {
                    match (k.as_str(), e) {
                        ("name" | "assign", Expr::Lit(Value::String(s))) => name = Some(s),
                        ("append", Expr::Lit(Value::Bool(b))) => append = b,
                        (other, _) => {
                            return Err(SyntaxError::new(
                                line,
                                format!("capture 不认识的参数 `{other}`（要字符串字面量）"),
                            ))
                        }
                    }
                }
                let name =
                    name.ok_or_else(|| SyntaxError::new(line, "capture 缺少 `name=\"…\"`"))?;
                let (body, term) = self.nodes(&["/capture"])?;
                if term.is_none() {
                    return Err(SyntaxError::new(line, "capture 缺少 `{/capture}`"));
                }
                Ok(Stmt::Capture { name, append, body })
            }
            "include" => {
                let r = rest.trim_start();
                if r.starts_with('"') || r.starts_with('\'') {
                    // `{include "x.tpl"}`：只有模板名，不传参数。
                    return Ok(Stmt::Include {
                        tpl: parse_expr(r, line)?,
                        params: Vec::new(),
                    });
                }
                let mut tpl = None;
                let mut params = Vec::new();
                for (k, e) in parse_args(rest, line)? {
                    if k == "file" {
                        tpl = Some(e);
                    } else {
                        params.push((k, e));
                    }
                }
                let tpl =
                    tpl.ok_or_else(|| SyntaxError::new(line, "include 缺少 `file=\"…\"`"))?;
                Ok(Stmt::Include { tpl, params })
            }
            "extends" => {
                // 只允许字面量：父模板名必须在编译期定下来，否则每次渲染
                // 都得重新解析一整份模板，等于把引擎最贵的一步搬到热路径。
                Ok(Stmt::Extends(parse_expr(rest, line)?))
            }
            "block" => {
                let name = block_name(rest, line)?;
                let (body, term) = self.nodes(&["/block"])?;
                if term.is_none() {
                    return Err(SyntaxError::new(line, "block 缺少 `{/block}`"));
                }
                Ok(Stmt::Block { name, body })
            }
            "assign" => {
                let args = parse_args(rest, line)?;
                let mut name = None;
                let mut expr = None;
                for (k, e) in args {
                    match k.as_str() {
                        "var" => match e {
                            Expr::Lit(Value::String(s)) => name = Some(s),
                            _ => {
                                return Err(SyntaxError::new(
                                    line,
                                    "assign 的 `var` 需要字符串字面量",
                                ))
                            }
                        },
                        "value" => expr = Some(e),
                        other => {
                            return Err(SyntaxError::new(
                                line,
                                format!("assign 不认识的参数 `{other}`"),
                            ))
                        }
                    }
                }
                let name = name.ok_or_else(|| SyntaxError::new(line, "assign 缺少 `var=`"))?;
                let expr = expr.ok_or_else(|| SyntaxError::new(line, "assign 缺少 `value=`"))?;
                Ok(Stmt::Assign { name, expr })
            }
            "cycle" => {
                let mut values = None;
                let mut name = None;
                let mut reset = false;
                for (k, e) in parse_args(rest, line)? {
                    match k.as_str() {
                        "values" => values = Some(e),
                        "name" => name = Some(e),
                        "reset" => match e {
                            Expr::Lit(Value::Bool(b)) => reset = b,
                            _ => reset = true,
                        },
                        "advance" => {
                            // Smarty 的 `advance=false` 是"不前进"，少见的写法，
                            // 与其实现一个没人用的开关，不如明确报错。
                            return Err(SyntaxError::new(
                                line,
                                "cycle 不支持 `advance=`（需要不前进就换个写法）",
                            ));
                        }
                        other => {
                            return Err(SyntaxError::new(
                                line,
                                format!("cycle 不认识的参数 `{other}`"),
                            ))
                        }
                    }
                }
                let values =
                    values.ok_or_else(|| SyntaxError::new(line, "cycle 缺少 `values=\"…\"`"))?;
                Ok(Stmt::Cycle {
                    name,
                    values,
                    reset,
                })
            }
            "html_select" => {
                let mut name = None;
                let mut options = None;
                let mut selected = None;
                let mut empty = None;
                for (k, e) in parse_args(rest, line)? {
                    match k.as_str() {
                        "name" => name = Some(e),
                        "options" => options = Some(e),
                        "selected" => selected = Some(e),
                        "empty" => empty = Some(e),
                        other => {
                            return Err(SyntaxError::new(
                                line,
                                format!("html_select 不认识的参数 `{other}`"),
                            ))
                        }
                    }
                }
                let name =
                    name.ok_or_else(|| SyntaxError::new(line, "html_select 缺少 `name=\"…\"`"))?;
                let options = options
                    .ok_or_else(|| SyntaxError::new(line, "html_select 缺少 `options=$…`"))?;
                Ok(Stmt::HtmlSelect {
                    name,
                    options,
                    selected,
                    empty,
                })
            }
            "literal" => {
                let end = self
                    .src
                    .get(self.i..)
                    .and_then(|s| s.find("{/literal}"))
                    .ok_or_else(|| SyntaxError::new(line, "`{literal}` 没有结束"))?;
                let body = self.src[self.i..self.i + end].to_string();
                self.bump(end + "{/literal}".len());
                Ok(Stmt::Literal(body))
            }
            other => {
                let args = parse_args(rest, line)?;
                Ok(Stmt::Call {
                    name: other.to_string(),
                    args,
                })
            }
        }
    }

    /// `{for $i=1 to 5}` / `{for $i=10 to 1 step -1}` / `{forelse}`。
    fn for_loop(&mut self, rest: &str, line: usize) -> Result<Stmt, SyntaxError> {
        let r = rest.trim();
        let eq = r
            .find('=')
            // `$i == 1` 这种把条件写进 for 的错误写法，也在这里给个明确的提示
            .filter(|&i| r.as_bytes().get(i + 1) != Some(&b'='))
            .ok_or_else(|| SyntaxError::new(line, "for 缺少 `=`（写法是 `{for $i=1 to 5}`）"))?;
        let var = var_name(&r[..eq], line)?;
        let after = &r[eq + 1..];
        let to_i = find_word(after, "to").ok_or_else(|| SyntaxError::new(line, "for 缺少 `to`"))?;
        let start = parse_expr(&after[..to_i], line)?;
        let tail = after[to_i + 2..].trim();
        let (end, step) = match find_word(tail, "step") {
            Some(i) => (
                parse_expr(&tail[..i], line)?,
                Some(parse_expr(&tail[i + 4..], line)?),
            ),
            None => (parse_expr(tail, line)?, None),
        };
        self.loops += 1;
        let r = self.nodes(&["/for", "forelse"]);
        self.loops -= 1;
        let (body, mut term) = r?;
        let mut else_ = Vec::new();
        loop {
            let Some((kind, _)) = term else {
                return Err(SyntaxError::new(line, "for 缺少 `{/for}`"));
            };
            match kind.as_str() {
                "forelse" => {
                    let (b, t) = self.nodes(&["/for"])?;
                    else_ = b;
                    term = t;
                }
                "/for" => break,
                _ => return Err(SyntaxError::new(line, "for 块结构异常")),
            }
        }
        Ok(Stmt::For {
            var,
            start,
            end,
            step,
            body,
            else_,
        })
    }

    fn foreach(&mut self, rest: &str, line: usize) -> Result<Stmt, SyntaxError> {
        // `$items as $it` / `$items as $k => $v`
        let r = rest.trim();
        let as_i = find_word(r, "as").ok_or_else(|| SyntaxError::new(line, "foreach 缺少 `as`"))?;
        let iter = parse_expr(&r[..as_i], line)?;
        let target = r[as_i + 2..].trim();
        let (key, val) = match target.find("=>") {
            Some(i) => (
                Some(var_name(&target[..i], line)?),
                var_name(&target[i + 2..], line)?,
            ),
            None => (None, var_name(target, line)?),
        };
        self.loops += 1;
        let r = self.nodes(&["/foreach", "foreachelse"]);
        self.loops -= 1;
        let (body, mut term) = r?;
        let mut else_ = Vec::new();
        loop {
            let Some((kind, _)) = term else {
                return Err(SyntaxError::new(line, "foreach 缺少 `{/foreach}`"));
            };
            match kind.as_str() {
                "foreachelse" => {
                    let (b, t) = self.nodes(&["/foreach"])?;
                    else_ = b;
                    term = t;
                }
                "/foreach" => break,
                _ => return Err(SyntaxError::new(line, "foreach 块结构异常")),
            }
        }
        Ok(Stmt::ForEach {
            iter,
            key,
            val,
            body,
            else_,
        })
    }

    /// 读到匹配的 `}`（跳过字符串里的 `}`）。
    fn tag(&mut self) -> Result<Tag, SyntaxError> {
        if self.s.get(self.i) == Some(&b'*') {
            let end = self
                .src
                .get(self.i..)
                .and_then(|s| s.find("*}"))
                .ok_or_else(|| SyntaxError::new(self.line, "注释没有 `*}` 收尾"))?;
            self.bump(end + 2);
            return Ok(Tag::Comment);
        }
        let start = self.i;
        let end = find_tag_end(self.s, start)
            .ok_or_else(|| SyntaxError::new(self.line, "标签缺少 `}`"))?;
        let body = self.src[start..end].trim().to_string();
        self.bump(end - start + 1);
        Ok(match body.as_bytes().first() {
            Some(b'/') => Tag::Close(body[1..].trim().to_string()),
            Some(b'$') | Some(b'!') | Some(b'(') => Tag::Print(body),
            _ => {
                let (name, rest) = match body.find(char::is_whitespace) {
                    Some(i) => (&body[..i], body[i..].trim()),
                    None => (body.as_str(), ""),
                };
                match name {
                    "else" | "elseif" | "foreachelse" | "forelse" | "sectionelse" => {
                        Tag::Mid(name.to_string(), rest.to_string())
                    }
                    _ => Tag::Open(name.to_string(), rest.to_string()),
                }
            }
        })
    }
}

enum Tag {
    Comment,
    Print(String),
    Close(String),
    Mid(String, String),
    Open(String, String),
}

fn find_tag_end(s: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    let mut quote = 0u8;
    while i < s.len() {
        let c = s[i];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'}' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// 找独立出现的单词（`as` / `to` / `step` / `file`），不做正则。
fn find_word(s: &str, w: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + w.len() <= bytes.len() {
        if bytes[i..i + w.len()].eq_ignore_ascii_case(w.as_bytes()) {
            let before = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let after = bytes.get(i + w.len()).copied().unwrap_or(b' ');
            if before && !after.is_ascii_alphanumeric() {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn var_name(s: &str, line: usize) -> Result<String, SyntaxError> {
    s.trim()
        .strip_prefix('$')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty() && x.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .ok_or_else(|| SyntaxError::new(line, "这里需要一个变量名（`$name`）"))
}

/// `{block name="content"}` 与 `{block "content"}` 两种写法都收。
fn block_name(rest: &str, line: usize) -> Result<String, SyntaxError> {
    let r = rest.trim();
    let e = if r.starts_with("name") {
        parse_args(r, line)?
            .into_iter()
            .find(|(k, _)| k == "name")
            .map(|(_, e)| e)
            .ok_or_else(|| SyntaxError::new(line, "block 需要 `name=\"…\"`"))?
    } else {
        parse_expr(r, line)?
    };
    match e {
        Expr::Lit(Value::String(s)) => Ok(s),
        _ => Err(SyntaxError::new(line, "block 的名字必须是字符串字面量")),
    }
}

/// 双引号字符串里的 `{$expr}` / `$var` / `$var.key` 插值。
///
/// 按字节找边界，但拼接的是 `&s[a..b]` 切片，所以中文不会被拆坏。
fn interpolate(s: &str, line: usize) -> Result<Expr, SyntaxError> {
    let b = s.as_bytes();
    let mut parts: Vec<Expr> = Vec::new();
    let mut lit_start = 0usize;
    let mut i = 0usize;
    let flush = |parts: &mut Vec<Expr>, from: usize, to: usize| {
        if to > from {
            parts.push(Expr::Lit(Value::String(s[from..to].to_string())));
        }
    };
    while i < b.len() {
        if b[i] == b'{' && b.get(i + 1) == Some(&b'$') {
            if let Some(end) = find_close(s, i + 1) {
                flush(&mut parts, lit_start, i);
                parts.push(parse_expr(&s[i + 1..end], line)?);
                i = end + 1;
                lit_start = i;
                continue;
            }
        }
        if b[i] == b'$' && b.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') {
            flush(&mut parts, lit_start, i);
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            let mut path = vec![Access::Key(s[i + 1..j].to_string())];
            loop {
                if b.get(j) == Some(&b'.') && b.get(j + 1).is_some_and(u8::is_ascii_alphabetic) {
                    let k = j + 1;
                    let mut m = k;
                    while m < b.len() && (b[m].is_ascii_alphanumeric() || b[m] == b'_') {
                        m += 1;
                    }
                    path.push(Access::Key(s[k..m].to_string()));
                    j = m;
                } else if b.get(j) == Some(&b'[') {
                    match s[j + 1..].find(']') {
                        Some(off) => {
                            let inner = s[j + 1..j + 1 + off].trim();
                            path.push(Access::Index(Box::new(parse_expr(inner, line)?)));
                            j += off + 2;
                        }
                        None => break,
                    }
                } else {
                    break;
                }
            }
            parts.push(Expr::Var(path));
            i = j;
            lit_start = i;
            continue;
        }
        i += 1;
    }
    flush(&mut parts, lit_start, b.len());
    Ok(match parts.len() {
        0 => Expr::Lit(Value::String(String::new())),
        1 => parts.pop().unwrap(),
        _ => Expr::Concat(parts),
    })
}

/// 从 `$` 的位置找配对的 `}`（跳过引号里的 `}`，够用即可）。
fn find_close(s: &str, from: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut q: Option<u8> = None;
    for (k, c) in b.iter().enumerate().skip(from) {
        match q {
            Some(qc) => {
                if *c == qc {
                    q = None;
                }
            }
            None => match *c {
                b'\'' | b'"' => q = Some(*c),
                b'}' => return Some(k),
                _ => {}
            },
        }
    }
    None
}

fn parse_args(s: &str, line: usize) -> Result<Vec<(String, Expr)>, SyntaxError> {
    let mut out = Vec::new();
    let mut p = Ex {
        s: s.as_bytes(),
        src: s,
        i: 0,
        line,
    };
    loop {
        p.ws();
        if p.at_end() {
            break;
        }
        let name = p.ident().ok_or_else(|| SyntaxError::new(line, "参数名不合法"))?;
        if !p.eat(b'=') {
            return Err(SyntaxError::new(line, format!("参数 `{name}` 缺少 `=`")));
        }
        // 裸词当字符串：Smarty 里 `{section name=i loop=$x}`、`{cycle values=row}`
        // 都是这种写法。只在"整段就是个标识符、后面紧跟空白/逗号/结束"时才这么认，
        // 免得把 `a=foo+1` 这类写错的表达式悄悄吞成字符串。
        let save = p.i;
        if let Some(w) = p.ident() {
            p.ws();
            // 到边界：结束、下个参数（`ident=`）、逗号。`foo+1` 这类仍按表达式走。
            let boundary = if p.at_end() || p.peek() == Some(b',') {
                true
            } else {
                let at = p.i;
                let next = p.ident();
                let ok = next.is_some() && {
                    p.ws();
                    p.peek() == Some(b'=')
                };
                p.i = at;
                ok
            };
            let word_like = w
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
            if boundary && word_like {
                let v = match w.as_str() {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    _ => Value::String(w),
                };
                out.push((name, Expr::Lit(v)));
                let _ = p.eat(b',');
                continue;
            }
            p.i = save;
        }
        out.push((name, p.expr()?));
        let _ = p.eat(b',');
    }
    Ok(out)
}

/// 解析一个表达式片段。
pub fn parse_expr(s: &str, line: usize) -> Result<Expr, SyntaxError> {
    let mut p = Ex {
        s: s.as_bytes(),
        src: s,
        i: 0,
        line,
    };
    let e = p.expr()?;
    p.ws();
    if !p.at_end() {
        return Err(SyntaxError::new(
            line,
            format!("表达式多余内容：`{}`", &s[p.i..]),
        ));
    }
    Ok(e)
}

struct Ex<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    line: usize,
}

impl<'a> Ex<'a> {
    fn at_end(&self) -> bool {
        self.i >= self.s.len()
    }

    fn ws(&mut self) {
        while !self.at_end() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn eat_sym(&mut self, sym: &str) -> bool {
        self.ws();
        if self.src[self.i..].starts_with(sym) {
            self.i += sym.len();
            true
        } else {
            false
        }
    }

    fn eat_word(&mut self, w: &str) -> bool {
        self.ws();
        let rest = &self.s[self.i..];
        if rest.len() >= w.len() && rest[..w.len()].eq_ignore_ascii_case(w.as_bytes()) {
            let after = rest.get(w.len()).copied().unwrap_or(b' ');
            if !after.is_ascii_alphanumeric() && after != b'_' {
                self.i += w.len();
                return true;
            }
        }
        false
    }

    fn ident(&mut self) -> Option<String> {
        self.ws();
        let start = self.i;
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == b'_' {
                self.i += 1;
            } else {
                break;
            }
        }
        if self.i == start {
            None
        } else {
            Some(self.src[start..self.i].to_string())
        }
    }

    fn expr(&mut self) -> Result<Expr, SyntaxError> {
        self.or()
    }

    fn or(&mut self) -> Result<Expr, SyntaxError> {
        let mut l = self.and()?;
        loop {
            if self.eat_sym("||") || self.eat_word("or") {
                let r = self.and()?;
                l = Expr::Bin(BinOp::Or, Box::new(l), Box::new(r));
            } else {
                return Ok(l);
            }
        }
    }

    fn and(&mut self) -> Result<Expr, SyntaxError> {
        let mut l = self.equality()?;
        loop {
            if self.eat_sym("&&") || self.eat_word("and") {
                let r = self.equality()?;
                l = Expr::Bin(BinOp::And, Box::new(l), Box::new(r));
            } else {
                return Ok(l);
            }
        }
    }

    fn equality(&mut self) -> Result<Expr, SyntaxError> {
        let mut l = self.comparison()?;
        loop {
            let op = if self.eat_sym("==") {
                BinOp::Eq
            } else if self.eat_sym("!=") {
                BinOp::Ne
            } else {
                return Ok(l);
            };
            let r = self.comparison()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
    }

    fn comparison(&mut self) -> Result<Expr, SyntaxError> {
        let mut l = self.additive()?;
        loop {
            let op = if self.eat_sym(">=") {
                BinOp::Ge
            } else if self.eat_sym("<=") {
                BinOp::Le
            } else if self.eat_sym(">") {
                BinOp::Gt
            } else if self.eat_sym("<") {
                BinOp::Lt
            } else {
                return Ok(l);
            };
            let r = self.additive()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
    }

    fn additive(&mut self) -> Result<Expr, SyntaxError> {
        let mut l = self.multiplicative()?;
        loop {
            let op = if self.eat_sym("+") {
                BinOp::Add
            } else if self.eat_sym("-") {
                BinOp::Sub
            } else {
                return Ok(l);
            };
            let r = self.multiplicative()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
    }

    fn multiplicative(&mut self) -> Result<Expr, SyntaxError> {
        let mut l = self.unary()?;
        loop {
            let op = if self.eat_sym("*") {
                BinOp::Mul
            } else if self.eat_sym("/") {
                BinOp::Div
            } else if self.eat_sym("%") {
                BinOp::Mod
            } else {
                return Ok(l);
            };
            let r = self.unary()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
    }

    fn unary(&mut self) -> Result<Expr, SyntaxError> {
        if self.eat_sym("!") || self.eat_word("not") {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        if self.eat_sym("-") {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Expr, SyntaxError> {
        let mut e = self.primary()?;
        loop {
            self.ws();
            match self.peek() {
                Some(b'.') => {
                    self.i += 1;
                    let key = self
                        .ident()
                        .ok_or_else(|| SyntaxError::new(self.line, "`.` 后面需要字段名"))?;
                    e = match e {
                        Expr::Var(mut acc) => {
                            acc.push(Access::Key(key));
                            Expr::Var(acc)
                        }
                        _other => {
                            return Err(SyntaxError::new(self.line, "只有变量能取字段"));
                        }
                    };
                }
                Some(b'@') => {
                    self.i += 1;
                    let key = self
                        .ident()
                        .ok_or_else(|| SyntaxError::new(self.line, "`@` 后面需要属性名"))?;
                    match &key[..] {
                        "index" | "iteration" | "first" | "last" | "total" | "key" => {}
                        other => {
                            return Err(SyntaxError::new(
                                self.line,
                                format!("不认识的循环属性 `@{other}`"),
                            ))
                        }
                    }
                    e = match e {
                        Expr::Var(mut acc) => {
                            acc.push(Access::Prop(key));
                            Expr::Var(acc)
                        }
                        _ => return Err(SyntaxError::new(self.line, "只有变量能取循环属性")),
                    };
                }
                Some(b'[') => {
                    self.i += 1;
                    let idx = self.expr()?;
                    if !self.eat(b']') {
                        return Err(SyntaxError::new(self.line, "缺少 `]`"));
                    }
                    e = match e {
                        Expr::Var(mut acc) => {
                            acc.push(Access::Index(Box::new(idx)));
                            Expr::Var(acc)
                        }
                        _ => return Err(SyntaxError::new(self.line, "只有变量能下标访问")),
                    };
                }
                Some(b'|') if self.s.get(self.i + 1) != Some(&b'|') => {
                    self.i += 1;
                    let name = self
                        .ident()
                        .ok_or_else(|| SyntaxError::new(self.line, "`|` 后面需要修饰符名"))?;
                    let mut args = Vec::new();
                    while self.eat(b':') {
                        args.push(self.expr()?);
                    }
                    e = Expr::Mod {
                        base: Box::new(e),
                        name,
                        args,
                    };
                }
                _ => return Ok(e),
            }
        }
    }

    fn primary(&mut self) -> Result<Expr, SyntaxError> {
        self.ws();
        match self.peek() {
            Some(b'$') => {
                self.i += 1;
                let name = self
                    .ident()
                    .ok_or_else(|| SyntaxError::new(self.line, "`$` 后面需要变量名"))?;
                Ok(Expr::Var(vec![Access::Key(name)]))
            }
            Some(b'"') | Some(b'\'') => self.string(),
            Some(b'(') => {
                self.i += 1;
                let e = self.expr()?;
                if !self.eat(b')') {
                    return Err(SyntaxError::new(self.line, "缺少 `)`"));
                }
                Ok(e)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => self.number(),
            _ => {
                if self.eat_word("true") {
                    return Ok(Expr::Lit(Value::Bool(true)));
                }
                if self.eat_word("false") {
                    return Ok(Expr::Lit(Value::Bool(false)));
                }
                if self.eat_word("null") || self.eat_word("nil") {
                    return Ok(Expr::Lit(Value::Null));
                }
                Err(SyntaxError::new(
                    self.line,
                    format!("看不懂的表达式：`{}`", &self.src[self.i..]),
                ))
            }
        }
    }

    fn string(&mut self) -> Result<Expr, SyntaxError> {
        let q = self.s[self.i];
        self.i += 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c == q {
                self.i += 1;
                if q == b'"' && out.contains('$') {
                    return interpolate(&out, self.line);
                }
                return Ok(Expr::Lit(Value::String(out)));
            }
            if c == b'\\' {
                self.i += 1;
                let esc = self.peek().unwrap_or(b'\\');
                self.i += 1;
                out.push(match esc {
                    b'n' => '\n',
                    b't' => '\t',
                    b'r' => '\r',
                    other => other as char,
                });
            } else {
                let ch = self.src[self.i..].chars().next().unwrap();
                out.push(ch);
                self.i += ch.len_utf8();
            }
        }
        Err(SyntaxError::new(self.line, "字符串缺少结束引号"))
    }

    fn number(&mut self) -> Result<Expr, SyntaxError> {
        let start = self.i;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == b'.' || c == b'e' || c == b'E' || c == b'+' || c == b'-'
            {
                // `1-2` 的 `-` 是运算符，不是数字的一部分；`1e-3` 的才是
                if (c == b'+' || c == b'-')
                    && !matches!(self.s.get(self.i.wrapping_sub(1)), Some(b'e') | Some(b'E'))
                {
                    break;
                }
                self.i += 1;
            } else {
                break;
            }
        }
        let raw = &self.src[start..self.i];
        if let Ok(v) = raw.parse::<i64>() {
            return Ok(Expr::Lit(Value::Number(v.into())));
        }
        raw.parse::<f64>()
            .ok()
            .and_then(|f| serde_json::Number::from_f64(f).map(Value::Number))
            .map(Expr::Lit)
            .ok_or_else(|| SyntaxError::new(self.line, format!("不是合法数字：`{raw}`")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 断言用：把行号标记剔掉，测试只关心语义。
    fn strip(nodes: Vec<Stmt>) -> Vec<Stmt> {
        fn one(n: Stmt) -> Stmt {
            match n {
                Stmt::If { arms, else_ } => Stmt::If {
                    arms: arms.into_iter().map(|(c, b)| (c, strip(b))).collect(),
                    else_: strip(else_),
                },
                Stmt::ForEach {
                    iter,
                    key,
                    val,
                    body,
                    else_,
                } => Stmt::ForEach {
                    iter,
                    key,
                    val,
                    body: strip(body),
                    else_: strip(else_),
                },
                Stmt::For {
                    var,
                    start,
                    end,
                    step,
                    body,
                    else_,
                } => Stmt::For {
                    var,
                    start,
                    end,
                    step,
                    body: strip(body),
                    else_: strip(else_),
                },
                Stmt::Capture { name, append, body } => Stmt::Capture {
                    name,
                    append,
                    body: strip(body),
                },
                Stmt::Block { name, body } => Stmt::Block {
                    name,
                    body: strip(body),
                },
                other => other,
            }
        }
        nodes
            .into_iter()
            .filter(|n| !matches!(n, Stmt::At(_)))
            .map(one)
            .collect()
    }

    fn p(src: &str) -> Vec<Stmt> {
        strip(parse(src).unwrap())
    }

    #[test]
    fn plain_text_is_one_node() {
        assert_eq!(p("hello"), vec![Stmt::Text("hello".into())]);
    }

    #[test]
    fn braces_that_are_not_tags_stay_text() {
        assert_eq!(
            p("body { color: red }"),
            vec![Stmt::Text("body { color: red }".into())]
        );
    }

    #[test]
    fn comment_disappears() {
        assert_eq!(p("a{* x *}b"), vec![Stmt::Text("ab".into())]);
    }

    #[test]
    fn line_marks_are_emitted_for_each_tag() {
        let n = parse("a\n{$x}\n{if $y}b{/if}").unwrap();
        let lines: Vec<usize> = n
            .iter()
            .filter_map(|s| match s {
                Stmt::At(l) => Some(*l),
                _ => None,
            })
            .collect();
        assert_eq!(lines, vec![2, 3]);
    }

    #[test]
    fn print_a_variable_path() {
        let n = p("{$user.name}");
        assert_eq!(
            n,
            vec![Stmt::Print(Expr::Var(vec![
                Access::Key("user".into()),
                Access::Key("name".into())
            ]))]
        );
    }

    #[test]
    fn modifier_chain() {
        let n = p("{$x|upper|truncate:10}");
        match &n[0] {
            Stmt::Print(Expr::Mod { base, name, args }) => {
                assert_eq!(name, "truncate");
                assert_eq!(args.len(), 1);
                match base.as_ref() {
                    Expr::Mod { name, .. } => assert_eq!(name, "upper"),
                    other => panic!("{other:?}"),
                }
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn if_elseif_else() {
        let n = p("{if $a > 1}a{elseif $a == 1}b{else}c{/if}");
        match &n[0] {
            Stmt::If { arms, else_ } => {
                assert_eq!(arms.len(), 2);
                assert_eq!(else_, &vec![Stmt::Text("c".into())]);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn foreach_with_key_and_else() {
        let n = p("{foreach $list as $k => $v}{$v}{foreachelse}empty{/foreach}");
        match &n[0] {
            Stmt::ForEach {
                key,
                val,
                body,
                else_,
                ..
            } => {
                assert_eq!(key.as_deref(), Some("k"));
                assert_eq!(val, "v");
                println!("BODY={:?}", body); assert_eq!(body.len(), 1);
                assert_eq!(else_, &vec![Stmt::Text("empty".into())]);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn for_with_step_and_else() {
        let n = p("{for $i=10 to 1 step -1}{$i}{forelse}x{/for}");
        match &n[0] {
            Stmt::For {
                var,
                start,
                end,
                step,
                body,
                ..
            } => {
                assert_eq!(var, "i");
                assert_eq!(start, &Expr::Lit(Value::Number(10.into())));
                assert_eq!(end, &Expr::Lit(Value::Number(1.into())));
                assert!(step.is_some());
                assert_eq!(body.len(), 1);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn capture_and_cycle_and_select() {
        match &p("{capture name=\"x\"}a{/capture}")[0] {
            Stmt::Capture { name, append, .. } => {
                assert_eq!(name, "x");
                assert!(!append);
            }
            other => panic!("{other:?}"),
        }
        match &p("{cycle values=\"a,b\"}")[0] {
            Stmt::Cycle { values, reset, .. } => {
                assert_eq!(values, &Expr::Lit(Value::String("a,b".into())));
                assert!(!reset);
            }
            other => panic!("{other:?}"),
        }
        match &p("{html_select name=\"c\" options=$list}")[0] {
            Stmt::HtmlSelect { options, .. } => {
                assert_eq!(options, &Expr::Var(vec![Access::Key("list".into())]))
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn literal_keeps_braces() {
        let n = p("{literal}{$not_a_var}{/literal}");
        assert_eq!(n, vec![Stmt::Literal("{$not_a_var}".into())]);
    }

    #[test]
    fn include_accepts_both_forms() {
        for src in [r#"{include "x.tpl"}"#, r#"{include file="x.tpl"}"#] {
            match &p(src)[0] {
                Stmt::Include { tpl, params } => {
                    assert!(params.is_empty());
                    assert_eq!(tpl, &Expr::Lit(Value::String("x.tpl".into())));
                }
                other => panic!("{other:?}"),
            }
        }
        match &p(r#"{include file="row.tpl" item=$it label="名字"}"#)[0] {
            Stmt::Include { params, .. } => assert_eq!(params.len(), 2),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn missing_close_is_an_error() {
        assert!(parse("{if $a}b").is_err());
        assert!(parse("{foreach $a as $b}c{/if}").is_err());
        assert!(parse("{for $i=1 to 3}b").is_err());
    }

    #[test]
    fn strings_with_braces_do_not_break_the_tag() {
        let n = p(r#"{$x|default:"a}b"}"#);
        assert_eq!(n.len(), 1);
    }

    #[test]
    fn loop_property_is_parsed() {
        let n = p("{$it@index}");
        assert_eq!(
            n,
            vec![Stmt::Print(Expr::Var(vec![
                Access::Key("it".into()),
                Access::Prop("index".into())
            ]))]
        );
        let err = parse("{$it@nope}").unwrap_err();
        assert!(err.msg.contains("循环属性"), "{}", err.msg);
    }
}
