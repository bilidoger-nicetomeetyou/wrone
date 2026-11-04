# W-015 daemon 装配与自启动证据

- 结论：PASS
- 日期：2026-11-04
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-015` → `framework/evidence/W-015/verify.sh`
- 最新卡片日志：`framework/evidence/W-015/verify-20261104-140415.log`
- 全量门禁：`framework/evidence/_gates/verify-all-20261104-140514.log`（PASS=12 FAIL=0）

## 装配落点

| 组件 | 位置 | 说明 |
|---|---|---|
| `DaemonApp` / `assemble*` | `crates/wrone-core/src/runtime.rs` | mock 与真实引擎的唯一装配入口；真实档必须 `--features sherpa,llama` |
| `DictationDriver` | `crates/wrone-core/src/runtime.rs` | 独立 OS 音频线程、VAD、停止/取消、2s shutdown join |
| `run_daemon` | `crates/wrone-core/src/runtime.rs` | 路径/配置 → 模型校验 → llama-server → IPC → 后台 warmup → portal；SIGTERM/SIGINT；`PidFile` |
| IPC 路由 | `crates/wrone-core/src/daemon.rs` | `with_dictation`；Start/Stop/Cancel/StopSpeaking 走 driver |
| portal | `crates/wrone-core/src/portal.rs` | `HotkeyService` 以 `&dyn DictationOperations` 触发，与 IPC 同一条路径 |
| CLI | `crates/wrone-cli/src/main.rs` | 默认后台并等待 socket，`--foreground`、`--mock`、`--no-hotkeys`；`status` 打印 pid |
| systemd | `packaging/wrone-daemon.service` | `Type=simple`，`--foreground`，`TimeoutStopSec=5`，`KillMode=mixed` |

启动顺序与 W-015 卡一致；模型缺失在绑定 socket 之前失败（F-02），不会留下半可用 daemon。

## 验收断言核对

1. **systemd unit**：`systemd-analyze --user verify packaging/wrone-daemon.service` 退出 0。
   日志中只有系统自带的 `spice-vdagent.service` 无关警告。
2. **socket / status**：mock 与真实 daemon 都在运行后返回
   `daemon: wrone-daemon (protocol v1)`、`state: Idle`、`playback: Idle`。
   权限实测：runtime 目录 `0700`、socket `0600`、pid 文件 `0600`。
3. **SIGTERM / 孤儿**：mock 后台进程 4–5ms 退出；真实引擎 375–430ms 退出（预算 2s）。
   停止后无 `fake_pw_record.py`（真实 `pw-record` 替身）与 `llama-server` 孤儿；
   socket 与 pid 文件均被删除。
4. **模型缺失**：以 `WRONE_ASR_MODEL_DIR=<missing>` 启动真实 daemon，退出码 1，
   输出 `model is missing: WRONE_ASR_MODEL_DIR=... is not a directory`，
   且未创建 socket。
5. **端到端**（IPC 触发，与 portal 共用 `DictationOperations`）：
   `StartDictation` → `PwRecordSource` 启动替身采集 → 流式 partial →
   `StopDictation` → SenseVoice 二次识别 → LLM 润色 → `FinalText` → `Idle`。
   固定 WAV `test_wavs/0.wav`（10.05s，长于卡片要求的 5s）经替身按实时速率回放；
   提交文本 `昨天是monday，today is礼拜2the day after tomorrow是星期三。`，
   `used_llm=True`。`FinalText` 事件与 `GetState=Idle` 均被断言。
6. **重启残留**：真实 daemon 关闭后立即以 mock 模式重启，能绑定新 socket 并返回 Idle，
   证明没有残留 socket/pid 或半截会话。

## 关键输出

```text
hello: wrone-daemon protocol v1
state: idle
start: ok
stop: ok
final_text: 昨天是monday，today is礼拜2the day after tomorrow是星期三。 (used_llm=True)
state: idle
sigterm_exit_ms=5              # mock 后台（最近一次）
real_socket_ready_ms=6286
real_sigterm_exit_ms=377       # 真实引擎（最近一次，历史区间 375–430）
llama_server_pid=25116
missing_model_exit=1
W-015 PASS

summary: PASS=1 FAIL=0 NOT_RUN=0
```

真实启动耗时（本机实测）：流式 ASR 加载约 0.2s，SenseVoice 约 2.2s，
llama-server 就绪约 5.2s，socket 约 6.3s 可用；Kokoro warmup 523–568ms，
LLM warmup 539–668ms（均在 IPC 可用后后台执行，不计入请求延迟）。

## 隐私与日志（F-03）

- 真实 E2E 结束后断言 daemon 日志不包含提交文本（`昨天是`），通过。
- 默认 `privacy.log_transcripts=false`；日志只记录模型路径、耗时和状态。
- 替身 `fake_pw_record.py` 仅在 evidence 脚本内使用，不进入安装包。

## 复现

```bash
bash scripts/verify-card.sh W-015
# 或直接：
bash framework/evidence/W-015/verify.sh
```

脚本自行探测 `SHERPA_ONNX_LIB_DIR`、ASR/SenseVoice/Kokoro 模型、
`llama-server` 与 Gemma GGUF；缺任意一项时对应真实段打印 `NOT_RUN:`，
mock 生命周期、信号与模型缺失断言仍会执行。

## NOT_RUN 与已知限制

- **物理 portal 热键未在真实桌面按键上回放**：本机无 `xdotool`/`ydotool`/`wtype`。
  W-003/W-004/W-005 已覆盖 portal 注册、`SetGlobalEngine("wrone")` 确认与 IBus 提交；
  W-015 的真实 E2E 从同一 `DictationOperations` 入口触发，未覆盖的只有物理按键到
  portal `Activated` 信号这一段。
- **真实麦克风未使用**：E2E 以固定 WAV + `pw-record` 兼容替身保证可复现；
  `PwRecordSource` 的真实子进程 spawn/参数/kill 路径已被执行。
- E2E 配置 `vad_enabled=false` 以便用 IPC 精确停止；VAD 端点自动结束由
  `vad_endpoint_stops_capture_without_a_stop_request` 单测覆盖。
- 真实 E2E 使用 balanced Kokoro 装配并完成 warmup，但未触发朗读；
  TTS 质量档行为见 W-012/W-013。
