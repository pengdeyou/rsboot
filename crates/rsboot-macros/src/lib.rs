//! `#[cacheable]` / `#[cache_evict]` 两个属性宏。展开出来的代码全部走
//! `::rsboot::cache::*` 的公开 API，所以这里不需要依赖 rsboot 本体
//! （proc-macro crate 依赖自己的宿主就是循环依赖）。
//!
//! ## 为什么"包一层同名函数"而不是"把 body 包进闭包"
//!
//! 闭包方案看着更短，但会悄悄改语义：`return` 变成"从闭包返回"、`?` 变成
//! "从闭包返回 Err"、`async` 根本没法包（闭包捕获不了 `&mut` 的跨 await 借用）。
//! 把原函数原样改名成 `__cacheable_xxx`、外面再套一个同名函数，body 一个
//! 字节都不动：`return`、`?` 的 `From` 转换、生命周期推断全部照旧。

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Expr, FnArg, ItemFn, Lit, Meta, Pat, Token};

/// 解析后的属性参数。所有项都有默认值，`#[cacheable]` 裸写也成立。
struct Spec {
    namespace: String,
    key: String,
    ttl: Option<u64>,
    /// `vary`：参与键的请求头；`cache_evict` 里这个位置放"前缀"。
    list: Vec<String>,
    ignore: Vec<String>,
    private: bool,
    methods: Vec<String>,
    condition: Option<Expr>,
    unless: Option<Expr>,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            namespace: "default".into(),
            key: String::new(),
            ttl: None,
            list: Vec::new(),
            ignore: Vec::new(),
            private: false,
            methods: Vec::new(),
            condition: None,
            unless: None,
        }
    }
}

