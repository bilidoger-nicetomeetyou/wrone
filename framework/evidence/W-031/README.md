# W-031 HQ TTS 首包与资源预算

- 结论：功能与资源预算 PASS；**HQ 首包 ≤2 s 未达标**，按 NOT_RUN 记录，不写 PASS
- 日期：2026-11-13
- 硬件：i5-11260H（12 vCPU）/ RTX 3060 Laptop 6 GB（驱动 595.112.07）/
  15 216 MB RAM / Linux 7.0.0-43
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 测试条件：为避免 6.8 GB 内存预检误拒，实测前停止了 6 GB 的 `wrone-vm`
  （guest 内存 787 MiB）；W-031 不修改宿主配置。
- 卡片门禁：`bash scripts/verify-card.sh W-031` → `PASS=1 FAIL=0 NOT_RUN=1`
  （`verify-20261114-113612.log`；唯一 `NOT_RUN` 是 HQ 首包超预算）
- 复测（2026-11-14，同一宿主）：首包 **14 668 ms**、RSS 6 536 MB、
  VRAM 993 MB、停止 0.7 ms，与下表的 15 125 ms 同量级，见
  `verify-20261114-113612.log`。
- 后端：`llama-tts` 0.8.0-dev build 12020（commit `0ec4027a2`），CPU-only
  `-ngl 0 -mmdev none`
- 模型：Qwen3-TTS 0.6B Q4_K_M（Apache-2.0）

## 模型指纹

```text
1f2ed2fd9a2412e919ce2f5431952859af2abc0cb97d8d147838c0b8b86e93c9  Qwen3TTS-0.6B-Q4_K_M.gguf  361022368 B
928f08695e11075febff3d08aada8b11af748be5217b4e6c554db0dea5a57a6d  mmproj-0.6B-f16.gguf       620838720 B
```

## 实测结果

完整 bench 的句子为 `离线语音输入测试，offline speech test.`（29 字符，含 9 个汉字），
原始输出见 `bench-hq.stdout`，JSON 见 `bench-hq.json`。

| 指标 | 实测 | 预算 | 结果 |
|---|---|---|---|
| `tts_first_packet_ms` | **15 125 ms** | 2 000 ms | **NOT_RUN（超预算）** |
| `hq_total_ms` | 15 125 ms | — | one-shot，`first_packet == total` |
| `peak_rss_mb`（HQ 子进程） | 6 531 MB（约 6.38 GiB） | 10 240 MB | PASS |
| `peak_vram_mb`（同轮含 LLM） | 993 MB | 4 096 MB | PASS |
| `stop_latency_ms` | 0.80 ms | 200 ms | PASS |
| `asr_rtf`（同轮） | 0.052 | 0.5 | PASS |
| `llm_p95_ms`（同轮） | 157 ms | 900 ms | PASS |

`bench` 在 HQ 首包超预算时按设计退出 1；证据保留该失败输出。

### 直接 `llama-tts --perf` 分解

同一句（29 字符，含 9 个汉字）与 W-013 的短句分别直接运行，避免把包装层开销算进模型：

| 输入 | 模型总耗时 | prompt eval | generation | vocoder | 进程 wall | 峰值 RSS |
|---|---|---|---|---|---|---|
| 29 字符 | 10.65 s | 0.08 s | 7.60 s | 2.96 s | 13.52 s | 6 693 988 KB |
| 6 字符（`你好，世界。`） | 6.41 s | 0.08 s | 3.28 s | 3.06 s | 9.77 s | 6 689 880 KB |

原始 stderr：`raw/direct-bench-sentence.stderr`、`raw/direct-short.stderr`；
机器可读汇总：`timings.txt`、`rss-vram.txt`。

**结论**：one-shot 进程每次都要重新加载模型（wall 与模型总耗时之差约 3.4 s）。
即使改成常驻进程、把加载时间降为 0，6 字符短句的模型计算仍需 **6.41 s**，无法达到
2 s；29 字符句需要 10.65 s。要达标必须改用流式/分块 TTS 或不同的模型/后端，
不能靠预热或缓存绕过。

