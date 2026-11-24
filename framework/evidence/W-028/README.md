# W-028 长稳、故障注入与资源回归

- 结论：2 h mock soak、25/25 故障用例、4/4 图形 VM 场景与 ADR-017 加速
  GA soak（7 200.2 s、43,220 cycles、RSS +0.24%、fd/线程无增长）PASS；
  v1.0.0 GA 候选包上的图形 VM 套件于 2026-11-19 复跑 PASS（4/4、34 checks、
  真实 S3）。连续 8 h 墙钟 soak 三次被宿主/会话中断；按 ADR-017 改为
  2 h 加速 soak（`--cycle-gap 0`，要求 ≥24,770 cycles）后又被宿主关机
  中断两次；2026-11-24 19:13 由 cron 监督的一轮完成并通过门禁。真实 GPU
  的长时间 VRAM 增长采样仍为 `NOT_RUN`。
- 日期：2026-11-13（soak/headless）；2026-11-18（RC1 图形 VM）；
  2026-11-19（GA 包图形复跑）；2026-11-21（ADR-017）；
  2026-11-24（cron 监督的加速 soak PASS）
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 分支：`main`（GA 候选提交 `fafb51e`）
- 卡片门禁：`bash scripts/verify-card.sh W-028`；8 h 墙钟维度按 ADR-017
  显式标注为未直接测量，不写成 PASS。

## 范围与结论

| 断言 | 证据 | 结果 |
|---|---|---|
| 2 h soak 无崩溃/挂起/状态机卡死 | `soak-2h/soak-*.json`、`.md` | PASS |
| 资源增长在阈值内 | 同左：RSS ≤10%、VRAM ≤5%、fd/线程 ≤+8 | PASS（mock） |
| 200 次听写后无残留子进程 | `soak-20261113-120606.json` + lifecycle | PASS |
| 故障注入有明确错误/恢复 | `faults/faults-20261113-123131.{json,md}` | PASS 21/25 headless + 4/4 图形 = 25/25 |
| suspend/resume、音频热插拔、真实 IBus 焦点、听写中 kill daemon | `graphical/runs/20261118-140337/`（RC1） | PASS 4/4 |
| 同上，在 v1.0.0 GA 包上复跑 | `graphical/runs/20261119-184120/` | PASS 4/4 |
| ADR-017 加速 GA soak | `soak-accel/soak-20261124-191302.json`（2026-11-24 19:13 启动） | PASS：7,200.2 s / 43,220 cycles / RSS +0.24% / fd、线程 +0 / lifecycle PASS |
| 真实 GPU 长稳 VRAM 增长 | mock soak 不采样 | `NOT_RUN` |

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

- PASS 21（headless）：模型缺失/损坏/截断、llama-server 崩溃/挂起、
  pw-record/pw-play 失败、磁盘满、网络关闭（bwrap 网络命名空间）、
  socket 权限/非 socket 路径、daemon kill -9 恢复、5 组焦点故障回归。
- PASS 4（图形 VM）：`suspend_resume`、`audio_hotplug`、`live_ibus_focus`、
  `daemon_kill_live_dictation`。headless 套件本身不能控制 S3 或真实
  IBus/PipeWire，因此默认仍报 `NOT_RUN`；`verify.sh` 把已提交的图形
  JSON 传给 `--graphical-evidence`，驱动会先校验四个场景均为 PASS、
  每个 check 均为 true，才把这些用例计为 PASS。过期或残缺的 JSON 会
  直接让门禁失败，不会把 `NOT_RUN` 变成 PASS。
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

## 图形 VM 场景（2026-11-18）

运行产物：`graphical/runs/20261118-140337/`（`graphical-*.json`、`.md`、
`run.log`、`logs/`、`suspend-marker`、`final-screen.png`）。

```bash
WRONE_VM_REBOOT=1 bash framework/evidence/W-028/graphical/run-graphical.sh
```

- `scenario.py` 在 guest 内跑四个场景；`run-graphical.sh` 负责重启、
  同步 W-023 harness、在 guest 外只通过 QMP 检测 S3 并发送一次
  `system_wakeup`、回收证据。实现提交：`01171c7`（harness 与首次证据）、
  `00246af`（IME 重连修复）。
- 被测环境：Ubuntu 26.04 / GNOME Wayland / kernel 7.0.0-43；安装包
  `wrone 1.0.0~rc1`，`/usr/bin/wrone-ibus` 替换为当前源码构建
  （sha256 `c6912dee…`，含 `00246af` 的 IPC 重连修复；RC1 原包不含该修复）。
  报告中的 `ibus_binary_sha256` 记录该值。
- 自动化前置：测试 VM 必须用 `-vga std` 启动，并在套件前干净重启。
  `virtio-vga` 的 guest 驱动在本内核 resume 后卡在 D 状态
  （`virtio_gpu_queue_ctrl_sgs`），SSH 仍通但 GNOME 不再渲染。一次干净
  启动也清掉之前武装的 QMP wake 请求；否则下一次 S3 会立即返回。
