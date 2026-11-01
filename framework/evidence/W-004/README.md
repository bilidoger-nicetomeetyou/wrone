# W-004 IBus 组件注册证据

- 结论：PASS
- 日期：2026-11-01
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 环境：Ubuntu 26.04，GNOME Shell 50.1 Wayland，IBus 1.5.34-rc2
- 命令入口：`bash scripts/verify-card.sh W-004` → `framework/evidence/W-004/verify.sh`
- 原始日志：`verify-20261101-*.log`（verify-card 生成）

## 断言核对

1. **XML 可解析**：`verify.sh` 用 `xml.etree.ElementTree` 解析模板并检查 `component` 根节点。
2. **必需字段齐全**：`name/language/license/author/layout/longname/description/rank/icon/exec`
   全部存在；组件级 `license`/`author` 也存在。
3. **引擎名与 rank**：唯一引擎 `wrone`，`language=zh`，`layout=us`，`rank=50`。
4. **无 sudo 安装路径**：安装到 `$XDG_DATA_HOME/ibus/component/`（默认 `~/.local/share/ibus/component/`），
   实测文件权限 `644`。
5. **缓存/重载**：安装后调用 `IBUS_COMPONENT_PATH=<dir>:/usr/share/ibus/component ibus write-cache`；
   失败只告警，不删除已安装文件。`ibus-daemon --reload` 在 IBus 1.5.34 中不存在
   （`Unknown option --reload`），因此改用 `ibus write-cache` + systemd 用户服务重启。
6. **卸载隔离**：临时目录预置 `other-engine.component.xml`，卸载后该文件仍在；重复卸载幂等。

## 关键环境事实

IBus 1.5.34 默认只扫描 `/usr/share/ibus/component`，不会自动读取
`~/.local/share/ibus/component`（`ibus read-cache` 的 `observed-paths` 只有 `/usr/share/...`）。
因此无 sudo 安装还需要让 `ibus-daemon` 看到用户目录：

```bash
bash packaging/install-ime.sh --bin "$PWD/target/debug/wrone-ibus" --systemd-dropin
```

`--systemd-dropin` 写入：

```ini
# ~/.config/systemd/user/org.freedesktop.IBus.session.GNOME.service.d/wrone-component.conf
[Service]
Environment=IBUS_COMPONENT_PATH=/home/user/.local/share/ibus/component:/usr/share/ibus/component
```

随后 `systemctl --user daemon-reload` + `try-restart org.freedesktop.IBus.session.GNOME.service`。
真实安装后 `ibus list-engine` 出现 `wrone - Wrone 离线语音`，见 `ibus-list-engine.txt`。

## 关键输出

```text
component: org.freedesktop.IBus.wrone
engine: wrone zh us rank 50
installed: /home/user/.local/share/ibus/component/wrone-ibus.component.xml
  wrone - Wrone 离线语音
IBUS_COMPONENT_PATH=/home/user/.local/share/ibus/component:/usr/share/ibus/component
```

## 备注

- `exec` 使用绝对路径：IBus 不通过 shell 启动组件，`~` 与 `$HOME` 不会展开。
- 组件模板保留 `@WRONE_IBUS_BIN@` 占位符；安装脚本原子替换，渲染失败不会覆盖已有文件。
- 卸载只删除本项目 XML（以及可选的 drop-in），不修改共享 registry/cache 中的其他引擎。
- 当前真实安装指向 `target/debug/wrone-ibus`；W-018 打包时会改为发布版绝对路径。
