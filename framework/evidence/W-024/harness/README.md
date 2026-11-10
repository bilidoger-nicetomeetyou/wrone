# W-024 harness

这些脚本在 `wrone-vm` 内以 `ubuntu`（uid 1000）运行，依赖：

- `python3-gi`、`python3-pyatspi`
- `gnome-shell` 50.1 与 nested headless Wayland
- `ibus`、`wrone` 包（`/usr/bin/wrone-settings`、`/usr/bin/wrone-tray`）
- `dbus-run-session`、`gsettings`、`dpkg-deb`
- 截图尝试另需 `webkit2gtk-driver` / `python3-selenium`，但本卡截图仍为
  `NOT_RUN`

脚本把中间文件写到 `/tmp/w024/`，不会修改
`/home/ubuntu/.config/wrone/config.toml`；`a11y-test.sh`、`hidden-test.sh`、
`error-test.sh` 和错误窗口测试都先复制到 `/tmp` 的独立目录。

## 运行顺序

1. `package-install.sh /tmp/wrone-w024.deb`
2. `environment.sh`
3. `a11y-test.sh` → 生成 `/tmp/w024/a11y/config.toml`
4. `run-py-config.sh reopen-values.py /tmp/w024/a11y/reopen.log /tmp/w024/a11y/config.toml`
5. `hidden-test.sh`、`error-test.sh`、`error-window-test.sh`
6. `tray-events-test.sh`、`tray-states-test.sh`、`selection-test.sh`
7. `smoke-test.sh`、`scale-test.sh`
8. `shell-tray-atspi.sh`、`shell-menu-test.sh`（会临时启用
   `ubuntu-appindicators@ubuntu.com`，结束时恢复原设置）

## 说明

- `a11y-test.sh`、`tray-events-test.sh`、`selection-test.sh`、
  `scale-test.sh`、`error-window-test.sh` 依赖第 3 步生成的
  `/tmp/w024/a11y/config.toml`。
- `hidden-test.sh`、`error-test.sh`、`shell-tray-atspi.sh` 和
  `shell-menu-test.sh` 直接复制用户配置到独立目录。
- 所有脚本使用 `wayland-wrone` 显示名；不要并行运行，否则会争用同一个
  Wayland socket。
- nested shell 没有真实登录焦点，RemoteDesktop 注入不会到达窗口；
  键盘/Orca/物理会话仍按 `NOT_RUN` 处理。
