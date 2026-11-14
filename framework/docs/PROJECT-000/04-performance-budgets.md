# 性能预算与失败阈值（PROJECT-000）

> Owner：QA（W-019）。预算来源：`01-requirements.md` N-01..N-07、ADR-010、F-08。
> 任何 `not_run` 都不是 PASS；超预算必须让门禁失败（F-08/F-10）。

## 预算表

| id | 指标 | bench key | 预算 | 档位 / 条件 |
|---|---|---|---|---|
| N-01 | 流式 ASR 实时率 | `asr_rtf` | ≤ 0.5 | CPU，balanced |
| N-02 | 二次识别延迟 | `asr_second_pass_ms` | ≤ 800 ms | balanced；high ≤ 1200 ms（未单独测量） |
| N-03 | LLM 润色 p95 | `llm_p95_ms` | ≤ 900 ms | ADR-010 修订值（原 500 ms） |
| N-04 | Kokoro 首包 | `tts_first_packet_ms` | ≤ 800 ms | fast/balanced |
| N-04 | HQ 首包 | `tts_first_packet_ms` | ≤ 2 s | high；W-013/W-031 均未达标，见下文 |
| N-05 | 停止朗读 | `stop_latency_ms` | ≤ 200 ms | 真实 `pw-play` 子进程 |
| N-06 | 峰值 RSS | `peak_rss_mb` | < 3 072 MB | 轻量档；HQ 档 <10 GB |
| N-07 | 峰值显存 | `peak_vram_mb` | < 2 048 MB | 默认档；HQ 档 <4 096 MB |

`N-02` 的 high 档尚未单独测量；`N-06`/`N-07` 的 HQ 档已由 W-031 纳入
`bench --tts-quality high`，超预算仍必须让门禁失败或显式记 `NOT_RUN`。

HQ 档的预算切换按**实际选中的档位**生效：`auto` 预检通过并选中 HQ 时使用
10 240 MB / 4 096 MB，降级到 Kokoro 时回到 3 072 MB / 2 048 MB。HQ 首包
是 one-shot 总时长（`first_packet_source = one-shot-total`），不得当成
“首个可播放包”而写 PASS。

## 运行方式

```bash
# 默认构建：所有真实模型阶段记 not_run，只校验 JSON 契约与停止延迟/RSS。
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- bench --json-out bench.json

# 真实引擎：模型和 llama-server 路径按本机实际情况传入。
RUSTUP_TOOLCHAIN=stable cargo build -p wrone-cli --features sherpa,llama
target/debug/wrone bench \
  --wav "$ASR/test_wavs/0.wav" \
  --asr-model-dir "$ASR" \
  --asr-final-dir "$FINAL" \
  --llm-model "$LLM" \
  --tts-model-dir "$TTS" \
  --config /path/to/config.toml \
  --json-out bench.json \
  --require-all
```

`--config` 只需提供 `[llm] server_binary` 的绝对路径；`--llm-model` 会覆盖模型。
默认档完整基线由 `framework/evidence/W-019/verify.sh` 自动重跑。

## 退出码与判定

| 情况 | 退出码 | `overall.status` |
|---|---|---|
| 所有预算已测且达标 | 0 | `pass` |
| 有指标超预算 | 1 | `fail` |
| 有指标未测（未加 `--require-all`） | 0 | `incomplete` |
| 有指标未测（加 `--require-all`） | 1 | `incomplete` |

- 预算边界含等号：`actual == budget` 记 PASS。
- `not_run` 的 `actual`/`pass` 必须为 JSON `null`；把它写成 `true` 视为门禁缺陷。
- `budgets_met` 只表示“已测指标没有超预算”，不等于“全部指标已测”。
- CI 只跑默认 feature 的 JSON 契约 smoke；真实模型基线属于发布证据，不在 CI 里伪造。

## 2026-11-04 基线（RTX 3060 Laptop 6GB / 12 vCPU）

默认档：zipformer int8 流式 + SenseVoice small 二次识别 + Qwen3-0.6B Q4_K_M
+ Kokoro fp32，`--tts-quality balanced`。

| 指标 | 实测 | 预算 | 结果 |
|---|---|---|---|
| `asr_rtf` | 0.050 | 0.5 | PASS |
| `asr_second_pass_ms` | 388 ms | 800 ms | PASS |
| `llm_p95_ms` | 153 ms（p50 126 ms） | 900 ms | PASS |
| `tts_first_packet_ms` | 684 ms | 800 ms | PASS |
| `stop_latency_ms` | 0.69 ms | 200 ms | PASS |
| `peak_rss_mb` | 646 MB | 3 072 MB | PASS |
| `peak_vram_mb` | 993 MB | 2 048 MB | PASS |

原始 JSON：`framework/evidence/W-019/bench-real.json`。

### 本轮发现并修复的默认档问题

`llama-server` 未指定 `--ctx-size` 时会按模型训练上下文分配 KV cache。Qwen3-0.6B
在默认启动参数下实测占用约 4.7 GB 显存，超过 N-07 的 2 GB 预算。W-019 在
`[llm]` 增加 `ctx_size`（默认 4096）并传给 sidecar；润色 prompt 很短，4096 足够。
修复后同一基线显存降到 993 MB。

### W-031 HQ 档基线（2026-11-13）

同一环境、`llama-tts` 0.8.0-dev（build 12020，CPU-only `-ngl 0`），
Qwen3-TTS 0.6B Q4_K_M。完整 JSON 见
`framework/evidence/W-031/bench-hq.json`。

| 指标 | 实测 | 预算 | 结果 |
|---|---|---|---|
| HQ 首包（29 字符句） | 15 125 ms（复测 14 668 ms） | 2 000 ms | **NOT_RUN（超预算）** |
| HQ 子进程峰值 RSS | 6 531 MB | 10 240 MB | PASS |
| 同轮峰值 VRAM（含 LLM） | 993 MB | 4 096 MB | PASS |
| 停止朗读 | 0.80 ms | 200 ms | PASS |

直接 `llama-tts --perf` 分解（6 字符短句 `你好，世界。`）：prompt 0.08 s +
generation 3.28 s + vocoder 3.06 s = 6.41 s；进程 wall 9.77 s（约 3.4 s 为
模型加载）。即使常驻进程把加载降为 0，模型计算仍 >2 s。

`-ngl 99` 的 GPU 路径峰值显存 4 626 MiB（超过 HQ 4 096 MB 预算），短句
wall 7.33 s，仍不达标；因此默认保持 CPU-only，GPU 档需另开 ADR。

### 已知未达标 / 未测项

- **HQ TTS（W-013/W-031，B-004）**：Qwen3-TTS one-shot CPU-only 首包实测
  8.4–15.1 s（随句长变化），超过 `high` 档 2 s 预算；`high` 保持非默认档，
  `auto` 降档必须可见。W-031 已把 HQ RSS/VRAM 纳入自动 bench。
- **W-009**：真人中英混合语料的 CER 未测，不影响本页的时延/资源预算。
- HQ 档仍未实现流式/分块或常驻后端；该优化需要新 ADR，不得把 one-shot 总时长
  当作首包写 PASS。
