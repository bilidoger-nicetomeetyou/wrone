# W-041 安全复核 — 浮窗听写（acting SEC）

- **复核角色：** SEC（acting；单代理环境，非独立第三方）
- **日期：** 2026-12-14
- **范围：** F-11、F-03；敏感字段 raw、浮窗点击来源、快捷键移除、跨应用
  提交守卫、配置兼容、日志与历史边界、托盘/宏/侧键残留。
- **方法：** 只读源码与 ADR-021；检查 D-Bus 接口、sender 校验、按钮过滤、
  raw 管线、配置删除与旧 TOML 兼容；运行定向测试；未修改产品行为。

## 1. 结论

**有界安全断言 PASS；真实桌面关键安全路径 PASS（2026-12-14）。**
KVM guest 内验证了敏感字段单句 raw（rc6：监听中无 partial preedit、
最终只提交 ASR 原文，journal `raw=true`）、终端/非白名单连续行隐藏、
右键/中键忽略、`Super+Alt+R` 失效，以及从非 IBus 所有者伪造
`CandidateClicked` 被拒绝（rc7 发布包）。LibreOffice/Thunderbird 与
托盘图标实际渲染未验收（环境缺失，`NOT_RUN`）。本文件是 acting 复核，
不是独立第三方签字。

## 2. 控制点复核

| 控制点 | 结论 | 证据 |
|---|---|---|
| 麦克风只在显式左键点击后开启 | PASS。`FocusIn*`/`ContentType`/`Enable` 不发送启动请求；浮窗本身只改 UI。 | IME 单元测试 `enable_alone_never_starts_dictation`、`focus_and_content_type_never_start_dictation`；D-Bus `focus_shows_the_floating_bar_without_opening_the_microphone`。 |
| 敏感字段 single raw | PASS。PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 启动 `Single raw=true`；raw 丢弃 partial preedit，管线跳过 LLM 与历史，只提交最终 ASR。 | `raw_single_skips_the_rewriter_and_history`、`password_pin_private_and_hidden_fields_start_raw_single_only`；KVM rc6：`acc-14`（监听中字段为空、只有停止行）、`acc-15`（最终文本一次出现），journal `chars=22 raw=true`。 |
| 终端规则 | PASS。终端单句为普通模式；连续永久排除，即使白名单显式包含终端身份。 | `terminals_allow_normal_single_but_hide_continuous`、`unlisted_apps_hide_continuous_but_allow_single_shot`；KVM rc7：`rc7e-00/01` 只有开始行，提交最终文本。 |
| 非白名单应用 | PASS。单句可用；连续行隐藏且点击无效。 | 同上与 `continuous_checkbox_is_hidden_outside_allowlisted_apps`；KVM rc6：`acc-11/12`（只有停止/开始行，最终提交）。 |
| 点击来源 | PASS。`CandidateClicked` 只接受当前 `org.freedesktop.IBus` 所有者（`ibus-daemon` 转发）；直接 client 调用被拒绝。 | `clicks_from_a_non_ibus_peer_are_rejected`；`sender_is_ibus_daemon`；KVM 发布包从 IBus 私有总线用普通 peer 发 `CandidateClicked 0 1 0`，状态保持 `Idle`、无 journal 条目（`logs/kvm-20261214/forged-sender.txt`）。 |
| 点击按钮/修饰键 | PASS。只接受 `button == 1` 且无键盘修饰键；中键/右键/未知行被吞。 | `non_primary_or_modified_clicks_do_not_activate_the_bar`、`primary_button_only_and_visible_bar_only`。 |
| 迟到/重复点击 | PASS。浮窗隐藏、焦点 epoch 变化、启动/收尾未完成时忽略；双击开始不会发 Stop。 | `repeated_start_click_while_starting_does_not_send_stop`、`a_click_without_a_visible_bar_is_ignored`、连续重复 Stop 集成断言。 |
| 迟到 UI hide | PASS。旧焦点产生的 lookup/auxiliary hide 带 UI generation，新渲染后自动失效，不能清掉新上下文的浮窗或状态行。 | `stale_bar_hide_is_dropped_after_a_newer_render_on_the_same_engine`、`stale_auxiliary_hide_is_dropped_after_a_newer_session_render`。 |
| 跨应用提交 | PASS（既有有界残余）。`CurrentInputContext` 查询不符/无焦点/超时/查询后焦点变化均丢弃 CommitText。 | 四个 commit-guard D-Bus 集成测试。 |
| 快捷键/托盘/宏/侧键 | PASS。`ProcessKeyEvent` 只保留 Escape；`ime.continuous_hotkey` 删除；托盘无听写入口；无 GlobalShortcuts/uinput/ydotool/剪贴板注入。 | 静态 grep；任务卡/冻结面；`key_event` 实现；KVM rc7：注入 `meta_l-alt-r` 后无 start、状态 `Idle`（`rc7g-04`）；托盘菜单 4 项契约由 `tray_dbus` 测试覆盖。 |
| 配置兼容 | PASS。旧 TOML 的 `ime.continuous_hotkey` 被 Serde 忽略；不恢复隐藏入口。 | `removed_hotkey_key_is_ignored_on_load`。 |

## 3. 残余风险

1. **IBus daemon 信任边界。** 若 `org.freedesktop.IBus` 被恶意进程抢占，
   它可伪造 `CandidateClicked`。这是输入法架构内无法完全消除的信任根；
   引擎只校验名称所有者，无法区分合法 ibus-daemon 与冒充者。
2. **非 GNOME panel。** lookup table 渲染、候选点击和字号行为未在
   GNOME Shell 50 之外的 panel 验证；不承诺一致交互。
3. **未知 `ContentType`。** 客户端不上报输入用途时，连续模式无法证明
   字段不敏感，可能按普通字段允许。单句在敏感字段的 raw 保护也依赖
   客户端上报；文档已披露。
4. **TOCTOU 提交窗口。** 既有 `CurrentInputContext` 核对与 `CommitText`
   发送之间仍非原子；按次数有界（每次听写最多一个 final），不得宣称
   绝对零跨应用提交。
5. **a11y 缺口。** 无纯键盘启动入口；依赖指针点击。ADR-021 明确范围外。
6. **未安装应用的渲染。** LibreOffice/Thunderbird 未在 guest 安装，其
   浮窗渲染未验收；白名单身份门禁本身由集成测试与实机 Text Editor/
   终端/非白名单场景覆盖。
7. **托盘 UI。** guest 无 `StatusNotifierWatcher`，托盘图标与菜单只在
   假 watcher 的 D-Bus 集成测试中验证；真实 GNOME 托盘渲染为 `NOT_RUN`。

## 4. 放行意见

- 有界安全范围：**PASS**。
- 真实桌面 KVM 输入隔离/敏感字段/伪造发送者：**PASS**；W-041 可标 DONE。
- 未发现需要阻断合并的安全缺陷；LibreOffice/Thunderbird 与托盘 UI
  渲染为 `NOT_RUN`，其余残余风险已在 README、ADR-021 与本文档披露。
