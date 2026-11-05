# W-019 门禁与性能基线

- 日期：2026-11-04
- 分支：`feat/w-019-qa`
- 结论：**PASS**（卡片门禁 PASS=1 FAIL=0 NOT_RUN=0）
- 最终门禁日志：`verify-20261104-165739.log`（总耗时 53 720 ms）
- 全量门禁：`verify-all-latest.log`（PASS=13 FAIL=0 NOT_RUN=0，耗时 2 190 ms，含真实 bench 预热后的增量编译）
- 原始 bench：`bench-real.json`（`--require-all`，7/7 已测且达标）、`bench-mock.json`（默认 feature，契约测试）

> 最终结果以 `verify-20261104-165739.log` 为准；其中已包含路径解析、
> 单调时钟（避免 NTP 回拨产生负耗时）和 VRAM 采样口径的修复。

## 验收断言对照

| # | 断言 | 证据 |
|---|---|---|
| 1 | `verify-all.sh` 可重复运行，失败返回非 0 | 最终日志 `PASS=13 FAIL=0`；同一脚本用假 `cargo` 注入失败后返回非 0（`PASS: verify-all.sh returns non-zero on a failing gate`） |
| 2 | `verify-card.sh` 生成含退出码的日志 | `verify-card-W-001-latest.log`：每条命令 `PASS(<ms>): ...`，结尾 `total_elapsed_ms=4430` |
| 3 | `NOT_RUN` 单独计数，不能显示为 PASS | mock JSON 断言 `not_run.pass == null`；汇总行 `NOT_RUN` 独立计数；`--require-all` 在未测时返回 1 |
| 4 | CI YAML 语法有效 | `python3 -c "yaml.safe_load(...)"` 通过；CI 增加 bench JSON smoke |
| 5 | bench JSON 可被 `jq` 解析并包含预算/实际值 | `bench-mock.json`、`bench-real.json` 均通过 schema/字段/预算断言 |
| 6 | 证据记录完整运行耗时 | 卡门禁 53 720 ms；全量门禁 2 190 ms；逐命令耗时见两份日志 |

## 默认档性能基线

主机：RTX 3060 Laptop 6GB、12 vCPU、Ubuntu 26.04。
配置：zipformer int8 流式 + SenseVoice small 二次识别 + Qwen3-0.6B Q4_K_M
+ Kokoro fp32，`--tts-quality balanced`。

| 指标 | 实测 | 预算 | 结果 |
|---|---|---|---|
| `asr_rtf` | 0.052 | ≤ 0.5 | PASS |
| `asr_second_pass_ms` | 378 ms | ≤ 800 ms | PASS |
| `llm_p95_ms` | 151 ms（p50 127 ms） | ≤ 900 ms | PASS |
| `tts_first_packet_ms` | 639 ms | ≤ 800 ms | PASS |
| `stop_latency_ms` | 0.66 ms | ≤ 200 ms | PASS |
| `peak_rss_mb` | 643 MB | < 3 072 MB | PASS |
| `peak_vram_mb` | 993 MB | < 2 048 MB | PASS |

2026-11-05 0.2.0 发布门禁复跑（当前 `bench-real.json`，见 W-021 日志
`verify-20261105-131210.log`）：ASR RTF 0.053、二次识别 351 ms、
LLM p95 153 ms、Kokoro 首包 610 ms、停止 0.68 ms、峰值 RSS 642 MB、
峰值显存 993 MB；仍为 7/7，`overall.status=pass`、`measured=7`。

完整预算表、退出码语义与失败阈值见
`framework/docs/PROJECT-000/04-performance-budgets.md`。

## 本轮代码变更

1. `wrone bench`（`crates/wrone-cli/src/bench.rs`）：真实阶段以子进程运行，崩溃
   或缺失模型不会拖垮报告；输出 `wrone.bench.v1` JSON；`not_run` 永远不是 PASS。
2. `llama-server` 上下文上限：发现默认启动会按模型训练上下文分配 KV cache，
   Qwen3-0.6B 实测占用约 4.7 GB 显存，超过 N-07。新增 `[llm] ctx_size`
   （默认 4096，范围 512..32768），修复后显存降到 993 MB。
3. VRAM 采样仅在 GPU 阶段（`--llm-model`）实际成功后记为 measured；否则记
   `not_run`，避免 CPU-only 阶段用 0 MB 冒充达标。
4. `verify-all.sh`：逐项与总耗时；所有 DONE 卡必须有 README + verify 日志。
5. `verify-card.sh`：逐命令退出码与耗时、总耗时；兼容卡专属 `verify.sh`。
6. CI：新增 `bench --json-out` + `jq` 契约 smoke。

## 复现

```bash
bash scripts/verify-card.sh W-019
```

真实模型阶段在缺失时输出 `NOT_RUN` 并保持门禁可解释；模型路径可用
`WRONE_ASR_MODEL_DIR`、`WRONE_ASR_FINAL_DIR`、`WRONE_TTS_MODEL_DIR`、
`WRONE_LLM_MODEL`、`WRONE_LLAMA_SERVER`、`WRONE_E2E_WAV` 覆盖。

## 未测 / 已知限制

- **HQ TTS（W-013/B-004）**：Qwen3-TTS one-shot CPU-only 首包 8.4–10.4 s，
  超过 `high` 档 2 s 预算；`high` 保持非默认档，未纳入本次默认档基线。
- **W-009**：真人中英混合语料 CER 仍未测。
- 停止延迟使用真实 `pw-play` 静音子进程；`pw-play` 缺失时记 `NOT_RUN`。
- 真实 bench 需要本机模型与 `llama-server`；CI 只验证默认 feature 的 JSON 契约，
  不伪造性能数字。
