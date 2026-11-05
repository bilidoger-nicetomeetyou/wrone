# W-022 GTK4/Adwaita 设置窗口证据

- 结论：**自动构建、clippy、单测、Xvfb 窗口映射、打包脚本检查 PASS；
  真实 Ubuntu 26.04 VM 中的安装/使用测试 PASS（`0.2.0-preview.2` 发布包，
  覆盖真实 ASR、IBus 提交、Kokoro TTS 与设置窗口）；
  真实 GNOME Wayland 人工视觉复核 NOT_RUN**
- 日期：2026-11-05
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-022` → `framework/evidence/W-022/verify.sh`
- 最新卡片日志：`framework/evidence/W-022/verify-20261105-131023.log`
  （`summary: PASS=1 FAIL=0 NOT_RUN=1`，NOT_RUN 行来自真实桌面视觉复核）
- GTK 构建环境：Ubuntu 26.04 容器镜像 `wrone-gtk-dev`，
  GTK 4.22.4、libadwaita 1.9.1；crate `gtk4 0.11.5`、`libadwaita 0.9.2`
  （启用 `v1_4` 以使用 `AdwEntryRow`/`AdwSpinRow`/`AdwSwitchRow`）

## 交付内容

| 能力 | 位置 | 说明 |
|---|---|---|
| GUI feature | `crates/wrone-ui/Cargo.toml` | `gui = ["dep:gtk4", "dep:libadwaita"]`；默认构建不解析 GTK |
| 设置窗口 | `crates/wrone-ui/src/settings/gtk_ui.rs` | Audio / Recognition / TTS / Local polish / Hotkeys / Privacy / Configuration 七组 `AdwPreferencesGroup` |
| 纯逻辑模型 | `crates/wrone-ui/src/settings/form.rs` | `SettingsDraft` 解析、校验、保存；无 GTK/显示服务器依赖 |
| 二进制 | `crates/wrone-ui/src/bin/wrone-settings.rs` | `--config`、`--smoke-test`、`--debug`、`--version`、`--help` |
| 托盘联动 | `crates/wrone-ui/src/tray/service.rs` | 优先启动托盘同目录的 `wrone-settings`，失败才回退通知 |
| 构建入口 | `scripts/build-gui.sh`、`scripts/gtk-dev.Dockerfile` | 主机有 pkg-config+GTK 头文件时本地构建，否则用 Docker |
| 打包 | `scripts/package-deb.sh`、`scripts/install-user.sh`、`scripts/uninstall-user.sh` | 安装/卸载 `wrone-settings`，声明 GTK/Adw 运行时依赖 |

保存路径复用 `WroneConfig::validate` + 原子 `save`（0600）。界面未暴露的
`asr.model_dir`、`llm.model`、`llm.mmproj`、`llm.api_key`、`llm.port`、
`llm.extra_args` 等字段从原始配置克隆，保存时原样保留。

## 验收断言核对

1. **默认构建保持 GTK-free**
   - `cargo tree -p wrone-ui -e normal --offline` 无 `gtk4`/`libadwaita`；
     脚本命中即 FAIL。
   - `cargo build -p wrone-ui --offline` 在无 `pkg-config`、无 GTK 开发头的
     主机上通过。
2. **`gui` feature 真实编译并通过静态检查**
   - 容器内 `cargo clippy -p wrone-ui --all-targets --features gui -- -D warnings`
     PASS。
   - `cargo test -p wrone-ui --features gui --lib`：28 passed。
3. **草稿模型语义**
   - `round_trips_editable_fields_and_preserves_hidden_ones`：所有可编辑字段
     往返一致，模型路径/API key/端口/extra_args 不变。
   - 非数字、越界 `tts.speed`、越界 `history_limit` 均返回 `WroneError::Config`。
   - `loads_defaults_when_the_file_is_absent_and_refuses_broken_toml`：文件不存在
     用默认值；损坏 TOML 返回错误而不是覆盖。
   - `save_writes_a_loadable_private_config`：保存后可重新加载，权限 0600。
4. **有效配置 smoke**
   - `dbus-run-session -- xvfb-run -a ./target/release/wrone-settings
     --smoke-test --config <valid>` 退出 0，输出
     `wrone-settings: settings window presented`。
   - 运行前后配置 SHA-256 相同，冒烟不写盘。
5. **损坏配置 smoke**
   - `[tts] quality = "ultra"` 打开显式错误页，窗口仍成功映射并退出 0。
   - 原文件首行仍为 `[tts]`，未被默认配置替换。
6. **发布二进制链接正确**
   - `readelf -d target/release/wrone-settings` 含 `libgtk-4.so.1` 与
     `libadwaita-1.so.0`；无绝对 `RPATH`/`RUNPATH`。
   - 二进制 2,070,672 字节；主机 `ldd` 解析到系统 GTK/Adw 运行时。
7. **打包/安装/卸载集成**
   - `package-deb.sh` 安装 `usr/bin/wrone-settings`，`Depends` 含
     `libgtk-4-1`、`libadwaita-1-0 (>= 1.4.0)`，且拒绝 GTK `-dev`/`pkg-config`。
   - `install-user.sh --from-deb` 断言安装后 `wrone-settings --version` 匹配
     workspace 版本；`uninstall-user.sh` 删除该二进制且保留配置/模型。
8. **真实桌面视觉复核**
   - **NOT_RUN**：本机无 sudo、无 GTK 开发头文件，且自动化只在 Xvfb 中渲染。
     未在真实 GNOME Wayland 会话人工检查窗口布局/缩放/主题，故不写 PASS。
   - 2026-11-05 增补：已在真实 Ubuntu 26.04 VM 的 Xvfb/X11 会话中运行
     安装后的 `wrone-settings`（560×760，`--smoke-test` rc=0），但没有
     GNOME Wayland、HiDPI、暗色主题或逐控件交互，仍不改变本项 NOT_RUN。

## 真实 VM 安装与使用测试（2026-11-05）

在 Multipass `wrone-vm`（Ubuntu 26.04.1，4 vCPU/5.8 GiB，Xvfb + openbox
X11，PipeWire 虚拟麦克风）中安装 `dist/wrone_0.2.0_amd64.deb`，导入真实
sherpa-onnx ASR、SenseVoice 二次识别与 Kokoro TTS，走真实使用路径：
聚焦 GTK4 输入框 → 引擎本地 `Ctrl+Alt+Space` → ASR → IBus 提交；
另做 TTS 回环录音与设置窗口启动/截图。LLM 显式关闭。

| 断言 | `0.2.0-preview.1` 发布包 | `4e7a1e2` 修复引擎（手工替换） | `0.2.0-preview.2` 发布包 |
|---|---|---|---|
| `IBUS_ENGINE` / `DAEMON_SOCKET` | PASS | PASS | PASS |
| `DICTATION_COMMIT` | **FAIL**（输入框为空） | **PASS** | **PASS** |
| `IBUS_SERIALIZATION_CRITICALS` | 14 | **0** | **0** |
| `TTS_AUDIO` | PASS（25 s 采集窗口内有非静音音频，peak 9170） | PASS（同左） | PASS（同左） |
| `SETTINGS_GUI` | PASS（560×760，smoke rc=0） | PASS（同左） | PASS（同左） |
| `OVERALL` | **FAIL** | **PASS** | **PASS** |

preview.1 引擎把 `CommitText`/`UpdatePreeditText` 发成裸字符串，
`ibus-daemon` 以 `ibus_serializable_deserialize_object: should not be reached`
和 `text != NULL` 断言拒绝每条信号。修复提交 `4e7a1e2` 改为序列化
`IBusText`，W-005 门禁与勘误为 `4610416`，均已合入 main。
`0.2.0-preview.2` 的 `.deb` 在 VM 中覆盖安装后用同一套脚本复验，
结果与手工替换一致，证明发布制品本身可用。

完整日志、A/B 原始 critical、截图和复现脚本见
[`vm-usage/README.md`](vm-usage/README.md)。该测试不覆盖真实 GNOME
Wayland、物理热键、LLM 润色、实体麦克风/扬声器或设置窗口逐项交互；
这些仍是 `NOT_RUN`。

## 关键输出

```text
$ bash scripts/build-gui.sh
== building wrone-settings (release) in wrone-gtk-dev ==
warning: wrone-ui@0.2.0: GTK4/libadwaita headers detected; building the W-022 GTK settings window
    Finished `release` profile [optimized] target(s) in 12.53s
