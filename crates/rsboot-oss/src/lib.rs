//! 跨语言对象存储的统一抽象 ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/OSS-BEHAVIOR.md`（O01~O20 ✓）。
//!
//! 分层 ✓：
//! - 本 crate（核心）= 抽象接口 ✓ + 模型 ✓ + 命名规则 ✓ + 错误映射 ✓ + 内存 provider ✓ **零依赖** ✓
//! - 厂商 provider = 用**官方 SDK** ✓（允许三方依赖 ✓）但**必须走统一映射** ✓（O14/O15 ✓）
//!
//! 设计意图 ✓：**跨厂商、跨语言必须一致的是「语义」** ✓ ——
//! 命名规则 ✓ 校验规则 ✓ 错误映射 ✓ 分片模型 ✓ —— 而不是 SDK 的调用方式 ✓。

pub mod error;
pub mod memory;
pub mod rule;

use std::fmt;

/// 统一元信息模型 ✓（O02 ✓）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OssFile {
    /// 所属桶 ✓。
    pub bucket: String,
    /// 对象名 ✓ —— **不含桶前缀** ✓（O02 ✓）。
    pub key: String,
    /// **字节数** ✓（O20 ✓ 不是字符数 ✓）。
    pub size: u64,
    /// 内容指纹 ✓ —— **不保证跨厂商同算法** ✓（O02 ✓）。
    pub etag: String,
    /// 内容类型 ✓。
    pub content_type: String,
    /// 最后修改时间（秒 ✓）✓（O20 ✓）。
    pub last_modified: u64,
}

/// 待写对象的描述 ✓。
#[derive(Debug, Clone, Default)]
pub struct ObjectInfo {
    /// 目标桶 ✓。
    pub bucket: String,
    /// 对象名 ✓。
    pub key: String,
    /// 内容 ✓。
    pub content: Vec<u8>,
    /// 内容类型 ✓ —— 为空则按扩展名推断 ✓（O19 ✓）。
    pub content_type: String,
    /// 为 `"*"` 时表示**仅当对象不存在才写** ✓（O13 ✓）。
    pub if_none_match: String,
}

/// 分片回执 ✓（O10 ✓）。
#[derive(Debug, Clone, PartialEq)]
pub struct PartETag {
    /// 分片号 ✓ —— **从 1 开始** ✓（O10 ✓）。
    pub part_number: u32,
    /// 该片的指纹 ✓。
    pub etag: String,
}

/// 列举结果 ✓（O11 ✓）。
#[derive(Debug, Clone, Default)]
pub struct ObjectListing {
    /// 本页对象 ✓ —— **按 key 升序** ✓（O11 ✓）。
    pub objects: Vec<OssFile>,
    /// 是否还有更多 ✓（O11 ✓）。
    pub is_truncated: bool,
    /// 下一页起点 ✓ —— 为本页最后一个 key ✓（O11 ✓）。
    pub next_marker: String,
}

/// 预签名请求 ✓（O09 ✓）。
#[derive(Debug, Clone, Default)]
pub struct PresignRequest {
    /// 桶名 ✓。
    pub bucket: String,
    /// 对象名 ✓。
    pub key: String,
    /// 过期秒数 ✓ —— 必须 > 0 且 ≤ 7 天 ✓（O09 ✓）。
    pub expires: i64,
    /// `"GET"`（读）或 `"PUT"`（写）✓（O09 ✓）。
    pub method: String,
}

/// 分片上传会话 ✓（O10 ✓）。
#[derive(Debug, Clone, Default)]
pub struct MultipartUpload {
    /// 桶名 ✓。
    pub bucket: String,
    /// 对象名 ✓。
    pub key: String,
    /// 上传 ID ✓（O10 ✓）。
    pub upload_id: String,
}