- S3 期间 host **不轮询 SSH**（入包会唤醒 guest 网卡），只看 QMP
  `query-status`；guest 醒来后不再补发 `system_wakeup`，否则请求会残留
  并让后续 suspend 立即返回。
- `ubuntu-lock-on-suspend=false` 只为自动化能在 resume 后继续驱动会话，
  不是产品行为；报告记录该值，断言只要求“会话可驱动、daemon/IPC/音频
  恢复”，不声称锁屏策略。

| 场景 | 关键断言 | 结果 |
|---|---|---|
| `live_ibus_focus` | 听写中切到密码窗口 3/3 不提交；再回文本窗口后提交语音片段；engine 保持选中 | PASS 6/6 |
| `audio_hotplug` | 停掉虚拟采集设备后不进入 Listening、不提交，弹出显式音频错误；恢复后下一次听写提交 | PASS 8/8 |
| `daemon_kill_live_dictation` | Listening 中 SIGKILL daemon；systemd 重启；无半截提交、无孤儿 `pw-record`；IME 存活；下一次焦点提交 | PASS 9/9 |
| `suspend_resume` | 真实 S3 睡眠 **5.41 s**（`CLOCK_BOOTTIME` 跳变 + kernel `PM: suspend entry/exit`）；resume 后会话可驱动，daemon/PipeWire/IBus/QMP 桥恢复，下一次听写提交 | PASS 11/11 |

- 本轮发现并修复真实缺陷：daemon 被 SIGKILL 时 socket EOF 被 `serve()`
  当成正常 shutdown，IME 的 IPC task 永久退出，之后所有焦点请求进入无人
  读取的 channel。`00246af` 改为 `ServeOutcome::ConnectionLost` 并重连，
  新增 3 个测试；VM 内验证 daemon 重启后下一次焦点正常提交。
- 证据完整性：`systemctl suspend` 可能在 kernel 真正 suspend 前就返回。
  早期一次运行因此在 suspend 前采样了 “after” 状态而误判 PASS；该产物已
  删除。现在的 harness 等到 `CLOCK_BOOTTIME - CLOCK_MONOTONIC` 的差值
  ≥2 s 才继续，保证所有 resume 断言都在唤醒之后执行。

## GA 包图形复跑（2026-11-19）

运行产物：`graphical/runs/20261119-184120/`（`graphical-*.json`、`.md`、
`run.log`、`logs/`、`suspend-marker`、`final-screen.png`）。

- 被测包：`dist/wrone_1.0.0_amd64.deb`，sha256
  `da00c21339481febfcdf1e53bc4513910b587731b4d692535c886dd7191fe680`；
  VM 内 `wrone --version` 为 `wrone 1.0.0`，`dpkg -l wrone` 为 `1.0.0`。
- `/usr/bin/wrone-ibus` 由 GA 包提供，sha256
  `7e13594f584089bd52bb82f734f4e50bb059282d97d3e280d066b0be5c08fe77`
  （包含 `00246af` 的 IPC 重连修复）；报告 `session.ibus_binary_sha256`
  记录同一值。
- 结果：4/4 场景 PASS、34 个 check 全 true、墙钟 80.6 s；真实 S3 睡眠
  5.16 s（`CLOCK_BOOTTIME` 跳变 + kernel `PM: suspend entry/exit`）。
  `live_ibus_focus` 6/6、`audio_hotplug` 8/8、
  `daemon_kill_live_dictation` 9/9、`suspend_resume` 11/11。
- 前置：`-vga std`、干净重启、QMP 输入桥；自动化临时设置
  `ubuntu-lock-on-suspend=false`，运行后已恢复 `true`。VM 已停止。
- 复现命令不变；`verify.sh` 现在还会断言报告中的
  `wrone_version` 与工作区 `Cargo.toml` 版本一致，避免用旧包报告冒充
  GA 证据。

## ADR-017 加速 GA soak（替代 8 h 墙钟）

连续 8 h 墙钟 soak 在冻结候选上尝试三次，均在完成前被宿主/会话中断
（tmux server 消失或会话退出），没有生成 `soak-*.json`：

- 2026-11-19 18:43 启动，2026-11-20 14:17 前中断；
- 2026-11-20 14:17 启动，15:14 左右中断（仅剩
  `soak-8h/logs/soak-20261120-141718.*` 部分日志）；
- 另有一次会话丢失未留下完整产物。

ADR-017 接受后又两次以 systemd 用户单元启动 2 h 加速 soak，都因宿主
关机/重启中断：2026-11-21 16:00 启动、16:08 宿主关机；2026-11-23 12:04
启动、12:20 宿主重启（该次开机仅 23 min）。日志分别归档在
`soak-accel/attempts/20261121-160018/` 与 `soak-accel/attempts/20261123-120401/`
（两次 daemon 都正常收到 shutdown 信号后退出）。这些是测试环境中止，
不是产品失败；按 F-10 不写成 PASS。
2026-11-24 19:13 起改由 **cron 监督脚本**运行：脚本存放在
`~/.local/bin/`（不再随 `/tmp` 重启丢失），每分钟检查一次，宿主重启后
自动把被中断的日志归档并**从零开始**新一轮 2 h，不会拼接分段日志。

