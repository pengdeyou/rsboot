//! 家族 View 规范 V01~V17 的 Rust 实现：零三方依赖的 Jinja 子集渲染器。
//!
//! 语义基准：pboot-view / Jinja 3.x（语料 gboot-core/testdata/view_corpus/view_corpus.json）。
//! 与 Go 侧 view_jinja.go、PHP 侧 Pboot\View\Jinja、Java 侧 org.jboot.view.Jinja 逐条对齐。
//!
//! 与 rsboot-view 的 Smarty 引擎（{$x}）并存：本模块走 V 规范的 Jinja 语法（{{ x }}），
//! 互不干扰。支持：变量插值、属性/下标、HTML 转义、if/elif/else、for/else/loop、
//! include/extends/block、空白控制、过滤器 upper/lower/default/join/escape/safe。

use serde_json::Value;

/// 渲染选项。
#[derive(Default, Clone)]
pub struct VOptions {
    /// 变量插值是否 HTML 转义（默认 true）。
    pub autoescape: bool,
    /// include / extends 用的模板名 → 模板源码。
    pub templates: std::collections::HashMap<String, String>,
}

/// 用家族 Jinja 子集渲染模板。
pub fn vrender(src: &str, data: &Value, opts: &VOptions) -> Result<String, String> {
    let toks = tokenize(src)?;
    let mut prog = parse(&toks)?;
    if let Some(parent_name) = &prog.extends_name {
        let parent = opts
            .templates
            .get(parent_name)
            .ok_or_else(|| format!("extends: 模板 {parent_name} 不存在"))?;
        let parent_toks = tokenize(parent)?;
        let mut parent_prog = parse(&parent_toks)?;
        apply_blocks(&mut parent_prog.nodes, &prog.blocks);
        prog.nodes = parent_prog.nodes;
    }
    let mut ctx = VContext {
        vars: data.clone(),
        autoescape: opts.autoescape,
        templates: &opts.templates,
        depth: 0,
    };
    let mut out = String::new();
    ctx.eval_nodes(&prog.nodes, &mut out)?;
    Ok(out)
}

// ---------- 词法 ----------

#[derive(Clone, PartialEq)]
enum Kind {
    Text,
    Var,
    Block,
}

#[derive(Clone)]
struct Token {
    kind: Kind,
    val: String,
}

fn is_space(c: char) -> bool {
    c.is_whitespace()
}

fn tokenize(src: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut toks = Vec::new();
    let mut trim_next = false;
    let mut i = 0usize;
    let n = chars.len();
    while i < n {
        let mut open = None;
        let mut j = i;
        while j + 1 < n {
            if chars[j] == '{' && (chars[j + 1] == '{' || chars[j + 1] == '%') {
                open = Some(j);
                break;
            }
            j += 1;
        }
        let Some(open) = open else {
            let mut text: String = chars[i..].iter().collect();
            if trim_next {
                text = text.trim_start_matches(is_space).to_string();
            }
            if !text.is_empty() {
                toks.push(Token { kind: Kind::Text, val: text });
            }
            break;
        };
        let mut text: String = chars[i..open].iter().collect();
        if trim_next {
            text = text.trim_start_matches(is_space).to_string();
        }
        let mut content_start = open + 2;
        if content_start < n && chars[content_start] == '-' {
            text = text.trim_end_matches(is_space).to_string();
            content_start += 1;
        }
        if !text.is_empty() {
            toks.push(Token { kind: Kind::Text, val: text });
        }
        let close_str: Vec<char> = if chars[open + 1] == '%' {
            vec!['%', '}']
        } else {
            vec!['}', '}']
        };
        let mut idx = None;
        let mut k = content_start;
        while k + 1 < n {
            if chars[k] == close_str[0] && chars[k + 1] == close_str[1] {
                idx = Some(k);
                break;
            }
            k += 1;
        }
        let idx = idx.ok_or_else(|| format!("未闭合的 {}（位置 {open}）", close_str.iter().collect::<String>()))?;
        let mut content: String = chars[content_start..idx].iter().collect();
        if content.ends_with('-') {
            content.pop();
            trim_next = true;
        } else {
            trim_next = false;
        }
        toks.push(Token {
            kind: if close_str[0] == '%' { Kind::Block } else { Kind::Var },
            val: content.trim().to_string(),
        });
        i = idx + 2;
    }
    Ok(toks)
}

