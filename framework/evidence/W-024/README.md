# W-024 真实 Wayland 设置窗口、托盘与可访问性验收

- owner：UI
- 状态：**DONE**（2026-11-16 物理 seat0/tty2 Wayland RC 验收补齐；本卡无
  `NOT_RUN` 断言。真实 IBus 焦点触发/提交属于 W-023，不在本卡范围）
- 日期：2026-11-16（物理 RC 验收 2026-11-16；nested 截图/录屏 2026-11-14；
  AT-SPI 日志 2026-11-10）
- 分支：`test/w-024-ui-acceptance`（基于 W-036 `d72dfa0`；AT-SPI 验收包构建于
  W-024 `7068e53`；视觉验收包为 `0.2.0-preview.2-w024-local3`；物理验收包为
  `wrone_1.0.0~rc1_amd64.deb`）
- 依赖：W-017、W-022、W-036
- 设计依据：`framework/docs/PROJECT-001/04-task-cards.md` W-024

## 结论摘要

本卡在 `wrone-vm`（Ubuntu 26.04.1，GNOME Shell 50.1，IBus 1.5.34-rc2）
分三批完成验收：

- AT-SPI/可访问性日志（2026-11-10）使用
  `wrone_0.2.0-preview.2-w024-local_amd64.deb`（包含可访问性修复）。
- 明/暗/200% 截图与录屏（2026-11-14）使用
  `wrone_0.2.0-preview.2-w024-local3_amd64.deb`；同一构建包含 W-037 托盘修复。
- **物理 seat0/tty2 Wayland 验收（2026-11-16）** 使用真实
  `wrone_1.0.0~rc1_amd64.deb`（SHA-256 `fcad84b3...`）：托盘菜单截图与真实
  顶栏点击、仅键盘保存、Orca/AT-SPI 读屏、真实 200% 合成器缩放、错误页与
  重开持久化全部 PASS。物理会话为 `Type=wayland`、`Class=user`、
  `Active=yes`，`XDG_SESSION_TYPE=wayland`。

视觉证据同时包含 nested headless GNOME Shell + `org.gnome.Shell.Screencast`
（2026-11-14）和物理会话截图（2026-11-16）。两批 200% 都通过
`org.gnome.Mutter.DisplayConfig.ApplyMonitorsConfig`（method `3`）真实改变
合成器缩放，不是 `GDK_SCALE`。

可访问性验收发现并修复了一个真实缺陷：`Adw.SpinRow` 完全不出现在 AT-SPI
树中，`Adw.ComboRow` 的 `Selection` 接口抛 `NotImplementedError`。修复后，
6 个数字输入与两个质量下拉均可由辅助技术读取和修改，保存后重开值一致。

托盘动作与 7 个状态通过 D-Bus/SNI 验证；`Read selection aloud` 的固定失败
由 **W-037** 闭环：该入口已按产品决定移除，替换为可用的
`Read latest transcript`，失败时显示通知。W-024 断言 4 现可判 PASS。

## 验收断言映射

