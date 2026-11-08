# W-034 输入框聚焦自动听写与焦点安全（移除 portal 触发）

- owner：IME（ARCH 协助）
- 状态：DRAFT —— 实现与自动门禁 PASS；ADR-013 仍为 Proposed，
  等待 QA/SEC 双签后才能关闭本卡并修改 F-11
- 日期：2026-11-09
- 分支：`feat/w-034-focus-dictation`（提交 `fcb4ed3`）
- 设计依据：`framework/docs/adr/ADR-013-focus-triggered-dictation.md`
- 全量门禁：`bash scripts/verify-all.sh` → `PASS=14 FAIL=0 NOT_RUN=0`

## 交付内容

当 Wrone 是当前 IBus 输入法时，任意可编辑输入框获得焦点即自动开始听写；
密码、PIN、终端等敏感上下文永不启动。触发不再依赖 XDG
`GlobalShortcuts` portal，也不注册全局快捷键。

### IBus D-Bus 契约

| 成员 | 方向/类型 | 说明 |
|---|---|---|
| `ContentType` | 属性，`(uu)`，**只写** | IBus 通过 `Properties.Set` 写入 `purpose` / `hints`；引擎按当前输入上下文缓存 |
| `FocusId` | 属性，`b`，只读，值为 `true` | IBus 读取后改用 `FocusInId` / `FocusOutId`；daemon 期望裸布尔，而非上游 XML 标注的 `(b)` |
| `ActiveSurroundingText` | 属性，`b`，只读，值为 `false` | 必须可读；IBus 在延迟读取该属性后会补发一次 `FocusInId`，用于把无 id 焦点原地升级 |
| `FocusInId(object_path, client)` | 方法 | 真实上下文焦点；隔离键是 `input_context_path` |
| `FocusOutId(object_path)` | 方法 | 上下文失焦 |
| `Factory.CreateEngine` | 方法 | 每次返回唯一引擎对象路径；所有对象共享一个 `EngineCore`、命令队列与 IPC 连接 |

Ubuntu 默认 `use-global-engine=true` 时 IBus 只创建一个引擎代理，
`FocusIn` 不携带上下文 id。因此上下文隔离、`ContentType` 缓存和可见
effect 路由都以 `FocusInId` 的 `input_context_path` 为准，**不以引擎对象
路径为准**；引擎对象路径只用于确认 effect 的目标对象仍匹配。

`service.rs` 使用 `#[zbus::interface(..., spawn = false)]`，保证
`FocusInId` / `ContentType` / `FocusOutId` 按 D-Bus 到达顺序处理，避免
“焦点已切换但旧 ContentType 后到”导致误判。

### 焦点状态机

`crates/wrone-ime/src/lib.rs` 的 `EngineCore` 新增：

- `focused { engine, context, synthetic }`：当前焦点；无 id 的 `FocusIn`
  使用合成上下文，随后到达的 `FocusInId` **原地升级**，保留 epoch、
  待启动项与活跃会话，不发送 `Cancel`，也不重复 `StartDictation`。
- 每个上下文的 `purpose` / `hints` / `seen` 缓存：`FocusOut` **不清空**
  最近值，因为 IBus daemon 会按值缓存，密码框再次聚焦时不会重发相同
  `ContentType`；不同上下文的显式缓存互相隔离。
- `engine_content_types`：每个引擎对象最近一次收到的 `ContentType`。
  IBus 1.5.34 的 daemon 把缓存挂在 **engine proxy** 上并按值去重，下一个
  上下文值相同时不会调用 `Properties.Set`；因此从未上报过的上下文必须继承
  该引擎对象的最近值，不能默认按 `FREE_FORM` 放行（否则同值密码框切换会
  误启动）。该表与上下文表都有上限，超限失败关闭。
- `FOCUS_CONTENT_TYPE_GRACE_MS = 50`：焦点进入后等待该上下文的新
  `ContentType`；超时优先沿用该上下文最近值，从未上报过则沿用引擎对象
  最近值，两者都没有才按 `FREE_FORM(0)` 处理。