built: .../target/release/wrone-settings

$ readelf -d target/release/wrone-settings | grep NEEDED
 (NEEDED) Shared library: [libadwaita-1.so.0]
 (NEEDED) Shared library: [libgtk-4.so.1]
 (NEEDED) Shared library: [libgio-2.0.so.0]
 ...

$ ./target/release/wrone-settings --version
wrone-settings 0.2.0

$ dbus-run-session -- xvfb-run -a ./target/release/wrone-settings --smoke-test --config /tmp/valid.toml
wrone-settings: settings window presented

$ cat /tmp/broken.toml
[tts]
quality = "ultra"
# 窗口显示 “Cannot load configuration”，文件保持原样
```

## 环境说明

- 主机没有 `pkg-config`、`libgtk-4-dev`、`libadwaita-1-dev`；没有 sudo。
  `scripts/build-gui.sh` 自动选择 Docker，不修改主机包状态。
- `scripts/gtk-dev.Dockerfile` 固定 `ubuntu:26.04`，仅安装构建/冒烟所需包，
  不把 GTK 开发包装进运行时 `.deb` 依赖。
- 容器内 `dbus-run-session` 需要可解析的 UID；以 root 运行冒烟是容器内行为，
  与主机用户安装无关。clippy/单测仍以宿主 UID 运行，避免污染缓存权限。
- 冒烟环境设置 `GDK_BACKEND=x11`、`GSK_RENDERER=cairo`、`GTK_A11Y=none`；
  `libEGL DRI3` 警告来自 Xvfb 无 GPU，不影响窗口映射结果。

## NOT_RUN 与限制

- **真实 GNOME Wayland 视觉/交互复核 NOT_RUN**：未验证 HiDPI、暗色主题、
  输入法焦点、窗口动画和屏幕阅读器行为。
- **热键捕获 NOT_RUN**：热键以文本编辑，未实现按键录屏控件。
- **运行时热切换 NOT_RUN**：保存后提示重启 daemon；`SetConfig` 仍返回
  `Unsupported`（W-016 范围）。
- 音频设备枚举、模型下载页不在本卡范围。
- 冒烟只证明窗口能构建、映射并按预期退出，不证明每个控件的交互路径。

## 复现

```bash
bash scripts/verify-card.sh W-022
# 或直接：
bash framework/evidence/W-022/verify.sh
```

首次运行会构建 `wrone-gtk-dev` 镜像（约 8 分钟，需要 Docker 和外网）。
之后复用缓存，完整门禁约 4 秒（构建已缓存时）。脚本在
`/tmp/opencode/w022-verify` 与 `target/w022-smoke` 下工作，不触碰用户配置。
