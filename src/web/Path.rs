use super::*;

/// 路径参数，例如 `/users/{id}` 对应 `Path<u64>`。
///
/// 先把字符串尽力转成数字/布尔再反序列化，这样 `Path<u64>` 能直接工作；
/// 失败时退回全字符串再试一次，让自定义 `Deserialize` 也有机会。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Path<T>(pub T);

impl<T: DeserializeOwned> FromRequest for Path<T> {
    #[allow(clippy::result_large_err)]
    fn from_request(req: &mut Request) -> Result<Self, ApiError> {
        // 一个参数 → 直接反序列化成 T（`Path<u64>`）；
        // 多个参数 → 序列（tuple），顺序即模板里的顺序。
        // 用 map 会失败：`u64` 期望数字，`(A, B)` 期望序列，都不是 map。
        let shape = |as_string: bool| -> serde_json::Value {
            let conv = |v: &str| {
                if as_string {
                    serde_json::Value::String(v.to_string())
                } else {
                    coerce(v)
                }
            };
            match req.params.len() {
                1 => conv(&req.params[0].1),
                _ => serde_json::Value::Array(req.params.iter().map(|(_, v)| conv(v)).collect()),
            }
        };

        match serde_json::from_value(shape(false)) {
            Ok(v) => Ok(Path(v)),
            Err(first) => serde_json::from_value(shape(true)).map(Path).map_err(|_| {
                let names = req
                    .params
                    .iter()
                    .map(|(n, _)| n.as_str())
                    .collect::<Vec<_>>()
                    .join("、");
                ApiError::validation("path_type", "path", &names, first.to_string())
            }),
        }
    }
}