/// 对象存储抽象接口 ✓（O01 ✓）。
///
/// 每个实现都要有 provider ✓ —— 但**行为差异必须被抹平** ✓（O01 ✓）。
pub trait Provider {
    /// 写对象 ✓ —— **默认覆盖** ✓（O12 ✓）。
    fn put(&self, obj: &ObjectInfo) -> Result<OssFile, error::OssError>;
    /// 读对象 ✓ —— 不存在 → `NotFound` ✓。
    fn get(&self, bucket: &str, key: &str) -> Result<Vec<u8>, error::OssError>;
    /// 删对象 ✓ —— **幂等** ✓（O17 ✓）。
    fn delete(&self, bucket: &str, key: &str) -> Result<(), error::OssError>;
    /// 判存在 ✓。
    fn exists(&self, bucket: &str, key: &str) -> Result<bool, error::OssError>;
    /// 取元信息 ✓ —— 不存在 → `NotFound` ✓。
    fn stat(&self, bucket: &str, key: &str) -> Result<OssFile, error::OssError>;
    /// 列对象 ✓ —— 分页 ✓（O11 ✓）。
    fn list(
        &self,
        bucket: &str,
        prefix: &str,
        marker: &str,
        max_keys: i32,
    ) -> Result<ObjectListing, error::OssError>;
    /// 拷贝对象 ✓ —— 目标存在则覆盖 ✓（O18 ✓）。
    fn copy(
        &self,
        src_bucket: &str,
        src_key: &str,
        dst_bucket: &str,
        dst_key: &str,
    ) -> Result<(), error::OssError>;
    /// 生成预签名 URL ✓（O09 ✓）。
    fn presign(&self, req: &PresignRequest) -> Result<String, error::OssError>;
    /// 发起分片上传 ✓（O10 ✓）。
    fn multipart_init(&self, bucket: &str, key: &str) -> Result<MultipartUpload, error::OssError>;
    /// 上传一个分片 ✓（O10 ✓）。
    fn upload_part(
        &self,
        upload: &MultipartUpload,
        part_number: u32,
        data: &[u8],
    ) -> Result<String, error::OssError>;
    /// 完成分片上传 ✓ —— 分片号必须**连续** ✓（O10 ✓）。
    fn complete(
        &self,
        upload: &MultipartUpload,
        parts: &[PartETag],
    ) -> Result<OssFile, error::OssError>;
    /// 放弃分片上传 ✓ —— 之后 upload id 失效 ✓（O10 ✓）。
    fn abort(&self, upload: &MultipartUpload) -> Result<(), error::OssError>;
}

/// 默认每页条数 ✓（O11 ✓）。
pub const DEFAULT_MAX_KEYS: i32 = 100;
/// 每页条数上限 ✓（O11 ✓）。
pub const MAX_MAX_KEYS: i32 = 1000;
/// 分片号上限 ✓（O10 ✓）。
pub const MAX_PART_NUMBER: u32 = 10000;
/// 预签名最长有效期（秒 ✓）✓（O09 ✓）。
pub const MAX_PRESIGN_EXPIRES: i64 = 7 * 24 * 3600;
/// 对象 key 的最大长度（字节 ✓）✓（O05 ✓）。
pub const MAX_KEY_LENGTH: usize = 1024;
/// 未知内容类型的兜底 ✓（O19 ✓）。
pub const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";

/// 归一化每页条数 ✓（O11 ✓）。
///
/// ≤ 0 取默认 100 ✓ 超过 1000 截断 ✓。
pub fn normalize_max_keys(max_keys: i32) -> i32 {
    if max_keys <= 0 {
        return DEFAULT_MAX_KEYS;
    }
    if max_keys > MAX_MAX_KEYS {
        return MAX_MAX_KEYS;
    }
    max_keys
}

/// 校验分片列表 ✓（O10 ✓）。
///
/// 分片号必须从 1 开始且**连续** ✓ —— 不满足 → InvalidArgument ✓。
pub fn validate_parts(parts: &[PartETag]) -> Result<(), error::OssError> {
    if parts.is_empty() {
        return Err(error::OssError::invalid_argument("分片列表为空"));
    }
    if parts.len() as u32 > MAX_PART_NUMBER {
        return Err(error::OssError::invalid_argument("分片数超过上限"));
    }
    for (index, part) in parts.iter().enumerate() {
        if part.part_number as usize != index + 1 {
            return Err(error::OssError::invalid_argument("分片号必须从 1 开始且连续"));
        }
    }
    Ok(())
}

/// 按分片号**升序**排序 ✓（O10 ✓）。
pub fn sort_parts(parts: &[PartETag]) -> Vec<PartETag> {
    let mut out = parts.to_vec();
    out.sort_by_key(|part| part.part_number);
    out
}

/// 对手机号**脱敏** ✓（中间四位打码 ✓）。
pub fn mask_phone(phone: &str) -> String {
    let chars: Vec<char> = phone.chars().collect();
    if chars.len() < 7 {
        return phone.to_string();
    }
    let head: String = chars[..3].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}****{tail}")
}

/// 展示用的错误文本 ✓。
impl fmt::Display for error::OssError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.vendor_code.is_empty() {
            write!(formatter, "oss: {}: {}", self.code, self.message)
        } else {
            write!(
                formatter,
                "oss: {}: {} (vendor={})",
                self.code, self.message, self.vendor_code
            )
        }
    }
}
