# ADR-009：sherpa-onnx 采用离线 vendored sys + 共享库链接

- 状态：Accepted
- 日期：2026-11-01
- 决策者：ARCH、VOICE、QA
- 关联冻结面：F-02（全离线）、F-05（模型不入 Git）、F-08（性能预算）
- 关联任务卡：W-007、W-008、W-018

## 背景

项目红线原文要求“`sherpa-onnx` 通过 Cargo 静态库接入，放在 feature `sherpa` 后面”。
在目标机上实测发现该路径不可行：

1. crates.io 的 `sherpa-onnx-sys` 在 **build.rs 里下载** 预编译归档（`ureq` + `zip` +
   `bzip2`），构建阶段访问 GitHub Releases；本机 HuggingFace/GitHub 受限，且 F-02 要求
   构建与运行都可离线复现。
2. 从源码构建 sherpa-onnx 需要 CMake 拉取并编译 onnxruntime，首次构建超过 30 分钟，
   且同样依赖网络；本机无 sudo、无 pkg-config，缺少系统开发包。
3. 本机已有 `sherpa_onnx` Python wheel（1.13.8），自带
   `libsherpa-onnx-c-api.so` 与 `libonnxruntime.so`，ABI 与 crates.io wrapper 2.0.1
   实测兼容：同一 WAV 的流式/SenseVoice 输出与 Python 参考实现逐字一致。

## 决策

- 在仓库内 vendored 一份 `sherpa-onnx-sys`（`vendor/sherpa-onnx-sys/`，Apache-2.0），
  通过根 `Cargo.toml` 的 `[patch.crates-io]` 覆盖上游 crate。
- vendored build.rs **不做任何网络或解压 I/O**，只负责发出链接指令。它按以下顺序解析
  原生库目录：
  1. `SHERPA_ONNX_LIB_DIR`；
  2. `WRONE_NATIVE_LIB_DIR`（打包脚本设置）；
  3. `$HOME/.local/lib/python3*/site-packages/sherpa_onnx/lib`（本机开发回退）。
- 默认走 **shared** 链接：`-lsherpa-onnx-c-api -lonnxruntime`，并为测试/二进制写入
  rpath；目录缺失是硬错误，绝不静默关闭 ASR（F-02）。
- `sherpa` feature 仍保持默认关闭：默认 `cargo build/test` 不链接任何原生库，mock
  门禁可在无模型机器上运行。
- 版本以 ABI 为准：wrapper `sherpa-onnx = 2.0.1` 对应原生 C API 1.13.8；升级任一侧
  必须重跑 W-007/W-008 的真实模型证据。

## 备选方案与放弃原因

| 方案 | 放弃原因 |
|---|---|
| 上游 `sherpa-onnx-sys` 静态归档 | build.rs 联网下载，违反离线与可复现要求 |
| 源码构建静态库 | 需 CMake 联网拉 onnxruntime；本机无开发头文件，构建时间不可接受 |
| 直接 `dlopen` 手写 FFI | 需要维护完整 C API 绑定，风险高于复用 wrapper |
| 绑定系统包管理器安装的 sherpa | 无 sudo、系统无该包，且版本不可控 |

## 后果

- 运行时依赖 `libsherpa-onnx-c-api.so` 与 `libonnxruntime.so`；打包（W-018）必须把
  这两个库随产品分发，或在安装时校验用户环境并给出明确指引。
- `cargo` 构建需要 `SHERPA_ONNX_LIB_DIR`（或 `WRONE_NATIVE_LIB_DIR`）；CI 的
  `sherpa` 作业必须显式设置，缺失时构建失败并打印可操作提示。
- `wrone-asr/build.rs` 与 `wrone-cli/build.rs` 为测试/二进制补 rpath，避免依赖
  `LD_LIBRARY_PATH`。`scripts/package-deb.sh` 设置 `WRONE_PACKAGE_BUILD=1`，发布包
  只嵌入 `$ORIGIN/../lib/wrone`，不泄漏构建机绝对路径；普通开发构建行为不变。
- 该决策把“静态库”红线改为“feature 门控的共享库链接”。冻结面 F-01..F-13 未变更；
  若后续要恢复静态链接，需新增 ADR 并重新评估离线构建成本。
- 证据：`framework/evidence/W-007/`、`W-008/`；同 WAV 的 Python/Rust 输出对比记录在
  W-007 README。
