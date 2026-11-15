# W-024 media — 2026-11-14

本目录是 `wrone-vm` 内 nested headless GNOME Shell 50.1 的真实录屏与帧截图，
使用 `0.2.0-preview.2-w024-local3` 安装包中的 `/usr/bin/wrone-settings`。

## 文件

| 文件 | 场景 | 帧尺寸 |
|---|---|---|
| `2026-11-14/light.webm` / `.png` | 100%，明色 | 1920×1080 |
| `2026-11-14/dark.webm` / `.png` | 100%，暗色 | 1920×1080 |
| `2026-11-14/scale2.webm` / `.png` | 200%（合成器 scale 2），明色 | 2880×1800 |
| `2026-11-14/dark2.webm` / `.png` | 200%（合成器 scale 2），暗色 | 2880×1800 |
| `2026-11-14/error.webm` / `.png` | 非法 TOML 错误页 | 1920×1080 |

同目录的 `summary.txt` 是机器可读捕获记录；`*-shell.log`、`*-settings.log`、
`*-escape.log`、`*-scale.log` 是各场景日志；`displayconfig.js`、`rd.js`
是 200% 应用与 overview 退出脚本；`error-invalid.toml` 是错误页输入。

## 捕获方法

1. 私有 D-Bus 会话内启动
   `gnome-shell --headless --virtual-monitor <WxH> --wayland-display=wayland-wrone`。
2. 200% 场景调用 `org.gnome.Mutter.DisplayConfig.ApplyMonitorsConfig`，
   method `3` 持久化，逻辑缩放 `1 → 2`。`summary.txt` 记录
   `display_before=scale=1` / `display_after=scale=2`。这不是 `GDK_SCALE`。
3. `gsettings` 设置 `color-scheme prefer-dark` 并以 `GTK_THEME=Adwaita:dark`
   启动设置窗口。
4. 通过 `org.gnome.Mutter.RemoteDesktop` 注入 Escape 键码 `1`，退出无头
   shell 的启动 overview。
5. 用 `org.gnome.Shell.Screencast.Screencast` 录制约 3 s，再
   `StopScreencast`；主机侧用 ffmpeg 提取第 0 帧为 PNG。

## 边界

- `org.gnome.Shell.Screenshot` 在无头会话返回 `AccessDenied`，因此使用
  Screencast + 帧提取，而不是伪造静态图。
- webm 在无头软件渲染下通常只含一帧；PNG 与 webm 都保留，尺寸由
  `../verify.sh` 直接解析 PNG IHDR 校验。
- 没有顶栏托盘截图，也没有物理鼠标点击；托盘由 AT-SPI 与 D-BusMenu
  `Event` 验证（见 `../logs/06-*` 与 `framework/evidence/W-037/logs/`）。
- 这些不是物理 Wayland 登录会话的截图；`wrone-vm` 没有图形登录。
