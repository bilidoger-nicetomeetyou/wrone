# W-041 非作者 QA 复核 — 浮窗单句/连续听写（acting）

- **复核角色：** QA（acting；单代理环境，非独立第三方）
- **日期：** 2026-12-14
- **复核对象：** `feat/w-041-floating-dictation-bar` 工作树相对 `1822fd5`
  的未提交变更集。
- **范围：** F-09/F-11/F-10；浮窗出现与点击、单句 VAD、连续勾选/停止、
  敏感字段 raw、终端/非白名单/终端连续排除、快捷键移除、配置兼容、
  D-Bus 序列化与发送者校验、证据与状态一致性。
- **方法：** 只读阅读 ADR-021、任务卡、冻结面与源码；运行 `cargo fmt`、
  `cargo clippy -D warnings`、`cargo test --workspace`、定向 D-Bus 集成
  测试与静态 grep；未修改产品行为。首轮发现的问题由本会话修复后重跑；
  因此本文件是 **acting QA**，不是独立签字。

## 1. 结论

**有界自动范围 PASS；真实 GNOME Wayland KVM 核心验收 PASS。**
2026-12-14 在 QEMU/KVM guest 内完成浮窗显示、左键开始、单句自动提交、
单句提前停止、连续多句、取消勾选/停止、Reset/应用切换复位、终端与
非白名单单句、敏感字段 raw、右键/中键忽略、`Super+Alt+R` 失效、伪造
`CandidateClicked` 拒绝与托盘菜单契约（断言 1–18）。LibreOffice/
Thunderbird（guest 未安装）、托盘图标实际渲染（guest 无
`StatusNotifierWatcher`）与独立第三方签字仍为 `NOT_RUN`（QA-6/QA-9），
按证据披露，不写成 PASS。

## 2. 发现与处置

| ID | 严重度 | 发现 | 处置 |
|---|---|---|---|
| QA-1 | 中 | 双击“开始”时，第二次点击在 `awaiting_start` 期间会走 `request_stop()`，可能在 daemon 尚未进入 `Listening` 前发送 `StopDictation`。 | 已修复：`request_stop()` 在 `awaiting_start` 时直接忽略；新增 `repeated_start_click_while_starting_does_not_send_stop` 单元测试。 |
| QA-2 | 低 | 连续会话点“停止”行后，勾选要到 `Idle` 才复位，与 ADR-021“连续停止清除勾选”不完全一致。 | 已修复：停止连续时立即清除勾选；D-Bus 集成测试断言 Stop 后为未勾选。 |
| QA-3 | 低（文档真实性） | README 曾称客户端不上报 `ContentType` 时连续行“失败关闭”，实际 `context_allowed` 在缓存未溢出时按普通字段允许。 | 已改为实际行为：未知 `ContentType` 仍可能按普通字段允许连续；需要严格隔离时用单句或切换输入法。 |
| QA-4 | 低（文档真实性） | ADR/任务卡/冻结面写“校验 IBus panel 发送者”和“250 ms 去抖”，但 stock IBus 由 `ibus-daemon` 转发 `CandidateClicked`，实现按 `org.freedesktop.IBus` 所有者校验，且无固定时间去抖。 | 已改为“`ibus-daemon`（当前 `org.freedesktop.IBus` 所有者）发送者”和“按启动/收尾状态忽略重复点击”。 |
| QA-5 | 通过 | 敏感字段 raw 不显示 partial preedit，最终提交仍走 `CommitText`；终端单句是普通模式。 | 单元测试与 D-Bus 集成测试覆盖。 |
| QA-8 | 中 | 焦点切换/错误恢复会先排入 `HideLookupTable`/`HideAuxiliaryText`，同一 engine 对象随后又渲染新浮窗；异步发送顺序反转时旧 hide 可能清掉新浮窗或新状态行。 | 已修复：为 lookup/auxiliary 效果引入 UI generation；hide 仅对创建它的那一代有效，旧代 hide 在新渲染后被丢弃。新增 `stale_bar_hide_is_dropped_after_a_newer_render_on_the_same_engine` 与 `stale_auxiliary_hide_is_dropped_after_a_newer_session_render`。 |
| QA-6 | PASS（核心） | 真实 GNOME Wayland KVM：浮窗显示、指针点击、单句自动提交、连续多句、取消勾选/停止、终端/非白名单/敏感字段 raw、快捷键失效、伪造发送者拒绝。 | 2026-12-14 KVM guest 实机验收，断言 1–18 PASS，见 README §3 与 `logs/kvm-20261214/`。LibreOffice/Thunderbird 与托盘图标渲染为 `NOT_RUN`（环境缺失），单列为 QA-9。 |
| QA-9 | NOT_RUN | LibreOffice/Thunderbird 浮窗；托盘图标在 guest 中实际渲染/点击。 | guest 未安装前两者；GNOME 50 无 StatusNotifierWatcher，托盘进程降级。白名单身份与托盘菜单契约由集成测试覆盖，具体 UI 未验收；按 `NOT_RUN` 披露。 |
| QA-7 | 已知限制 | 浮窗无纯键盘启动入口。 | ADR-021 明确范围外；证据列为 `NOT_RUN`，不得写成 PASS。 |

