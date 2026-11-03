# ADR-004：TTS 质量档与禁止静默降档

- 状态：Accepted
- 日期：2026-10-30
- 决策者：ARCH、TTS
- 关联冻结面：F-02、F-08、F-13

## 背景

Kokoro 低延迟、低内存，适合默认朗读；Qwen3-TTS 0.6B 音质更好，但本人实测峰值 RSS 约 7.66GB，不能无条件常驻。

## 决策

| 档位 | 引擎 | 行为 |
|---|---|---|
| `fast` | Kokoro v1.1 | 只使用 Kokoro |
| `balanced` | Kokoro | 默认轻量档；句级流水线 |
| `high` | Qwen3-TTS 0.6B（llama-tts） | 缺模型/预检失败则显式失败 |
| `auto` | 预检通过用 `high`，否则 `balanced` | 降档必须写日志并在托盘提示 |

- 预检内容：模型文件存在、`llama-tts` 可执行、可用内存 ≥ 阈值；端口可绑定仅适用于
  常驻服务，one-shot 子进程后端见 ADR-012。
- HQ 与 fast 使用不同缓存命名空间。
- 任何档位都禁止回落系统 TTS（F-02）。

## 后果

- `wrone-tts` 需要质量策略层与两个后端适配器。
- `core` 只依赖统一 `TtsEngine` trait，不感知档位实现。
- 性能门禁分别记录 Kokoro 首包、HQ 首包与停止延迟。
