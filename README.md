# Wrone

**Ubuntu 离线语音输入法**：IBus 直接提交，sherpa-onnx 流式识别，llama.cpp 本地润色，Kokoro 本地朗读。

- 平台：Ubuntu 26.04 LTS / GNOME 50 Wayland / IBus 1.5.34+
- 状态：**M5 产品化中**。daemon 已装配真实 ASR/LLM/TTS 并通过固定 WAV 端到端验证；
  配置/模型 CLI（W-016）、托盘（W-017）与 `.deb`/无 sudo 安装（W-018）已完成；
  W-019 性能基线（默认档 7/7 达标）与 W-020 隐私/安全审计（`PASS=20`）已完成，
  下一步是发布准备。GTK 设置页仍为 `NOT_RUN`；残余风险见
  [`framework/docs/PROJECT-000/03-security.md`](framework/docs/PROJECT-000/03-security.md)
- 规划：[`CAPABILITY_MAP.md`](CAPABILITY_MAP.md)
- 架构基线：[`framework/docs/PROJECT-000/`](framework/docs/PROJECT-000/)
- 任务卡：[`framework/docs/PROJECT-001/04-task-cards.md`](framework/docs/PROJECT-001/04-task-cards.md)

## 快速命令（开发）

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash scripts/verify-all.sh
bash scripts/audit-security.sh   # 静态扫描 + 权限 + 脱敏日志
```

## 运行 daemon（W-015）

默认构建只包含 mock 引擎，便于门禁与无模型环境：

```bash
cargo run -p wrone-cli -- daemon --mock
cargo run -p wrone-cli -- status
```

真实引擎需要显式构建 feature 并指定本地模型（模型不入 Git，见 F-05）：

```bash
export SHERPA_ONNX_LIB_DIR="$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib"
export WRONE_ASR_MODEL_DIR=/path/to/streaming-zipformer
export WRONE_ASR_FINAL_DIR=/path/to/sensevoice
export WRONE_TTS_MODEL_DIR=/path/to/kokoro
cargo build -p wrone-cli --features sherpa,llama
./target/debug/wrone daemon            # 后台；日志在 $XDG_CACHE_HOME/wrone/daemon.log
./target/debug/wrone daemon --foreground   # systemd 使用
```

`llm.server_binary` / `llm.model`（以及可选的 `llm.mmproj`）必须在
`$XDG_CONFIG_HOME/wrone/config.toml` 中配置。模型缺失时 daemon 会在绑定 socket
之前失败，不会静默回落到 mock（F-02）。

systemd user unit：

```bash
cp packaging/wrone-daemon.service ~/.config/systemd/user/
# 将模型路径与 SHERPA_ONNX_LIB_DIR 写入 ~/.config/wrone/daemon.env
systemctl --user daemon-reload
systemctl --user enable --now wrone-daemon
systemctl --user status wrone-daemon
```

`wrone daemon` 默认后台启动并等待 socket 就绪；`--no-hotkeys` 仅用于自动化门禁，
它会跳过 portal 注册但保留 IPC。

## 安装与卸载（W-018）

`.deb` 默认构建真实引擎（`sherpa,llama`），随包携带 sherpa-onnx 运行库，但不包含
任何模型。构建与用户级安装：

```bash
bash scripts/package-deb.sh
dpkg-deb --info dist/wrone_0.1.0_amd64.deb
dpkg-deb --contents dist/wrone_0.1.0_amd64.deb

