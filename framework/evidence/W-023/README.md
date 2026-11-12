# W-023 — 真实 GNOME Wayland 聚焦自动听写验收（KVM 虚拟机）

- 日期：2026-11-11
- 制品：`0.2.0-preview.2-w023d`（本地验收候选，非分发件）
  - 大小 / SHA-256：`11,833,928 B` / `f041fa7cc300bc34dbaf96069def5cd8591a62c208b4abc0fb7e8cd6741e2746`
  - 源码提交：`10471fd`（含 `c14c7f5` 的 ContentType 修复与 FinalText 计时锚点）
  - 分发件 `dist/wrone_0.2.0-preview.2_amd64.deb` 保持 `cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350`，未被本次验收覆盖。
- 结论：焦点自动听写验收 **PASS**（候选 `w023d`，140 次压力矩阵未观察到
  跨应用插入）；F-11 替换条款仍待 SEC 按 ADR-013 签署后才能关闭卡片。

## 环境

| 项目 | 值 |
|---|---|
| 系统 | Ubuntu 26.04.1 LTS（KVM/QEMU 虚拟机） |
| 桌面 | GNOME Shell 50.1，Wayland，seat0 / tty2 |
| IBus | 1.5.34-rc2，stock `ibus-daemon`，`use-global-engine=true` |
| 输入法 | 仅 `wrone`；无全局快捷键 |
| 音频 | PipeWire 虚拟环回 `wrone-vm-sink` → `wrone-vm-mic`（非物理麦克风） |
| ASR | 流式 Zipformer 双语 + SenseVoice 二次识别，均导入并 SHA-256 校验 |
| 模型/服务 | LLM、TTS 关闭；`wrone-daemon`、`wrone-tray` 用户服务 |

采集器经 SSH 进入客户机，SSH 会话的 `XDG_SESSION_TYPE` 是 `tty`；图形会话
类型以 logind 为准：session `70` 为 `Type=wayland`、`Active=yes`、
`Seat=seat0`、`TTY=tty2`，`gnome-shell` 50.1 与 stock `ibus-daemon` 均在该
会话内运行。证据见 `logs/session.txt` 与 `logs/verify-wayland-e2e.log`。

虚拟音频不是伪造：`pw-play` 写入真实 PipeWire sink，`pw-record` 从真实 source
采样；`audio-check.py` 实测 `peak=11970 rms=1554`。物理麦克风只对 W-009 人工
CER 必需，F-11 焦点/提交验收允许虚拟声源（卡片范围）。

## 方法

- 使用 QEMU QMP `sendkey` 注入 Alt+Tab（GNOME Wayland 不支持 `wtype` 的
  virtual-keyboard 协议；`wtype` 实测返回 “Compositor does not support the
  virtual keyboard protocol”）。桥接进程在 runner 容器内监听 TCP，客户机经
  `10.0.2.2:8877` 调用，硬失败而不是静默跳过。
- 仪器化 GTK4 客户端：A = `text`（TextView，记录 IBus 提交），B = `password`，
  P = `pin`，T = `terminal`。矩阵始终只开两个窗口（A+B），排除阶段单独开
  A+P / A+T，避免 GNOME Alt+Tab 在三四个窗口间只循环部分窗口。
- B 必须是密码框：若听写中切到 B，B 自身不会启动新的听写，因此任何落到 B 的
  插入都是真实的跨应用提交，而不是第二个会话的合法提交。
- 真实应用场景另外使用 `gnome-text-editor`（50.1），验证卡片点名的 GNOME
  Text Editor，而不是只用自建客户端。
- `dbus-monitor` 记录 IBus 方法调用/信号；`stress.py` 逐次记录
  `expected_context` / `actual_context` / `commit_emitted` / `inserted_in`。

## 发现的引擎缺陷与修复

在 A → B（密码）→ A 的复测中，引擎不再启动听写。`dbus-monitor` 显示
`FocusInId` 后 IBus 会重放引擎代理缓存的 `ContentType` 突发：

```
Set ContentType (8, 6144)  # PASSWORD | PRIVATE | HIDDEN_TEXT
Set ContentType (8, 0)     # PASSWORD
Set ContentType (0, 0)     # FREE_FORM（新上下文）
```

旧实现把第一个排除值当成终态并清除 pending start，导致之后聚焦普通输入框也
不再开麦。修复：排除值在“尚未允许”时保留 pending，交给 250 ms grace 重新读取
最终缓存；只有“已允许后转为排除”才撤销启动。新增回归测试：