- `focus_epoch`：每次焦点变化递增；可见 effect 携带生成时的 epoch 与
  目标引擎对象路径，`emit_effects` 在发送前比对，过期或目标不匹配即丢弃。
- `awaiting_start`：只有引擎自己发出 `StartDictation` 才授权提交；
  `set_state(StateChanged(Listening))` 不会重新武装 `dictation_active`，
  FocusOut 后迟到的 `Listening` 不能复活提交。
- `MAX_CONTEXTS = 256`：上下文表超限时失败关闭（拒绝新听写并告警），
  不做无界增长，也不跳过排除判定。
- 若引擎处于 `Finalizing` / `Rewriting` / `Committing`，新焦点不启动会话，
  等回到 `Idle` 且仍聚焦时再试。

`FocusOut` / `FocusOutId` / `Disable` / `Reset` 都会取消活跃听写、清空
本地 preedit、清除焦点与待启动项，并推进 epoch。IBus 已在上下文失焦时
清除预编辑，因此不向新焦点发送 `HidePreedit`。

### ContentType 排除边界

```
purpose ∈ { PASSWORD(8), PIN(9), TERMINAL(10) }
或 hints & ( PRIVATE(2048) | HIDDEN_TEXT(4096) ) != 0
```

其余情况允许。从未上报 `ContentType` 的上下文先继承该引擎对象最近一次
收到的值；只有连引擎对象也没有历史值时才按 `FREE_FORM` 允许。该规则仍
意味着**从不报告 `ContentType` 且此前没有任何排除值的客户端无法被区分为
密码框**；这是 IBus 协议边界，记录在“已知边界”中。

### 无声超时与模式

- `crates/wrone-foundation/src/ipc.rs` 加法扩展 `DictationMode::Focus`，
  协议版本仍为 1；`FOCUS_NO_SPEECH_TIMEOUT_MS = 3_000`。
- `crates/wrone-core/src/runtime.rs` 的 `DictationDriver` 接收模式：
  `Focus` 模式在 3 s 内没有 VAD 检出的语音时静默回到 `Idle`，不发错误
  通知；有 VAD 时沿用既有端点语义。`Toggle` 模式保持原有最长录音与
  错误语义。
- `crates/wrone-core/src/daemon.rs` 把 IPC `StartDictation { mode }` 原样
  传给 driver。

### 移除的 portal / 热键触发路径

- 删除 `crates/wrone-core/src/portal.rs`（763 行）：GlobalShortcuts 会话、
  代理、`HotkeyService`、`Shortcut`、`HOST_APP_ID`、`normalize_trigger`。
- 删除 `crates/wrone-core/tests/portal_app_id.rs`。
- `crates/wrone-core/src/ibus_control.rs` 收敛为只读 `GetGlobalEngine`
  诊断查询；删除 `SetGlobalEngine` 确认门、激活逻辑、写侧 trait 与切换测试。
- `crates/wrone-core/src/runtime.rs` 删除 `hotkeys` 选项、hotkey task 与
  watch channel；`DaemonOptions.hotkeys` 不再存在。
- 删除 `WroneError::PortalUnavailable`。
- `Notifier` / `CommandNotifier` / `NullNotifier` 迁移到新的
  `crates/wrone-core/src/notify.rs`，只依赖 `notify-send`，不再经过 portal。
- 引擎键位收敛为仅 `Escape` 取消（活跃时消费）；`Ctrl+Alt+Space/R/S`
  交还应用。
- `wrone daemon --no-hotkeys` 改为隐藏兼容 no-op：可解析、不进入帮助、
  输出 debug 日志说明已废弃。

打包 `.desktop`、`HotkeyConfig`、设置 UI 与托盘手动听写入口不在本卡，
保留给 W-036；W-033 的 portal app-id 工作已取消，不得随本卡合入。

## 验收断言映射

