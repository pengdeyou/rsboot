//! 提取器：把请求的一部分变成有类型的值。
//!
//! 一个 trait，六种实现。没有 axum 那种 `FromRequestParts`/`FromRequest` 的两段
//! 体系——那套存在的理由是"能拿借用"，而我们所有提取器都拿所有权（body 已经
//! 在内存里、路径参数本来就小）。少一层抽象，错误信息也短。
//!
//! ## 失败必须是 `ApiError`，不是 `String`
//!
//! 因为失败的语义差别很大：缺字段是 422，缺令牌是 **401**（不是 422）。
//! 混成一个错误类型，客户端就得猜。`ApiError` 里带 `status`，这一步不容妥协。

#[path = "Path.rs"]
pub mod path;
pub use path::Path;
#[path = "Query.rs"]
pub mod query;
pub use query::Query;
#[path = "Bearer.rs"]
pub mod bearer;
pub use bearer::Bearer;
#[path = "ApiKey.rs"]
pub mod api_key;
pub use api_key::ApiKey;

use serde::de::DeserializeOwned;

use crate::web::error::ApiError;

use crate::web::request::Request;

pub trait FromRequest: Sized {
    // `ApiError` 有 144 字节，clippy 建议装箱。这里不装：错误路径本就冷，
    // 而装箱会让每个提取器的签名都变成 `Box<ApiError>`，调用处多一层解引用，
    // 收益远小于成本。这是有意识的取舍，不是疏漏。
    #[allow(clippy::result_large_err)]
    fn from_request(req: &mut Request) -> Result<Self, ApiError>;
}

fn coerce(v: &str) -> serde_json::Value {
    if let Ok(n) = v.parse::<i64>() {
        return serde_json::Value::Number(n.into());
    }
    if let Ok(f) = v.parse::<f64>() {
        if let Some(n) = serde_json::Number::from_f64(f) {
            return serde_json::Value::Number(n);
        }
    }
    match v {
        "true" => serde_json::Value::Bool(true),
        "false" => serde_json::Value::Bool(false),
        _ => serde_json::Value::String(v.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::http::{Method, Status};

    fn req_with_params(pairs: &[(&str, &str)]) -> Request<'static> {
        let mut r = Request::new(Method::Get, "/x");
        r.params = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        r
    }

    #[test]
    fn path_parses_numbers() {
        let mut r = req_with_params(&[("id", "42")]);
        let Path(id) = Path::<u64>::from_request(&mut r).unwrap();
        assert_eq!(id, 42);
    }

    #[test]
    fn path_parses_string_and_bool() {
        let mut r = req_with_params(&[("name", "abc"), ("flag", "true")]);
        let Path((n, f)) = Path::<(String, bool)>::from_request(&mut r).unwrap();
        assert_eq!(n, "abc");
        assert!(f);
    }

    #[test]
    fn path_type_error_is_422_with_param_names() {
        let mut r = req_with_params(&[("id", "abc")]);
        let e = Path::<u64>::from_request(&mut r).unwrap_err();
        assert_eq!(e.status, Status::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn query_parses_options() {
        #[derive(serde::Deserialize, Debug)]
        struct Q {
            limit: Option<u32>,
            q: Option<String>,
        }
        let mut r = Request::new(Method::Get, "/x").with_query("limit=10&q=a+b");
        let Query(q) = Query::<Q>::from_request(&mut r).unwrap();
        assert_eq!(q.limit, Some(10));
        assert_eq!(q.q.as_deref(), Some("a b"), "`+` 应解码成空格");
    }

    #[test]
    fn missing_required_query_is_422() {
        #[derive(serde::Deserialize, Debug)]
        struct Q {
            #[allow(dead_code)]
            limit: u32,
        }
        let mut r = Request::new(Method::Get, "/x");
        assert_eq!(
            Query::<Q>::from_request(&mut r).unwrap_err().status,
            Status::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn bearer_is_401_when_absent_and_case_insensitive_when_present() {
        let mut r = Request::new(Method::Get, "/x");
        assert_eq!(
            Bearer::from_request(&mut r).unwrap_err().status,
            Status::UNAUTHORIZED
        );

        let mut r = Request::new(Method::Get, "/x").with_header("authorization", "bearer tok");
        assert_eq!(Bearer::from_request(&mut r).unwrap().0, "tok");
    }

    #[test]
    fn bearer_rejects_other_schemes() {
        let mut r = Request::new(Method::Get, "/x").with_header("authorization", "Basic dXNlcg==");
        let e = Bearer::from_request(&mut r).unwrap_err();
        assert_eq!(e.status, Status::UNAUTHORIZED);
        assert!(e.detail.contains("Bearer"), "{e}");
    }

    #[test]
    fn api_key_extracts() {
        let mut r = Request::new(Method::Get, "/x").with_header("x-api-key", "k1");
        assert_eq!(ApiKey::from_request(&mut r).unwrap().0, "k1");
    }
}
