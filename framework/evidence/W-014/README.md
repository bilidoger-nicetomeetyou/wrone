# W-014 core 两遍流水线证据

- 结论：PASS
- 日期：2026-10-31
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-014`
- 原始日志：`verify-20261031-133834.log`

## 断言核对

1. Happy path：`pipeline::tests::second_pass_is_used_and_rewritten` 断言最终文本来自二次识别并经过润色，随后 TTS `speak_text`/`stop_speaking` 回到 Idle。
2. 二次识别回退：`second_pass_failure_falls_back_to_streaming_final` 校验 `used_second_pass == false` 且 `reason` 含 `second pass failed`；`second_pass_timeout_respects_budget` 用 50ms 预算证明在 150ms 内返回流式 final。
3. LLM 回退：`falls_back_when_llm_fails`、`falls_back_when_llm_answers_instead_of_rewriting` PASS；超时路径由 `rewrite_or_passthrough` 的 `tokio::time::timeout` 覆盖。
4. 取消：`cancel_in_listening_and_finalizing_returns_idle`、`cancel_during_rewrite_does_not_commit`；后者确认取消后无 `FinalText` 事件。
5. 单飞：`second_dictation_is_busy_and_can_restart_after_cancel` 第二次触发返回 `Busy`，取消后可重新开始。
6. 状态机：`state::tests::allows_valid_transitions_and_rejects_invalid`；ASR/TTS 失败路径均回到 Idle。
7. 测试：`cargo test -p wrone-core` → 26 passed, 0 failed；`wrone selftest` PASS。

## 附加

- 历史：`history_is_bounded_and_keeps_latest` 证明仅内存保留最近 20 条，最新在前。
- 隐私：历史与转写全文不写日志、不落盘（F-03）。

## 关键输出

```text
test result: ok. 26 passed; 0 failed
selftest PASS: state machine + rewrite + playback lifecycle
```
