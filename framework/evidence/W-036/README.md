# W-036 移除热键配置、托盘手动听写、设置 UI 与打包残留

- owner：ARCH（UI 协助）
- 状态：DONE（2026-11-12）—— 实现与自动门禁 PASS；首次 QA/SEC 复核的
  B1–B4 已在 W-034 修复，B5 文档残留已在本卡修复；ADR-013 已双签，
  F-11/配置冻结面已更新；W-023 真实验收 PASS。
- 日期：2026-11-10
- 分支：`chore/w-036-remove-hotkeys`（基于 W-034 `34b70ec`；本文档修订见分支头）
- 依赖：`feat/w-034-focus-dictation`（提交 `34b70ec`）
- 设计依据：`framework/docs/adr/ADR-013-focus-triggered-dictation.md`

## 交付内容

Wrone 的唯一自动听写入口是“Wrone 为当前 IBus 输入法时的输入框焦点”。
本卡清理 ADR-013 取代的配置、设置 UI、托盘入口、打包与文档残留：

- 删除 `WroneConfig.hotkeys` 与 `HotkeyConfig`。
- 删除设置窗口的 Hotkeys 组与四个热键字段；设置页固定为 6 组。
- 托盘删除 `StartDictation` / `StopDictation` 菜单项；保留朗读选中文本、
  停止朗读、设置、退出与状态显示。托盘图标单击不再开始听写。
- 删除 `packaging/dev.wrone.Wrone.desktop` 及打包/安装中的引用；`.deb`
  不再安装 desktop entry。
- 删除 `packaging/config.toml.example` 的 `[hotkeys]` 表。
- 更新 README、CAPABILITY_MAP、PROJECT-000 文档与 ADR-001 的触发方式说明。
- `wrone daemon --no-hotkeys` 保留为帮助中隐藏的兼容 no-op。

旧 `config.toml` 中的 `[hotkeys]` 不会导致启动失败（serde 默认忽略未知字段），
但 `wrone config list` 不再显示该表，`wrone config set hotkeys.*` 返回
`unknown config key`。保存配置时未知表会被丢弃。

`framework/freeze/FROZEN-baseline.yaml` 已于 2026-11-12 按 ADR-013 更新：
F-11 替换为聚焦触发与焦点安全条款，`contracts.config.keys_frozen` 中的
`hotkeys.toggle_dictation` 已删除。

## 验收断言映射

| # | 断言 | 结果 | 证据 |
|---|---|---|---|
| 1 | 源码/脚本/示例配置无 `HotkeyConfig`、`hotkeys`、`GlobalShortcuts`、`dev.wrone.Wrone` 残留（历史证据/ADR/任务卡除外） | PASS | `logs/residue-scan.log`：`HotkeyConfig`、`dev.wrone.Wrone` 均为 `(none)`；`GlobalShortcuts` 只出现在“不注册”的说明句；`hotkeys` 只出现在兼容 no-op、旧配置兼容测试与否定断言；`packaging/config.toml.example` 无该表 |
| 2 | 含 `[hotkeys]` 的旧配置可加载；`config list` 不显示；`config set hotkeys.*` 返回未知键错误 | PASS | `logs/foundation-legacy-config.log` → `legacy_hotkeys_table_is_ignored_and_unknown_to_dotted_paths`；`logs/cli-legacy-config.log` → `legacy_hotkeys_table_is_tolerated_but_not_part_of_the_config_contract` |
| 3 | 设置窗口/设置模型为 6 组，无 Hotkeys 字段；单测与 GUI 构建通过 | PASS | `logs/settings-groups.log` → `settings_groups_are_six_and_have_no_hotkeys_group`；`logs/ui-tests.log`；`logs/build-gui.log` 构建真实 GTK4/libadwaita `wrone-settings` 成功 |
| 4 | 托盘无“开始/停止听写”；朗读/停止朗读/设置/退出可执行；`.deb` 不再安装 `.desktop`；VM 干净重装后 `dpkg -L` 无 desktop 条目 | PASS | `logs/tray-menu.log`、`logs/tray-dbus.log`；`logs/dpkg-contents.log`：`dpkg-deb --contents` 中 `desktop|applications` 为 `(none)`；`logs/vm-install.log`：VM `dpkg -L wrone` 无 `.desktop`/`applications`；`logs/vm-doctor.log`：`doctor` 退出码 0、`config list` 无 hotkey 键、`/usr/share/applications` 无 wrone 条目 |
| 5 | `--no-hotkeys` 仍被接受但不产生 portal/热键行为，帮助文本默认不显示 | PASS | `logs/workspace-tests.log` → `no_hotkeys_flag_is_accepted_but_hidden_from_help`；`verify-all.log` 中安全审计使用该参数启动 daemon |
| 6 | ADR-013 双签后 F-11/配置契约与 ADR 一致 | PASS（2026-11-12 已签） | `framework/freeze/FROZEN-baseline.yaml` version 2：F-11 已替换为聚焦触发与焦点安全，`hotkeys.toggle_dictation` 已从 `keys_frozen` 删除；SEC 复核见 `framework/evidence/W-023/sec-review.md` |
| 7 | 全量门禁通过；文档不再宣称全局快捷键 | PASS | `verify-fmt.log`、`verify-clippy.log`、`logs/workspace-tests.log`、`verify-all.log`（`PASS=14 FAIL=0 NOT_RUN=0`）；`logs/docs-hotkey-scan.log`：README 已含聚焦使用/`ContentType`/VAD 关闭/无手动听写说明，RELEASE-NOTES 把 preview.2 热键路径标为历史制品并增加当前源码触发方式，残留的 `Ctrl+Alt+Space` 只出现在明确的历史段落 |