| # | 断言 | 结果 | 证据 |
|---|---|---|---|
| 1 | `ContentType` 为 `(uu)` 只写，`FocusId` 为只读裸 `b` 且为 true，含 `FocusInId`/`FocusOutId`；`CreateEngine` 返回唯一路径 | PASS | `logs/ime-dbus-integration.log` → `introspection_and_focus_id_match_the_ibus_contract` |
| 2 | 双上下文 `ContentType` 隔离、密码不继承普通判定、再次聚焦不重发仍启动；`PRIVATE`/`HIDDEN_TEXT`/`PIN`/`TERMINAL` 同样排除；无 id 焦点原地升级 | PASS | `logs/ime-unit-tests.log` → `per_context_content_type_cache_is_isolated`、`password_pin_terminal_and_private_contexts_never_start`、`content_type_filter_matches_adr_013`、`id_less_focus_in_is_upgraded_in_place`；`logs/ime-dbus-integration.log` → `password_context_never_starts_and_its_cache_survives_focus_out`、`id_less_focus_is_upgraded_without_cancel_or_restart` |
| 3 | 50 ms 内排除型 `ContentType` 取消待启动；迟到排除型取消活跃会话；超时优先沿用上下文最近值，否则沿用引擎对象最近值，两者皆无才用 `FREE_FORM`；上下文/引擎回退表超限失败关闭 | PASS | `logs/ime-unit-tests.log` → `late_exclusion_cancels_the_active_session`、`grace_timeout_uses_cached_value_or_free_form`、`unseen_context_inherits_the_engine_last_content_type`、`unseen_context_inherits_an_allowed_engine_content_type`、`context_capacity_fails_closed`、`stale_grace_token_is_ignored`；`logs/ime-dbus-integration.log` → `password_context_never_starts_and_its_cache_survives_focus_out`（含同值密码上下文无 `Properties.Set` 的继承场景）、`context_capacity_is_enforced_across_engine_objects` |
| 4 | `FocusOut`/`FocusOutId`/`Disable`/`Reset` 发送 `Cancel`；迟到 `FinalText` 不提交；迟到 `Listening` 不重新授权；过期/目标不符的 `CommitText` 丢弃，包括同一引擎对象重新聚焦 | PASS | `logs/ime-unit-tests.log` → `focus_out_drops_late_final_text_and_rejects_late_listening`、`final_text_after_cancel_is_not_committed`、`disable_and_reset_cancel_and_clear_focus`、`stale_effects_are_not_current`、`stale_effect_is_dropped_when_the_same_engine_refocuses`、`partial_after_cancel_is_ignored`；`logs/ime-dbus-integration.log` → `preedit_signals_follow_the_focus_epoch_and_stale_commits_are_dropped`（含同一引擎对象 `FocusOut → FocusIn` 后旧 epoch 提交被丢弃） |
| 5 | `Focus` 模式 3 s 无语音静默回 `Idle` 且无错误通知；`Toggle` 行为不变 | PASS | `logs/core-tests.log` → `runtime::tests::focus_mode_returns_to_idle_silently_after_no_speech`、`runtime::tests::toggle_mode_keeps_listening_past_the_focus_no_speech_budget`；`logs/ime-unit-tests.log` → `ipc::tests::idle_after_a_pending_focus_start_returns_a_request` |
| 6 | `Escape` 仍取消；`Ctrl+Alt+Space/R/S` 不再被消费 | PASS | `logs/ime-unit-tests.log` → `default_bindings_keep_only_escape`、`escape_is_only_consumed_while_active`、`maps_only_escape_and_ignores_releases` |
| 7 | daemon 不再引用 portal / `SetGlobalEngine` / `.desktop`；无 session bus 时启动、听写、通知正常；`--no-hotkeys` no-op 可解析 | PASS | `logs/core-tests.log` → `notify::tests::null_notifier_is_a_no_op`、`ibus_control::tests::ibus_address_file_is_parsed`、`daemon::tests::*`；`logs/cli-tests.log` → `cli_tests::no_hotkeys_flag_is_accepted_but_hidden_from_help`；本文件“移除的 portal 路径” |
| 8 | 单测覆盖状态机、双上下文隔离、迟到事件与目标路径；fmt / clippy / workspace / verify-all 通过 | PASS | `verify-fmt.log`、`verify-clippy.log`、`logs/workspace-tests.log`、`verify-all.log` |

