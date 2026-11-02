# ADR-010：润色默认模型选用 Gemma 4 E2B，超时预算 1500 ms

- 状态：Accepted
- 日期：2026-11-02
- 决策者：ARCH、LLM、QA
- 关联冻结面：F-02（全离线）、F-05（模型不入 Git）、F-06（输出校验与原文回退）、F-08（性能预算）
- 关联任务卡：W-010、W-011、W-015

## 背景

W-011 需要为“全局高质量语音输入”选定默认润色模型。原计划使用 Qwen3-0.6B
Q4_K_M，理由是体积小、Apache-2.0、单次请求约 100–180 ms。真实联调发现问题：

1. Qwen3 是混合推理模型。llama-server 默认把思维链放进
   `reasoning_content`，`content` 为空且 `finish_reason=length`；必须显式发送
   `chat_template_kwargs: {"enable_thinking": false}`。
2. 关闭 thinking 后，0.6B 仍会把 few-shot 示例里的词抄进结果：
   `这个功能已经做完了` → `我们功能已经做完了`，
   `今天天气不错` → `我们今天天气不错`。这是语义改写，听写场景不可接受。
3. 去掉 few-shot 后 0.6B 变得“不作为”：中文不加标点，英文首字母小写。
4. 计划中的 p95 <500 ms 与“不改写原文”在 0.6B 上无法同时满足。

## 实测对比

同一台机器（RTX 3060 Laptop 6 GB，llama-server 0.8.0-dev build 12020，
temperature=0，max_tokens=256，关闭 thinking），5 条固定中英输入：

| 模型 | 体积 | 许可 | 实测 p50 / p95 | 质量 |
|---|---|---|---|---|
| Qwen3-0.6B Q4_K_M | 397 MB | Apache-2.0 | 151 / 183 ms | 改词、英文可能被翻译 |
| Qwen3-1.7B Q8_0 | 1.8 GB | Apache-2.0 | 526 / 661 ms | 中文常不加标点；英文输出被校验器拒绝 |
| Gemma 4 E2B It Q4_0 | 3.0 GB | Apache-2.0 | 642 / 806 ms（中）, 545 / 638 ms（英） | 保留原词、标点正确、语言不翻转 |

Gemma 的 806 ms 是“每条输入第一次请求”（新 user prompt，KV 前缀未复用）的
上界；同一输入后续请求约 640 ms。模型加载后的首请求含 CUDA kernel 与 prompt
cache 预热，实测约 1.7 s，不能计入稳态 p95。

## 决策

- 默认质量档模型改为 **Gemma 4 E2B It Q4_0**（Apache-2.0，3.0 GB），
  记录于 `framework/models.toml`，SHA-256
  `31d3a3c630d4e71a7416498c42660dd3805066948acaec76a47e1ffac7010132`。
- Qwen3-0.6B 保留为“低延迟/低显存”备选档，但不得作为默认高质量档；
  文档必须提示其改写风险。
- `[llm].timeout_ms` 默认从 800 ms 调整为 **1500 ms**。这是质量档的
  上限（p95 806 ms + 调度余量），超时仍按 F-06 回退原文。
- 服务就绪后必须做一次 **warmup**（30 s 预算，不进入 p95 统计）；daemon
  在 W-015 装配时执行，CLI 的 `rewrite` 已实现。
- 请求固定发送 `chat_template_kwargs.enable_thinking=false`；客户端仍会剥离
  可能出现的 `<think>…</think>` 块。仅产生 `reasoning_content` 的响应报明确错误，
  由 core 回退原文。
- 在 `sanitize_output` 增加“内容字符子序列”校验：输出只能删除输入中的字符
  （去口水词/重复）、改变大小写或加标点；任何插入、改词、翻译、扩写都会被拒绝。
  该规则与模型无关，作为 F-06 的最后一道闸门。
- M3/S2 的润色 p95 目标从 500 ms 修订为 **900 ms**（质量档），
  500 ms 仅适用于未来可选的低延迟档。

## 备选方案与放弃原因

| 方案 | 放弃原因 |
|---|---|
| Qwen3-0.6B + 更严格 prompt | 仍会抄示例、漏标点；模型能力不足，无法稳定保真 |
| Qwen3-1.7B Q8 | 速度与 Gemma 接近，但中文标点和保真更差；Q8 体积也不小 |
| 下载更大的 Qwen3-4B | 6 GB VRAM 与 TTS HQ 共存风险高；未验证前不作为默认 |
| 保持 500 ms 预算 + 0.6B | 与“全局高质量”目标冲突，且实测会改写文本 |

## 后果

- 高质量档 LLM 显存约 3 GB（Q4_0 + 2K context），与 HQ TTS 同时常驻需要
  W-015 做预检/错峰；轻量档仍可切回 Qwen3-0.6B。
- 默认提交延迟增加约 0.6 s；ASR 二次识别 400 ms + LLM 640–806 ms，端到端
  仍在 1.5 s 量级。超时 1500 ms 是硬上限，不会阻塞输入法。
- 模型体积从 397 MB 增至 3.0 GB；`models.toml` 与打包脚本需按 profile 选择，
  不把模型提交进 Git（F-05）。
- 证据：`framework/evidence/W-011/` 保存 5 条输入 × 5 次的中英实测输出、
  p50/p95 与模型 SHA-256；`framework/evidence/W-011/verify.sh` 可复现。