### 测试计数

- `cargo test --workspace`：274 passed，0 failed，退出码 0。
- `cargo test -p wrone-ui`：tray 5 + 2 个 D-Bus 测试、settings 目标测试全部
  通过，退出码 0。
- `cargo fmt --all -- --check`：退出码 0。
- `cargo clippy --workspace --all-targets -- -D warnings`：退出码 0。
- `bash scripts/verify-all.sh`：`PASS=14 FAIL=0 NOT_RUN=0`，退出码 0。
- `bash scripts/build-gui.sh --debug`：真实 GTK4/libadwaita 构建成功，退出码 0。
- `WRONE_VERSION=0.2.0-preview.2-w036-local bash scripts/package-deb.sh --force`：
  真实 `.deb` 构建成功，退出码 0；本地验证构建 SHA-256 为
  `77cb5266223a972c200d8a49892077519341addbf174593b56d385deb1058e73`，
  保存在 `dist/wrone_0.2.0-preview.2-w036-local_amd64.deb`（包内版本
  `0.2.0-preview.2-w036-local`）。该构建包含 W-034 焦点竞态修复。
- 发布制品与本地验证构建隔离：`package-deb.sh` 默认拒绝覆盖已有制品，
  本卡使用独立的 `-w036-local` 版本号。2026-11-11 的旧验证命令曾无保护地
  覆盖 `dist/wrone_0.2.0-preview.2_amd64.deb`；该制品已从 `02d46ac7`
  重切，新哈希见 `dist/SHA256SUMS` 与
  `framework/evidence/_gates/preview2-artifact-incident-20261111.md`。
- 验证 VM `wrone-vm`（2026-11-09 的 multipass 环境）：`sudo dpkg -r wrone`
  后干净重装新 `.deb` 成功；`dpkg -L wrone` 无 desktop/applications 条目；
  `wrone doctor` 退出码 0（仅 IBus bus 连接告警），`wrone config list`
  无 hotkey 键。

## 首次复核 B5：文档残留修复

首次独立 QA/SEC 复核在 B1–B4 的代码缺陷之外指出 B5：README 与
RELEASE-NOTES 仍宣称全局热键和托盘手动听写，且没有说明聚焦触发的使用方式、
`ContentType` 排除边界与 VAD 关闭时的行为。本卡补充：

- README 新增“使用：聚焦自动听写（ADR-013）”：选为当前 IBus 输入法后，
  可编辑输入框聚焦即开麦；不注册快捷键；`Esc` 只取消当前听写。
- README 明示 `PASSWORD` / `PIN` / `TERMINAL` 与 `PRIVATE` / `HIDDEN_TEXT`
  排除，以及客户端从未上报 `ContentType` 时无法区分、需要切回其他输入法的
  已知边界。
- README 明示 VAD 关闭时 Focus 模式仍使用 3 秒能量门限；检测到语音后按既有
  语义录到最长录音上限，不把 3 秒当硬截断。
- README 托盘菜单改为“朗读选区 / 停止朗读 / 设置 / 退出”，明确不提供手动
  开始/停止听写；选区采集未实现时菜单动作显式失败。
- RELEASE-NOTES 把 preview.2 的 `Ctrl+Alt+Space` 验证与热键触发明确标为
  **历史制品**行为，并新增“当前源码（未发布）的触发方式”；已知限制表移除
  对当前源码不适用的物理热键项，加入 W-023 真实 Wayland 聚焦验收与
  ADR-013 双签阻塞项。preview.2 的已发布哈希与“唯一可分发预览制品”地位
  不变。

## 已知边界与未完成项

- **ADR-013 已双签（2026-11-12）**：F-11 与配置冻结面已按 ADR 更新，
  `hotkeys.toggle_dictation` 已从 `keys_frozen` 删除；本卡可关门。SEC 复核见
  `framework/evidence/W-023/sec-review.md`。
- **真实 Wayland 验收（W-023）已通过**：KVM guest 的 GNOME Wayland 会话
  验证了聚焦触发、密码/PIN/终端排除、preedit/提交与 140 次切换矩阵；
  0 次观察到跨应用插入，残余边界见 `framework/evidence/W-023/`。使用虚拟
  PipeWire 声源，物理麦克风/噪声环境仍为 `NOT_RUN`。
- **旧 `[hotkeys]` 被静默忽略**：不迁移、不告警；这是 ADR-013 的兼容策略。
  需要用户主动删除旧表才能让文件与 `config list` 完全一致。
- **GUI 仅编译与模型单测**：没有在本机真实桌面点击 6 组页面；W-022 的真实
  GNOME 视觉/键盘/Orca 验收仍为 `NOT_RUN`。
- **发布制品隔离**：本卡不重新定义 preview.2；本地 W-036 验证构建单独保存为
  `dist/wrone_0.2.0-preview.2-w036-local_amd64.deb`，包内版本
  `0.2.0-preview.2-w036-local`。2026-11-11 旧命令误覆盖发布路径后，
  preview.2 已从 `02d46ac7` 重切，新 SHA-256 为
  `cfeea47c…f0350`；事故与防护见
  `framework/evidence/_gates/preview2-artifact-incident-20261111.md`。
