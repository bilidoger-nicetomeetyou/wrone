# W-028 长稳、故障注入与资源回归

- 结论：headless 门禁 PASS；2 h mock soak 与 21/25 故障注入用例 PASS；
  4 个图形 VM 场景和 8 h GA soak 为 `NOT_RUN`，不写成 PASS。卡保持
  `IN_PROGRESS`，直到 8 h GA soak 在 v1.0.0 构建上完成。
- 日期：2026-11-13
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 分支：`test/w-028-soak`
- 卡片门禁：`bash scripts/verify-card.sh W-028` → `PASS=1 FAIL=0 NOT_RUN=6`
  （日志 `verify-20261114-113440.log`；6 项为 4 个图形 VM 场景、8 h GA soak
  与真实 VRAM 采样，均显式标注，不计 PASS）

## 范围与结论

| 断言 | 证据 | 结果 |
|---|---|---|
| 2 h soak 无崩溃/挂起/状态机卡死 | `soak-2h/soak-*.json`、`.md` | PASS |
| 资源增长在阈值内 | 同左：RSS ≤10%、VRAM ≤5%、fd/线程 ≤+8 | PASS |
| 200 次听写后无残留子进程 | `soak-20261113-120606.json` + lifecycle | PASS |
| 故障注入有明确错误/恢复 | `faults/faults-20261113-123131.{json,md}` | PASS=21/25 |
| suspend/resume、音频热插拔、真实 IBus 焦点、听写中 kill daemon | 需要图形 VM | `NOT_RUN` |
| 8 h GA soak | 未执行 | `NOT_RUN` |

## 2 h mock soak

命令：

```bash
bash scripts/soak.sh --duration 2h --interval 30 --warmup 5m --cycle-gap 1
```

- 实测墙钟 **7 200.6 s**（requested 7 200 s）、**6 188 cycles**、239 个 30 s
  采样点、5 min warmup 完整；每个 cycle 依次等待 `idle`，覆盖听写、TTS、
  配置热更新与 focus 状态切换。
- 资源：RSS 基线 14 856 kB → 峰值 14 872 kB（**+0.11%**，限制 <10%）；
  fd 11 → 11；线程 4 → 5（+0，限制 +8）；**无 cycle error**。
- 事件：`state_changed` 21 105、`final_text`/`partial_text` 各 5 626、
  `speaks` 6 188、`config_updates` 619、`cancels` 562、`cancel_races` 884。
- 生命周期：daemon 退出 0、非强制 kill、socket/pidfile 均删除、无残留子进程。
- mock 模式使用 `NullSink`，不启动真实 `pw-record`/`pw-play`；因此本证据
  不证明音频设备路径，真实音频故障由故障注入和 W-023 覆盖。
- 原始 JSON/Markdown：`soak-2h/soak-20261113-121008.{json,md}`；运行日志：
  `logs/soak-20261113-121008.log`、`logs/soak-20261113-121008.daemon.log`。
- 校验命令：`python3 framework/evidence/W-028/check_soak.py
  --min-duration 7200 --min-cycles 200
  framework/evidence/W-028/soak-2h/soak-20261113-121008.json` → PASS。

## 200-cycle 资源回归

`soak-20261113-120606.json`：200 cycles / 42.7 s，RSS 增长 6.02%，
fd/线程无增长，daemon 退出 0，socket/pidfile 清理，residual children 0。
该短跑只用于快速资源回归，**不是** 2 h/8 h 门禁。

## 故障注入

`scripts/fault-inject.sh` 共 25 个用例：

- PASS 21：模型缺失/损坏/截断、llama-server 崩溃/挂起、pw-record/pw-play
  失败、磁盘满、网络关闭（bwrap 网络命名空间）、socket 权限/非 socket 路径、
  daemon kill -9 恢复、5 组焦点故障回归。
- `NOT_RUN` 4：`suspend_resume`、`audio_hotplug`、`live_ibus_focus`、
  `daemon_kill_live_dictation`，均需要图形验收 VM；不是代码失败。
- 网络关闭与磁盘满使用 `bwrap` 私有命名空间，不修改宿主防火墙/挂载；
  `unshare` 在本机不可用。

本轮故障注入发现并修复了三个真实缺陷：

1. `943352d`：损坏/截断 ONNX 会在 sherpa C API 内抛 C++ 异常并 SIGABRT；
   现在先做 protobuf 包络与 token ID 结构校验，显式返回 ASR 错误。
2. `b56c0bf`：daemon 主循环错误可能以 0 退出；现在显式非零，且启动清理
   只删除确实是 socket 的路径，不删除用户文件。
3. `2255a35`：`pw-play` 启动后立即失败曾被当成播放成功；现在 spawn 后
   50 ms 内轮询，捕获 stderr 并返回 `audio` 错误。

另有 `963c3ef`（IME daemon 故障恢复回归）、`d8b9dfa` + `dfe8541`
（故障驱动、IPC 测试与可移植临时沙箱）。

2026-11-17 门禁复跑发现 `failing_pw_play_is_reported_instead_of_silent_playback`
在并行测试下偶发 `ETXTBSY`（假 `pw-play` 刚写入就执行，另一个测试的
`spawn` 继承了写句柄）。`c0f07fe` 用测试内互斥锁串行化三个使用
`fake_player` 的用例；连续 100 次 4 用例复跑 0 失败，生产路径未改变。

## 复现

```bash
bash scripts/soak.sh --duration 2h --interval 30 --warmup 5m --cycle-gap 1
bash scripts/fault-inject.sh
bash framework/evidence/W-028/verify.sh
```

`verify.sh` 会跑脚本单测、5-cycle 短烟测、完整 headless 故障套件，并校验
`soak-2h/` 的时长/cycle/资源/lifecycle；短烟测不会被当成 2 h 门禁。

## 残余

- 8 h GA soak 未执行；必须在 v1.0.0 GA 构建上重跑。
- 4 个图形 VM 场景仍未执行。W-024/W-025 已在物理 Wayland 会话完成
  设置/托盘/可访问性与登录/自启/升级验收，但**不覆盖**
  `suspend_resume`、`audio_hotplug`、`live_ibus_focus`、
  `daemon_kill_live_dictation`；这四项需要在最终 GA 构建的图形 VM 上单独
  执行并落盘。
- mock soak 未测真实 VRAM；真实 GPU 资源见 W-031 的 HQ bench。