ADR-017 将 GA 长稳门禁改为**连续 2 h、8 h 等效循环量**：

- 命令（cron 脱离 tmux/智能体会话；非交互环境无法获得 `systemd-inhibit`
  授权，改用墙钟起止与 `duration_s` 差值校验未发生 suspend/中断）：
  `bash scripts/soak.sh --duration 2h --interval 30 --warmup 5m
  --cycle-gap 0 --out-dir framework/evidence/W-028/soak-accel`
- 门禁：≥7,200 s、≥24,770 cycles、warmup 完整、RSS/fd/线程阈值不变、
  lifecycle PASS、无 cycle error。
- 产物：`soak-accel/soak-<stamp>.{json,md}`、`logs/`、`provenance.txt`
  （HEAD、`target/debug/wrone` SHA-256、开始/结束时间）；监督脚本
  `soak-accel/supervisor.sh` 由用户 crontab 每分钟调用，宿主重启后自动
  归档中断日志并从头重跑，校验通过才写 `~/.local/state/wrone-soak-accel/done`。
- 披露：实际墙钟覆盖是 2 h；8 h 墙钟维度未直接测量。W-032 必须把该项
  打印为 `ADR-017 accelerated soak`，不得写成 “8 h soak PASS”。

### 结果（2026-11-24）

- 连续 **7,200.2 s**、**43,220 cycles**（阈值 7,200 s / 24,770），241 个
  30 s 采样点、5 min warmup 完整；cycle 速率约 6.0/s。
- RSS 基线 15,008 kB → 峰值 15,044 kB（**+0.24%**，限制 <10%）；fd 12 → 12
  （delta 0）；线程 delta 0（限制 +8）；无 cycle error。
- 事件：`state_changed` 146,957、`partial_text`/`final_text` 各 39,291、
  `speaks` 43,220、`config_updates` 4,322、`cancels` 3,929、
  `cancel_races` 6,175。
- 生命周期：daemon 退出 0、未强制 kill、socket/pidfile 删除、残留子进程 0。
- 墙钟连续性：daemon 日志首尾 **7,200.0 s** vs 记录 7,200.2 s，
  slack **-0.2 s**（容差 300 s），运行内无 suspend/重启缺口。
- 来源：`soak-accel/provenance.txt`（start HEAD `875e1e2`、end HEAD
  `92bd2d9`、`target/debug/wrone` sha256 `fcba7d64…`）；`git diff
  bdc5e04..HEAD` 无产品/打包/脚本改动，仍对应冻结源码。
- 校验：
  `python3 framework/evidence/W-028/check_soak.py --min-duration 7200
  --min-cycles 24770 framework/evidence/W-028/soak-accel/soak-20261124-191302.json`
  → PASS；
  `python3 framework/evidence/W-028/check_wallclock.py --json … --daemon-log …`
  → PASS。
- 本次运行的 supervisor 与中断归档：`soak-accel/supervisor.sh`、
  `soak-accel/attempts/20261121-160018/`、`attempts/20261123-120401/`。

## 复现

```bash
bash scripts/soak.sh --duration 2h --interval 30 --warmup 5m --cycle-gap 1
bash scripts/soak.sh --duration 2h --interval 30 --warmup 5m --cycle-gap 0 \
  --out-dir framework/evidence/W-028/soak-accel
bash scripts/fault-inject.sh
WRONE_VM_REBOOT=1 bash framework/evidence/W-028/graphical/run-graphical.sh
bash framework/evidence/W-028/verify.sh
```

`verify.sh` 会跑脚本单测、5-cycle 短烟测、完整 headless 故障套件，校验
`soak-2h/` 与 GA soak（`soak-8h/` 或 ADR-017 的 `soak-accel/`）的
时长/cycle/资源/lifecycle，并校验最新的图形 JSON（4 个场景全 PASS、
每个 check 为 true、`wrone_version` 与工作区版本一致、真实 S3 睡眠
≥2 s）后把它传给 `fault-inject.sh --graphical-evidence`；短烟测不会被
当成时长门禁。GA soak 产物缺失时只打印 `NOT_RUN`，不会伪造 PASS。

## 残余

- ADR-017 加速 soak 的实际墙钟是 2 h；8 h 墙钟未直接测量，纯时间型退化
  只能由后续 1.0.x 补测。
- 真实 GPU 的长时间 VRAM 增长未由 mock soak 采样。绝对 HQ VRAM 见
  W-031；若要关闭本项，需要另跑 `--mode real` 的长稳或提供等效的
  `nvidia-smi` 采样证据。不得把 mock soak 写成 GPU 长稳 PASS。
