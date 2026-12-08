/// 曲线参数。`size` 是域元素/坐标的字节数（P-256 = 32，P-384 = 48）。
pub struct Params {
    pub p: &'static str,
    pub n: &'static str,
    pub b: &'static str,
    pub gx: &'static str,
    pub gy: &'static str,
    /// p − 2（求逆用）
    pub pm2: &'static str,
    /// n − 2（求逆用）
    pub nm2: &'static str,
    pub size: usize,
}