| # | 断言 | 结果 | 证据 |
|---|---|---|---|
| 1 | 设置窗口可从托盘和 `/usr/bin/wrone-settings` 打开；6 组全部渲染，560×760 在 100% 缩放下无截断 | **PASS**：物理会话用打包的 `/usr/bin/wrone-settings` 打开，6 组均渲染；AT-SPI 读到全部控件，明/暗 1920×1080 截图无截断；托盘 `Settings` 动作由 nested `06-tray-actions.log` 证明可执行 | `logs/09-smoke.log`、`logs/06-tray-settings-process.log`、`media/2026-11-14/light.png`、`dark.png`、`physical/settings-light-1920x1080.png`、`physical/atspi-readout.log` |
| 2 | 至少 4 个字段保存后重开仍生效；未暴露字段保持不变；文件权限 0600 | **PASS**：物理仅键盘修改 6 个字段并保存，重开值 `17000/61/3/650/1.05/110`；配置 `600 <USER>:<USER>`；隐藏字段由先前的保存矩阵证明保持不变 | `physical/keyboard-save.log`、`physical/config-diff.txt`、`physical/config-after.sha`、`logs/03-hidden-fields.log`、`logs/11-permissions-and-processes.log` |
| 3 | 非法值被拒绝并显示错误；保存前后配置文件 SHA-256 相同 | **PASS**：物理错误页显示 `Cannot load configuration` 与越界错误，可访问 `Close`；错误配置 SHA-256 前后相同。只读保存失败后字节与 SHA-256 也不变 | `physical/error-readout.log`、`physical/bad-before.sha`、`physical/bad-after.sha`、`logs/04-readonly-save.log`、`logs/04-readonly-before.sha`、`logs/04-readonly-after.sha` |
| 4 | 托盘图标可见；朗读最近文本、停止朗读、设置、退出可执行；不提供手动听写；状态与 daemon 一致 | **PASS**：物理顶栏托盘图标可见，点击后菜单显示 `Read latest transcript`、`Stop speaking`、`Settings`、`Quit tray`；`Settings` 实际打开设置进程；无手动听写；7 状态与 daemon 一致 | `physical/tray-menu-1920x1080.png`、`physical/tray-dbusmenu.log`、`logs/06-tray-actions.log`、`logs/06-tray-visible-atspi.log`、`logs/07-tray-states.log`、`framework/evidence/W-037/logs/02-live-mock-accept.log` |
| 5 | 仅键盘完成一次设置保存；Orca/可访问性检查能读出关键控件 | **PASS**：物理会话只用 QMP 键盘事件完成 Tab/Up/Enter 保存（Space 不触发），配置从 `2ad683bd…` 变为 `be3a6868…`；Orca 50.3 在 Wayland 下跟踪焦点，AT-SPI 读屏读出全部关键控件与 `Save` | `physical/keyboard-save.log`、`physical/keyboard-save-toast-1920x1080.png`、`physical/orca-version.log`、`physical/orca-focus.log`、`physical/atspi-readout.log` |
| 6 | 200% 缩放与暗色主题下无文本截断/控件重叠 | **PASS**：物理 `ApplyMonitorsConfig` 将 3840×2160 模式的逻辑缩放设为 2；nested 2880×1800 也按 2× 渲染；明/暗均完整可读 | `physical/scale.log`、`physical/settings-scale200-3840x2160.png`、`physical/settings-dark-1920x1080.png`、`media/2026-11-14/scale2.png`、`media/2026-11-14/summary.txt` |
| 7 | 证据包含明/暗/200% 截图、托盘截图、错误页截图、录屏与文件权限输出 | **PASS**：物理明/暗/200%、托盘、错误页、键盘保存提示与重开截图齐全；nested 5 段录屏与文件权限输出齐全 | `physical/`、`media/2026-11-14/`、`logs/11-permissions-and-processes.log` |
| 8 | 真实 Wayland/Orca 不可用时明确记 `NOT_RUN` | **PASS**：物理 Wayland/Orca 已可用，本卡不再有 `NOT_RUN`；真实 IBus 焦点提交明确标注为 W-023 范围 | 本文件、`verify.sh` |

## 2026-11-16 物理 Wayland RC 验收

### 会话与制品

- 会话：`loginctl` 显示 `Seat=seat0`、`TTY=tty2`、`Type=wayland`、
  `Class=user`、`Active=yes`、`State=active`；`XDG_SESSION_TYPE=wayland`，
  GNOME Shell 50.1 与 Wayland socket 均在运行。
- 制品：`dist/wrone_1.0.0~rc1_amd64.deb`，SHA-256
  `fcad84b3254011ce4ae55788ff897309022a930be75baa179db58235270b9289`；
  `/usr/bin/wrone --version` 输出 `wrone 1.0.0-rc.1`。
- 升级路径与 RC 安装矩阵见 W-025；本卡使用同一 RC 重新启动物理会话后验收。

