# ADR-008：IBus 引擎使用纯 Rust zbus

- 状态：Accepted
- 日期：2026-10-30
- 决策者：ARCH、IME
- 关联冻结面：F-04、F-09

## 背景

IBus 引擎需要与 IBus daemon 通过 D-Bus 通信。系统只安装了 `libdbus-1.so.3` 运行库，没有 `libdbus-1-dev` 与 `pkg-config`，因此 `dbus` crate 无法构建。

## 决策

- 使用纯 Rust `zbus` 实现 IBus 服务端接口（`org.freedesktop.IBus.Engine` 及工厂）。
- 引擎进程独立于 daemon；通过 Unix socket 与 `wrone-core` 通信。
- 所有 D-Bus 回调只做转发，不做推理或阻塞 I/O（F-04）。
- 不引入 `libdbus-1-dev`、GTK、GLib 开发依赖。

## 后果

- 需要手写 IBus 接口的 zbus 代理与服务实现，工作量高于 C 绑定。
- 可在无 sudo 环境构建与测试。
- 引擎与 daemon 的 IPC 协议成为稳定契约，变更需 ADR。
