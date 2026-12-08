use super::*;

pub struct Route {
    pub method: Method,
    pub template: PathTemplate,
    pub(crate) handler: HandlerFn,
    /// OpenAPI 描述。`None` 的路由仍会被列出来（只是没有 summary/参数说明），
    /// 因为"路由存在但没写文档"应该是可见的，而不是从文档里凭空消失。
    pub doc: Option<crate::web::openapi::RouteDoc>,
}

impl Route {
    pub fn path(&self) -> &str {
        &self.template.raw
    }
}
