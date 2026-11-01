# W-007 流式 zipformer ASR 证据

- 结论：PASS
- 日期：2026-11-01
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-007` → `framework/evidence/W-007/verify.sh`
- 原生库：`SHERPA_ONNX_LIB_DIR=$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib`（1.13.8）

## 断言核对

1. **默认构建不链接 sherpa**：`cargo tree -p wrone-asr` 不含 `sherpa-onnx`；
   `cargo test -p wrone-asr` 在无原生库的机器上通过。只有 `--features sherpa` 才启用
   `sherpa-onnx` wrapper，`vendor/sherpa-onnx-sys/build.rs` 只做链接、不下载（见 ADR-009）。
2. **缺失模型显式失败**：`StreamingModelPaths::from_dir` / `require_files` 返回
   `WroneError::ModelMissing`；单测 `missing_directory_is_reported` 覆盖，不 panic、不回退其他引擎。
3. **固定夹具产生 partial 与 final**：`tests/sherpa_real.rs` 以 100 ms 块喂入
   `test_wavs/0.wav`，收集到 16 个变化后的 partial；`finish()` 返回 final 且
   `is_final = true`。夹具断言包含 `monday` 与 `星期三`。
4. **真实模型 + SHA-256 前 12 位**：见下方“模型与哈希”。
5. **两套测试结果**：
   - 默认：`cargo test -p wrone-asr` → 4 passed；
   - `--features sherpa`：lib 4 + `sherpa_real` 2 passed。
6. **RTF 与峰值 RSS**：10.05 s 音频，流式解码 525 ms，RTF 0.052；含 SenseVoice 二次
   识别的进程峰值 RSS 655640 KiB（约 640 MiB）。

## 关键输出

```text
streaming: text="昨天是 MONDAY TODAY IS LIBR THE DAY AFTER TOMORROW是星期三" \
           partials=16 load_ms=1309 decode_ms=553 rtf=0.055
streaming: "昨天是 MONDAY TODAY IS LIBR THE DAY AFTER TOMORROW是星期三" \
           (audio 10053 ms, partials 16, decode 525 ms, rtf 0.052)
peak_rss_kb: 655640
W-007 PASS
```

## 模型与哈希（SHA-256 前 12 位）

| 文件 | SHA-256 前 12 位 | 大小 |
|---|---|---|
| `encoder-epoch-99-avg-1.int8.onnx` | `8fa764187a26` | 181,895,032 |
| `decoder-epoch-99-avg-1.int8.onnx` | `1a70c593d71e` | 13,091,040 |
| `joiner-epoch-99-avg-1.int8.onnx` | `1ed689c5ed19` | 3,228,404 |
| `tokens.txt` | `a8e0e4ec5381` | 56,317 |

- 目录：`/home/user/AndroidStudioProjects/naoacrtoc/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20/`
- 来源：ModelScope `pkufool/sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20`
- 许可证：Apache-2.0；模型不入 Git，仅通过导入引用（F-05）。
- 完整哈希与大小见 `framework/models.toml`。

## 已知限制

- encoder 12 层 zipformer 在 CPU 上首包延迟约 1.2 s 模型加载；加载只发生一次，
  daemon 常驻后可忽略。partial 间隔由 `num_threads=2` 与 100 ms 块决定。
- 流式文本保留英文大写与缺少标点，属模型行为；由 W-008 的 SenseVoice 二次识别补标点与 ITN。
- 真机麦克风链路（`PwRecordSource` → `SherpaStreamingAsr`）在 W-015 装配 daemon 时联调；
  本卡的证据使用固定 WAV，避免把随机环境噪声写进回归基线。