# 无 sudo，安装到 ~/.local；不会覆盖已有 config.toml/daemon.env
bash scripts/install-user.sh --from-deb dist/wrone_0.1.0_amd64.deb
```

安装会写入：

- `~/.local/bin/{wrone,wrone-daemon,wrone-ibus,wrone-tray}`
- `~/.local/lib/wrone/`（`$ORIGIN` 相对路径解析的 sherpa-onnx 运行库）
- `~/.local/share/ibus/component/wrone-ibus.component.xml`
- `~/.config/systemd/user/{wrone-daemon.service,wrone-tray.service}`
- `~/.config/wrone/{config.toml,daemon.env}`（仅当文件不存在时创建，权限 0600）
- `~/.local/share/wrone/models.toml`（模型清单，供 `wrone models` 使用）
- `~/.local/share/wrone/install-manifest.txt`（卸载只删这里记录的文件）

然后导入模型并启动：

```bash
~/.local/bin/wrone doctor
~/.local/bin/wrone models import asr-streaming-zipformer-bilingual-zh-en /path/to/model
~/.local/bin/wrone models import asr-sensevoice-small-int8 /path/to/sensevoice
~/.local/bin/wrone models import tts-kokoro-multi-lang-v1-1-fp32 /path/to/kokoro
systemctl --user start wrone-daemon.service wrone-tray.service
```

`pipewire-bin` 与 `ibus` 由包依赖声明；GTK4/Adw 开发包不在依赖里。`--mock` 只用于
结构门禁，会生成 `wrone_<version>+mock_amd64.deb`，不会静默替换正式包。卸载保留
配置与模型：

```bash
bash scripts/uninstall-user.sh
```

系统级 `/usr` 安装不在 W-018 范围；`dpkg -i` 需要 sudo，本机不可用。

## 托盘（W-017）

托盘是纯 Rust `zbus` 的 StatusNotifierItem + DBusMenu，不依赖 GTK：

```bash
cargo run -p wrone-ui --bin wrone-tray
```

需要 daemon 已在运行，并需要 `org.kde.StatusNotifierWatcher`（Ubuntu 默认的
AppIndicator 扩展提供）。没有 watcher 时托盘记录一条 warning 后继续运行，不会崩溃。
图标随 daemon 状态变化：Idle/Listening/Finalizing/Rewriting/Committing/Speaking/Error。
菜单提供开始/停止听写、朗读选区、停止朗读、设置和退出；点击走版本化 IPC。
daemon 重启后托盘自动重连并恢复状态。

`Settings` 目前只弹通知提示配置文件路径（GTK 设置窗口尚未实现）；`Quit tray`
只退出托盘，不关闭 daemon。自动化证据见 `framework/evidence/W-017/`；GNOME
禁止自动截图，顶栏截图记为 `NOT_RUN`。

## 设置与模型（W-016）

配置使用点号路径，类型从当前值推断；写入是 0600 的原子替换，非法值不会落盘：

```bash
wrone config list
wrone config get llm.timeout_ms
wrone config set llm.timeout_ms 900
wrone config set audio.device alsa_input.usb-mic
wrone config set llm.extra_args '["--no-webui","--threads","4"]'
wrone config unset audio.device
```

`llm.api_key` 在终端输出中显示为 `<redacted>`，但会保存在 0600 的
`$XDG_CONFIG_HOME/wrone/config.toml` 中供 llama-server 使用。

模型清单只记录身份、许可证与 SHA-256，模型文件不入 Git（F-05）：

```bash
wrone models list                 # profile、许可证、大小、本地状态
wrone models list --verify        # 额外计算 SHA-256（大模型会慢）
wrone models import asr-streaming-zipformer-bilingual-zh-en \
  /home/user/AndroidStudioProjects/naoacrtoc/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20
wrone models verify
```

`models import` 会先校验源目录中每个文件的 SHA-256，再在
`$XDG_DATA_HOME/wrone/models/<profile-id>` 创建**符号链接**，不复制
`.onnx` / `.gguf`。清单搜索顺序为 `--manifest` →
`WRONE_MODELS_MANIFEST` → `$XDG_DATA_HOME/wrone/models.toml` →
`framework/models.toml`；模型根目录可用 `WRONE_MODELS_DIR` 覆盖。

GTK4/Adwaita 设置页保留在 `wrone-ui` 的 `gui` feature 后面。默认构建不链接
GTK；`cargo build -p wrone-ui --features gui` 在缺少
`pkg-config`/`libgtk-4-dev`/`libadwaita-1-dev` 时会给出明确的构建错误。
本机没有这些开发头文件，实际 GUI 验收记为 `NOT_RUN`，CLI 设置面已可用。

## 当前环境约束

本机 **没有 sudo**，且未安装 GTK4/libadwaita/dbus 的开发头文件。因此：

- `wrone-core`、`wrone-audio`、`wrone-asr`、`wrone-llm`、`wrone-tts`、`wrone-ime`、`wrone-cli` 必须能在**无系统开发头文件**的环境构建。
- 音频采集/播放优先使用已安装的 `pw-record` / `pw-play`。
- IBus 引擎使用纯 Rust D-Bus（zbus）实现，避免依赖 `libdbus-1-dev`。
- `wrone-ui` 的 GTK4 前端是**可选的后续任务**；GUI 构建需要另行准备本地 sysroot 或安装 dev 包。CLI 与托盘（纯 Rust）先保证可用。

## 许可

代码：`MIT OR Apache-2.0`，完整文本见 `LICENSE-MIT` 与 `LICENSE-APACHE`。
模型各自遵循其原始许可证，见 `framework/docs/PROJECT-000/02-architecture.md` 的模型登记表。
