use super::*;

/// `Authorization: Bearer <token>`。
///
/// 缺失或格式不对 → **401**，不是 422。客户端据此决定"去取令牌"而不是
/// "改参数"，这个区分是可观测的行为差异。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bearer(pub String);

impl FromRequest for Bearer {
    fn from_request(req: &mut Request) -> Result<Self, ApiError> {
        let raw = req
            .header("authorization")
            .ok_or_else(|| ApiError::unauthorized("缺少 Authorization 头"))?;
        let (scheme, token) = raw
            .split_once(' ')
            .ok_or_else(|| ApiError::unauthorized("Authorization 头格式应为 `Bearer <token>`"))?;
        if !scheme.eq_ignore_ascii_case("bearer") {
            return Err(ApiError::unauthorized(format!(
                "只支持 Bearer 方案，收到 `{scheme}`"
            )));
        }
        let token = token.trim();
        if token.is_empty() {
            return Err(ApiError::unauthorized("Bearer 令牌是空的"));
        }
        Ok(Bearer(token.to_string()))
    }
}