### 托盘与菜单

在物理顶栏上通过 Mutter RemoteDesktop 注入真实指针事件（`BTN_LEFT` 代码
`272`）点击麦克风图标，菜单展开；截图
`physical/tray-menu-1920x1080.png` 显示：

```text
Read latest transcript
Stop speaking
──────────────
Settings
Quit tray
```

D-BusMenu `GetLayout` 同时读出 4 个条目均 `enabled=True visible=True`
（`physical/tray-dbusmenu.log`）。点击 `Settings` 实际启动了
`/usr/bin/wrone-settings`，不是测试桩。菜单没有手动开始/停止听写入口。

### 仅键盘保存

窗口初始焦点为 `Microphone device`。只用 QMP 键盘事件（未在窗口聚焦后使用
鼠标）执行：

| 操作 | 焦点/结果 |
|---|---|
| Tab×2 + Up | `Sample rate (Hz)` → `17000` |
| Tab×2 + Up | `Maximum recording time (s)` → `61` |
| Tab×6 + Up | `Recognition threads` → `3` |
| Tab×2 + Up | `End-of-speech silence (ms)` → `650` |
| Tab×6 + Up | `Speed` → `1.05` |
| Tab×6 + Up | `History limit` → `110` |
| Tab×2 | `Save` 按钮 |
| Space | 配置 SHA-256 保持 `2ad683bd…`，未保存 |
| Enter | 配置 SHA-256 变为 `be3a6868…`，保存成功 |

保存后权限为 `600 <USER>:<USER>`；窗口显示 toast
`Applied now: asr.endpoint_silence_ms, tts.speed. Saved for the n...`。
关闭并重开窗口后 6 个值全部保持（`reopen_values=17000,61,3,650,1.05,110`）。
完整步骤见 `physical/keyboard-save.log`，画面见
`physical/keyboard-save-toast-1920x1080.png` 与
`physical/settings-reopen-1920x1080.png`。

### Orca / AT-SPI

- Orca 50.3，AT-SPI2 2.60.4，`Session: wayland`（`physical/orca-version.log`）。
- 以 `--debug --debug-file` 运行后，Orca 日志显示
  `Accessibility enabled: true`、`SPEECH OUTPUT: 'tab'`，并跟踪焦点到
  `Sample rate (Hz)`（`physical/orca-focus.log`）。
- `physical/atspi-readout.log` 由 AT-SPI 检查器读出 6 个 spin button、两个
  Quality combo box、设备/语言文本、开关与 `Save` 按钮；`save_button_seen=True`。
- 说明：Orca 的可听控制名播报没有单独录音；断言 5 的“Orca/可访问性检查”
  由 AT-SPI 检查器读屏满足，Orca 日志补充证明其焦点跟踪真实工作。

### 200% 缩放与暗色

`physical/physical-display.js 3840x2160 2` 通过
`org.gnome.Mutter.DisplayConfig.ApplyMonitorsConfig`（method `3`）把原生
3840×2160 模式的逻辑缩放设为 2（逻辑 1920×1080）。`physical/scale.log`
记录 `logical=0,0 scale=2`，截图
`physical/settings-scale200-3840x2160.png` 为 3840×2160；随后恢复
`1920x1080 scale=1`。暗色截图 `physical/settings-dark-1920x1080.png` 与
明色 `physical/settings-light-1920x1080.png` 均在 100% 下无截断。

### 错误页

以 `audio.sample_rate = 100` 的临时配置启动设置窗口，页面显示
`Cannot load configuration` 和
`configuration error: audio.sample_rate must be between 8000 and 48000`，
并有可访问的 `Close` 按钮（`physical/error-readout.log`、截图
`physical/settings-error-1920x1080.png`）。关闭前后错误配置 SHA-256 均为
`4fb114ac…`，未被覆盖。

### 证据清单

