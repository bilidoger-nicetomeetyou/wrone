# W-012 Kokoro 低延迟 TTS 证据

- 结论：PASS
- 日期：2026-11-03
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-012` → `framework/evidence/W-012/verify.sh`
- 决策记录：`framework/docs/adr/ADR-011-sherpa-tts-abi-vendor.md`

## 实现范围

| 能力 | 实现 |
|---|---|
| Kokoro 适配器 | `SherpaKokoroTts`（feature `sherpa`），fp32 `model.onnx`，24 kHz 单声道 |
| 模型发现 | `KokoroModelPaths::from_model_dir`：`model.onnx` / `model.int8.onnx`、`voices.bin`、`tokens.txt`、`espeak-ng-data`、lexicon |
| 缺失模型 | `WroneError::ModelMissing`，CLI 退出码 1；不调用系统 TTS（F-02） |
| 句段切分 | `segment_text`：首段 4 个中文字符预算；后续段 28 字符；中英标点/空白/引号；不切 ASCII 单词 |
| 语音 | `tts.voice`：数字 speaker id、`zh`/`default`/`auto` → 18，`en` → 0；103 speakers |
| 语速 | `tts.speed` 0.5–2.0，透传 Kokoro `GenerationConfig.speed` |
| 缓存 | `TtsCache` 内容寻址，key = text + voice + speed；命中不加载模型 |
| 预热 | `SherpaKokoroTts::warmup()`；CLI 报告 `warmup`，不计入首包 |
| 播放停止 | `PwPlaySink::stop()` 执行 `kill + wait`；core 在听写开始时调用 `stop_speaking` |
| CLI | `wrone speak --model-dir --voice --speed --output --no-cache` |

## 断言核对

1. **缺失模型显式失败**：`wrone speak --model-dir <missing>` 输出
   `model is missing: … (expected model.onnx or model.int8.onnx)`，退出码 1，
   不生成 WAV。
2. **固定文本产生非空 24 kHz 音频**：12 个真实 WAV（4 类文本 × 3 轮）全部为
   `channels=1, bits=16, rate=24000`，帧数 > 0；`pw-play --volume 0` 可解码播放。
3. **切分单测**：17 项默认测试覆盖中英混排、无标点、超长句、英文单词、
   引号归属、硬切后英文逗号保留。
4. **缓存**：同一文本第二次运行打印 `cache: hit`，不加载模型、不打印合成耗时；
   `--voice 0` 与 `--speed 1.2` 各自打印 `cache: miss`；本次门禁生成 3 个缓存文件。
5. **真实 Kokoro 性能**（模型加载后先 warmup，再测首包）：

   | 文本 | 首包 3 轮 (ms) | p95 | 总合成 3 轮 (ms) | 峰值 RSS (KB) | WAV 时长 (ms) |
   |---|---|---|---|---|---|
   | `你好，世界。` | 490 / 496 / 500 | 500 | 985 / 979 / 1003 | 522,392–522,608 | 2081–2084 |
   | 长中文 28 字 | 541 / 627 / 661 | 658 | 2803 / 2529 / 2650 | 572,880–573,196 | 6669–6678 |
   | 中英混合 21 字 | 586 / 603 / 620 | 618 | 2001 / 2095 / 2149 | 540,748–540,996 | 4985–5001 |
   | 英文 62 字符 | 404 / 405 / 427 | 425 | 2552 / 2510 / 2597 | 540,312–540,456 | 6455–6460 |

   12 次首包全部 <800 ms（min 404 / max 661 / p95 642）。模型加载
   1.19–1.28 s，warmup 465–526 ms，均单独报告、不计入首包。
6. **测试/门禁**：`cargo test -p wrone-tts` → 17 passed；
   `--features sherpa` → 21 passed；两种组合的 clippy `-D warnings` 与
   `wrone-cli --features sherpa` clippy 均通过。
7. **播放停止**：`cargo run -p wrone-audio --example playback_stop` 在真实
   `pw-play` 子进程上测得 `playback_stop_ms: 0`（预算 <200 ms）。
8. **模型指纹**：`framework/models.toml` 的
   `tts-kokoro-multi-lang-v1-1-fp32` 与本地文件逐项匹配：

   ```text
   model.onnx           acc4adc175b9d9986106cd20060329673ad5a2e12ef3c557d2d3745b694f8b38
   voices.bin           e64a5a581d8c2a350d848f51c3121657cd83aa07ed6109172177345874a7244c
   tokens.txt           931ab2df2400cd65d580a22402024c2347ced8ae9ea300e545144b1aacc48e14
   lexicon-us-en.txt    7daaab53a181be9885b853a8582bf1838186317e5dadacbcef9c426d6fa0da14
   lexicon-zh.txt       11111d8cd695fba2ace1367a1d0a708b586e6ef5c1f9be91da5d7eef129b651c
   ```

   许可证：Apache-2.0（模型目录 `LICENSE` 与 `framework/models.toml` 一致）。

## 设计说明

### 为什么首段是 4 个中文字符

Kokoro 每次 `generate` 有固定开销，且首包时间随音频时长增长。实测（warmup 后）：

| 文本 | 字符数 | 生成耗时 |
|---|---|---|
| `这是` | 2 | 0.41–0.47 s |
| `这是一个` | 4 | 0.57–0.64 s |
| `这是一个比` | 5 | 0.63–0.65 s |
| `这是一个比较` | 6 | 0.70–0.71 s |
| `这是一个比较长` | 7 | 0.78–0.88 s |

6 字符预算在系统负载高时曾把首包推到 902 ms。4 字符预算给 800 ms 留出约
140 ms 余量；标点更早出现时仍优先在标点处切分。英文单词不会被硬切，因此
`Hello,` 这类首段允许超过 4 字符，并保留尾随逗号。

### 为什么引入 warmup

首次 `generate` 会触发 onnxruntime 内存池与线程池的惰性初始化，实测多出
200–300 ms。CLI 在加载模型后先合成一次固定 `你好`，单独打印 `warmup`，
再开始首包计时；W-015 装配 daemon 时必须在开放热键前调用
`SherpaKokoroTts::warmup()`。该策略与 ADR-010 的 LLM warmup 一致。

### 缓存与模型加载解耦

缓存 key 包含完整文本、voice、speed。CLI 在创建引擎前先查缓存，命中时直接
写 WAV，不加载 325 MB 模型（本次命中峰值 RSS 16.8 MB，未命中约 522 MB）。
缓存 WAV 为 16-bit PCM，读回值与原始 f32 的误差 ≤ 1/32768，单测按该容差比较。

### sherpa-onnx ABI

本机 Python wheel 为 1.13.8，crates.io wrapper 为 2.0.1；后者
`OfflineTtsKittenModelConfig` 多一个 `lexicon` 字段，导致聚合配置整体错位并在
`strlen` 崩溃。仓库按 ADR-009 的离线策略同时 vendored 高层 wrapper 与 sys，
删除该字段；详见 `framework/docs/adr/ADR-011-sherpa-tts-abi-vendor.md`。

## 已知限制

- 首包证据在 warmup 后测量；冷启动第一句话仍会多付约 0.5 s，daemon 必须预热。
- 句段之间会插入短暂静音，`你好，世界。` 被切成 2 段后 WAV 时长从单段
  1.52 s 变为 2.08 s；这是低首包延迟的权衡。
- 缓存量化到 i16，极安静段落的 LSB 有 1/32768 误差。
- 峰值 RSS 约 573 MB（长中文）；与 W-013 HQ TTS 同时常驻仍需预检/错峰。
- 播放停止探针只验证 `PwPlaySink` 的 `kill + wait`；完整“听写开始自动停止”
  链路在 W-015 daemon 集成时复测。
- 本卡不包含 Qwen3-TTS HQ 档（W-013）。