#[proc_macro_attribute]
pub fn cacheable(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_cacheable(attr.into(), item.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

#[proc_macro_attribute]
pub fn cache_evict(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_evict(attr.into(), item.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

fn expand_cacheable(attr: TokenStream2, item: TokenStream2) -> syn::Result<TokenStream2> {
    let spec = parse_spec(attr)?;
    let func: ItemFn = syn::parse2(item)?;
    let parts = split_signature(&func, "cacheable")?;

    let ns = lit(&spec.namespace);
    let key = lit(&spec.key);
    let vary = &spec.list;
    let ignore = &spec.ignore;
    let private = spec.private;
    let methods = method_tokens(&spec.methods);
    let eligible = match &spec.condition {
        Some(e) => quote!(#e),
        None => quote!(true),
    };
    let unless = match &spec.unless {
        Some(e) => quote!(#e),
        None => quote!(false),
    };
    let ttl = match spec.ttl {
        Some(s) => quote!(::core::option::Option::Some(::core::time::Duration::from_secs(#s))),
        None => quote!(::core::option::Option::None),
    };

    let Parts {
        req,
        ctx,
        vis,
        attrs,
        wrapper_sig,
        inner,
    } = parts;
    let inner_ident = inner.sig.ident.clone();

    Ok(quote! {
        #(#attrs)*
        #vis #wrapper_sig {
            // 缓存没装（`App` 没启用）时这里拿到 `None`，下面每个 `if let`
            // 都不成立 —— 行为与没标注过的函数完全一致。
            let __cache = ::rsboot::cache::handle(#ctx);
            let __key = match __cache.as_deref() {
                ::core::option::Option::Some(__c) => __c.key(
                    #req,
                    #ns,
                    #key,
                    &[#(#vary),*],
                    &[#(#ignore),*],
                    #private,
                    &[#(#methods),*],
                ),
                ::core::option::Option::None => ::core::option::Option::None,
            };
            // `condition` / `unless` 里统一叫 `req` / `ctx` / `resp`，
            // 与形参叫什么无关：先 bind 一次别名，表达式就不用猜名字。
            // 别名只活到这一行，不挡住下面 `&mut *req` 的独占借用。
            let __eligible: bool = {
                let req = &*#req;
                let ctx = #ctx;
                #eligible
            };
            // 回源登记（单飞）。顺序必须是 命中 → 登记：
            // 命中不摸登记表的锁，冷路径才付这份成本。
            let mut __leader: ::core::option::Option<::rsboot::cache::FlightGuard> =
                ::core::option::Option::None;
            if __eligible {
                if let (::core::option::Option::Some(__c), ::core::option::Option::Some(__k)) =
                    (__cache.as_deref(), __key.as_deref())
                {
                    if let ::core::option::Option::Some(__hit) = __c.get(#ns, __k) {
                        return __hit;
                    }
                    if let ::core::option::Option::Some(__admission) = __c.enter(#ns, __k) {
                        match __admission {
                            ::rsboot::cache::Admission::Leader(__g) => __leader = Some(__g),
                            ::rsboot::cache::Admission::Follower(__w) => {
                                // 等到了就直接返回；等不到（对方放弃缓存 / 超时）
                                // 就往下自己算，绝不把它的失败复制给整批请求。
                                if let ::core::option::Option::Some(__hit) = __c.wait(__w) {
                                    return __hit;
                                }
                            }
                        }
                    }
                }
            }
            // 重借一次 `&mut`：原函数要按原签名拿请求，而外层还要用它拼键。
            let __out = #inner_ident(&mut *#req, #ctx);
            let __resp = ::rsboot::cache::into_response(__out);
            let __store = {
                let req = &*#req;
                let ctx = #ctx;
                let resp = &__resp;
                __eligible && !(#unless)
            };
            // 领头方无论写不写都要收尾：`finish` 里 drop 会把 done 标上，
            // 否则等待者只能靠 `coalesce_wait_ms` 超时才脱身。
            if let (::core::option::Option::Some(__c), ::core::option::Option::Some(__k)) =
                (__cache.as_deref(), __key.as_deref())
            {
                if __store {
                    match __leader {
                        ::core::option::Option::Some(__g) => {
                            __c.finish(__g, #ns, __k, Some(&__resp), #ttl)
                        }
                        ::core::option::Option::None => {
                            __c.put(#ns, __k, &__resp, #ttl);
                        }
                    }
                } else if let ::core::option::Option::Some(__g) = __leader {
                    __c.finish(__g, #ns, __k, ::core::option::Option::None, #ttl);
                }
            }
            __resp
        }

        #[allow(dead_code)]
        #inner
    })
}

fn expand_evict(attr: TokenStream2, item: TokenStream2) -> syn::Result<TokenStream2> {
    let spec = parse_spec(attr)?;
    // `cache_evict` 复用同一套参数名，但语义换了两处：
    // `all` / `before` 是开关（写成 `all = true`），`prefix` 代替 `vary`。
    let all = spec.methods.iter().any(|m| m == "all");
    let before = spec.methods.iter().any(|m| m == "before");
    let keys: Vec<syn::LitStr> = spec
        .key
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(lit)
        .collect();
    let prefixes: Vec<syn::LitStr> = spec.list.iter().map(|s| lit(s)).collect();
    if keys.is_empty() && prefixes.is_empty() && !all {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "cache_evict 至少给 keys、prefix、all = true 之一，否则它什么也不删",
        ));
    }

    let func: ItemFn = syn::parse2(item)?;
    let parts = split_signature(&func, "cache_evict")?;
    let ns = lit(&spec.namespace);
    let req = parts.req.clone();

    // 删除代码要在"执行前 / 执行后"各贴一遍。不用闭包：闭包会借住
    // `__cache`，后面 `&mut *req` 就跟它打架。
    let evict_body = quote! {
        if let ::core::option::Option::Some(__c) = __cache.as_deref() {
            #( __c.evict(#ns, #req, #keys); )*
            #( __c.evict_prefix(#ns, #prefixes); )*
            if #all {
                __c.clear(::core::option::Option::Some(#ns));
            }
        }
    };
    let before_body = if before {
        quote!(#evict_body)
    } else {
        quote!()
    };
    let after_body = if before {
        quote!()
    } else {
        // 只在 2xx 之后删：写失败了就把缓存清空，会白白让一波请求回源。
        quote! {
            if __resp.status.is_success() {
                #evict_body
            }
        }
    };
    let Parts {
        req,
        ctx,
        vis,
        attrs,
        wrapper_sig,
        inner,
    } = parts;
    let inner_ident = inner.sig.ident.clone();

    Ok(quote! {
        #(#attrs)*
        #vis #wrapper_sig {
            let __cache = ::rsboot::cache::handle(#ctx);
            #before_body
            let __out = #inner_ident(&mut *#req, #ctx);
            let __resp = ::rsboot::cache::into_response(__out);
            #after_body
            __resp
        }

        #[allow(dead_code)]
        #inner
    })
}

struct Parts {
    req: syn::Ident,
    ctx: syn::Ident,
    vis: syn::Visibility,
    attrs: Vec<syn::Attribute>,
    wrapper_sig: syn::Signature,
    inner: ItemFn,
}

/// 取出 `(req, ctx)` 两个形参名，并把原函数改名。
///
/// 只接受"恰好两个具名参数"：handler 的注册签名就是
/// `Fn(&mut Request, &Context) -> _`，多一个参数在注册时也通不过。
/// 具名是硬要求——宏要用这两个名字拼缓存键，`_` 无从引用。
fn split_signature(func: &ItemFn, macro_name: &str) -> syn::Result<Parts> {
    if func.sig.asyncness.is_some() {
        return Err(syn::Error::new_spanned(
            &func.sig.ident,
            format!("#[{macro_name}] 不支持 async fn：rsboot 的 handler 是同步的"),
        ));
    }
    let mut idents = Vec::with_capacity(2);
    let mut types: Vec<syn::Type> = Vec::with_capacity(2);
    for arg in &func.sig.inputs {
        match arg {
            FnArg::Typed(t) => match &*t.pat {
                Pat::Ident(pi) => {
                    idents.push(pi.ident.clone());
                    types.push((*t.ty).clone());
                }
                _ => {
                    return Err(syn::Error::new_spanned(
                        &t.pat,
                        format!("#[{macro_name}] 两个参数都要具名（不能写 `_`），宏要用它拼缓存键"),
                    ))
                }
            },
            FnArg::Receiver(r) => {
                return Err(syn::Error::new_spanned(
                    r,
                    format!("#[{macro_name}] 只能标在自由函数上，不能标在方法上"),
                ))
            }
        }
    }
    if idents.len() != 2 {
        return Err(syn::Error::new_spanned(
            &func.sig,
            format!("#[{macro_name}] 要求函数恰好是 (req: &mut Request, ctx: &Context) 两个参数"),
        ));
    }

    let inner = {
        let mut f = func.clone();
        f.attrs = Vec::new();
        f.vis = syn::Visibility::Inherited;
        f.sig.ident = syn::Ident::new(
            &format!("__{macro_name}_{}", func.sig.ident),
            func.sig.ident.span(),
        );
        f
    };

    // 包装函数：参数名/类型照抄，返回类型换成 `Response`。
    // 原返回类型可能是 `Result<Response, ApiError>` 之类，由 `into_response` 归一。
    let mut wrapper_sig = func.sig.clone();
    let req = idents.remove(0);
    let ctx = idents.remove(0);
    let (t0, t1) = (types.remove(0), types.remove(0));
    wrapper_sig.inputs = Punctuated::new();
    wrapper_sig.inputs.push(parse_arg(quote!(#req: #t0))?);
    wrapper_sig.inputs.push(parse_arg(quote!(#ctx: #t1))?);
    wrapper_sig.output = syn::parse_quote!(-> ::rsboot::web::response::Response);

    Ok(Parts {
        req,
        ctx,
        vis: func.vis.clone(),
        attrs: func.attrs.clone(),
        wrapper_sig,
        inner,
    })
}

fn parse_arg(tokens: TokenStream2) -> syn::Result<FnArg> {
    syn::parse2(tokens)
}

fn parse_spec(attr: TokenStream2) -> syn::Result<Spec> {
    let mut spec = Spec::default();
    if attr.is_empty() {
        return Ok(spec);
    }
    let metas = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(attr)?;
    for m in metas {
        let nv = match m {
            Meta::NameValue(nv) => nv,
            other => {
                return Err(syn::Error::new_spanned(
                    other,
                    "参数要写成 `名字 = 值`，比如 `ttl = 30`、`key = \"user:{id}\"`",
                ))
            }
        };
        let Some(ident) = nv.path.get_ident().map(|i| i.to_string()) else {
            return Err(syn::Error::new_spanned(nv.path, "参数名必须是简单标识符"));
        };
        match ident.as_str() {
            "name" => spec.namespace = lit_str(&nv.value)?,
            "key" => spec.key = lit_str(&nv.value)?,
            // `keys = [...]` 是 `key` 的复数写法：多个键用 `;` 串起来，
            // 内部分解时再拆开（省一个字段）。
            "keys" => spec.key = lit_str_list(&nv.value)?.join(";"),
            "ttl" => spec.ttl = Some(lit_int(&nv.value)?),
            "private" => spec.private = lit_bool(&nv.value)?,
            // `condition` / `unless` 收的是 Rust 表达式源码，用 `syn::parse_str`
            // 变成真表达式再插进去。这是刻意的：Rust 里手搓一个"表达式解释器"
            // 既不可能完整也不可调试，直接编译进代码才是对的。
            "condition" => spec.condition = Some(syn::parse_str(&lit_str(&nv.value)?)?),
            "unless" => spec.unless = Some(syn::parse_str(&lit_str(&nv.value)?)?),
            "vary" | "prefix" => spec.list = lit_str_list(&nv.value)?,
            "ignore" => spec.ignore = lit_str_list(&nv.value)?,
            "methods" => spec.methods = lit_str_list(&nv.value)?,
            "all" => {
                if lit_bool(&nv.value)? {
                    spec.methods.push("all".into());
                }
            }
            "before" => {
                if lit_bool(&nv.value)? {
                    spec.methods.push("before".into());
                }
            }
            other => {
                return Err(syn::Error::new_spanned(
                    nv.path,
                    format!(
                        "未知参数 `{other}`。可用：name / key / ttl / vary / ignore / private / methods / condition / unless / prefix / all / before"
                    ),
                ))
            }
        }
    }
    Ok(spec)
}

/// `"get"` / `"post"` → `Method::Get` / `Method::Post`。默认只有 GET：
/// 开箱就缓存 POST 是危险的——那会把"下单"变成"第一次真下单，之后返回同一张订单"。
fn method_tokens(names: &[String]) -> Vec<TokenStream2> {
    if names.is_empty() {
        return vec![quote!(::rsboot::web::http::Method::Get)];
    }
    names
        .iter()
        .filter_map(|n| match n.to_ascii_lowercase().as_str() {
            "get" => Some(quote!(::rsboot::web::http::Method::Get)),
            "post" => Some(quote!(::rsboot::web::http::Method::Post)),
            "put" => Some(quote!(::rsboot::web::http::Method::Put)),
            "patch" => Some(quote!(::rsboot::web::http::Method::Patch)),
            "delete" => Some(quote!(::rsboot::web::http::Method::Delete)),
            "head" => Some(quote!(::rsboot::web::http::Method::Head)),
            "options" => Some(quote!(::rsboot::web::http::Method::Options)),
            _ => None,
        })
        .collect()
}

fn lit(s: &str) -> syn::LitStr {
    syn::LitStr::new(s, proc_macro2::Span::call_site())
}

fn lit_str(expr: &Expr) -> syn::Result<String> {
    match expr {
        Expr::Lit(l) => match &l.lit {
            Lit::Str(s) => Ok(s.value()),
            other => Err(syn::Error::new_spanned(other, "这里要一个字符串字面量")),
        },
        other => Err(syn::Error::new_spanned(other, "这里要一个字符串字面量")),
    }
}

fn lit_int(expr: &Expr) -> syn::Result<u64> {
    match expr {
        Expr::Lit(l) => match &l.lit {
            Lit::Int(i) => i.base10_parse(),
            other => Err(syn::Error::new_spanned(other, "这里要一个整数（秒）")),
        },
        other => Err(syn::Error::new_spanned(other, "这里要一个整数（秒）")),
    }
}

fn lit_bool(expr: &Expr) -> syn::Result<bool> {
    match expr {
        Expr::Lit(l) => match &l.lit {
            Lit::Bool(b) => Ok(b.value),
            other => Err(syn::Error::new_spanned(other, "这里要 true 或 false")),
        },
        other => Err(syn::Error::new_spanned(other, "这里要 true 或 false")),
    }
}

fn lit_str_list(expr: &Expr) -> syn::Result<Vec<String>> {
    match expr {
        Expr::Array(a) => a.elems.iter().map(lit_str).collect(),
        // 单个元素也允许，省得为一个值写数组。
        other => Ok(vec![lit_str(other)?]),
    }
}