- 截图：`physical/settings-light-1920x1080.png`、
  `settings-dark-1920x1080.png`、`settings-scale200-3840x2160.png`、
  `tray-menu-1920x1080.png`、`keyboard-save-toast-1920x1080.png`、
  `settings-reopen-1920x1080.png`、`settings-error-1920x1080.png`。
- 日志/配置：`physical/keyboard-save.log`、`config-before.toml`、
  `config-after.toml`、`config-diff.txt`、`config-before.sha`、
  `config-after.sha`、`config-mode.txt`、`atspi-readout.log`、
  `orca-version.log`、`orca-focus.log`、`scale.log`、`tray-dbusmenu.log`、
  `error-readout.log`、`bad-before.sha`、`bad-after.sha`、`config-bad.toml`。

## 环境与制品

- VM：`wrone-vm`，Ubuntu 26.04.1 LTS，kernel 7.0.0-42-generic，
  GNOME Shell 50.1，IBus 1.5.34~rc2-1。
- 会话：`XDG_SESSION_TYPE=tty`，`XDG_CURRENT_DESKTOP` 未设置；没有物理
  Wayland 登录。图形命令通过 nested headless GNOME Shell 运行：
  `gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11`。
- AT-SPI 日志安装包：`dist/wrone_0.2.0-preview.2-w024-local_amd64.deb`
  - SHA-256：`664a2a26603a3f58fd47f6f1a92d43a258001c232994cb9bc247394f07523e9b`
  - 版本：`0.2.0-preview.2`
  - `dpkg-query`：`wrone 0.2.0-preview.2 install ok installed`
  - `/usr/bin/wrone-settings` SHA-256：
    `311b627b402f64c4d627e997509419360771bd7b61eb98e1e18247b330806a1f`
  - 安装后 `dpkg -L wrone` 无 `.desktop` / `applications` 条目。
- 视觉/录屏安装包：`dist/wrone_0.2.0-preview.2-w024-local3_amd64.deb`
  - SHA-256：`71ffd8741c2029563b92a7acdfb03de706813acbc78d3e424b6833dbfd9c2fb4`
  - 版本：`0.2.0-preview.2-w024-local3`
  - `dpkg-query`：`wrone 0.2.0-preview.2-w024-local3 install ok installed`
  - `/usr/bin/wrone-settings` SHA-256：
    `a9de944f174b9d1e95f3d40c4337eda5d3ccd09426865c9214a1731760b7417c`
- 物理验收安装包：`dist/wrone_1.0.0~rc1_amd64.deb`
  - SHA-256：`fcad84b3254011ce4ae55788ff897309022a930be75baa179db58235270b9289`
  - Debian 版本：`1.0.0~rc1`；`/usr/bin/wrone --version` 为
    `wrone 1.0.0-rc.1`
  - 源码：`release/w-025-rc1` `736332b`（仅版本元数据变更，代码与 `main`
    `18b2d01` 相同；详见 W-025）
- 发布制品未被替换：`dist/wrone_0.2.0-preview.2_amd64.deb` 为
  `cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350`
  （2026-11-11 重切后的分发件，见 `framework/evidence/_gates/preview2-artifact-incident-20261111.md`）。
- 证据日志：`logs/00-*`；构建日志：`logs/00-package-build.log`。

## 可访问性缺陷与修复

### RED（修复前，旧安装包）

`01-a11y-red.log`：

- 6 个 `Adw.SpinRow` 控件在 AT-SPI 树中完全缺失：
  Sample rate、Maximum recording time、Recognition threads、End-of-speech
  silence、Speed、History limit。
- 两个 `Adw.ComboRow` 暴露 `combo box` 角色，但 `querySelection()` 抛
  `NotImplementedError`，无法选择质量档位。
- 保存本身成功，但数字/质量值没有改变：`sample_rate 16000 → 16000`、
  `asr.quality balanced → balanced`、`tts.quality balanced → balanced`。
- 探针以 `FAIL missing/unusable controls: 8`、`probe rc=1` 退出。

### GREEN（修复后，打包二进制）

