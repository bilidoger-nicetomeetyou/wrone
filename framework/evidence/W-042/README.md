# W-042 证据 — gettext/i18n 接入（en / zh_CN，BO-018）

状态：实现与自动验证完成（2026-12-16）。`framework/STATUS.yaml` 与任务卡由
ARCH 维护，本 session 不修改；本目录记录 BO-018 的实际实现、复现命令与日志。

## 1. 范围与实现

- `po/`：新增 `LINGUAS`（`en`、`zh_CN`）、`POTFILES.in`（12 个含 gettext
  文案的 Rust 源文件）、`en.po`、`zh_CN.po`（339 个 msgid/en 条目，zh_CN
  全量翻译，占位符集合与 en 一致）与 `README.md`（流程说明）。
- `crates/wrone-foundation/src/i18n/`：纯 std、无 unsafe 的 gettext 运行时：
  - `mo.rs`：PO 解析、GNU MO 序列化/大小端解析、畸形输入拒绝；
  - `mod.rs`：`gettext`/`gettext_args`、locale 规范化与 gettext 优先级
    （`WRONE_LOCALE` > `LANGUAGE` > `LC_ALL` > `LC_MESSAGES` > `LANG`；
    C/POSIX 不翻译）、嵌入目录查找、外部 `.mo` 覆盖（先外部、缺失回退
    嵌入目录、坏文件忽略并回退）与 `compile_po`/`compile_po_file`；
  - `build.rs`：读取 `po/LINGUAS`/`po/*.po`，构建时编译并嵌入 GNU MO，
    带 round-trip 与非空自检。
- `wrone-cli`：用户可见帮助/子命令文案（含 clap 派生帮助递归本地化）、
  `doctor`/`selftest`/`daemon`/`status`/`config`/`models` 输出与错误；
  隐藏子命令 `wrone compile-po <input.po> <output.mo>` 供打包/安装复用。
- `wrone-ui`：设置窗口 `settings/{form,gtk_ui,mod}.rs`、托盘
  `tray/{menu,status,sni,service}.rs` 与 `wrone-settings`/`wrone-tray`
  帮助文案接入 gettext；保留稳定英文 `label()`、日志/证据 marker
  （`wrone-settings-save`、`wrone-settings: settings window presented` 等）。
- 打包/安装/卸载：
  - `scripts/package-deb.sh`：按 `po/LINGUAS` 调 `wrone compile-po` 生成
    `/usr/share/locale/<lang>/LC_MESSAGES/wrone.mo` 并检查打进 `.deb`；
  - `scripts/install-user.sh`：源码安装编译到
    `$XDG_DATA_HOME/wrone/locale/<lang>/LC_MESSAGES/wrone.mo`；`--from-deb`
    从包内 `/usr/share/locale` 复制；两者均写入 manifest；
  - `scripts/uninstall-user.sh`：默认文件列表、`allowed_path` 白名单与目录
    清理同步支持 locale `.mo`。
- `scripts/check-i18n.py`：无第三方依赖的校验脚本：POTFILES 文件存在、
  源码 gettext 字面量与动态/clap 文案在 en/zh_CN 均存在且非空、占位符一致、
  两目录 msgid 集合一致、zh_CN 不得保留未翻译英文（命令/协议字面量白名单除外）。
- 未修改冻结面、门禁脚本、审批、SA；未新增依赖、未引入 `#[allow(dead_code)]`、
  `#[ignore]` 或删除既有测试。

## 2. 自动验证结果（2026-12-16）

- `bash framework/evidence/W-042/verify.sh`：**PASS=5 FAIL=0**（日志
  `verify-20261216-203500.log`）：目录文件与 `check-i18n.py`、foundation/cli
  i18n 测试、`LANG=en`/`LANG=zh_CN` 真实二进制切换、`compile-po` GNU MO
  magic `de120495`、打包/安装/卸载脚本与 locale 白名单、uninstaller 自测。
- `python3 scripts/check-i18n.py`：**PASS**（2 catalogs、258 source msgids、
  339 zh_CN entries）。
- `cargo test -p wrone-foundation --test i18n`：**5 passed**（嵌入目录 en/zh_CN
  切换、locale 优先级、PO→MO 编译与外部 `.mo` 覆盖、坏 `.mo` 回退、畸形 PO 拒绝）。