## 3. 断言复核

| 断言 | 命令 | 结果 |
|---|---|---|
| IPC Single/raw 兼容 | `cargo test -p wrone-foundation ipc::tests::single_raw_mode_round_trips_as_an_additive_value` | PASS |
| 旧 hotkey TOML 忽略 | `cargo test -p wrone-foundation config::tests::removed_hotkey_key_is_ignored_on_load` | PASS |
| 浮窗状态机 | `cargo test -p wrone-ime --lib` | 71 passed，1 ignored |
| D-Bus 合同/点击/提交守卫 | `cargo test -p wrone-ime --test focus_dictation_dbus` | 20 passed |
| 单句强制 VAD | `cargo test -p wrone-core single_mode_forces_vad` | PASS |
| raw 跳过 LLM/历史 | `cargo test -p wrone-core raw_single_skips` 与 `raw_mode_is_rejected_outside_single_shot` | PASS |
| 设置往返 | `cargo test -p wrone-ui settings::form` | PASS |
| 热更新分类 | `cargo test -p wrone-core config_apply` | PASS |
| 有界门禁 | `bash framework/evidence/W-041/verify.sh` | PASS=24 FAIL=0 NOT_RUN=4，见 `logs/verify-bounded-rc7.log` |
| 真实桌面 KVM | 见 README §3 | 断言 1–18 PASS；QA-9 两项 `NOT_RUN` |

关键行为复核：

- `candidate_clicked` 仅接受 `button == 1` 且无 `IBUS_KEYBOARD_MODIFIER_MASK`
  位；未知行、隐藏浮窗、启动/收尾中的重复点击均被吞掉。
- `CandidateClicked` 在服务层校验发送者是 `org.freedesktop.IBus` 当前
  所有者；测试用独立 client 连接调用会被拒绝，server 连接调用通过。
- `DictationMode::Single` 强制 VAD；raw 仅允许 Single，其他模式返回
  `Unsupported`。
- 连续勾选在新焦点、`FocusOut`、`Disable`、`Reset`、单句结束、连续停止、
  错误、应用切换后清除。

## 4. 放行意见

- 有界自动范围：**PASS**。
- 真实桌面范围：**PASS（断言 1–18）**；W-041 可标 DONE。
- 已复测：双击/重复点击守卫、连续停止时勾选复位、密码框无 preedit、
  终端/非白名单连续行隐藏、`Super+Alt+R` 无效果、伪造
  `CandidateClicked` 被拒绝；托盘无入口由菜单契约测试覆盖。
- 保留 `NOT_RUN`：LibreOffice/Thunderbird（guest 未安装）、托盘图标实际
  渲染（无 StatusNotifierWatcher）、独立第三方签字。不得把这些写成 PASS；
  它们不改变本卡产品路径的结论。
