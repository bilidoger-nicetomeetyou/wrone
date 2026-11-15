# W-024 真实 Wayland 设置窗口、托盘与可访问性验收

- owner：UI
- 状态：READY（视觉与托盘证据完成；物理 Wayland/Orca、仅键盘保存与托盘截图仍 `NOT_RUN`）
- 日期：2026-11-15（截图/录屏 2026-11-14；AT-SPI 日志 2026-11-10）
- 分支：`test/w-024-ui-acceptance`（基于 W-036 `d72dfa0`；AT-SPI 验收包构建于
  W-024 `7068e53`；视觉验收包为 `0.2.0-preview.2-w024-local3`）
- 依赖：W-017、W-022、W-036
- 设计依据：`framework/docs/PROJECT-001/04-task-cards.md` W-024

## 结论摘要

本卡在 `wrone-vm`（Ubuntu 26.04.1，GNOME Shell 50.1，IBus 1.5.34-rc2）
分两批完成验收：

- AT-SPI/可访问性日志（2026-11-10）使用
  `wrone_0.2.0-preview.2-w024-local_amd64.deb`（包含可访问性修复）。
- 明/暗/200% 截图与录屏（2026-11-14）使用
  `wrone_0.2.0-preview.2-w024-local3_amd64.deb`；同一构建包含 W-037 托盘修复。

该 VM 没有物理图形登录（`XDG_SESSION_TYPE=tty`），因此真实 Wayland 登录、
Orca、仅键盘保存和托盘截图仍按 `NOT_RUN` 记录，绝不记 PASS。视觉证据来自
nested headless GNOME Shell + `org.gnome.Shell.Screencast`，200% 通过
`org.gnome.Mutter.DisplayConfig.ApplyMonitorsConfig` 真实改变合成器缩放，
不是 `GDK_SCALE`。

可访问性验收发现并修复了一个真实缺陷：`Adw.SpinRow` 完全不出现在 AT-SPI
树中，`Adw.ComboRow` 的 `Selection` 接口抛 `NotImplementedError`。修复后，
6 个数字输入与两个质量下拉均可由辅助技术读取和修改，保存后重开值一致。

托盘动作与 7 个状态通过 D-Bus/SNI 验证；`Read selection aloud` 的固定失败
由 **W-037** 闭环：该入口已按产品决定移除，替换为可用的
`Read latest transcript`，失败时显示通知。W-024 断言 4 现可判 PASS。

## 验收断言映射

| # | 断言 | 结果 | 证据 |
|---|---|---|---|
| 1 | 设置窗口可从托盘和 `/usr/bin/wrone-settings` 打开；6 组全部渲染，560×760 在 100% 缩放下无截断 | **PASS**：打开、6 组、100% 帧（1920×1080）与完整窗口截图；未见截断 | `logs/09-smoke.log`、`logs/06-tray-settings-process.log`、`logs/10-scale-normal.log`、`media/2026-11-14/light.png`、`dark.png` |
| 2 | 至少 4 个字段保存后重开仍生效；未暴露字段保持不变；文件权限 0600 | **PASS** | `logs/02-a11y-green.log`、`logs/02-a11y-reopen.log`、`logs/02-a11y-saved-config.toml`、`logs/03-hidden-fields.log`、`logs/11-permissions-and-processes.log` |
| 3 | 非法值被拒绝并显示错误；保存前后配置文件 SHA-256 相同 | **PARTIAL**：非法配置加载被拒绝并显示可读错误；只读保存失败后字节与 SHA-256 不变。所有数字控件被 GTK 范围钳制，UI 内构造不出越界保存值 | `logs/05-load-error-window.log`、`logs/04-readonly-save.log`、`logs/04-readonly-before.sha`、`logs/04-readonly-after.sha` |
| 4 | 托盘图标可见；朗读最近文本、停止朗读、设置、退出可执行；不提供手动听写；状态与 daemon 一致 | **PASS**：图标可见、Stop/Settings/Quit PASS、无手动听写 PASS、7 状态 PASS；`Read latest transcript` 在 W-037 mock 运行中提交前拒绝并通知、提交后接受 | `logs/06-tray-visible-atspi.log`、`logs/06-tray-menu-atspi.log`、`logs/06-tray-actions.log`、`logs/06-tray-settings-process.log`、`logs/07-tray-states.log`、`framework/evidence/W-037/logs/02-live-mock-accept.log` |
| 5 | 仅键盘完成一次设置保存；Orca/可访问性检查能读出关键控件 | **NOT_RUN**：AT-SPI 控件读写 PASS 作为可访问性代理；嵌套 shell 无焦点窗口，RemoteDesktop 键/指针注入未到达窗口，Orca 未运行 | `logs/02-a11y-green.log`（代理）；`NOT_RUN` 见 `verify.sh` |
| 6 | 200% 缩放与暗色主题下无文本截断/控件重叠 | **PASS**：`ApplyMonitorsConfig` 将合成器缩放到 2.0，2880×1800 帧下窗口按 2× 渲染；明/暗均完整可读，无截断或重叠 | `media/2026-11-14/scale2.png`、`dark2.png`、`media/2026-11-14/summary.txt`（`display_before=scale=1` → `display_after=scale=2`） |
| 7 | 证据包含明/暗/200% 截图、托盘截图、错误页截图、录屏与文件权限输出 | **PARTIAL**：明/暗/200% 截图、错误页截图、5 段录屏与文件权限齐全；托盘截图仍缺（AT-SPI/D-BusMenu 证据代替） | `media/2026-11-14/`、`logs/` |
| 8 | 真实 Wayland/Orca 不可用时明确记 `NOT_RUN` | **PASS**：本 README、`verify.sh` 与 `media/README.md` 均明确记录边界 | 本文件、`verify.sh` |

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

## 未完成/`NOT_RUN` 边界

- **物理 Wayland 会话**：`wrone-vm` 只有 GDM greeter，无图形登录；
  nested headless shell 不是真实登录。
- **仅键盘保存**：nested shell 没有聚焦窗口；Mutter RemoteDesktop
  `CreateSession` / `Start` 成功，但注入的 Tab、字符和指针事件未到达
  `wrone-settings`，因此无法证明 Tab/Enter/Ctrl+S 路径。
- **Orca**：未在真实会话中运行；AT-SPI 控件读写只是可访问性代理。
- **托盘截图/物理点击**：托盘可见性通过 AT-SPI 与 D-BusMenu `Event` 验证；
  没有顶栏合成器截图，也没有真实鼠标点击。
- **真实 IBus 焦点/密码框/终端排除**：属于 W-023，本卡不覆盖。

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
