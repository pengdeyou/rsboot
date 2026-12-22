# rsboot-oss

> rsboot 的**对象存储统一抽象** ✓ —— 命名规则 · 错误映射 · 分片模型 ✓
> （对齐家族规范 `gboot-core/docs/OSS-BEHAVIOR.md` 的 **O01~O20** ✓）

**核心零依赖** ✓ —— 抽象接口 ✓ + 模型 ✓ + 命名规则 ✓ + 错误映射 ✓ + 内存 provider ✓
厂商 provider 用**官方 SDK** ✓（允许三方依赖 ✓）但**必须走统一映射** ✓。

## 用法

```rust
use rsboot_oss::memory::MemoryProvider;
use rsboot_oss::rule::{DefaultKeyRule, KeyRule};
use rsboot_oss::{ObjectInfo, Provider};

let provider = MemoryProvider::new();
let rule = DefaultKeyRule::new(false);

let key = rule.file_name("report.txt", 1797897600);
let file = provider.put(&ObjectInfo {
    bucket: "my-bucket-1".to_string(),
    key,
    ..Default::default()
})?;
```

## 规范与语料

规范见 `gboot-core/docs/OSS-BEHAVIOR.md` ✓（O01~O20 ✓）
语料 `testdata/oss_corpus/oss_corpus.json` ✓ —— 85 条用例 ✓
与 Go / PHP / Python / Java **共用同一份** ✓

```bash
cargo test -p rsboot-oss
```
