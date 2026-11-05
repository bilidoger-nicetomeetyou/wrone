# W-018 打包与无 sudo 安装

真实引擎 `.deb` 构建、隔离 HOME 的用户级安装/幂等/卸载门禁。正式包默认链接
`sherpa,llama`，随包携带 sherpa-onnx 运行库，但不包含任何模型或音频资产。

## 实现

| 能力 | 位置 | 说明 |
|---|---|---|
| `.deb` 构建 | `scripts/package-deb.sh` | release 构建、staging tree、`dpkg-deb --root-owner-group`、元数据/内容自检 |
| 用户安装 | `scripts/install-user.sh` | 可读 `.deb` 或源码 `target/release`，写入 `~/.local`，创建/保留配置，启用两个 user unit |
| 用户卸载 | `scripts/uninstall-user.sh` | 按 `install-manifest.txt` 删除本包文件，保留配置与模型 |
| daemon 入口 | `packaging/wrone-daemon` | `wrone daemon --foreground` 的兼容启动器，按自身目录解析 `wrone` |
| systemd | `packaging/wrone-daemon.service`、`packaging/wrone-tray.service` | 包内渲染为 `/usr/bin/...`；用户安装渲染为 `%h/.local/bin/...` 与实际 `daemon.env` |
| IBus | `packaging/wrone-ibus.component.xml` | 包内渲染为 `/usr/bin/wrone-ibus --ibus`；用户安装渲染为用户路径 |
| 默认配置 | `packaging/config.toml.example`、`packaging/daemon.env.example`、`framework/models.toml` | 配置只在目标文件不存在时创建（0600）；模型清单安装到 `share/wrone/models.toml` |
| 许可证 | `LICENSE-MIT`、`LICENSE-APACHE`、`packaging/copyright` | 安装到 `/usr/share/doc/wrone/` 或 `~/.local/share/doc/wrone/` |

### 真实引擎与运行库

正式包不是 mock：

- `wrone` 带 `sherpa`/`llama` feature，`readelf -d` 显示依赖
  `libsherpa-onnx-c-api.so` / `libonnxruntime.so`。
- 两个 `.so` 随包安装到 `/usr/lib/wrone`（用户安装为 `~/.local/lib/wrone`）。
- 二进制带有 `$ORIGIN/../lib/wrone` 相对 RUNPATH，且不含构建机绝对路径，因此同一份
  二进制在 `/usr/bin` 和 `~/.local/bin` 都能解析到对应目录下的运行库；证据中 `ldd`
  指向隔离 HOME 的 `~/.local/lib/wrone`。本地开发构建仍保留绝对 wheel 路径。

`--mock` 只用于结构门禁，包版本为 `0.1.0+mock`，不会覆盖正式包，也不会被
W-018 卡门禁采用。

## 验收断言对照

| # | 断言 | 证据 |
|---|---|---|
| 1 | `dpkg-deb --info` 包名/版本/依赖正确 | `Package=wrone`、`Version=0.1.0`、`Architecture=amd64`、`Depends` 含 `pipewire-bin`/`ibus`；无 GTK 开发包 |
| 2 | `dpkg-deb --contents` 包含全部二进制、XML、service、许可证 | 4 个 `usr/bin` 入口、2 个 user unit、component、默认配置、`models.toml`、`copyright`、MIT/Apache 文本 |
| 3 | 临时 HOME 安装可重复执行（幂等） | 两次 `install-user.sh --from-deb ... --no-systemd`；配置 SHA-256 不变，模型 sentinel 仍在 |
| 4 | 卸载删本包文件，不删配置与模型 | manifest 驱动的卸载后二进制/unit/component/库消失，`config.toml`、`daemon.env`、models sentinel 保留；注入到 manifest 的非安装器路径被拒绝；二次卸载幂等 |
| 5 | 安装后 `wrone doctor` 可运行；user unit 存在 | 隔离 HOME 中 `doctor completed`、`wrone models list` 找到随包清单；两个 unit 通过 `systemd-analyze --user verify`；`systemctl --user enable` 调用由 stub 记录验证 |
| 6 | 包内无 `.onnx`/`.gguf`/大体积 WAV | `tar -tf` 清单扫描无模型/音频后缀 |

## 复现

```bash
bash scripts/package-deb.sh
dpkg-deb --info dist/wrone_0.1.0_amd64.deb
dpkg-deb --contents dist/wrone_0.1.0_amd64.deb
bash -n scripts/install-user.sh scripts/uninstall-user.sh
bash scripts/verify-card.sh W-018
```

证据脚本使用 `/tmp/opencode/w018-verify`，设置隔离的 `HOME`、`XDG_CONFIG_HOME`、
`XDG_DATA_HOME`、`XDG_CACHE_HOME`、`XDG_RUNTIME_DIR`，不会修改真实用户配置或模型。
`systemctl --user` 的 enable 调用使用 PATH 前置的 stub 记录，避免在隔离 HOME 中
误操作真实 user manager；真实 systemd 的 unit 有效性由 `systemd-analyze --user verify` 证明。

## 结果

- 最新卡片日志：`framework/evidence/W-018/verify-20261105-115329.log`
  （`summary: PASS=1 FAIL=0 NOT_RUN=0`；包含发布包 RUNPATH 无绝对路径检查）。
- 上一轮日志：`framework/evidence/W-018/verify-20261104-162725.log`
  （`summary: PASS=1 FAIL=0 NOT_RUN=0`）。
- 首次执行日志 `verify-20261104-161721.log` 因门禁脚本自身 `VERSION` 变量顺序错误失败，
  修复后重跑通过；保留该日志用于说明失败原因，不作为 PASS 证据。
- 全量门禁：`framework/evidence/_gates/verify-all-20261104-162820.log`
  （`PASS=12 FAIL=0 NOT_RUN=0`）；发布门禁复跑见 W-021 证据。

## 已知限制

- **真实 user manager 未在隔离 HOME 中启用**：`systemctl --user enable` 通过 stub
  验证调用参数；实际启用需要用户在真实会话执行安装脚本。`systemd-analyze --user verify`
  已证明 unit 语法和可执行路径有效。
- **系统级 `/usr` 安装不在范围**：本机无 sudo；`.deb` 仅作为用户级安装的输入。
- **模型不入包**：安装后必须 `wrone models import`；缺失模型时 daemon 显式失败，
  不会回落到 mock 或云端。
- **GTK 设置页**：W-016 的 GUI 仍为 `NOT_RUN`，托盘 Settings 菜单只提示配置文件路径。
