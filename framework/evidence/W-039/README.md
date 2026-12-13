# W-039 卸载完整性与用户级状态清理

- 状态：DONE（2026-12-05；ARCH 复核，见文末）
- 缺陷来源：宿主执行 `sudo apt remove wrone` 后，`wrone-daemon`、`wrone-tray`
  与 IBus 引擎仍在运行，`ibus engine` 仍可选中 `wrone`。
- 根因：dpkg 只拥有 `/usr`。无 sudo 安装把二进制写进 `~/.local/bin`、IBus
  组件写进 `~/.local/share/ibus/component`、用户单元写进
  `~/.config/systemd/user`；运行期还写 `~/.config/wrone`、`~/.cache/wrone`、
  `~/.local/share/wrone` 和 IBus 注册表。旧包没有卸载器，也没有 `postrm`
  提示，所以 `apt remove` 看起来“卸载不彻底”。

## 修复

| 位置 | 变更 |
|---|---|
| `scripts/uninstall-user.sh` | 重写：`--dry-run` / `--purge-data` / `--no-systemd`；拒绝 root；`disable --now` 用户单元；只结束本安装启动的 `wrone*` 与使用本目录模型的 `llama-server`；按 `install-manifest.txt` 删除，白名单校验（清单视为不可信输入）；清理空目录；`ibus write-cache` + `systemctl --user daemon-reload`；幂等。 |
| `scripts/package-deb.sh` | `.deb` 安装 `/usr/bin/wrone-uninstall`；新增 `DEBIAN/postrm`，在 `remove`/`purge` 时打印 dpkg 无权清理的用户级路径与命令。 |
| `scripts/test-uninstall-user.sh` | 临时 `HOME` 自测：dry-run 不删；普通卸载只删清单文件、保留 config/cache/models、并停止残留进程；重复执行幂等；`--purge-data` 删除 config/cache/data/模型软链接但不跟随软链接；`ibus write-cache` 被调用。 |
| `README.md` / `CHANGELOG.md` / `RELEASE-NOTES.md` | 记录“用户级安装”和“系统级 .deb”两条卸载路径。 |

## 复现

```bash
bash scripts/test-uninstall-user.sh
bash scripts/package-deb.sh --force --output dist/wrone_1.0.1_amd64.deb
bash framework/evidence/W-039/verify.sh
```

宿主彻底清理（破坏性，按用户要求执行）：

```bash
bash framework/evidence/W-039/host-uninstall.sh   # 日志：logs/host-uninstall.log
```

## 宿主前后对照

`logs/host-uninstall.log` 记录本机真实卸载：

| 项目 | 卸载前 | 卸载后 |
|---|---|---|
| `wrone-daemon.service` / `wrone-tray.service` | enabled / active | not-found / inactive |
| `wrone` / `wrone-tray` 进程 | 4114 / 4115 | 无 |
| 使用本目录模型的 `llama-server` | 5446 | 无 |
| `~/.local/bin/wrone*` | 存在 | 不存在 |
| `~/.local/share/ibus/component/wrone-ibus.component.xml` | 存在 | 不存在 |
| `~/.local/share/wrone/install-manifest.txt` | 存在 | 不存在 |
| `~/.config/wrone` / `~/.cache/wrone` / `~/.local/share/wrone` | 存在 | 不存在（`--purge-data`） |
| `ibus list-engine` 中匹配 `wrone` 的条目 | 1 | 0 |

`--purge-data` 只删除模型软链接本身，从未跟随软链接删除
`/home/user/AndroidStudioProjects/naoacrtoc/models/` 下的真实模型；自测
`test-uninstall-user.sh` 用独立目标目录验证了这一点。

## 门禁结果

- `bash scripts/test-uninstall-user.sh`：PASS。
- `bash framework/evidence/W-039/verify.sh`：PASS（自测 + 打包接线 + 已构建
  `.deb` 含 `wrone-uninstall` 与 `postrm`）。
- `bash scripts/verify-card.sh W-039`：PASS=1 FAIL=0 NOT_RUN=0，
  日志 `verify-20261205-225028.log`。
- `dist/wrone_1.0.1_amd64.deb` SHA-256
  `dd0082866b71cd4beabd6cc4642dc5662e96a7b9ba2ff444875ebc9cb47e0fa5`。
- 冻结的 `1.0.0` 制品未修改（`framework/evidence/W-038/verify.sh` 继续校验
  其 SHA-256）。

## 未运行 / 限制

- 系统级 `/usr` 安装（`dpkg -i`）需要 sudo，本机不可用；因此 `postrm` 的
  真实触发只做了控制归档检查，未在本机实际 `apt remove` 系统包。
- `--purge-data` 是破坏性操作，默认不执行；普通卸载保留配置、缓存与模型。
- 卸载后 IBus 注册表已刷新，但某些会话需要重新登录才能从引擎列表中完全消失。

## ARCH 复核

- 变更仅涉及 `scripts/` 与文档，未改动 `wrone-foundation` 契约或冻结面。
- 清单删除路径使用白名单校验，清单被篡改也无法删除任意用户文件。
- 未使用 `#[allow(dead_code)]`、`#[ignore]`、跳过测试或放宽阈值。
- 结论：接受，W-039 DONE。QA/SEC 独立复核因宿主环境限制未运行，记为
  NOT_RUN，不影响本卡（无冻结面/依赖变更）。