// ---------- 语法 ----------

#[derive(Clone)]
enum Node {
    Text(String),
    Var(String),
    If { branches: Vec<(String, Vec<Node>)>, otherwise: Vec<Node> },
    For { var: String, iter: String, body: Vec<Node>, otherwise: Vec<Node> },
    Include(String),
    Block { name: String, body: Vec<Node> },
}

#[derive(Default)]
struct Program {
    nodes: Vec<Node>,
    extends_name: Option<String>,
    blocks: std::collections::HashMap<String, Vec<Node>>,
}

fn parse(toks: &[Token]) -> Result<Program, String> {
    let mut pos = 0usize;
    let nodes = parse_nodes(toks, &mut pos, &[])?;
    let mut prog = Program { nodes, ..Default::default() };
    collect_blocks(&prog.nodes, &mut prog.blocks);
    for t in toks {
        if t.kind == Kind::Block {
            if let Some(rest) = t.val.strip_prefix("extends ") {
                prog.extends_name = Some(unquote(rest.trim()));
            }
        }
    }
    Ok(prog)
}

fn parse_nodes(toks: &[Token], pos: &mut usize, stops: &[&str]) -> Result<Vec<Node>, String> {
    let mut nodes = Vec::new();
    while *pos < toks.len() {
        let t = &toks[*pos];
        if t.kind == Kind::Block {
            let head = t.val.split_whitespace().next().unwrap_or("");
            if stops.contains(&head) {
                break;
            }
        }
        *pos += 1;
        match t.kind {
            Kind::Text => nodes.push(Node::Text(t.val.clone())),
            Kind::Var => nodes.push(Node::Var(t.val.clone())),
            Kind::Block => {
                if let Some(node) = parse_block(toks, pos, &t.val)? {
                    nodes.push(node);
                }
            }
        }
    }
    Ok(nodes)
}

fn parse_block(toks: &[Token], pos: &mut usize, head: &str) -> Result<Option<Node>, String> {
    let first = head.split_whitespace().next().unwrap_or("");
    match first {
        "if" => {
            let mut cond = head.strip_prefix("if").unwrap_or("").trim().to_string();
            let mut branches = Vec::new();
            let mut otherwise = Vec::new();
            loop {
                let body = parse_nodes(toks, pos, &["elif", "else", "endif"])?;
                branches.push((cond.clone(), body));
                if *pos >= toks.len() {
                    return Err("if 缺少 endif".into());
                }
                let tok = toks[*pos].val.clone();
                *pos += 1;
                if tok == "endif" {
                    break;
                }
                if tok == "else" {
                    otherwise = parse_nodes(toks, pos, &["endif"])?;
                    if *pos >= toks.len() {
                        return Err("else 缺少 endif".into());
                    }
                    *pos += 1;
                    break;
                }
                if let Some(rest) = tok.strip_prefix("elif ") {
                    cond = rest.trim().to_string();
                    continue;
                }
                return Err(format!("if 里出现意外指令 {tok}"));
            }
            Ok(Some(Node::If { branches, otherwise }))
        }
        "for" => {
            let spec = head.strip_prefix("for").unwrap_or("").trim();
            let Some(in_idx) = spec.find(" in ") else {
                return Err(format!("for 语法应为 for x in xs，实际 {head}"));
            };
            let var = spec[..in_idx].trim().to_string();
            let iter = spec[in_idx + 4..].trim().to_string();
            let body = parse_nodes(toks, pos, &["else", "endfor"])?;
            let mut otherwise = Vec::new();
            if *pos >= toks.len() {
                return Err("for 缺少 endfor".into());
            }
            let tok = toks[*pos].val.clone();
            *pos += 1;
            if tok == "else" {
                otherwise = parse_nodes(toks, pos, &["endfor"])?;
                if *pos >= toks.len() {
                    return Err("for else 缺少 endfor".into());
                }
                *pos += 1;
            }
            Ok(Some(Node::For { var, iter, body, otherwise }))
        }
        "block" => {
            let parts: Vec<&str> = head.split_whitespace().collect();
            let name = parts.get(1).copied().unwrap_or("").to_string();
            let body = parse_nodes(toks, pos, &["endblock"])?;
            if *pos < toks.len() {
                *pos += 1;
            }
            Ok(Some(Node::Block { name, body }))
        }
        "include" => {
            let name = unquote(head.strip_prefix("include").unwrap_or("").trim());
            Ok(Some(Node::Include(name)))
        }
        "extends" => Ok(None),
        _ => Err(format!("不支持的块指令 {first}")),
    }
}

