use super::*;

/// 查询串，例如 `?limit=10` 对应 `Query<Limit>`。
///
/// 空查询串交给 serde：字段全是 `Option` 的结构体可以成功，必填字段则会 422。
/// 这正是我们要的行为（FastAPI 里必填 query 参数缺失也是 422）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Query<T>(pub T);

impl<T: DeserializeOwned> FromRequest for Query<T> {
    #[allow(clippy::result_large_err)]
    fn from_request(req: &mut Request) -> Result<Self, ApiError> {
        serde_urlencoded::from_str::<T>(&req.query)
            .map(Query)
            .map_err(|e| ApiError::validation("query_invalid", "query", "", e.to_string()))
    }
}
