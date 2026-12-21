# rsboot-grpc

> rsboot 的 **gRPC 线格式实现** ✓ —— 帧编解码 · protobuf wire 编码 ·
> 状态码与 trailer ✓（对齐家族 `GRPC-BEHAVIOR.md` 规范 **G01~G20** ✓）。

**零运行时依赖** ✓ —— 不引 tonic ✓ 自己按官方线格式实现 ✓
与 rsboot 全家风格一致 ✓。

## 用法

```rust
use rsboot_grpc::{decode_frame, encode_frame, Field, FieldType, MessageSpec};

// 帧编解码（G01~G03 ✓）
let frame = encode_frame(b"\x08\x01");
let message = decode_frame(&frame)?;

// protobuf 编码（G11~G18 ✓）
let spec = MessageSpec::new(vec![
    Field::new("id", 1, FieldType::Int64),
    Field::new("name", 2, FieldType::String),
]);
let data = rsboot_grpc::encode(&spec, &values)?;
```

## 规范

完整规范见 `gboot-grpc/docs/GRPC-BEHAVIOR.md` ✓（G01~G20 ✓）。

## 语料对照

`testdata/grpc_corpus/grpc_corpus.json` ✓ —— 35 条用例 ✓ 覆盖 G01~G20 ✓
与 Go / Java / PHP / Python **共用同一份** ✓ —— 编码字节必须完全一致 ✓。

```bash
cargo test -p rsboot-grpc
```