fn collect_blocks(nodes: &[Node], out: &mut std::collections::HashMap<String, Vec<Node>>) {
    for n in nodes {
        match n {
            Node::Block { name, body } => {
                out.insert(name.clone(), body.clone());
                collect_blocks(body, out);
            }
            Node::If { branches, otherwise } => {
                for (_, body) in branches {
                    collect_blocks(body, out);
                }
                collect_blocks(otherwise, out);
            }
            Node::For { body, otherwise, .. } => {
                collect_blocks(body, out);
                collect_blocks(otherwise, out);
            }
            _ => {}
        }
    }
}

fn apply_blocks(nodes: &mut [Node], blocks: &std::collections::HashMap<String, Vec<Node>>) {
    for n in nodes.iter_mut() {
        match n {
            Node::Block { name, body } => {
                if let Some(replacement) = blocks.get(name) {
                    *body = replacement.clone();
                }
                apply_blocks(body, blocks);
            }
            Node::If { branches, otherwise } => {
                for (_, body) in branches.iter_mut() {
                    apply_blocks(body, blocks);
                }
                apply_blocks(otherwise, blocks);
            }
            Node::For { body, otherwise, .. } => {
                apply_blocks(body, blocks);
                apply_blocks(otherwise, blocks);
            }
            _ => {}
        }
    }
}

// ---------- 求值 ----------

struct VContext<'a> {
    vars: Value,
    autoescape: bool,
    templates: &'a std::collections::HashMap<String, String>,
    depth: usize,
}

impl<'a> VContext<'a> {
    fn eval_nodes(&mut self, nodes: &[Node], out: &mut String) -> Result<(), String> {
        for n in nodes {
            match n {
                Node::Text(text) => out.push_str(text),
                Node::Var(expr) => {
                    let val = self.eval_expr(expr)?;
                    out.push_str(&stringify(&val, self.autoescape));
                }
                Node::If { branches, otherwise } => {
                    let mut done = false;
                    for (cond, body) in branches {
                        let val = self.eval_expr(cond)?;
                        if truthy(&val) {
                            self.eval_nodes(body, out)?;
                            done = true;
                            break;
                        }
                    }
                    if !done {
                        self.eval_nodes(otherwise, out)?;
                    }
                }
                Node::For { var, iter, body, otherwise } => {
                    let iter_val = self.eval_base(iter)?;
                    let items = to_slice(&iter_val);
                    if items.is_empty() {
                        self.eval_nodes(otherwise, out)?;
                        continue;
                    }
                    let saved = self.vars.get(var).cloned();
                    let total = items.len();
                    for (i, item) in items.iter().enumerate() {
                        set_var(&mut self.vars, var, item.clone());
                        let mut loop_obj = serde_json::Map::new();
                        loop_obj.insert("index".into(), Value::from(i + 1));
                        loop_obj.insert("index0".into(), Value::from(i));
                        loop_obj.insert("first".into(), Value::Bool(i == 0));
                        loop_obj.insert("last".into(), Value::Bool(i == total - 1));
                        set_var(&mut self.vars, "loop", Value::Object(loop_obj));
                        self.eval_nodes(body, out)?;
                    }
                    match saved {
                        Some(v) => set_var(&mut self.vars, var, v),
                        None => remove_var(&mut self.vars, var),
                    }
                    remove_var(&mut self.vars, "loop");
                }
                Node::Include(name) => {
                    let src = self
                        .templates
                        .get(name)
                        .ok_or_else(|| format!("include: 模板 {name} 不存在"))?;
                    if self.depth > 32 {
                        return Err("模板嵌套过深（include/extends）".into());
                    }
                    let prog = parse(&tokenize(src)?)?;
                    self.depth += 1;
                    self.eval_nodes(&prog.nodes, out)?;
                    self.depth -= 1;
                }
                Node::Block { body, .. } => self.eval_nodes(body, out)?,
            }
        }
        Ok(())
    }