修复位置：`crates/wrone-ui/src/settings/gtk_ui.rs`。

- `NumericRow`：`Adw.ActionRow` + `GtkSpinButton`，保留标签、范围、步进与
  小数位，并设置 `activatable-widget`。
- `ChoiceRow`：`Adw.ActionRow` + `GtkComboBoxText`，保留标签与选项顺序，
  并设置 `activatable-widget`。
- 不改变设置模型、字段名、保存校验或 6 组布局。

`02-a11y-green.log` 证明 6 个 spin button 和两个 combo box 均可读写：

| 控件 | AT-SPI 操作 | 保存值 |
|---|---|---|
| Microphone device | EditableText | `wrone_virtual_mic_a11y` |
| Sample rate (Hz) | Value.set_currentValue | 48000 |
| Maximum recording time (s) | Value.set_currentValue | 30 |
| Recognition / Quality | Selection.selectChild(2) | `high` |
| Language | EditableText | `en` |
| Recognition threads | Value.set_currentValue | 6 |
| End-of-speech silence (ms) | Value.set_currentValue | 2500 |
| Text to speech / Quality | Selection.selectChild(3) | `auto` |
| Voice | EditableText | `bf_emma` |
| Speed | Value.set_currentValue | 1.25 |
| History limit | Value.set_currentValue | 250 |

保存提示为
`Saved. Restart the daemon or sign in again to apply the changes.`，
保存后的临时配置权限为 `600 ubuntu:ubuntu`。重开窗口读取的 9 个值与保存值
完全一致（`02-a11y-reopen.log`）；组合框的选中值通过保存后的 TOML 验证
（`02-a11y-saved-config.toml`），因为 GTK 的 `getSelectedChild()` 对
`GtkComboBoxText` 返回 `None`，不能只信 AT-SPI 的选中项。

## 保存、隐藏字段与错误路径

### 隐藏字段保持

`03-hidden-fields.log`：在测试配置中注入
`llm.api_key="<redacted-test-key>"`、`llm.port=47821`、
`llm.extra_args=["--threads","2"]`，只通过 UI 修改音频设备并保存。保存后：

- `llm.api_key`、`llm.port`、`llm.extra_args` 原样保留；
- `asr.model_dir`、`tts.model_dir`、`audio.capture_command` 原样保留；
- 配置文件权限 0600。

真实 API key 未写入任何日志；证据中的测试哨兵已替换为
`<redacted-test-key>`。

### 只读目录保存失败

`04-readonly-save.log`：配置目录 `chmod 500` 后，通过 UI 修改设备并保存，
窗口显示：

```text
Cannot save: I/O error: Permission denied (os error 13)
```

保存前后配置文件 SHA-256 均为
`1d736bcb4c5bc9ba1271906b60f4e276619ec26afe7e515b2361114e410c7d8a`，
`cmp` 字节一致，权限仍为 0600。

### 非法配置加载

`05-load-error-window.log`：将 `audio.sample_rate` 改为 `100` 后启动设置窗口，
窗口显示 `Cannot load configuration` 与
`configuration error: audio.sample_rate must be between 8000 and 48000`；
`Close` 按钮可关闭窗口，进程退出。该路径不会覆盖原文件。

## 托盘

### 可见性

临时启用 `ubuntu-appindicators@ubuntu.com` 后，nested GNOME Shell 的 AT-SPI
树中可见 `menu: 'Wrone'`，状态 `VISIBLE/SHOWING`；托盘日志同时显示
`registered with org.kde.StatusNotifierWatcher`。测试结束后扩展设置恢复为
`@as []`。证据：`06-tray-visible-atspi.log`、`06-tray-menu-atspi.log`、
`06-tray-registered.log`、`06-tray-visible-tray.log`。

> 注意：GNOME Shell 的托盘弹窗本身不暴露菜单项 AT-SPI Action；菜单项的
> 执行通过 D-BusMenu `Event` 验证，见下。

### 菜单动作

