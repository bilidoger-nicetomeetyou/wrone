# W-024 media — `NOT_RUN`

本目录没有截图或录屏。不是遗漏，而是当前 VM 环境无法取得可信图像：

- GNOME Shell 50.1 的 `org.gnome.Shell.Screenshot` 返回
  `AccessDenied: Screenshot is not allowed`。
- Xwayland 启动尝试挂起，未得到可用的 X11 根窗口。
- Broadway 后端 + WebKitWebDriver 在 nested shell 下超时，未能加载设置页。
- Mutter RemoteDesktop 的 `CreateSession` / `Start` 成功，但键盘和指针事件
  没有到达未聚焦的 `wrone-settings` 窗口，不能用注入键触发截图或 UI 操作。
- `GDK_SCALE=2` 在 nested Wayland 下没有改变帧尺寸（仍为 560×760），
  因此不能用它伪造 200% 截图。

可替代的客观证据在 `../logs/`：

- `10-scale-normal.log`、`10-scale-dark.log`、`10-scale-scale200.log`、
  `10-scale-dark200.log`：AT-SPI 帧尺寸、6 组和关键控件存在。
- `06-tray-visible-atspi.log`、`06-tray-menu-atspi.log`：托盘 `menu: 'Wrone'`
  在 GNOME Shell AT-SPI 树中可见。
- `05-load-error-window.log`：错误页文本与 Close 行为。
- `02-a11y-green.log`、`02-a11y-reopen.log`：可访问性读写与重开值。

W-024 断言 7 只能记 PARTIAL；真实明/暗/200% 截图、托盘截图和录屏必须
在具备物理图形登录的机器上补做，不能在本目录放置模拟图。
