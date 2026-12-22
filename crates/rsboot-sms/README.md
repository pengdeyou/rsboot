# rsboot-sms

> rsboot 的**短信统一抽象** ✓ —— 验证码语义 · 状态映射 · 校验 ✓
> （对齐家族规范 `gboot-core/docs/SMS-BEHAVIOR.md` 的 **S01~S20** ✓）

**核心零依赖** ✓ —— 抽象接口 ✓ + 模型 ✓ + 校验 ✓ + 状态映射 ✓ + 内存 provider ✓
厂商 provider 用**官方 SDK** ✓（允许三方依赖 ✓）但**必须走统一映射** ✓。

## 用法

```rust
use rsboot_sms::memory::MemoryProvider;
use rsboot_sms::Provider;

let provider = MemoryProvider::new();
let info = provider.send_code("13800138000", "login", 0, 0)?;
let result = provider.verify_code("13800138000", "login", &info.code);
```

## 规范与语料

规范见 `gboot-core/docs/SMS-BEHAVIOR.md` ✓（S01~S20 ✓）
语料 `testdata/sms_corpus/sms_corpus.json` ✓ —— 55 条用例 ✓
与 Go / PHP / Python / Java **共用同一份** ✓

```bash
cargo test -p rsboot-sms
```
