use super::*;

/// 成功响应包装。`Api(data)` 在 handler 里返回即可。
pub struct Api<T>(pub T);

impl<T> Api<T> {
    /// 带 trace_id 的完整包装。handler 里能拿到 `&Request` 时优先用它。
    pub fn respond(self, req: &Request) -> Response
    where
        T: Serialize,
    {
        match serialize(200, "success", Some(&self.0), req.request_id()) {
            Ok(bytes) => Response::json_owned(bytes, Status::OK),
            Err(e) => ApiError::internal(format!("响应序列化失败：{e}")).into_response(),
        }
    }
}

impl<T: Serialize> IntoResponse for Api<T> {
    fn into_response(self) -> Response {
        match serialize(200, "success", Some(&self.0), None) {
            Ok(bytes) => Response::json_owned(bytes, Status::OK),
            Err(e) => ApiError::internal(format!("响应序列化失败：{e}")).into_response(),
        }
    }
}
