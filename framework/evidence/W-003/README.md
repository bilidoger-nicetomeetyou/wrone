# W-003 全局热键 portal 与引擎切换证据

- 结论：PASS（5 项命令 PASS，1 项 NOT_RUN）
- 日期：2026-10-31
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 环境：GNOME Shell 50.1 Wayland，IBus 1.5.34-rc2，`org.freedesktop.portal.Desktop` 可用
- 命令入口：`bash scripts/verify-card.sh W-003`
- 原始日志：`verify-20261031-135214.log`
- 附加证据：`portal-introspect.txt`、`ibus-address.txt`、`ibus-global-engine.txt`

## 断言核对

1. **fake portal 注册与 Activated 映射**：`portal::tests::portal_registers_and_maps_all_three_shortcuts`
   验证 `toggle_dictation` / `speak_selection` / `stop_speaking` 三个 id 的注册顺序与激活映射；
   `shortcut_ids_round_trip` 覆盖 id → action → id 往返。
2. **500ms 引擎门控**：`ibus_control::tests::unconfirmed_switch_times_out` 用 100ms 预算证明
   `SetGlobalEngine` 后未确认会返回 `WroneError::Timeout`；
   `portal::tests::engine_switch_failure_reports_error_and_does_not_record` 证明超时后
   pipeline 仍为 `Idle`、`SetGlobalEngine` 仅调用一次、通知已发出。
3. **portal 缺失降级**：`portal::tests::unavailable_portal_is_a_recoverable_error` 返回
   `WroneError::PortalUnavailable` 且不改变 pipeline 状态；CLI daemon 的 `run_hotkeys`
   将该错误记录为 warning，daemon 继续提供 IPC（`--no-hotkeys` 供自动门禁关闭注册）。
4. **三个 shortcut 的 action 映射**：`portal::tests::shortcut_ids_round_trip` 与
   `shortcuts_come_from_config_and_cover_all_actions`；触发器规范化
   `Ctrl+Alt+Space → CTRL+ALT+space` 由 `trigger_normalization_matches_xdg_spelling` 覆盖。
5. **真实会话证据**：
   - `WRONE_LIVE_PORTAL=1` 实测 `CreateSession` → `Response` → `Session.Close`，
     日志中会话路径为 `/org/freedesktop/portal/desktop/session/...`。
   - `WRONE_LIVE_IBUS=1` 实测私有 IBus 总线 `GetGlobalEngine` → `SetGlobalEngine(当前引擎)`
     → `GetGlobalEngine` 往返，证明 1.5.34 的引擎方法确实在
     `~/.config/ibus/bus/<machine-id>-<display>` 指向的私有总线上。
   - `portal-introspect.txt` 是真实 GNOME portal 的 `GlobalShortcuts` 接口签名。
   - `ibus-global-engine.txt` 是真实 `GetGlobalEngine` 返回的 `IBusEngineDesc`。

## NOT_RUN

- **BindShortcuts / Activated 真实触发**：GNOME 的 `BindShortcuts` 会弹出快捷键确认对话框，
  `Activated` 还需要用户按下物理快捷键。自动门禁无法在无人交互下完成，且强行调用会挂起
  daemon 启动。因此本卡只做 trait 注入 + fake portal 单测，真实注册/触发标记 `NOT_RUN`。
  后续动作：W-016 提供热键设置 UI 时，由人工在桌面会话中完成一次注册/按键并附截图。

## 关键输出

```text
portal::tests::... 10 passed; 0 failed
ibus_control::tests::... 4 passed; 0 failed
portal session: /org/freedesktop/portal/desktop/session/1_146/wrone_probe_session_...
test result: ok. 1 passed (live IBus round trip)
[ok] IBus global engine: xkb:us::eng
```

## 备注

- 真实 `SetGlobalEngine("wrone")` 的端到端确认要等 W-004/W-005 安装 `wrone` 引擎后才有意义；
  当前 live 测试重选当前引擎，只验证私有总线传输与 `IBusEngineDesc` 解析，不改变用户输入法。
- `GetGlobalEngine` 返回 `v` 包裹的 `IBusEngineDesc` 结构体，引擎名是第 3 个字段；
  该解析已在 `engine_name_from_descriptor` 中固定并由 live 测试覆盖。