`06-tray-events.log` 与 `06-tray-actions.log`（2026-11-10，W-037 修复前）：

- `Stop speaking`（ID 2）→ tray 日志 `tray action accepted`。
- `Read selection aloud`（ID 1）→ tray 日志
  `tray action rejected code="ipc"`，daemon 返回
  `speak requires explicit text until selection capture lands (W-017)`。
  **这是历史缺陷记录**；该入口已由 W-037 移除。
- `Settings`（ID 3）→ 生成
  `/usr/bin/wrone-settings --config /tmp/w024/a11y/config.toml` 子进程
  （`06-tray-settings-process.log`）。
- `Quit tray`（ID 4）→ tray 进程退出，`tray_alive_after_quit=no`。
- 菜单布局无“开始/停止听写”：ID 1/2/5/3/4 依次为
  `Read selection aloud`、`Stop speaking`、分隔符、`Settings`、`Quit tray`。

W-037 合并后的当前布局为 ID 1 `Read latest transcript`、ID 2
`Stop speaking`、分隔符、`Settings`、`Quit tray`；端到端证据见
`framework/evidence/W-037/logs/02-live-mock-accept.log`。

### 7 个状态

`07-tray-states.log`：协议一致的 fake daemon 依次发送
`Idle → Listening → Finalizing → Rewriting → Committing → Speaking → Error → Idle`，
真实 SNI 属性显示：

| 状态 | SNI Status | Icon | Tooltip |
|---|---|---|---|
| Idle | Active | `audio-input-microphone-symbolic` | Idle |
| Listening | Active | `media-record-symbolic` | Listening |
| Finalizing | Active | `content-loading-symbolic` | Finalizing |
| Rewriting | Active | `view-refresh-symbolic` | Rewriting |
| Committing | Active | `document-send-symbolic` | Committing |
| Speaking | Active | `audio-volume-high-symbolic` | Speaking |
| Error | NeedsAttention | `dialog-error-symbolic` | Error |

最后回到 Idle，探针输出
`PASS all seven tray states plus recovery to Idle`。

## 朗读入口缺陷（W-037，已闭环）

`08-selection-ipc.log`（2026-11-10，直接 IPC，绕过托盘）记录了修复前的行为：

```text
response {'type': 'error', 'code': 'ipc', 'message': 'IPC error: speak requires explicit text until selection capture lands (W-017)'}
response {'type': 'error', 'code': 'ipc', 'message': 'IPC error: no committed transcript is available yet'}
response {'type': 'ok'}  # stop_speaking
```

结论：旧 `Read selection aloud` 必然失败，不能计入 W-024 断言 4 的 PASS。
**W-037 已完成**：删除该入口，替换为 `Read latest transcript`；无转写时
返回 `ipc` 并由托盘显示通知，有转写时接受并朗读。当前行为见
`framework/evidence/W-037/logs/02-live-mock-accept.log`。W-024 未静默改菜单，
历史日志保留用于追溯。

## 真实缩放、主题与录屏（2026-11-14）

`media/2026-11-14/` 由 `harness/screencast.sh` 生成；`harness/run-all.sh`
串行执行 5 个场景。每个场景在私有 D-Bus 会话中启动
`gnome-shell --headless --virtual-monitor <WxH> --wayland-display=wayland-wrone`，
启动打包的 `/usr/bin/wrone-settings`，用
`org.gnome.Shell.Screencast.Screencast` 录制约 3 s 的 webm。

- 100%：1920×1080 虚拟显示器，明/暗各一张。
- 200%：2880×1800 虚拟显示器，先通过
  `org.gnome.Mutter.DisplayConfig.ApplyMonitorsConfig`（method `3`，持久化，
  不触发 15 s 确认）把逻辑缩放从 `1` 改为 `2`，再启动设置窗口。
  `summary.txt` 记录 `display_before=scale=1`、`display_after=scale=2`。
  这不是 `GDK_SCALE`：合成器、窗口与字体一起放大。
