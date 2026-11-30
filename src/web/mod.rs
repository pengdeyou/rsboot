//! HTTP 层：协议词汇（`http`）、路由模板（`path`）、错误与响应。
//!
//! 这一层**不许** use `runtime::App`，路由与 handler 只认 `&Context`。
//! 这样路由表可以在没有 App 的情况下单独测试（`TestClient` 就是这么来的）。

#[path = "Code.rs"]

pub mod code;
#[path = "Envelope.rs"]
pub mod envelope;
#[path = "IntoApiError.rs"]
pub mod exception;
#[path = "ApiError.rs"]
pub mod error;
#[path = "FromRequest.rs"]
pub mod extract;
pub mod http;
#[path = "Json.rs"]
pub mod json;
pub mod openapi;
pub mod middleware;
#[path = "PathTemplate.rs"]
pub mod path;
#[path = "Request.rs"]
pub mod request;
#[path = "Res.rs"]
pub mod res;
#[path = "Response.rs"]
pub mod response;
#[path = "Router.rs"]
pub mod route;
#[path = "Observer.rs"]
pub mod stats;

pub use envelope::{Api, Envelope};
pub use exception::{ApiResult, IntoApiError};
pub use error::ApiError;
pub use extract::{ApiKey, Bearer, FromRequest, Path, Query};
pub use http::{Headers, Method, Status};
pub use json::Json;
pub use path::PathTemplate;
pub use request::Request;
pub use res::Res;
pub use response::{IntoResponse, Response};
pub use middleware::{Cors, Middleware, RateLimit, RequestLog, SecurityHeaders};
pub use openapi::{OpenApi, ParamDoc, RouteDoc};
pub use route::Router;
