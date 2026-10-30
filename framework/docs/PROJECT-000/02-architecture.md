# 架构基线（PROJECT-000）

## 进程

```text
wrone-ibus (IBus engine, zbus)
   │  Unix socket, JSON Lines, protocol v1
   ▼
wrone-daemon (core)
   ├── audio thread  → pw-record
   ├── asr worker    → sherpa-onnx streaming + SenseVoice final
   ├── llm worker    → llama-server (127.0.0.1, random port, API key)
   ├── tts worker    → Kokoro / llama-tts
   └── portal client → GlobalShortcuts + SetGlobalEngine
```

- `wrone-ibus` 与 `wrone-tray` 只通过 IPC 访问 core。
- 推理不在 D-Bus/主线程执行（F-04）。
- `llama-server` 是子进程，崩溃不影响 daemon。

## 数据流

```text
hotkey/portal
  → ensure engine active
  → StartDictation
  → pw-record 16k mono f32
  → streaming zipformer → PartialText → IBus preedit
  → StopDictation
  → SenseVoice final (≤800ms) ──失败/超时──► streaming final
  → LLM rewrite (≤800ms) ──失败/超时──► raw text
  → FinalText → IBus commit_text
```

## 模型登记

| profile | 用途 | 大小 | 运行时 | 许可证 |
|---|---|---|---|---|
| `asr-zh-en-streaming` | 流式 partial/final | 73MB | sherpa-onnx CPU | Apache-2.0 |
| `asr-sensevoice-small` | 高质量 final | 231MB | sherpa-onnx CPU | Apache-2.0 |
| `tts-kokoro-zh-en` | 默认朗读 | 409MB | sherpa-onnx CPU | Apache-2.0 |
| `tts-qwen3-0.6b` | HQ 朗读 | ~954MB | llama-tts | Apache-2.0 |
| `llm-qwen3-0.6b-q4` | 润色 | 397MB | llama-server CUDA/CPU | Apache-2.0 |

模型路径通过配置或环境变量导入，仓库只保存清单、SHA-256 与许可证。

## crate 边界

| crate | 职责 | 允许依赖 |
|---|---|---|
| `wrone-foundation` | 契约、配置、IPC、模型清单、日志 | 无 |
| `wrone-audio` | 采集、WAV、重采样、播放 | foundation |
| `wrone-asr` | 流式 + 离线 ASR | foundation |
| `wrone-llm` | llama-server、prompt、校验 | foundation |
| `wrone-tts` | Kokoro、HQ、缓存、播放队列 | foundation |
| `wrone-core` | 状态机、编排、portal、daemon | foundation + 适配器 |
| `wrone-ime` | IBus 引擎 | foundation（IPC） |
| `wrone-ui` | 设置、托盘、模型管理 | foundation（IPC） |
| `wrone-cli` | 无头命令与门禁 | 全部 |

## 构建 feature

- 默认：mock 可跑，不下载原生库，不依赖 GTK/dbus。
- `sherpa`：启用 sherpa-onnx（ASR/TTS）。
- `llama`：启用 reqwest/tokio 的 LLM 客户端与边车。
- `gui`：预留 GTK4/Adw 设置页，默认不构建。

## 失败策略

| 故障 | 行为 |
|---|---|
| 模型缺失 | 显式错误 + 安装指引；不回落系统引擎 |
| 二次 ASR 超时 | 用流式 final 提交，记录原因 |
| LLM 超时/坏输出 | 提交原文，记录原因 |
| HQ TTS 预检失败 | `high` 报错；`auto` 降档并提示 |
| 引擎切换失败 | 不录音，通知用户 |
| daemon 崩溃 | systemd 重启，回到 Idle |