    fn eval_expr(&self, expr: &str) -> Result<Value, String> {
        let parts = split_top(expr, '|');
        let mut val = self.eval_base(&parts[0])?;
        for spec in parts.iter().skip(1) {
            val = self.apply_filter(val, spec)?;
        }
        Ok(val)
    }

    fn eval_base(&self, expr: &str) -> Result<Value, String> {
        let e = expr.trim();
        if e.is_empty() {
            return Ok(Value::Null);
        }
        if let Some(rest) = e.strip_prefix("not ") {
            return Ok(Value::Bool(!truthy(&self.eval_base(rest.trim())?)));
        }
        for op in [">=", "<=", "==", "!=", ">", "<"] {
            if let Some(idx) = find_top(e, op) {
                if idx > 0 {
                    let l = self.eval_base(&e[..idx])?;
                    let r = self.eval_base(&e[idx + op.len()..])?;
                    return Ok(Value::Bool(compare(&l, &r, op)));
                }
            }
        }
        if e.len() >= 2 {
            let first = e.chars().next().unwrap();
            let last = e.chars().last().unwrap();
            if (first == '\'' && last == '\'') || (first == '"' && last == '"') {
                return Ok(Value::String(unquote(e)));
            }
        }
        match e {
            "true" | "True" => return Ok(Value::Bool(true)),
            "false" | "False" => return Ok(Value::Bool(false)),
            "none" | "null" | "None" => return Ok(Value::Null),
            _ => {}
        }
        if let Ok(n) = e.parse::<i64>() {
            return Ok(Value::from(n));
        }
        if let Ok(n) = e.parse::<f64>() {
            if e.contains('.') {
                return Ok(Value::from(n));
            }
        }
        Ok(resolve_path(&self.vars, e))
    }

    fn apply_filter(&self, v: Value, spec: &str) -> Result<Value, String> {
        let (name, args) = filter_spec(spec);
        match name.as_str() {
            "upper" => Ok(Value::String(plain(&v).to_uppercase())),
            "lower" => Ok(Value::String(plain(&v).to_lowercase())),
            "escape" | "e" => Ok(safe_value(&escape_html(&plain(&v)))),
            "safe" => Ok(safe_value(&plain(&v))),
            "default" | "d" => {
                if is_undef(&v) || (args.len() > 1 && args[1] == "true" && !truthy(&v)) {
                    if !args.is_empty() {
                        return self.eval_expr(&args[0]);
                    }
                }
                Ok(v)
            }
            "join" => {
                let sep = if args.is_empty() {
                    String::new()
                } else {
                    plain(&self.eval_expr(&args[0])?)
                };
                if let Value::Array(arr) = &v {
                    let parts: Vec<String> = arr.iter().map(plain).collect();
                    Ok(Value::String(parts.join(&sep)))
                } else {
                    Ok(Value::String(plain(&v)))
                }
            }
            "wordcount" => {
                let s = plain(&v);
                let n = s.split_whitespace().count();
                Ok(Value::Number(n.into()))
            }
            "striptags" => {
                // 去 <...> 标签，返回安全串（内部实体不二次转义）
                let s = plain(&v);
                let mut out = String::new();
                let mut in_tag = false;
                for c in s.chars() {
                    if c == '<' { in_tag = true; }
                    else if c == '>' { in_tag = false; }
                    else if !in_tag { out.push(c); }
                }
                Ok(safe_value(&out))
            }
            "replace" => {
                let s = plain(&v);
                if args.len() >= 2 {
                    let old = plain(&self.eval_expr(&args[0])?);
                    let new = plain(&self.eval_expr(&args[1])?);
                    Ok(Value::String(s.replace(&old, &new)))
                } else {
                    Ok(Value::String(s))
                }
            }
            "title" => Ok(Value::String(jinja_title(&plain(&v)))),
            "capitalize" => {
                let s = plain(&v);
                let mut it = s.chars();
                match it.next() {
                    None => Ok(Value::String(String::new())),
                    Some(first) => {
                        let mut out: String = first.to_uppercase().collect();
                        out.extend(it.flat_map(|c| c.to_lowercase()));
                        Ok(Value::String(out))
                    }
                }
            }
            "trim" => Ok(Value::String(plain(&v).trim().to_string())),
            _ => Ok(v),
        }
    }
}

