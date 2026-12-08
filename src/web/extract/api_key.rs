use super::*;

/// API Key，从 `X-API-Key` 头取。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiKey(pub String);

impl FromRequest for ApiKey {
    fn from_request(req: &mut Request) -> Result<Self, ApiError> {
        req.header("x-api-key")
            .map(|v| ApiKey(v.trim().to_string()))
            .filter(|k| !k.0.is_empty())
            .ok_or_else(|| ApiError::unauthorized("缺少 `X-API-Key` 头"))
    }
}