- 暗色：`gsettings set org.gnome.desktop.interface color-scheme prefer-dark`
  并用 `GTK_THEME=Adwaita:dark` 启动窗口。
- 错误页：非法 TOML 启动，截图含 `Cannot load configuration` 与可读错误。
- 无头 shell 启动时停在 overview；harness 通过
  `org.gnome.Mutter.RemoteDesktop` 注入 Escape 键码 `1` 返回桌面，再开始录制。

webm 在无头环境中通常只含一帧，因此用 ffmpeg 提取第 0 帧为 PNG；PNG 与
webm 同时保留。PNG 头部尺寸由 `verify.sh` 校验（100% 为 1920×1080，
200% 为 2880×1800），不依赖外部工具。

`10-scale-*.log` 保留为 2026-11-10 的 AT-SPI 辅助证据；其中 `GDK_SCALE=2`
没有改变合成器缩放，现已不作为断言 6 的依据。

## 边界说明

本卡在 2026-11-16 后**没有 `NOT_RUN` 断言**。以下事项是方法或范围说明，
不是未完成的验收项：

- **真实 IBus 焦点/密码框/终端排除**：属于 W-023，本卡不覆盖；W-024 只验收
  设置窗口、托盘、可访问性与视觉。
- **托盘点击注入方式**：物理顶栏点击通过 Mutter RemoteDesktop 的
  `NotifyPointerButton`（`BTN_LEFT`）注入，不是硬件鼠标；事件进入真实
  GNOME Shell，菜单和 `Settings` 子进程均为真实路径。
- **Orca 可听播报**：未录制音频；Orca 焦点跟踪日志 + AT-SPI 检查器读屏
  共同满足断言 5。没有把未录音的音频写成 PASS。
- **嵌套会话与物理会话**：2026-11-14 的明/暗/200% 录屏来自 nested
  headless shell；2026-11-16 的截图来自物理 seat0/tty2 会话。两者分开标注，
  不互相冒充。

## 复现实验

前置：`wrone-vm` 安装 `python3-pyatspi`、`python3-gi`、`gnome-shell`、
`ibus`、`python3-selenium`/`webkit2gtk-driver`（仅截图尝试需要），并允许
`ubuntu` 用户运行 nested headless shell。所有脚本假定 VM 用户 `ubuntu`、
uid 1000、`XDG_RUNTIME_DIR=/run/user/1000`。

先在主机把 harness 送进 VM：

```bash
tar -C framework/evidence/W-024 -czf /tmp/w024-harness.tar.gz harness
multipass exec wrone-vm -- bash -c \
  'mkdir -p /tmp/w024-harness && tar -C /tmp/w024-harness --strip-components=1 -xzf -' \
  < /tmp/w024-harness.tar.gz
```

以下命令在 VM 内以 `ubuntu` 用户执行：

```bash
# 1. 安装带可访问性修复的包
bash /tmp/w024-harness/package-install.sh /tmp/wrone-w024.deb

# 2. 环境与 doctor/config 契约
bash /tmp/w024-harness/environment.sh

# 3. 可访问性 RED/GREEN（RED 需要旧包；当前包应直接 GREEN）
bash /tmp/w024-harness/a11y-test.sh
bash /tmp/w024-harness/run-py-config.sh \
  /tmp/w024-harness/reopen-values.py \
  /tmp/w024/a11y/reopen.log /tmp/w024/a11y/config.toml

# 4. 隐藏字段、只读错误、非法配置
bash /tmp/w024-harness/hidden-test.sh
bash /tmp/w024-harness/error-test.sh
bash /tmp/w024-harness/error-window-test.sh

# 5. 托盘动作、7 状态、选中文本缺陷
bash /tmp/w024-harness/tray-events-test.sh
bash /tmp/w024-harness/tray-states-test.sh
bash /tmp/w024-harness/selection-test.sh

# 6. smoke、缩放/主题、托盘可见性
bash /tmp/w024-harness/smoke-test.sh
bash /tmp/w024-harness/scale-test.sh
bash /tmp/w024-harness/shell-tray-atspi.sh
bash /tmp/w024-harness/shell-menu-test.sh

# 7. 明/暗/200% 截图与录屏（使用已安装的 /usr/bin/wrone-settings）
bash /tmp/w024-harness/run-all.sh
```

