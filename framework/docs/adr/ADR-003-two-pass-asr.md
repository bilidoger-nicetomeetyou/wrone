# ADR-003：两遍 ASR（流式 partial + 高质量 final）

- 状态：Accepted
- 日期：2026-10-30
- 决策者：ARCH、VOICE、QA
- 关联冻结面：F-08、F-12

## 背景

单一流式模型延迟低但准确率有限；单一离线大模型准确率高但无法边说边出字。用户要求“全局高质量语音”。

## 决策

- 第一遍：sherpa-onnx streaming zipformer（中英双语，int8），持续输出 partial，驱动 IBus preedit 与端点判断。
- 停止后：把整段 16 kHz 单声道 PCM 交给 SenseVoice small int8 在独立线程重解码，作为 final。
- 二次解码预算 800ms（`balanced`）/ 1200ms（`high`）。
- 二次解码失败或超时：沿用流式 final，记录 `reason`，不阻断提交。
- `fast` 档跳过第二遍。

## 后果

- 需要缓存整段录音（默认仅在内存，F-03）。
- core 的 finalize 流程必须支持“先出 final 候选、再替换”的幂等语义。
- 质量证据必须同时记录流式与二次解码的 CER/RTF；未达标不得进默认档（F-08）。
