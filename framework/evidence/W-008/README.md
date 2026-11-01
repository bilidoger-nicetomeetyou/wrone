# W-008 SenseVoice 二次识别与回退证据

- 结论：PASS
- 日期：2026-11-01
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-008` → `framework/evidence/W-008/verify.sh`

## 架构落点

`TwoPassAsr` 组合器**没有**在 `wrone-asr` 里重复实现：两遍编排属于流水线语义，
已由 W-014 在 `wrone-core` 完成（`Pipeline::finalize_transcript_with_budget`）。

- 流式引擎：`wrone_asr::SherpaStreamingAsr`（W-007）持续产出 partial；
- 二次识别：`wrone_asr::SenseVoiceFinalizer` 实现 `wrone_foundation::contracts::AsrFinalizer`；
- 预算、超时、取消、回退与 `FinalPassOutcome { transcript, used_second_pass, reason }`
  由 `wrone-core` 的 `Pipeline` 负责（F-12）。
- `asr.quality = fast | balanced | high` 的预算映射见 `AsrConfig` / `AsrQuality`
  （W-001 契约 + W-014 流水线测试）。

这样 `wrone-asr` 只依赖 foundation 契约，不依赖 core，模块间保持零直连。

## 断言核对

1. **成功时 final 被替换**：`second_pass_is_used_and_replaces_streaming_text`
   用 fake 流式引擎 + fake finalizer，断言提交文本来自二次识别。
2. **失败沿用流式 final**：`second_pass_failure_keeps_streaming_text`，`reason` 非空，
   提交不被阻断。
3. **超时沿用流式 final**：`second_pass_timeout_respects_budget`，慢 finalizer 睡眠
   远超预算，流水线在“预算 + 100 ms 松弛”内返回；超时线程被丢弃但不影响提交。
4. **fast 档不调用 finalizer**：`fast_quality_skips_finalizer`，调用计数为 0。
5. **partial 不被二次识别阻塞**：`partials_are_not_blocked_by_the_second_pass`，
   finalizer 睡眠 300 ms 期间，`CoreEvent::PartialText` 在 200 ms 内被观察到。
6. **真实模型对比**：固定 WAV `test_wavs/0.wav`（10.05 s）：

   ```text
   streaming:   "昨天是 MONDAY TODAY IS LIBR THE DAY AFTER TOMORROW是星期三"
   second-pass: "昨天是monday，today is礼拜2the day after tomorrow是星期三。"
   second-pass elapsed: 371–445 ms（预算 800 ms）
   ```

   二次识别补齐了中文逗号/句号、英文小写与 ITN，同时保留中英混说内容。

## 关键输出

```text
test result: ok. 4 passed (wrone-core second_pass*)
test result: ok. 1 passed (fast_quality_skips_finalizer)
test result: ok. 1 passed (partials_are_not_blocked_by_the_second_pass)
sensevoice: text="昨天是monday，today is礼拜2the day after tomorrow是星期三。" elapsed_ms=371
second-pass: "昨天是monday，today is礼拜2the day after tomorrow是星期三。" (445 ms)
W-008 PASS
```

## 模型与哈希（SHA-256 前 12 位）

| 文件 | SHA-256 前 12 位 | 大小 |
|---|---|---|
| `model.int8.onnx` | `6cc08b7d7d66` | 241,226,506 |
| `tokens.txt` | `f449eb28dc56` | 315,894 |

- 目录：`/home/user/AndroidStudioProjects/naoacrtoc/models/asr/sensevoice/`
- 许可证：Apache-2.0（SenseVoice）；模型不入 Git（F-05）。
- 完整哈希与来源见 `framework/models.toml`。

## 已知限制

- `language=auto` 时 SenseVoice 会按整段音频判定语种；极短英文片段可能被标为中文，
  但转写文本本身仍正确。
- 二次识别在独立工作线程执行；超时后线程无法强杀，只能丢弃结果。模型解码本身是
  纯 CPU 计算，不存在网络或文件副作用（F-02/F-06）。
- 真实麦克风的两遍链路在 W-015 装配 daemon 时联调；本卡用固定 WAV 保证可复现。
