//! etcd v3 原生 gRPC 客户端（零依赖，不引 etcd-client crate）。
//!
//! 消息字段号严格对齐 etcd 官方 `rpc.proto`（与 gboot-cloud 的 etcd_proto.go 同源），
//! 走 `http2::Http2Client` + `grpc` 帧 + `protobuf` schema 编解码。
//! 实现 `Registry` 接口，与 `MemoryRegistry` 可混用。

use crate::grpc::GrpcError;
use crate::http2::Http2Client;
use crate::instance::Instance;
use crate::protobuf::{decode, encode, FieldSpec, MessageSpec, Wire};
use crate::registry::Registry;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// etcd v3 KV 服务的 gRPC 路径前缀。
const KV_PUT: &str = "/etcdserverpb.KV/Put";
const KV_RANGE: &str = "/etcdserverpb.KV/Range";
const KV_DELETE: &str = "/etcdserverpb.KV/DeleteRange";

// ---- 消息 schema（字段号对齐官方 rpc.proto）----

fn header_spec() -> MessageSpec {
    MessageSpec::new(vec![
        FieldSpec::new(1, "cluster_id", Wire::Varint),
        FieldSpec::new(2, "member_id", Wire::Varint),
        FieldSpec::new(3, "revision", Wire::Varint),
        FieldSpec::new(4, "raft_term", Wire::Varint),
    ])
}

fn kv_spec() -> MessageSpec {
    MessageSpec::new(vec![
        FieldSpec::new(1, "key", Wire::Len),
        FieldSpec::new(2, "value", Wire::Len),
        FieldSpec::new(3, "create_revision", Wire::Varint),
        FieldSpec::new(4, "mod_revision", Wire::Varint),
        FieldSpec::new(5, "version", Wire::Varint),
        FieldSpec::new(6, "lease", Wire::Varint),
    ])
}

fn put_request_spec() -> MessageSpec {
    MessageSpec::new(vec![
        FieldSpec::new(1, "key", Wire::Len),
        FieldSpec::new(2, "value", Wire::Len),
        FieldSpec::new(3, "lease", Wire::Varint),
        FieldSpec::new(4, "prev_kv", Wire::Varint),
    ])
}

fn range_request_spec() -> MessageSpec {
    MessageSpec::new(vec![
        FieldSpec::new(1, "key", Wire::Len),
        FieldSpec::new(2, "range_end", Wire::Len),
        FieldSpec::new(3, "limit", Wire::Varint),
        FieldSpec::new(9, "count_only", Wire::Varint),
    ])
}

fn range_response_spec() -> MessageSpec {
    MessageSpec::new(vec![
        FieldSpec::new(1, "header", Wire::Len).message(),
        FieldSpec::new(2, "kvs", Wire::Len).repeated().message(),
        FieldSpec::new(3, "more", Wire::Varint),
        FieldSpec::new(4, "count", Wire::Varint),
    ])
}

fn delete_request_spec() -> MessageSpec {
    MessageSpec::new(vec![
        FieldSpec::new(1, "key", Wire::Len),
        FieldSpec::new(2, "range_end", Wire::Len),
        FieldSpec::new(3, "prev_kv", Wire::Varint),
    ])
}

// ---- 一个可替换的 RPC 传输（便于测试 mock）----

/// etcd RPC 传输契约。
pub trait EtcdTransport: Send + Sync {
    fn invoke(&self, path: &str, payload: &[u8]) -> Result<Vec<u8>, GrpcError>;
}

/// 真实 h2c 传输。
pub struct H2cTransport {
    client: Http2Client,
}

impl H2cTransport {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            client: Http2Client::new(host, port),
        }
    }
    pub fn with_timeout(mut self, d: Duration) -> Self {
        self.client = self.client.with_timeout(d);
        self
    }
}

impl EtcdTransport for H2cTransport {
    fn invoke(&self, path: &str, payload: &[u8]) -> Result<Vec<u8>, GrpcError> {
        self.client.invoke(path, payload)
    }
}

// ---- 客户端 ----

/// etcd v3 原生 gRPC 客户端（KV 子集：Put / Range / Delete）。
pub struct EtcdClient {
    transport: Box<dyn EtcdTransport>,
    prefix: String,
}

impl EtcdClient {
    pub fn new(transport: impl EtcdTransport + 'static) -> Self {
        Self {
            transport: Box::new(transport),
            prefix: "/rsboot/registry/".into(),
        }
    }