// Jinja title: 每词首字母大写其余小写；apostrophe/underscore 不算词边界
fn jinja_title(s: &str) -> String {
    let mut out = String::new();
    let mut new_word = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if new_word { out.extend(c.to_uppercase()); }
            else { out.extend(c.to_lowercase()); }
            new_word = false;
        } else if c == '\'' || c == '_' {
            out.push(c); // 不重置 new_word
        } else {
            out.push(c);
            new_word = true;
        }
    }
    out
}

// UNDEF 用 Value::Null 承载，但要区分「显式 null」与「未定义」——
// 用一个哨兵对象标记未定义：Object {"__undef": true}。
fn undef() -> Value {
    let mut m = serde_json::Map::new();
    m.insert("__undef".into(), Value::Bool(true));
    Value::Object(m)
}

fn is_undef(v: &Value) -> bool {
    matches!(v, Value::Object(m) if m.len() == 1 && m.get("__undef") == Some(&Value::Bool(true)))
}

/// 安全字符串哨兵：Object {"__safe": "..."}，渲染时直接输出不转义（V04 safe / V16 escape）。
fn safe_value(s: &str) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("__safe".into(), Value::String(s.to_string()));
    Value::Object(m)
}

fn is_safe(v: &Value) -> Option<&str> {
    if let Value::Object(m) = v {
        if m.len() == 1 {
            if let Some(Value::String(s)) = m.get("__safe") {
                return Some(s);
            }
        }
    }
    None
}

fn set_var(vars: &mut Value, key: &str, val: Value) {
    if !vars.is_object() {
        *vars = Value::Object(serde_json::Map::new());
    }
    vars.as_object_mut().unwrap().insert(key.into(), val);
}

fn remove_var(vars: &mut Value, key: &str) {
    if let Some(m) = vars.as_object_mut() {
        m.remove(key);
    }
}

fn stringify(v: &Value, autoescape: bool) -> String {
    if let Some(s) = is_safe(v) {
        return s.to_string();
    }
    if is_undef(v) {
        return String::new();
    }
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(f) = n.as_f64() {
                if f == f.trunc() && f.is_finite() {
                    (f as i64).to_string()
                } else {
                    f.to_string()
                }
            } else {
                n.to_string()
            }
        }
        Value::String(s) => if autoescape { escape_html(s) } else { s.clone() },
        Value::Array(_) | Value::Object(_) => serde_json::to_string(v).unwrap_or_default(),
    }
}

fn plain(v: &Value) -> String {
    if let Some(s) = is_safe(v) {
        return s.to_string();
    }
    if is_undef(v) {
        return String::new();
    }
    stringify(v, false)
}

/// 家族 HTML 转义表（V03）：& < > " '，单次扫描避免二次转义。
fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn truthy(v: &Value) -> bool {
    if is_undef(v) || v.is_null() {
        return false;
    }
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !(m.len() == 1 && m.contains_key("__undef")),
        Value::Null => false,
    }
}

fn to_slice(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::Null => Vec::new(),
        _ if is_undef(v) => Vec::new(),
        _ => vec![v.clone()],
    }
}

fn to_float(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse::<f64>().ok(),
        _ => None,
    }
}

fn compare(l: &Value, r: &Value, op: &str) -> bool {
    if let (Some(lf), Some(rf)) = (to_float(l), to_float(r)) {
        return match op {
            ">=" => lf >= rf,
            "<=" => lf <= rf,
            ">" => lf > rf,
            "<" => lf < rf,
            "==" => lf == rf,
            "!=" => lf != rf,
            _ => false,
        };
    }
    let ls = plain(l);
    let rs = plain(r);
    match op {
        ">=" => ls >= rs,
        "<=" => ls <= rs,
        ">" => ls > rs,
        "<" => ls < rs,
        "==" => ls == rs,
        "!=" => ls != rs,
        _ => false,
    }
}

