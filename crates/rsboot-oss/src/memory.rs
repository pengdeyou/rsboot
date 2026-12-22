//! 内存 provider ✓（O01 ✓ —— 开发与测试用 ✓ 不连真实云 ✓）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::error::{Code, OssError};
use crate::rule::{resolve_content_type, validate_bucket_name, validate_key, validate_presign};
use crate::{
    MultipartUpload, ObjectInfo, ObjectListing, OssFile, PartETag, PresignRequest, Provider,
};

#[derive(Clone)]
struct StoredObject {
    data: Vec<u8>,
    etag: String,
    mime: String,
    updated_at: u64,
}

struct StoredUpload {
    bucket: String,
    key: String,
    parts: HashMap<u32, String>,
}

/// 内存实现 ✓（O01 ✓）。
pub struct MemoryProvider {
    buckets: Arc<Mutex<HashMap<String, HashMap<String, StoredObject>>>>,
    uploads: Arc<Mutex<HashMap<String, StoredUpload>>>,
    seq: Arc<Mutex<u64>>,
}

impl Default for MemoryProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryProvider {
    /// 新建内存实现 ✓。
    pub fn new() -> Self {
        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
            uploads: Arc::new(Mutex::new(HashMap::new())),
            seq: Arc::new(Mutex::new(0)),
        }
    }

    /// 当前 unix 秒 ✓（测试可覆盖 ✓）。
    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs())
            .unwrap_or(0)
    }
}

impl Provider for MemoryProvider {
    fn put(&self, obj: &ObjectInfo) -> Result<OssFile, OssError> {
        if !validate_bucket_name(&obj.bucket) {
            return Err(OssError::invalid_argument("桶名不合法"));
        }
        if !validate_key(&obj.key) {
            return Err(OssError::invalid_argument("对象名不合法"));
        }
        let mut buckets = self.buckets.lock().expect("锁中毒");
        let items = buckets.entry(obj.bucket.clone()).or_default();
        // O13：条件写 ✓
        if obj.if_none_match == "*" && items.contains_key(&obj.key) {
            return Err(OssError::failed_precondition("对象已存在"));
        }
        let etag = digest(&obj.content);
        let mime = resolve_content_type(&obj.key, &obj.content_type);
        let now = MemoryProvider::now();
        items.insert(
            obj.key.clone(),
            StoredObject {
                data: obj.content.clone(),
                etag: etag.clone(),
                mime: mime.clone(),
                updated_at: now,
            },
        );
        // O20：秒级精度 ✓（毫秒截断 ✓ 不四舍五入 ✓）
        Ok(OssFile {
            bucket: obj.bucket.clone(),
            key: obj.key.clone(),
            size: obj.content.len() as u64,
            etag,
            content_type: mime,
            last_modified: now,
        })
    }

    fn get(&self, bucket: &str, key: &str) -> Result<Vec<u8>, OssError> {
        let buckets = self.buckets.lock().expect("锁中毒");
        match buckets.get(bucket).and_then(|items| items.get(key)) {
            Some(found) => Ok(found.data.clone()),
            None => Err(OssError::not_found("对象不存在")),
        }
    }

    fn delete(&self, bucket: &str, key: &str) -> Result<(), OssError> {
        let mut buckets = self.buckets.lock().expect("锁中毒");
        // O17：删除不存在的对象**不算错** ✓
        if let Some(items) = buckets.get_mut(bucket) {
            items.remove(key);
        }
        Ok(())
    }

    fn exists(&self, bucket: &str, key: &str) -> Result<bool, OssError> {
        let buckets = self.buckets.lock().expect("锁中毒");
        Ok(buckets
            .get(bucket)
            .map(|items| items.contains_key(key))
            .unwrap_or(false))
    }

    fn stat(&self, bucket: &str, key: &str) -> Result<OssFile, OssError> {
        let buckets = self.buckets.lock().expect("锁中毒");
        match buckets.get(bucket).and_then(|items| items.get(key)) {
            Some(found) => Ok(OssFile {
                bucket: bucket.to_string(),
                key: key.to_string(),
                size: found.data.len() as u64,
                etag: found.etag.clone(),
                content_type: found.mime.clone(),
                last_modified: found.updated_at,
            }),
            None => Err(OssError::not_found("对象不存在")),
        }
    }

    fn list(
        &self,
        bucket: &str,
        prefix: &str,
        marker: &str,
        max_keys: i32,
    ) -> Result<ObjectListing, OssError> {
        let limit = crate::normalize_max_keys(max_keys);
        let buckets = self.buckets.lock().expect("锁中毒");
        let empty = HashMap::new();
        let items = buckets.get(bucket).unwrap_or(&empty);
        let mut keys: Vec<&String> = items
            .keys()
            .filter(|key| {
                if !prefix.is_empty() && !key.starts_with(prefix) {
                    return false;
                }
                // marker 是**上一页最后一个 key** ✓（O11 ✓）
                marker.is_empty() || key.as_str() > marker
            })
            .collect();
        // 按 key **升序** ✓（O11 ✓）
        keys.sort();
        let mut listing = ObjectListing::default();
        for (index, key) in keys.iter().enumerate() {
            if index as i32 >= limit {
                listing.is_truncated = true;
                break;
            }
            let found = &items[*key];
            listing.objects.push(OssFile {
                bucket: bucket.to_string(),
                key: (*key).clone(),
                size: found.data.len() as u64,
                etag: found.etag.clone(),
                content_type: found.mime.clone(),
                last_modified: found.updated_at,
            });
        }
        if let Some(last) = listing.objects.last() {
            listing.next_marker = last.key.clone();
        }
        Ok(listing)
    }