### 测试计数

- `cargo test -p wrone-ime`：40 个单元测试 + 5 个私有 D-Bus 集成测试，
  0 failed，退出码 0。
- `cargo test -p wrone-core`：41 passed，0 failed，退出码 0。
- `cargo test -p wrone-cli`：9 + 13 + 2 passed，0 failed，退出码 0。
- `cargo test --workspace`：245 passed，0 failed，退出码 0。
- `cargo fmt --all -- --check`：退出码 0。
- `cargo clippy --workspace --all-targets -- -D warnings`：退出码 0。
- `bash scripts/verify-all.sh`：`PASS=14 FAIL=0 NOT_RUN=0`，退出码 0。

集成测试每次启动私有 `dbus-daemon --session`，不接触宿主 session bus
或真实 IBus。

## 测试有效性（变异抽检）

为确认测试不是只验证实现细节，对关键判定做了临时变异后跑测试，再还原：

| 变异 | 结果 |
|---|---|
| `content_type_allowed` 恒为 `true` | 5 个单元测试失败（排除规则、超时缓存、迟到排除、双上下文） |
| 删除 `effect_is_current` 的 epoch 比较 | 初次仅剩目标对象检查时测试仍全绿 → 发现缺口；补 `stale_effect_is_dropped_when_the_same_engine_refocuses` 与 D-Bus 同引擎重聚焦场景后，两处测试均失败 |
| `FocusOut` 时清空上下文缓存 | 3 个单元测试 + 密码上下文 D-Bus 测试失败 |
| 删除引擎对象最近 `ContentType` 回退（未上报上下文直接返回 `None`） | `unseen_context_inherits_the_engine_last_content_type` 与密码上下文 D-Bus 测试失败 |
| `set_state(Listening)` 直接重新置 `dictation_active = true` | 迟到 `FinalText` 测试失败 |
| 删除 `awaiting_start` 对终止态的保护 | stale `Idle` 不得解除待启动的 IPC 测试失败 |

针对 epoch 的第一条是真实缺口：原先的迟到 effect 测试只覆盖
`FocusOut → focused = None`，没有覆盖同一引擎对象 `FocusOut(A) →
FocusIn(B)` 后 `focused.engine` 仍匹配、只有 epoch 变化的路径。补测后
epoch 检查成为被测试保护的约束。

引擎回退的变异同样确认了 engine-proxy 缓存语义被测试锁定，而不是只存在于
注释里。

## 已知边界与未完成项

- **真实 Wayland/IBus 验收为 NOT_RUN**：`wrone-vm` 当前无图形会话
  （GDM inactive），无法完成 W-023 的真实输入框聚焦、密码框与跨应用切换
  验收。自动测试使用真实 D-Bus 线格式，但不替代人工验收。
- **ADR-013 尚未双签**：F-11 仍是旧的 portal 热键条款，
  `FROZEN-baseline.yaml` 未修改；本卡保持 DRAFT。
- **客户端不上报 `ContentType` 时无法排除密码框**：只能依赖客户端/IBus
  daemon 正确上报 `PURPOSE_PASSWORD` 等值。引擎会继承该引擎对象最近一次
  收到的值，但若进程启动后从未收到任何 `ContentType`，首个密码框仍无法
  识别。
- **W-036 未完成**：`HotkeyConfig`、设置 UI 热键项、托盘“开始/停止听写”、
  打包 `.desktop` 与安装脚本残留仍存在，需在本卡合入后单独处理。
- 本卡不修改发布包；preview.2 `.deb` 仍是唯一可分发预览，GA 目标
  `v1.0.0` 不变。