    /// 直连真实 etcd（h2c）。
    pub fn connect(host: impl Into<String>, port: u16) -> Self {
        Self::new(H2cTransport::new(host, port))
    }

    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Put 一个键。
    pub fn put(&self, key: &str, value: &[u8]) -> Result<(), GrpcError> {
        let mut m = Map::new();
        m.insert("key".into(), json!(key));
        m.insert("value".into(), json!(String::from_utf8_lossy(value)));
        let payload = encode(&put_request_spec(), &m).expect("put 消息可编码");
        self.transport.invoke(KV_PUT, &payload)?;
        Ok(())
    }

    /// Range 查询（前缀扫描用 range_end = key + 0xFF 哨兵）。
    pub fn range(&self, prefix: &str) -> Result<Vec<(String, String)>, GrpcError> {
        let mut m = Map::new();
        m.insert("key".into(), json!(prefix));
        // etcd 前缀扫描：range_end = prefix 末尾加 1（这里用 \x00 哨兵即可覆盖常见服务名）
        m.insert("range_end".into(), json!(format!("{prefix}\u{10FFFF}")));
        let payload = encode(&range_request_spec(), &m).expect("range 消息可编码");
        let data = self.transport.invoke(KV_RANGE, &payload)?;
        let resp = decode(&range_response_spec(), &data).map_err(|e| {
            GrpcError::Frame(format!("range 响应解码失败: {e}"))
        })?;
        let mut out = Vec::new();
        if let Some(Value::Array(kvs)) = resp.get("kvs") {
            for kv in kvs {
                if let Value::Array(bytes) = kv {
                    // 嵌套 message 被解成字节数组 —— 用 kv schema 再解一次
                    let raw: Vec<u8> = bytes
                        .iter()
                        .filter_map(|b| b.as_u64().map(|n| n as u8))
                        .collect();
                    if let Ok(decoded) = decode(&kv_spec(), &raw) {
                        let key = decoded
                            .get("key")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let value = decoded
                            .get("value")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        out.push((key, value));
                    }
                }
            }
        }
        Ok(out)
    }

    /// Delete 一个键。
    pub fn delete(&self, key: &str) -> Result<(), GrpcError> {
        let mut m = Map::new();
        m.insert("key".into(), json!(key));
        let payload = encode(&delete_request_spec(), &m).expect("delete 消息可编码");
        self.transport.invoke(KV_DELETE, &payload)?;
        Ok(())
    }

    fn instance_key(&self, service: &str, id: &str) -> String {
        format!("{}{}/{}", self.prefix, service, id)
    }

    /// 把内存实例编码成 JSON 值存 etcd。
    pub fn register_instance(&self, instance: &Instance) -> Result<(), GrpcError> {
        let key = self.instance_key(&instance.service, &instance.id);
        let value = serde_json::to_vec(&serde_json::json!({
            "id": instance.id,
            "service": instance.service,
            "host": instance.host,
            "port": instance.port,
            "weight": instance.weight,
            "metadata": instance.metadata,
        }))
        .unwrap();
        self.put(&key, &value)
    }

    pub fn deregister_instance(&self, instance: &Instance) -> Result<(), GrpcError> {
        self.delete(&self.instance_key(&instance.service, &instance.id))
    }
}

/// etcd 注册中心：实现同一 `Registry` 接口。
pub struct EtcdRegistry {
    client: Arc<EtcdClient>,
}

impl EtcdRegistry {
    pub fn new(client: EtcdClient) -> Self {
        Self {
            client: Arc::new(client),
        }
    }
}