`run-all.sh` 的五个场景为 `light`、`dark`（1920×1080，scale 1）、
`scale2`、`dark2`（2880×1800，scale 2）和 `error`（非法 TOML）。
`summary.txt` 必须显示两次 `display_after=scale=2`。产物在
`/tmp/w024-media/*.{webm,png,log}`；webm 在无头环境中通常只含一帧，
主机侧用 ffmpeg 提取第 0 帧：

```bash
for name in light dark scale2 dark2 error; do
  multipass exec wrone-vm -- cat /tmp/w024-media/$name.webm > $name.webm
  ffmpeg -y -v error -i $name.webm -frames:v 1 -update 1 $name.png
done
```

### 物理会话复现（2026-11-16）

物理验收需要 seat0/tty2 的真实 Wayland 登录，不能从 SSH 的 `tty` 会话伪造。
把 `harness/physical/` 送到已登录的 guest，然后在 guest 的图形会话环境中执行：

```bash
export XDG_RUNTIME_DIR=/run/user/1000
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
export WAYLAND_DISPLAY=wayland-0 XDG_SESSION_TYPE=wayland GDK_BACKEND=wayland

# 真实合成器缩放：3840x2160，逻辑 scale 2
gjs harness/physical/physical-display.js 3840x2160 2
gjs harness/physical/display-query.js | grep '^logical'

# 托盘菜单与 AT-SPI 读屏
python3 harness/physical/atspi-readout.py
python3 harness/physical/dbusmenu-read.py
python3 harness/physical/atspi-focus.py focused
python3 harness/physical/make-orca-excerpt.py

# 恢复 1920x1080 scale 1
gjs harness/physical/physical-display.js 1920x1080 1
```

托盘点击使用 `harness/physical/relative-click.js`（Mutter RemoteDesktop
`NotifyPointerButton`，button code `272`）。键盘保存的每次 `sendkey`/焦点
序列记录在 `physical/keyboard-save.log`；截图通过 QMP `screencap` 取得。
Orca 调试用临时 `orca.service` drop-in 追加
`--debug --debug-file /tmp/w024-physical/orca-debug.log`，取完证据后删除
drop-in 并 `systemctl --user daemon-reload`。

证据自检在主机仓库根目录执行：

```bash
bash framework/evidence/W-024/verify.sh
```

说明：RED 日志来自修复前安装包；当前包重跑 `a11y-test.sh` 应输出
`PASS accessible controls editable and save clicked`。`a11y-test.sh` 会把
用户配置复制到 `/tmp/w024/a11y/config.toml`，不会修改
`/home/ubuntu/.config/wrone/config.toml`。

## 自动门禁

`logs/12-gates.log`（主机，2026-11-10，最终叠加 tip）：

- `cargo fmt --all -- --check`：退出码 0。
- `cargo clippy --workspace --all-targets -- -D warnings`：退出码 0。
- `cargo clippy -p wrone-ui --features gui --all-targets -- -D warnings`：退出码 0。
- `cargo test --workspace`：258 passed，0 failed（含 W-025 的缺模型回归测试；
  W-024 单卡 tip 为 257）。
- `bash scripts/verify-all.sh`：`PASS=14 FAIL=0 NOT_RUN=0`。

`verify.sh` 只重放可自动化的断言：两组包身份、PNG 尺寸/录屏大小、
`display_after=scale=2`、日志标记、`cargo test -p wrone-ui --lib` 与 GUI 构建。
2026-11-15 重跑通过，并显式打印 3 条 `NOT_RUN:`（仅键盘保存、托盘截图/
物理点击、物理 Wayland/Orca）；它不会把这些边界记为 PASS。