- `cargo test -p wrone-cli --test i18n`：**5 passed**（`LANG=en`/`zh_CN` 帮助与
  子命令切换、gettext 优先级、config 输出/错误本地化、`compile-po` 外部覆盖、
  坏 `.mo` 回退、畸形 PO 拒绝）。
- `cargo test -p wrone-cli --bin wrone every_clap_help_text_has_a_chinese_translation`：
  **1 passed**（遍历 clap 命令树，全部派生帮助文案在 zh_CN 目录有翻译）。
- `cargo test --workspace`：**414 passed，0 failed，1 ignored**（AT-SPI live
  测试忽略，与前基线一致；日志 `logs/cargo-test-workspace.log`）。
- `cargo fmt --all -- --check`：PASS；`cargo clippy --workspace --all-targets
  -- -D warnings`：PASS；`cargo check -p wrone-cli --features llama`：PASS
  （既有 `dead_code` warning 未新增）。
- `bash scripts/verify-all.sh`：**PASS=14 FAIL=0 NOT_RUN=0**（日志
  `logs/verify-all.log`）。
- `scripts/test-uninstall-user.sh`：**PASS**（新增 locale `.mo` 纳入 owned
  列表后被删除，用户数据保留）。

## 3. `.deb` 与用户级安装 locale 证据

- mock 包命令：
  `WRONE_VERSION=1.2.0-bo018-local bash scripts/package-deb.sh --mock --force`
  → `dist/wrone_1.2.0-bo018-local+mock_amd64.deb`（3.9 MiB）；日志
  `logs/package-mock.log`，包内容清单 `logs/mock-deb-contents.txt` 含：
  `./usr/share/locale/en/LC_MESSAGES/wrone.mo`、
  `./usr/share/locale/zh_CN/LC_MESSAGES/wrone.mo`。
- 解包后真实二进制：`LANG=zh_CN .../usr/bin/wrone --help` 输出
  `适用于 Ubuntu 的离线语音输入`；`LANG=en ... --help` 输出
  `Offline voice input for Ubuntu`。
- 隔离 HOME 下 `install-user.sh --from-deb ... --no-systemd`：安装 2 个
  locale catalog 到 `$XDG_DATA_HOME/wrone/locale/<lang>/LC_MESSAGES/wrone.mo`
  （0644），manifest 记录两路径；把自定义覆盖 `.mo` 放到安装路径后，
  安装的 `wrone --help` 在 `LANG=zh_CN` 输出 `安装目录 .mo 覆盖`，证明外部
  覆盖生效；`uninstall-user.sh --no-systemd` 删除了 locale 目录并保留
  `config.toml`。日志 `logs/install-user.log`、`logs/uninstall-user.log`。

## 4. 复现命令

```bash
RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true bash framework/evidence/W-042/verify.sh
python3 scripts/check-i18n.py
RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true cargo fmt --all -- --check
RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true cargo clippy --workspace --all-targets -- -D warnings
RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true cargo test --workspace
bash scripts/verify-all.sh
WRONE_VERSION=1.2.0-bo018-local bash scripts/package-deb.sh --mock --force
dpkg-deb --fsys-tarfile dist/wrone_1.2.0-bo018-local+mock_amd64.deb | tar -tf - | grep locale
```

## 5. 未运行 / 边界（不写成 PASS）

- 真实 GNOME Wayland 会话下的 GTK 设置窗口/托盘中文视觉截图复核：NOT_RUN
  （本次无图形会话；GTK 设置窗口用 host 编译通过、文案经 gettext 与目录校验，
  托盘 D-Bus/单元测试 PASS，但未做真实桌面中文截图）。
- 系统未安装 `msgfmt`/`xgettext`；`.mo` 生成使用仓库内纯 Rust 编译与
  `wrone compile-po`，未调用外部 gettext 工具。
- 仅发布 `en` 与 `zh_CN`；`zh`/`zh-TW` 等中文变体当前回退到 `zh_CN`，其他
  语言回退到英文源文案（不声称“99 语言”）。
- `.desktop`/AppStream 元数据本地化不在 BO-018 二元验收范围，未改动。