impl Registry for EtcdRegistry {
    fn register(&self, instance: Arc<Instance>) {
        let _ = self.client.register_instance(&instance);
    }
    fn deregister(&self, id: &str) {
        // 需要知道服务名 → 用 id 里的前缀解析（id = service:host:port）
        let service = id.split(':').next().unwrap_or("");
        let _ = self.client.delete(&self.client.instance_key(service, id));
    }
    fn instances(&self, service: &str) -> Vec<Arc<Instance>> {
        self.all_instances(service)
            .into_iter()
            .filter(|i| i.healthy())
            .collect()
    }
    fn all_instances(&self, service: &str) -> Vec<Arc<Instance>> {
        let prefix = format!("{}{}/", self.client.prefix, service);
        let mut out = Vec::new();
        if let Ok(kvs) = self.client.range(&prefix) {
            for (_key, value) in kvs {
                if let Ok(v) = serde_json::from_str::<Value>(&value) {
                    let host = v.get("host").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let port = v.get("port").and_then(|x| x.as_u64()).unwrap_or(0) as u16;
                    let weight = v.get("weight").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
                    let metadata: HashMap<String, String> = v
                        .get("metadata")
                        .and_then(|x| x.as_object())
                        .map(|m| {
                            m.iter()
                                .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    out.push(Instance::new(service, host, port, weight, metadata));
                }
            }
        }
        out
    }
    fn instance(&self, id: &str) -> Option<Arc<Instance>> {
        self.services()
            .iter()
            .flat_map(|s| self.all_instances(s))
            .find(|i| i.id == id)
    }
    fn services(&self) -> Vec<String> {
        let mut names = Vec::new();
        if let Ok(kvs) = self.client.range(&self.client.prefix) {
            for (key, _) in kvs {
                let rest = key.strip_prefix(&self.client.prefix).unwrap_or(&key);
                if let Some(service) = rest.split('/').next() {
                    if !service.is_empty() && !names.contains(&service.to_string()) {
                        names.push(service.to_string());
                    }
                }
            }
        }
        names.sort();
        names
    }
    fn health(&self, id: &str, healthy: bool) {
        if let Some(i) = self.instance(id) {
            i.set_healthy(healthy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 内存 mock：验证走的是真实 protobuf 消息 + gRPC 路径。
    struct MockEtcd {
        store: Mutex<HashMap<String, Vec<u8>>>,
        paths: Mutex<Vec<String>>,
    }

    impl EtcdTransport for MockEtcd {
        fn invoke(&self, path: &str, payload: &[u8]) -> Result<Vec<u8>, GrpcError> {
            self.paths.lock().unwrap().push(path.to_string());
            match path {
                KV_PUT => {
                    let req = decode(&put_request_spec(), payload).unwrap();
                    let key = req.get("key").and_then(|v| v.as_str()).unwrap().to_string();
                    let value = req.get("value").and_then(|v| v.as_str()).unwrap().to_string();
                    self.store.lock().unwrap().insert(key, value.into_bytes());
                    Ok(vec![]) // PutResponse（最小：空 also 合法跳过）
                }
                KV_DELETE => {
                    let req = decode(&delete_request_spec(), payload).unwrap();
                    let key = req.get("key").and_then(|v| v.as_str()).unwrap().to_string();
                    self.store.lock().unwrap().remove(&key);
                    Ok(vec![])
                }
                KV_RANGE => {
                    // 构造 RangeResponse：kvs[]（MessageSpec 自动处理变长 varint 长度）
                    let mut resp = Map::new();
                    let mut kvs_json = Vec::new();
                    let kvs = self.store.lock().unwrap();
                    for (key, value) in kvs.iter() {
                        let mut kv = Map::new();
                        kv.insert("key".into(), json!(key));
                        kv.insert("value".into(), json!(String::from_utf8_lossy(value)));
                        kvs_json.push(json!(
                            encode(&kv_spec(), &kv)
                                .unwrap()
                                .into_iter()
                                .map(|b| b as u64)
                                .collect::<Vec<u64>>()
                        ));
                    }
                    resp.insert("kvs".into(), Value::Array(kvs_json));
                    Ok(encode(&range_response_spec(), &resp).unwrap())
                }
                _ => Err(GrpcError::Frame(format!("未知路径 {path}"))),
            }
        }
    }

    #[test]
    fn etcd_put_range_delete_roundtrip() {
        let mock = MockEtcd {
            store: Mutex::new(HashMap::new()),
            paths: Mutex::new(Vec::new()),
        };
        let client = EtcdClient::new(mock);
        client.put("/k", b"hello").unwrap();
        let kvs = client.range("/k").unwrap();
        assert_eq!(kvs.len(), 1);
        assert_eq!(kvs[0].0, "/k");
        assert_eq!(kvs[0].1, "hello");
        client.delete("/k").unwrap();
        assert!(client.range("/k").unwrap().is_empty());
    }

    #[test]
    fn etcd_registry_register_and_discover() {
        let mock = MockEtcd {
            store: Mutex::new(HashMap::new()),
            paths: Mutex::new(Vec::new()),
        };
        let registry = EtcdRegistry::new(EtcdClient::new(mock));
        registry.register(Instance::of("user", "10.0.0.1", 8080));
        let instances = registry.instances("user");
        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].host, "10.0.0.1");
        assert_eq!(registry.services(), vec!["user"]);
    }

    #[test]
    fn etcd_frames_use_real_protobuf() {
        // PutRequest{key="a", value="b"} → tag1 len1 'a' tag2 len1 'b'
        let mut m = Map::new();
        m.insert("key".into(), json!("a"));
        m.insert("value".into(), json!("b"));
        let bytes = encode(&put_request_spec(), &m).unwrap();
        assert_eq!(bytes, vec![0x0a, 0x01, b'a', 0x12, 0x01, b'b']);
    }
}