- `stale_excluded_content_type_burst_does_not_block_allowed_focus`
- `excluded_value_after_an_allow_revokes_the_pending_start`

`cargo test -p wrone-ime`：54 个 lib 测试 + 10 个私有 D-Bus 测试通过。

## 验收结果

### 冒烟（`smoke.jsonl`）

| 检查 | 结果 |
|---|---|
| ASCII 共存（输入 `hello`） | PASS |
| 空闲 Escape 交还应用 | PASS |
| 听写中 Escape 取消且无迟到提交 | PASS |
| 静默聚焦约 3 s 回到 Idle | PASS |
| 收尾期 `FocusOut` 不提交到新焦点 | PASS |
| 密码框排除 | PASS |
| PIN 框排除 | PASS |
| 终端排除 | PASS |

### 提交窗口压力矩阵

- 对照组：20/20 提交到 A，全部从 A 插入；提交延迟 p50 `721 ms`、p95 `750 ms`，
  `FinalText` 延迟 p50 `719 ms`、p95 `745 ms`，无切换、无失败。
- 压力组：140 次会话，其中 20 次听写中切换、20 次收尾切换、80 次围绕
  `FinalText` 的 0–240 ms 提交窗口、20 次提交后切换。
- 实测计数：140/140 次切换；`FinalText` 锚定 97 次（其余在 final 前被取消，
  没有 final 时间戳）。`commit` 桶 80 次中 **66 次** 落在 `FinalText` 后
  0–240 ms（≥60，满足卡片阈值）；`post` 桶另有 19 次也在该窗口内；合计 85 次。
  窗口内切换延迟 p50 `112.3 ms`，最小 `1.0 ms`，最大 `237.0 ms`。
- 提交侧：`commit` 桶 77 次发出 `CommitText`、72 次落到 A；`post` 桶 19/19
  落到 A；`finalizing`/`listening` 共 40 次切换全部取消，0 次提交。
- 跨应用插入：**0 次**（B 密码框从未收到任何文本）。
- 迟到 A 插入（`FocusOut` 后）：**0 次**。
- 有 5 次提交信号落在 `FocusOutId` 之前 2.2–5.5 ms（iter 19/26/28/39/45），
  信号已发出但客户端在焦点切换中将其丢弃，任何窗口都没有插入。这是
  ADR-013 次数有界残余的实测外沿：不会跨应用，但可能丢失一次结果。
- 44 次带切换的会话在 final 前被取消/丢弃，没有任何提交（失败关闭）。
- 提交延迟：n=96，p50 `727 ms`，p95 `756 ms`；`FinalText` 延迟 n=97，
  p50 `724 ms`，p95 `750 ms`（查询/信号间隙约 3 ms）。
- 负向控制：20/20 PASS。10 次无焦点（B 密码框保持焦点）全部 `Idle`、0 提交；
  10 次 `CurrentInputContext` 查询超时全部失败关闭——`FinalText` 已就绪
  （707–724 ms）但 0 次 `CommitText`、0 次插入。
- 判据：任一次 B 插入即 `FAIL_CROSS_APP`；任何迟到 A 插入即
  `FAIL_STALE`；零次也只能表述为“140 次中未观察到”，不得写成绝对零残余。

### 切换、进程与真实客户端

- IBus 输入法切换（`logs/engine-switch.txt`）：听写中切到 `xkb:us::eng` 后
  引擎回到 `Idle`，切换后 0 次插入；切回 `wrone` 并重新聚焦 A 后恢复
  `Listening`。trace 中的 2 次 `SetGlobalEngine` 都是该场景用 `ibus engine`
  CLI 主动发起的一次性调用（连接存活 2.3 ms / 24.1 ms），没有长生命周期
  Wrone 进程调用它。
- `pw-record` 生命周期（`logs/pw-record-checks.txt`）：8/8 PASS。空闲不启动；
  聚焦 A 并说话时运行且状态 `Listening`；静默超时后停止并回到 `Idle`；
  密码框聚焦时从不启动。
- GNOME Text Editor（`logs/text-editor.txt`、`logs/text-editor.log`）：
  聚焦到 `Listening` 用时 `205 ms`；停顿后经 IBus 提交，`Ctrl+S` 保存
  63 字节 `这是第一种。第二种叫呃与O always什么意思啊？`；
  `logs/focus-order.txt` 记录了 `FocusIn` → `CommitText` 时间线，且无
  `SetGlobalEngine`。
