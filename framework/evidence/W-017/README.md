# W-017 托盘状态指示

纯 Rust `zbus` 实现的 StatusNotifierItem + DBusMenu 托盘，不依赖 GTK。
托盘通过 `wrone-tray` 启动，订阅 daemon 事件并映射到托盘图标，菜单点击转成
版本化 IPC 请求。

## 实现

| 能力 | 位置 | 说明 |
|---|---|---|
| 状态映射 | `crates/wrone-ui/src/tray/status.rs` | `PipelineState` 7 状态 → 图标/标签/SNI status/tooltip |
| DBusMenu | `crates/wrone-ui/src/tray/menu.rs` | `GetLayout`/`GetGroupProperties`/`GetProperty`/`Event`/`EventGroup`/`AboutToShow` |
| SNI 对象 | `crates/wrone-ui/src/tray/sni.rs` | `org.kde.StatusNotifierItem` 属性、`Activate`/`SecondaryActivate`、watcher 注册 |
| IPC 客户端 | `crates/wrone-ui/src/tray/ipc.rs` | 一次性请求 + 长期事件连接 + 指数退避重连 |
| 进程装配 | `crates/wrone-ui/src/tray/service.rs` | 导出对象、申请 `org.kde.StatusNotifierItem-<pid>-N`、菜单分发 |
| 二进制 | `crates/wrone-ui/src/bin/wrone-tray.rs` | `--socket`、`--config`、`--debug` |

菜单固定为 7 个节点：开始听写、停止听写、朗读选区、停止朗读、分隔符、设置、退出。
菜单树不随状态增删条目，避免指针悬停时菜单项消失。

- 开始/停止听写、朗读选区、停止朗读 → daemon IPC（`StartDictation`、
  `StopDictation`、`Speak{source: Selection}`、`StopSpeaking`）。
- 设置 → 本机动作；GUI 尚未实现，托盘用 `notify-send` 提示配置文件路径。
- 退出 → 只退出托盘进程，不关闭 daemon。

## 验收断言对照

| # | 断言 | 证据 |
|---|---|---|
| 1 | 无 `org.kde.StatusNotifierWatcher` 时优雅降级 | 集成测试 `tray_degrades_without_a_watcher`：私有总线无 watcher，托盘记录 warning 且进程不退出 |
| 2 | 状态映射单测覆盖 7 个状态 | `status::tests::every_pipeline_state_has_a_distinct_visual_status` 等 3 项 |
| 3 | 菜单项触发正确 IPC 请求 | 6 项动作映射单测 + 集成测试通过真实 DBusMenu `Event` 发送 `StartDictation` |
| 4 | AppIndicator 下可见、状态随事件变化 | 真实 session bus 注册 `RegisteredStatusNotifierItems`；`GetLayout`、图标 `Idle → Listening → NeedsAttention → Idle`、Quit 均实测通过；截图见下方 NOT_RUN |
| 5 | `cargo test -p wrone-ui` 全绿 | 19 个单测 + 2 个私有总线集成测试 |

## 运行

```bash
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-ui --bin wrone-tray
```

GNOME 需要 Ubuntu AppIndicator 扩展提供 `org.kde.StatusNotifierWatcher`。
没有 watcher 时托盘不会崩溃，只会记录：

```text
org.kde.StatusNotifierWatcher is not available; the tray icon stays hidden
```

托盘需要 daemon 已在 `$XDG_RUNTIME_DIR/wrone/daemon.sock` 监听。daemon 停止时
图标切到 `dialog-error-symbolic` / `NeedsAttention`；daemon 重启后通过
`GetState` 恢复，并由事件流继续更新。

## 证据

- `verify.sh`：构建、fmt、clippy、`cargo test -p wrone-ui`、真实 session bus
  注册、菜单点击、状态变化、断线重连、退出，以及截图尝试。
- 最新卡片日志：`framework/evidence/W-017/verify-20261104-153206.log`
  （`summary: PASS=1 FAIL=0 NOT_RUN=1`；NOT_RUN 为 GNOME 截图被拒绝）
- 全量门禁：`framework/evidence/_gates/verify-all-20261104-153214.log`
  （`PASS=12 FAIL=0 NOT_RUN=0`）

真实执行摘要：

```text
registered: org.kde.StatusNotifierItem-<pid>-1
menu: 6 actions + separator
status: Idle -> Listening via DBusMenu.Event
reconnect: daemon stop -> NeedsAttention
reconnect: daemon restart -> Idle
menu: Quit tray stopped the process
NOT_RUN: tray screenshot unavailable (org.freedesktop.DBus.Error.AccessDenied)
```

## 已知限制

- **托盘截图 NOT_RUN**：GNOME Shell 50 的
  `org.gnome.Shell.Screenshot.Screenshot` 返回
  `AccessDenied: Screenshot is not allowed`；本机也没有 `gnome-screenshot`/`grim`。
  自动化证据以 watcher 注册列表、菜单布局和 SNI 属性为准，顶栏外观仍需人工目视。
- **设置窗口**：GTK4/libadwaita 开发头文件缺失（W-016 遗留约束）；菜单项只发通知。
- **自启动**：托盘由 W-018 安装的 `wrone-tray.service` 随图形会话启动；源码运行时需手动启动。
- 托盘不转发 `PartialText`/`FinalText`，日志中不出现转写或 prompt（F-03）。