fn resolve_path(vars: &Value, expr: &str) -> Value {
    let segs = path_segs(expr);
    if segs.is_empty() {
        return undef();
    }
    let mut val = vars.get(&segs[0]).cloned().unwrap_or_else(undef);
    for seg in segs.iter().skip(1) {
        val = access(&val, seg);
        if is_undef(&val) {
            return undef();
        }
    }
    val
}

fn access(v: &Value, key: &str) -> Value {
    match v {
        Value::Object(m) => m.get(key).cloned().unwrap_or_else(undef),
        Value::Array(a) => key
            .parse::<usize>()
            .ok()
            .and_then(|i| a.get(i).cloned())
            .unwrap_or_else(undef),
        _ => undef(),
    }
}

fn path_segs(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut segs = Vec::new();
    let mut i = 0usize;
    while i < chars.len() && is_ident(chars[i]) {
        i += 1;
    }
    if i == 0 {
        return segs;
    }
    segs.push(chars[..i].iter().collect());
    while i < chars.len() {
        if chars[i] == '.' {
            i += 1;
            let start = i;
            while i < chars.len() && is_ident(chars[i]) {
                i += 1;
            }
            if i == start {
                return segs;
            }
            segs.push(chars[start..i].iter().collect());
        } else if chars[i] == '[' {
            i += 1;
            let start = i;
            let mut quote = '\0';
            while i < chars.len() {
                let c = chars[i];
                if quote != '\0' {
                    if c == quote {
                        quote = '\0';
                    }
                    i += 1;
                    continue;
                }
                if c == '\'' || c == '"' {
                    quote = c;
                    i += 1;
                    continue;
                }
                if c == ']' {
                    break;
                }
                i += 1;
            }
            if i >= chars.len() {
                return segs;
            }
            let mut inner: String = chars[start..i].iter().collect();
            inner = inner.trim().trim_matches(|c| c == '\'' || c == '"' || c == ' ').to_string();
            segs.push(inner);
            i += 1;
        } else {
            return segs;
        }
    }
    segs
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 {
        let first = t.chars().next().unwrap();
        let last = t.chars().last().unwrap();
        if (first == '\'' && last == '\'') || (first == '"' && last == '"') {
            return t[1..t.len() - 1].to_string();
        }
    }
    t.to_string()
}

fn filter_spec(spec: &str) -> (String, Vec<String>) {
    let s = spec.trim();
    let Some(i) = s.find('(') else {
        return (s.to_string(), Vec::new());
    };
    let name = s[..i].trim().to_string();
    let j = s.rfind(')').unwrap_or(s.len());
    let inner = s[i + 1..j].trim();
    let args = if inner.is_empty() { Vec::new() } else { split_top(inner, ',') };
    (name, args)
}

fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote = '\0';
    let mut start = 0usize;
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if quote != '\0' {
            if c == quote && (i == 0 || chars[i - 1] != '\\') {
                quote = '\0';
            }
            continue;
        }
        if c == '\'' || c == '"' {
            quote = c;
            continue;
        }
        if c == '(' || c == '[' {
            depth += 1;
            continue;
        }
        if c == ')' || c == ']' {
            depth -= 1;
            continue;
        }
        if c == sep && depth == 0 {
            parts.push(chars[start..i].iter().collect::<String>().trim().to_string());
            start = i + 1;
        }
    }
    parts.push(chars[start..].iter().collect::<String>().trim().to_string());
    parts
}

fn find_top(s: &str, op: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut quote = '\0';
    let chars: Vec<char> = s.chars().collect();
    let op_chars: Vec<char> = op.chars().collect();
    for i in 0..chars.len() {
        if i + op_chars.len() > chars.len() {
            break;
        }
        let c = chars[i];
        if quote != '\0' {
            if c == quote && (i == 0 || chars[i - 1] != '\\') {
                quote = '\0';
            }
            continue;
        }
        if c == '\'' || c == '"' {
            quote = c;
            continue;
        }
        if c == '(' || c == '[' {
            depth += 1;
            continue;
        }
        if c == ')' || c == ']' {
            depth -= 1;
            continue;
        }
        if depth == 0 && chars[i..i + op_chars.len()] == op_chars[..] {
            return Some(i);
        }
    }
    None
}
