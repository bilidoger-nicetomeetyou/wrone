# W-036 移除热键配置、托盘手动听写、设置 UI 与打包残留

- owner：ARCH（UI 协助）
- 状态：DRAFT —— 实现与自动门禁 PASS；ADR-013 仍为 Proposed，
  等待 QA/SEC 双签后才能关闭本卡并修改 F-11/配置冻结面
- 日期：2026-11-09
- 分支：`chore/w-036-remove-hotkeys`（基于 W-034 `3a4bbf7`；W-036 提交见分支头）
- 依赖：`feat/w-034-focus-dictation`（提交 `3a4bbf7`）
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

`framework/freeze/FROZEN-baseline.yaml` **未修改**。ADR-013 双签前，F-11 与
`contracts.config.keys_frozen` 里的 `hotkeys.toggle_dictation` 保持原样；
本卡不得进入 `DONE`。

## 验收断言映射

| # | 断言 | 结果 | 证据 |
|---|---|---|---|
| 1 | 源码/脚本/示例配置无 `HotkeyConfig`、`hotkeys`、`GlobalShortcuts`、`dev.wrone.Wrone` 残留（历史证据/ADR/任务卡除外） | PASS | `logs/residue-scan.log`：`HotkeyConfig`、`dev.wrone.Wrone` 均为 `(none)`；`GlobalShortcuts` 只出现在“不注册”的说明句；`hotkeys` 只出现在兼容 no-op、旧配置兼容测试与否定断言；`packaging/config.toml.example` 无该表 |
| 2 | 含 `[hotkeys]` 的旧配置可加载；`config list` 不显示；`config set hotkeys.*` 返回未知键错误 | PASS | `logs/foundation-legacy-config.log` → `legacy_hotkeys_table_is_ignored_and_unknown_to_dotted_paths`；`logs/cli-legacy-config.log` → `legacy_hotkeys_table_is_tolerated_but_not_part_of_the_config_contract` |
| 3 | 设置窗口/设置模型为 6 组，无 Hotkeys 字段；单测与 GUI 构建通过 | PASS | `logs/settings-groups.log` → `settings_groups_are_six_and_have_no_hotkeys_group`；`logs/ui-tests.log`；`logs/build-gui.log` 构建真实 GTK4/libadwaita `wrone-settings` 成功 |
| 4 | 托盘无“开始/停止听写”；朗读/停止朗读/设置/退出可执行；`.deb` 不再安装 `.desktop`；VM 干净重装后 `dpkg -L` 无 desktop 条目 | PASS | `logs/tray-menu.log`、`logs/tray-dbus.log`；`logs/dpkg-contents.log`：`dpkg-deb --contents` 中 `desktop|applications` 为 `(none)`；`logs/vm-install.log`：VM `dpkg -L wrone` 无 `.desktop`/`applications`；`logs/vm-doctor.log`：`doctor` 退出码 0、`config list` 无 hotkey 键、`/usr/share/applications` 无 wrone 条目 |
| 5 | `--no-hotkeys` 仍被接受但不产生 portal/热键行为，帮助文本默认不显示 | PASS | `logs/workspace-tests.log` → `no_hotkeys_flag_is_accepted_but_hidden_from_help`；`verify-all.log` 中安全审计使用该参数启动 daemon |
| 6 | ADR-013 双签后 F-11/配置契约与 ADR 一致；未双签时冻结面未改 | PASS（未双签分支） | `logs/freeze-untouched.log`：`git diff -- framework/freeze` 为空；F-11 仍是旧 portal 条款。QA/SEC 签字仍未记录，因此冻结面变更继续阻塞 |
| 7 | 全量门禁通过；文档不再宣称全局快捷键 | PASS | `verify-fmt.log`、`verify-clippy.log`、`logs/workspace-tests.log`、`verify-all.log`（`PASS=14 FAIL=0 NOT_RUN=0`）；README/CAPABILITY_MAP/PROJECT-000 已改为“聚焦自动听写 + 无全局快捷键” |

### 测试计数

- `cargo test --workspace`：248 passed，0 failed，退出码 0。
- `cargo fmt --all -- --check`：退出码 0。
- `cargo clippy --workspace --all-targets -- -D warnings`：退出码 0。
- `bash scripts/verify-all.sh`：`PASS=14 FAIL=0 NOT_RUN=0`，退出码 0。
- `bash scripts/build-gui.sh --debug`：真实 GTK4/libadwaita 构建成功，退出码 0。
- `bash scripts/package-deb.sh`：真实 `.deb` 构建成功，退出码 0；W-036 本地
  验证构建 SHA-256 为
  `3df3c368b3f15652bb5b76708e7d7050523fc5186ea17e4738594e40d313c095`，
  保存在 `dist/wrone_0.2.0-preview.2-w036-local_amd64.deb`。
- 发布制品未替换：`dist/wrone_0.2.0-preview.2_amd64.deb` 已从 VM 恢复为
  preview.2 原始 SHA-256
  `f9b6ccc38c968b5626582694086d29c8d9ddf23cc3b2fbadb057c4ef42162d9b`，
  与 `framework/evidence/W-021/SHA256SUMS-0.2.0-preview.2.txt` 一致。
- `multipass` VM `wrone-vm`：`sudo dpkg -r wrone` 后干净重装新 `.deb` 成功；
  `dpkg -L wrone` 无 desktop/applications 条目；`wrone doctor` 退出码 0
  （仅 IBus bus 连接告警），`wrone config list` 无 hotkey 键。

## 已知边界与未完成项

- **ADR-013 尚未双签**：F-11 与配置冻结面仍是旧条款；W-036 保持 DRAFT。
- **真实 Wayland 验收为 NOT_RUN**：`wrone-vm` 无图形会话，无法完成 W-023
  的真实焦点、密码框与跨应用切换验收。
- **旧 `[hotkeys]` 被静默忽略**：不迁移、不告警；这是 ADR-013 的兼容策略。
  需要用户主动删除旧表才能让文件与 `config list` 完全一致。
- **GUI 仅编译与模型单测**：没有在本机真实桌面点击 6 组页面；W-022 的真实
  GNOME 视觉/键盘/Orca 验收仍为 `NOT_RUN`。
- **不修改发布制品**：本卡不重新定义 preview.2；本地 W-036 验证构建单独保存为
  `dist/wrone_0.2.0-preview.2-w036-local_amd64.deb`，发布路径上的
  `dist/wrone_0.2.0-preview.2_amd64.deb` 已恢复原始 SHA-256
  `f9b6ccc3...`。preview.2 已发布的哈希不变。
