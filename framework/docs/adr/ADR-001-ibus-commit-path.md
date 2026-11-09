# ADR-001：IBus 作为唯一文本提交路径

- 状态：Accepted
- 日期：2026-10-30
- 决策者：ARCH、IME
- 关联冻结面：F-01、F-09

## 背景

Wayland 下无法可靠地全局注入按键或剪贴板。焦点应用、输入上下文与光标位置只能由输入法框架安全获知。候选方案包括：

1. IBus 引擎 `commit_text`
2. 剪贴板 + 模拟粘贴（wl-copy + ydotool）
3. uinput 虚拟键盘
4. GNOME Shell 扩展直接写入

## 决策

采用 **IBus 引擎**作为唯一文本提交路径。`preedit` 用于实时显示中间结果，`commit_text` 提交最终文本。引擎只做协议转换，不做推理（F-04）。

## 后果

- 必须提供 `packaging/wrone-ibus.component.xml` 并注册引擎。
- 引擎未激活时无法提交；Wrone 必须是当前 IBus 输入法，焦点触发由 ADR-013 取代 ADR-002 的 portal 热键。
- 不依赖 `wl-clipboard`、`ydotool`、`uinput`。
- IBus 引擎使用纯 Rust `zbus`，避免 `libdbus-1-dev`（本机无 sudo）。
