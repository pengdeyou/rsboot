use super::*;

/// 让 handler 可以直接返回各种类型。
///
/// 用 trait 而不是"只接受 Response"：handler 里写 `Ok("done")`、`Ok(())`、
/// `Ok(Status::NO_CONTENT)` 都应该能编译过，这是易用性最直接的体现。
pub trait IntoResponse {
    fn into_response(self) -> Response;
}

impl IntoResponse for () {
    fn into_response(self) -> Response {
        Response::new(Status::NO_CONTENT)
    }
}

impl IntoResponse for &str {
    fn into_response(self) -> Response {
        Response::text(self)
    }
}
