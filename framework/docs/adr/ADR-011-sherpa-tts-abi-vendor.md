# ADR-011：sherpa-onnx TTS wrapper 按本机 1.13.8 ABI vendoring

- 状态：Accepted
- 日期：2026-11-02
- 决策者：ARCH、TTS、QA
- 关联冻结面：F-02（全离线）、F-05（模型不入 Git）、F-08（性能预算）
- 关联任务卡：W-012、W-013、W-018
- 关联记录：ADR-009（sherpa-onnx 离线 vendored sys + 共享库链接）

## 背景

W-012 在接入 Kokoro 时遇到进程级 `SIGSEGV`。崩溃发生在
`SherpaOnnxCreateOfflineTts` → `GetOfflineTtsConfig` 的 `strlen`，输入是非法指针。
根因不是模型文件，而是两套 sherpa-onnx ABI 的字段差异：

- 本机原生库来自 `sherpa_onnx` Python wheel **1.13.8**
  （`libsherpa-onnx-c-api.so`，头文件 `c-api.h`）。
- crates.io 的 Rust wrapper **2.0.1** 按更新的 C API 生成。

差异集中在 `SherpaOnnxOfflineTtsKittenModelConfig`：

```c
/* 原生 1.13.8 */
typedef struct {
  const char *model;
  const char *voices;
  const char *tokens;
  const char *data_dir;
  float length_scale;
} SherpaOnnxOfflineTtsKittenModelConfig;

/* Rust sys 2.0.1 曾多出一个字段 */
pub struct OfflineTtsKittenModelConfig {
    pub model: *const c_char,
    pub voices: *const c_char,
    pub tokens: *const c_char,
    pub data_dir: *const c_char,
    pub length_scale: c_float,
    pub lexicon: *const c_char,   // 1.13.8 没有
}
```

`OfflineTtsModelConfig` 按值内嵌 Kitten 配置，后面还有 ZipVoice、Pocket、
Supertonic 等结构。多出的 8 字节指针使后续字段整体错位：C 侧把 Kokoro 的
`lang` 或 ZipVoice 的 `tokens` 当成字符串指针解引用，最终在 `strlen` 崩溃。
崩溃与“模型是否量化”“线程数”“provider”无关；只要走 `OfflineTts` 聚合配置就会触发。

ADR-009 已经为离线构建 vendored 了 `sherpa-onnx-sys`，但只 patch 了 sys，
高层 `sherpa-onnx` 2.0.1 的 `OfflineTtsKittenModelConfig` 仍带 `lexicon`，
其 `to_sys` 也会写该字段。仅改 sys 会导致 Rust 侧结构体初始化缺字段，无法编译。

## 决策

- 在 `vendor/sherpa-onnx/` vendored 高层 wrapper（Apache-2.0），保留 2.0.1 的
  API 与实现，仅删除 `OfflineTtsKittenModelConfig.lexicon` 字段及其 `to_sys` 赋值。
- 同步在 `vendor/sherpa-onnx-sys/src/tts.rs` 删除 Kitten 的 `lexicon` 字段，
  使 `#[repr(C)]` 布局与原生 1.13.8 头文件一致。
- 根 `Cargo.toml` 的 `[patch.crates-io]` 同时覆盖
  `sherpa-onnx` 与 `sherpa-onnx-sys`；两者必须成对升级/回退。
- 不在运行时 `dlopen` 或手写 TTS FFI；继续复用上游 wrapper，降低维护面。
- `sherpa` feature 仍默认关闭；默认 `cargo build/test` 不链接原生库。

## 备选方案与放弃原因

| 方案 | 放弃原因 |
|---|---|
| 升级本机 Python wheel 到与 2.0.1 匹配的版本 | 目标机只有 1.13.8；升级需要联网下载，违反离线可复现；打包也尚未锁定新 wheel |
| 降级 Rust wrapper 到 1.13.x | 需要的 `generate_with_config`、Kokoro `lexicon`/`lang` 等 API 在旧 crate 中不完整；仍需 patch |
| 只改 sys，不改高层 wrapper | 高层 `to_sys` 仍会写 `lexicon`，编译失败 |
| 用 `mem::zeroed` + 手工偏移写 C 结构 | 绕过类型系统，后续字段变更会再次静默错位；不可维护 |
| 改走 Python 子进程做 TTS | 引入 Python 运行时与 IPC，违背“Rust 原生、低延迟”目标 |

## 后果

- 本机 `cargo` 构建的 TTS ABI 固定为 sherpa-onnx C API **1.13.8**；升级原生库到
  2.0.x 时必须删除两处 vendored patch，重跑 W-007/W-008/W-012 的真实模型证据，
  并新增 ADR 记录新的 ABI 基线。
- vendored 高层 crate 与上游 2.0.1 只差 Kitten 的一个字段；补丁面小、可审计。
  `cargo tree`/`Cargo.lock` 仍显示 2.0.1，实际源码来自 `vendor/`。
- 打包（W-018）必须同时携带 `libsherpa-onnx-c-api.so` 与 `libonnxruntime.so`；
  只带 Rust 二进制会加载失败。
- 该决策不改变 F-01..F-13；它只是 ADR-009 链接方案的 TTS 补充。
- 证据：`framework/evidence/W-012/` 记录修复前后的崩溃命令、真实 Kokoro WAV、
  首包计时与 RSS；`cargo test -p wrone-tts --features sherpa` 覆盖 20 项。
