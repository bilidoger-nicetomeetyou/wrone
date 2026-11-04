# Wrone

**Ubuntu 离线语音输入法**：IBus 直接提交，sherpa-onnx 流式识别，llama.cpp 本地润色，Kokoro 本地朗读。

- 平台：Ubuntu 26.04 LTS / GNOME 50 Wayland / IBus 1.5.34+
- 状态：**M5 产品化中**。daemon 已装配真实 ASR/LLM/TTS 并通过固定 WAV 端到端验证；
  设置、托盘与安装包（W-016..W-018）待完成
- 规划：[`CAPABILITY_MAP.md`](CAPABILITY_MAP.md)
- 架构基线：[`framework/docs/PROJECT-000/`](framework/docs/PROJECT-000/)
- 任务卡：[`framework/docs/PROJECT-001/04-task-cards.md`](framework/docs/PROJECT-001/04-task-cards.md)

## 快速命令（开发）

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash scripts/verify-all.sh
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

## 当前环境约束

本机 **没有 sudo**，且未安装 GTK4/libadwaita/dbus 的开发头文件。因此：

- `wrone-core`、`wrone-audio`、`wrone-asr`、`wrone-llm`、`wrone-tts`、`wrone-ime`、`wrone-cli` 必须能在**无系统开发头文件**的环境构建。
- 音频采集/播放优先使用已安装的 `pw-record` / `pw-play`。
- IBus 引擎使用纯 Rust D-Bus（zbus）实现，避免依赖 `libdbus-1-dev`。
- `wrone-ui` 的 GTK4 前端是**可选的后续任务**；GUI 构建需要另行准备本地 sysroot 或安装 dev 包。CLI 与托盘（纯 Rust）先保证可用。

## 许可

代码：`MIT OR Apache-2.0`。模型各自遵循其原始许可证，见 `framework/docs/PROJECT-000/02-architecture.md` 的模型登记表。