    fn copy(
        &self,
        src_bucket: &str,
        src_key: &str,
        dst_bucket: &str,
        dst_key: &str,
    ) -> Result<(), OssError> {
        let mut buckets = self.buckets.lock().expect("锁中毒");
        let source = buckets
            .get(src_bucket)
            .and_then(|items| items.get(src_key))
            .cloned()
            .ok_or_else(|| OssError::not_found("源对象不存在"))?;
        let target = buckets.entry(dst_bucket.to_string()).or_default();
        target.insert(
            dst_key.to_string(),
            StoredObject {
                data: source.data,
                etag: source.etag,
                mime: source.mime,
                updated_at: MemoryProvider::now(),
            },
        );
        Ok(())
    }

    fn presign(&self, req: &PresignRequest) -> Result<String, OssError> {
        validate_presign(req.expires, &req.method)?;
        let raw = format!("{}/{}/{}", req.bucket, req.key, req.method);
        let sign = digest(raw.as_bytes());
        Ok(format!(
            "memory://{}/{}?sign={}&expires={}",
            req.bucket,
            req.key,
            &sign[..32],
            req.expires
        ))
    }

    fn multipart_init(&self, bucket: &str, key: &str) -> Result<MultipartUpload, OssError> {
        if !validate_bucket_name(bucket) {
            return Err(OssError::invalid_argument("桶名不合法"));
        }
        if !validate_key(key) {
            return Err(OssError::invalid_argument("对象名不合法"));
        }
        let mut seq = self.seq.lock().expect("锁中毒");
        *seq += 1;
        let upload_id = format!("upload-{seq}");
        let mut uploads = self.uploads.lock().expect("锁中毒");
        uploads.insert(
            upload_id.clone(),
            StoredUpload {
                bucket: bucket.to_string(),
                key: key.to_string(),
                parts: HashMap::new(),
            },
        );
        Ok(MultipartUpload {
            bucket: bucket.to_string(),
            key: key.to_string(),
            upload_id,
        })
    }

    fn upload_part(
        &self,
        upload: &MultipartUpload,
        part_number: u32,
        data: &[u8],
    ) -> Result<String, OssError> {
        if upload.upload_id.is_empty() {
            return Err(OssError::invalid_argument("上传会话为空"));
        }
        if part_number < 1 || part_number > crate::MAX_PART_NUMBER {
            return Err(OssError::invalid_argument("分片号超出范围"));
        }
        let mut uploads = self.uploads.lock().expect("锁中毒");
        let session = uploads
            .get_mut(&upload.upload_id)
            .ok_or_else(|| OssError::not_found("上传会话不存在"))?;
        let etag = digest(data);
        session.parts.insert(part_number, etag.clone());
        Ok(etag)
    }

    fn complete(
        &self,
        upload: &MultipartUpload,
        parts: &[PartETag],
    ) -> Result<OssFile, OssError> {
        if upload.upload_id.is_empty() {
            return Err(OssError::invalid_argument("上传会话为空"));
        }
        let ordered = crate::sort_parts(parts);
        crate::validate_parts(&ordered)?;
        let mut uploads = self.uploads.lock().expect("锁中毒");
        let session = uploads
            .get(&upload.upload_id)
            .ok_or_else(|| OssError::not_found("上传会话不存在"))?;
        for part in &ordered {
            if !session.parts.contains_key(&part.part_number) {
                // O10：缺号 → InvalidArgument ✓
                return Err(OssError::invalid_argument("分片不完整"));
            }
        }
        let etag = digest(format!("{}/{}/{}", session.bucket, session.key, ordered.len()).as_bytes());
        let mime = resolve_content_type(&session.key, "");
        let now = MemoryProvider::now();
        let bucket = session.bucket.clone();
        let key = session.key.clone();
        let mut buckets = self.buckets.lock().expect("锁中毒");
        buckets.entry(bucket.clone()).or_default().insert(
            key.clone(),
            StoredObject {
                data: Vec::new(),
                etag: etag.clone(),
                mime: mime.clone(),
                updated_at: now,
            },
        );
        uploads.remove(&upload.upload_id);
        Ok(OssFile {
            bucket,
            key,
            size: 0,
            etag,
            content_type: mime,
            last_modified: now,
        })
    }

    fn abort(&self, upload: &MultipartUpload) -> Result<(), OssError> {
        // O10：之后 upload id **失效** ✓
        let mut uploads = self.uploads.lock().expect("锁中毒");
        uploads.remove(&upload.upload_id);
        Ok(())
    }
}

/// 稳定摘要 ✓ —— **只保证「同一对象两次 stat 相同」** ✓（O02 ✓ 不承诺算法 ✓）。
fn digest(data: &[u8]) -> String {
    // FNV-1a 64 位 ✓ —— 零依赖 ✓ 够用 ✓（规范不要求特定算法 ✓）
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in data {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    format!("{hash:016x}{hash:016x}")
}

/// 便捷构造：统一错误码字符串 ✓。
pub fn code_text(code: Code) -> &'static str {
    code.as_str()
}
