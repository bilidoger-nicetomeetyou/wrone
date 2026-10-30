# ADR-002：全局热键经 XDG GlobalShortcuts portal 并先确认引擎

- 状态：Accepted
- 日期：2026-10-30
- 决策者：ARCH、IME
- 关联冻结面：F-01、F-11

## 背景

IBus 引擎只有在被激活时才能收到按键。用户要求“任意应用全局触发”。GNOME Wayland 不允许应用自行注册系统级热键；XDG `GlobalShortcuts` portal 是受支持的路径。

## 决策

1. daemon 启动时通过 portal 注册 `toggle_dictation`（默认 `Ctrl+Alt+Space`）与 `speak_selection`。
2. 热键触发后，daemon 调用 IBus bus 的 `SetGlobalEngine("wrone")`。
3. daemon 轮询 `GetGlobalEngine`，确认激活后才启动录音。
4. 确认超时（默认 500ms）或失败时：不录音，发通知并回到 Idle。
5. portal 不可用时降级：仅在引擎激活时由 IBus 引擎收键，并在托盘给出一次性提示。

## 后果

- 需要实现 portal `org.freedesktop.portal.GlobalShortcuts` 会话与 `Activated` 信号。
- 引擎切换存在竞态；必须以确认结果为准，不能假设 `SetGlobalEngine` 同步生效。
- 热键绑定由桌面管理，配置中的加速键是“请求值”，实际以 portal 返回为准。
