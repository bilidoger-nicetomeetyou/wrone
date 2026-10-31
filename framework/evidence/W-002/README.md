# W-002 IPC daemon 证据

- 结论：PASS
- 日期：2026-10-31
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-002`
- 原始日志：`verify-20261031-135252.log`（最新）；`verify-20261031-133834.log`（首次）

## 断言核对

1. 并发客户端：`daemon::tests::concurrent_clients_are_served` PASS；`hello_and_state_round_trip` 校验 `protocol_version == 1`。
2. 错误协议版本：`daemon::tests::bad_protocol_version_is_rejected` 返回 `Error { code: "protocol" }`，连接未崩溃。
3. 权限：实测 `runtime dir: 700`、`socket: 600`；`daemon::tests::socket_permissions_are_private` 同步覆盖。
4. 关闭：运行时通过 Unix socket 发送 `shutdown`，收到 `ok`，进程退出且 socket 被删除；`shutdown_removes_socket` 覆盖 2s 超时。
5. 事件广播：`daemon::tests::state_events_are_broadcast_to_all_clients` 让两个长连接同时收到 `StateChanged { Listening }`。
6. 隔离：验证脚本使用 `mktemp -d` 作为 `XDG_RUNTIME_DIR`，未触碰真实运行目录。
7. 热键隔离：daemon 冒烟使用 `--no-hotkeys`，避免自动门禁弹出 GNOME 快捷键确认对话框；
   portal 注册路径由 W-003 单独验证。

## 关键输出

```text
test result: ok. 40 passed; 0 failed
runtime dir: 700 (expect 700)
socket:      600 (expect 600)
daemon exited and removed its socket
```

## 备注

- 真实音频采集与推理尚未装配（W-006/W-007/W-008）；本卡只证明 IPC 契约、权限与生命周期。