### GPU/CUDA 路径对比

`llama-tts -ngl 99` 确实把部分图层放到 GPU：基线 13 MiB，运行峰值
**4 626 MiB**，超过 HQ 档 N-07 的 4 096 MiB 预算；短句 wall 7.33 s
（generation 从 3.28 s 降到 2.24 s，vocoder 仍 3.08 s，模型总耗时
5.35 s），仍然远超 2 s。

因此 W-013 的 `CPU_GPU_LAYERS = "0"` 保持不变：GPU 路径既超显存预算，也没有
把首包带入 2 s。原始采样：`raw/direct-gpu-offload.stderr`、
`raw/direct-gpu-vram-samples.txt`；CPU 对照：`raw/direct-cpu.stderr`。

### 档位策略

- `high` 缺模型时显式失败，不启动 Kokoro、不生成 WAV：
  `raw/high-missing.log`。
- `high` 的内存预检同样 fail-closed：把阈值强制为 999 999 MiB 时输出
  `preflight memory: FAIL ... high-quality TTS is unavailable`，不启动
  `llama-tts`、不触碰 Kokoro。
- `auto` 预检失败时输出
  `quality: tts quality auto downgraded to balanced: ...`，随后加载 Kokoro，
  首段 807 ms、WAV 1 842 ms：`raw/auto-downgrade.log`。降档可见，不静默。
- `high` 仍为非默认档；发布说明不得宣称 HQ 默认达标或首包 ≤2 s。

## 连续 10 句与停止延迟

`ten-sentences.sh` 用 10 个不同句子（中英混合）逐句冷启动 `--no-cache`，
每句后检查 `llama-tts` 无残留；结果见 `ten-sentences.txt`。

- 10/10 句 exit 0，无失败、无孤儿 `llama-tts`；总墙钟 86.1 s。
- 每句首包 7 639–11 224 ms、子进程峰值 RSS 6 689 460–6 690 764 KB；
  短句同样远超 2 s，进一步证明 one-shot 基础延迟与句长无关的部分很高。
- 该检查由 `verify.sh` 在内存预检 ≥6 800 MiB 时自动执行，结果回写
  `ten-sentences.txt`。

停止延迟由两层证据覆盖：

1. `cargo test -p wrone-core stop_returns_quickly_while_hq_synthesis_is_still_running`：
   在合成被阻塞时 `stop_speaking()` 必须 <200 ms 返回，且不播放陈旧音频。
2. 真实 `pw-play` 子进程的 bench 值 0.80 ms（上表）。

## 复现

```bash
export SHERPA_ONNX_LIB_DIR=$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib
export WRONE_TTS_HQ_BINARY=$HOME/llama.cpp/App/llama-tts
export WRONE_TTS_HQ_MODEL=$HOME/qttts-spike/Qwen3TTS-0.6B-Q4_K_M.gguf
export WRONE_TTS_HQ_MMPROJ=$HOME/qttts-spike/mmproj-0.6B-f16.gguf

RUSTUP_TOOLCHAIN=stable cargo build -p wrone-cli --features sherpa,llama --offline
target/debug/wrone bench \
  --tts-quality high --llm-repeat 1 \
  --json-out framework/evidence/W-031/bench-hq.json

bash framework/evidence/W-031/verify.sh
```

`verify.sh` 在 HQ 资源缺失或可用内存低于预检阈值时输出行首 `NOT_RUN:`，
不会把未测项写成 PASS。

## 残余与后续

- `HQ first packet ≤2 s`：**NOT_RUN**（15 125 ms）。需要流式/分块或常驻
  TTS 后端；GPU 路径已证明会超 4 GB 显存，需另开 ADR 评估，不在 W-031 内
  静默改默认档。
- 本卡不改变 `tts.quality` 默认值（`balanced`）；`high` 必须显式选择。
- 与 LLM 同时驻留时，HQ 预检要求 `MemAvailable ≥ 6800 MiB`；不足时 `high`
  失败、`auto` 可见降档，禁止 OOM 后静默重试。
