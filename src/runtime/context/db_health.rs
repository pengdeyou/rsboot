#[derive(Debug, Clone)]
pub struct DbHealth {
    pub name: String,
    pub ok: bool,
    pub message: Option<String>,
    pub elapsed: std::time::Duration,
}