- IBus 序列化 critical（`logs/ibus-criticals.txt`）：`should not be reached`
  共 52 条，全部为 GNOME `translate_purpose`（PIN/TERMINAL 探测的预期噪声），
  `IBUS_SERIALIZATION_CRITICALS=0`。

### 托盘与截图

- `org.kde.StatusNotifierWatcher` 已注册 Wrone 项，`Status=Active`，
  Idle 图标 `audio-input-microphone-symbolic`，Listening 图标
  `media-record-symbolic`。
- 证据截图：`media/focus-listening.png`、`media/preedit.png`、
  `media/commit.png`、`media/password-excluded.png`、
  `media/pin-excluded.png`、`media/terminal-excluded.png`。
- 真实应用：`media/text-editor-commit.png` + `logs/text-editor.txt`。

人工检查单与证据对应关系：

| 检查项 | 证据 |
|---|---|
| 聚焦文本框出现 preedit、托盘 `Listening` | `media/focus-listening.png`、`media/preedit.png` |
| 停顿后提交到同一窗口 | `media/commit.png`、`media/text-editor-commit.png`、`logs/text-editor.txt` |
| 密码框不开麦、不提交 | `media/password-excluded.png`、`smoke.jsonl` |
| PIN 框不开麦、不提交 | `media/pin-excluded.png`、`smoke.jsonl` |
| 终端（`TERMINAL`）不开麦、不提交 | `media/terminal-excluded.png`、`smoke.jsonl` |
| 静默约 3 s 回到 `Idle` 且无错误弹窗 | `smoke.jsonl`（`silence_timeout`）、`logs/verify-wayland-e2e.log` |
| 听写中按 `Escape` 取消且无迟到提交 | `smoke.jsonl`（`escape_idle` / `escape_cancel`） |
| Wrone 选中时 ASCII 原样输入 | `smoke.jsonl`（`ascii_coexistence`） |
| 听写中切换窗口不提交到新窗口 | `smoke.jsonl`（`focusout_cancel`）、`logs/stress.jsonl` |

## 复现命令

本次使用的客户机脚本完整保存在 `harness/`（`stress.py`、`smoke.py`、
`wrone_harness.py`、`app.py`、`final-checks.sh`、`text-editor-check.sh`、
`engine-switch-check.sh`、`pw-record-check.sh`、`collect-evidence.sh`、
`session-env.sh`，以及 QMP 输入桥 `input-bridge.py` / `vmctl.py`），
在客户机内放到 `~/wrone-assets/guest/` 后按下列命令执行。

在图形会话内（客户机）：

```bash
WRONE_EVIDENCE=~/wrone-evidence bash scripts/verify-wayland-e2e.sh --checklist
```

在仓库根目录（宿主机，验证已落盘证据 + 回归测试）：

```bash
bash framework/evidence/W-023/verify.sh
```

矩阵原始命令（客户机）：

```bash
cd ~/wrone-assets/guest
python3 stress.py control --iterations 20 --out ~/wrone-evidence/logs/controls.jsonl
python3 stress.py stress --final-latency-ms 722 --commit-windows 80 \
  --iterations 140 --listening 20 --finalizing 20 --post-commit 20 \
  --out ~/wrone-evidence/logs/stress.jsonl
python3 stress.py negative --no-focus 10 --timeout 10 \
  --commit-latency-ms 722 --out ~/wrone-evidence/logs/negative.jsonl
bash final-checks.sh          # engine switch、smoke、pw-record 生命周期
bash text-editor-check.sh     # GNOME Text Editor 真实提交
bash collect-evidence.sh      # 打包 session/artifact/engine/criticals/daemon 日志
```

## NOT_RUN / 已知边界

- W-009 人工双语 CER：`NOT_RUN`，没有 20 条真人录音；虚拟环回不能替代。
- 物理麦克风/真实噪声环境：`NOT_RUN`，本机无可用物理输入；F-11 不要求。
- W-024 的 200% 缩放、设置窗口可访问性：不在本卡范围。
- W-037“朗读选中文本”：选择捕获缺失，托盘菜单项仍可能失败；不在本卡范围。
- 零跨应用插入只代表本次 140 次压力运行中未观察到；ADR-013 的
  次数有界残余仍然成立，发布说明必须继续披露。
