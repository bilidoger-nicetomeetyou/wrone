# Wrone

**Offline voice input for Ubuntu.** IBus-native dictation with streaming Chinese/English recognition (sherpa-onnx), local rewriting with llama.cpp, and local speech output with Kokoro. Audio, transcripts, and prompts stay on your machine: no cloud, no account, no telemetry.

- **Platform:** Ubuntu 26.04 LTS · GNOME 50 Wayland · IBus 1.5.34+
- **Status:** preview / release candidate — not GA. Known limits are documented in [RELEASE-NOTES.md](RELEASE-NOTES.md).
- **Install:** user-level `.deb`, no sudo — see “安装与卸载” below, then run `wrone doctor` and download the models.
- **Docs:** [architecture](framework/docs/PROJECT-000/) · [changelog](CHANGELOG.md) · [release notes](RELEASE-NOTES.md)
- **中文说明:** 见下方 [中文说明](#中文说明)。

---

## 中文说明

**Ubuntu 离线语音输入法**：IBus 直接提交，sherpa-onnx 流式识别，llama.cpp 本地润色，Kokoro 本地朗读。

- 平台：Ubuntu 26.04 LTS / GNOME 50 Wayland / IBus 1.5.34+
- 状态：**0.2.0-preview.2 预览版 / 发布候选**，不是 GA。daemon 已装配真实 ASR/LLM/TTS
  并通过固定 WAV 端到端验证；配置/模型 CLI（W-016）、托盘（W-017）、
  GTK4/Adwaita 设置窗口（W-022）与 `.deb`/无 sudo 安装（W-018）已完成；
  W-019 默认档性能 7/7、W-020 隐私/安全审计 `PASS=20`、W-021 发布候选门禁
  已覆盖自动部分。真实 VM 中 ASR → IBus 提交已验证（W-005 修复）；
  真实 GNOME Wayland（KVM guest）聚焦自动听写、密码/PIN/终端排除与
  焦点切换压力矩阵已通过 W-023；F-11 残余边界见
  [`RELEASE-NOTES.md`](RELEASE-NOTES.md)。
- 变更记录：[`CHANGELOG.md`](CHANGELOG.md)
- 发布检查表：[`framework/docs/PROJECT-000/05-release-readiness.md`](framework/docs/PROJECT-000/05-release-readiness.md)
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
bash scripts/release-check.sh    # 全量门禁 + 真实包 + 安装/卸载 + 性能/安全
```

## 发布候选（W-021）

当前产物是 `wrone_0.2.0-preview.2_amd64.deb` 预览版。发布构建必须显式重建真实
引擎包（`package-deb.sh` 默认拒绝覆盖已有制品）；发布门禁在隔离 `HOME` 中
安装/重装/卸载，重跑默认档性能和隐私审计，并生成
`dist/SHA256SUMS` 与 `dist/wrone-0.2.0-preview.2-release-manifest.txt`：

```bash
bash scripts/package-deb.sh --force
bash scripts/release-check.sh
(cd dist && sha256sum -c SHA256SUMS)
cat dist/wrone-0.2.0-preview.2-release-manifest.txt
```

自动化门禁通过**不代表** GA 条件满足：W-009 CER、W-013 HQ 首包、真实桌面
视觉复核等仍是已知限制；W-023 已在 KVM GNOME Wayland guest 通过，ADR-013
也已由 acting SEC 签署（GA 前建议独立复阅）。GTK 设置窗口已通过 Xvfb 映射
冒烟，但真实 GNOME 桌面视觉复核仍为 `NOT_RUN`。安装步骤、验证范围和回滚
方式见 [`RELEASE-NOTES.md`](RELEASE-NOTES.md)。

## 发布签名与可复现构建（W-030）

发布门禁在 W-021/W-026 之后对当前制品计算
`dist/SHA256SUMS`、`dist/wrone-<version>-provenance.json`，并生成
`SHA256SUMS.asc` 与 manifest 的分离签名。签名之后不要再运行 W-021，因为它会
重写 `SHA256SUMS` 和 manifest。

预览签名公钥（2026-11-12 生成，**本地预览开发密钥，不是项目或第三方信任
锚**）：

- 指纹：`EEFCD0197069FF4C0EEE7A7590AA0E9B53319422`
- UID：`Wrone Release (local preview 20261112) <wrone@example.invalid>`
- 公钥：`dist/wrone-release-key.asc`，仓库副本见
  `framework/evidence/W-030/bundle/wrone-release-key.asc`
- 私钥只在本机 `~/.gnupg`，不入库、不写入证据。

```bash
gpg --import dist/wrone-release-key.asc
gpg --fingerprint EEFCD0197069FF4C0EEE7A7590AA0E9B53319422

# 严格校验：签名 -> SHA256SUMS -> manifest -> provenance/SBOM -> 包内容
# preview.2 早于 W-030，未使用可复现构建，因此这里不加 --require-reproducible
bash scripts/verify-release.sh dist/wrone_0.2.0-preview.2_amd64.deb \
  --public-key dist/wrone-release-key.asc \
  --fingerprint EEFCD0197069FF4C0EEE7A7590AA0E9B53319422
```

`--require-reproducible` 只应在制品确实来自可复现构建时使用（W-030 卡片构建
和 GA 制品）。签名与复现构建：

```bash
# 两次干净构建必须得到相同 SHA-256
WRONE_VERSION=1.0.0 bash scripts/package-deb.sh --reproducible --clean \
  --target-dir /tmp/wrone-build-1 --output /tmp/wrone-build-1/wrone_1.0.0_amd64.deb
WRONE_VERSION=1.0.0 bash scripts/package-deb.sh --reproducible --clean \
  --target-dir /tmp/wrone-build-2 --output /tmp/wrone-build-2/wrone_1.0.0_amd64.deb

# 发布门禁生成 manifest 后签名；SBOM 复用 W-026 的当前审计结果
WRONE_SIGNING_KEY=EEFCD0197069FF4C0EEE7A7590AA0E9B53319422 \
  bash scripts/sign-release.sh --deb dist/wrone_1.0.0_amd64.deb \
  --sbom framework/evidence/W-026/audit-latest/sbom.cdx.json --reproducible
```

GA 前仍需完成密钥仪式或由发布负责人明确接受这把预览密钥；在此之前不得把
它描述为项目长期信任锚。

## 使用：聚焦自动听写（ADR-013，当前源码，未发布）

以下描述当前源码的行为；已发布的 `0.2.0-preview.2` 制品仍使用全局热键，
两者触发方式不同。当前源码尚未发布。

Wrone 不注册任何全局快捷键。把 Wrone 选为当前 IBus 输入法后，焦点进入
可编辑输入框即自动开麦；停顿后自动转写并经 IBus 提交到同一输入框。`Esc`
只取消当前听写，空闲时交还应用。

1. 安装并启动 `wrone-daemon.service` 与 `wrone-tray.service`（见下文）。
2. 在 GNOME“键盘 → 输入源”中添加 Wrone，并切换到它（IBus engine 名
   `wrone`）。
3. 聚焦任意可编辑输入框；托盘状态变为 `Listening` 后直接说话。
4. 焦点离开输入框会立即取消本次听写并清空预编辑；迟到结果会被 epoch
   校验丢弃，提交前还会核对 daemon 当前上下文。受 IBus 全局引擎限制，
   仍存在无法原子消除的 TOCTOU 窗口（见下）。

以下上下文默认不自动录音：

- IBus `ContentType` 的 purpose 为 `PASSWORD`、`PIN`、`TERMINAL`；
- hints 含 `PRIVATE` 或 `HIDDEN_TEXT`。

该判定依赖客户端上报 `ContentType`。如果某个应用从不报告输入用途，引擎
无法把它与普通输入框区分，可能仍会按普通输入框启动；这类应用请先切回其他
输入法。真实 GNOME Wayland（KVM guest）逐项验收见 W-023（`PASS`，使用
虚拟 PipeWire 声源；物理麦克风与噪声环境仍为 `NOT_RUN`）。

跨应用提交边界：提交最终文本前，引擎会查询 ibus-daemon 的
`CurrentInputContext` 并与当前焦点上下文比对；不一致、无焦点、查询失败或
超过 250 ms 未响应都会丢弃该次提交。但 stock IBus 1.5.34 的全局引擎模式
没有按上下文原子的提交接口，“核对→发送”之间仍存在无法原子消除的
TOCTOU 窗口；该残余按次数有界（每次听写最多一个已生成的 final 文本），
时间窗没有硬实时上界，250 ms 只限制查询。Wrone 不宣称绝对零跨应用提交；
W-023 已在真实 GNOME Wayland（KVM guest）做了 140 次切换压力测试：66 次
`commit` 桶切换落在 `FinalText` 后 0–240 ms，观察到 0 次跨应用插入
（“140 次中未观察到”，不是绝对零）；另有 5 次 `CommitText` 在
`FocusOutId` 前 2.2–5.5 ms 发出并被客户端丢弃，未插入任何窗口。

无声与 VAD：

- 聚焦后 3 秒内没有检测到语音时静默回到 `Idle`，不弹错误通知，也不提交
  空转写。
- 关闭 VAD（`audio.vad_enabled = false`）时，Focus 模式仍使用同一 3 秒
  预算，并以能量门限判断是否听到语音：需连续 3 个 20 ms chunk（60 ms）
  超过门限，单个噪声 chunk 不会锁存录音。检测到语音后按既有语义录到最长
  录音上限，不会把 3 秒当作硬截断；持续超过 60 ms 的噪声仍可能锁存。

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

`wrone daemon` 默认后台启动并等待 socket 就绪；`--no-hotkeys` 是已废弃的
兼容 no-op，仅用于旧自动化脚本，不影响聚焦自动听写。

## 安装与卸载（W-018）

`.deb` 默认构建真实引擎（`sherpa,llama`），随包携带 sherpa-onnx 运行库，但不包含
任何模型。构建与用户级安装：

```bash
bash scripts/package-deb.sh
dpkg-deb --info dist/wrone_0.2.0-preview.2_amd64.deb
dpkg-deb --contents dist/wrone_0.2.0-preview.2_amd64.deb

# 无 sudo，安装到 ~/.local；不会覆盖已有 config.toml/daemon.env
bash scripts/install-user.sh --from-deb dist/wrone_0.2.0-preview.2_amd64.deb
```

安装会写入：

- `~/.local/bin/{wrone,wrone-daemon,wrone-ibus,wrone-tray,wrone-settings}`
- `~/.local/lib/wrone/`（`$ORIGIN` 相对路径解析的 sherpa-onnx 运行库）
- `~/.local/share/ibus/component/wrone-ibus.component.xml`
- `~/.config/systemd/user/{wrone-daemon.service,wrone-tray.service}`
- `~/.config/wrone/{config.toml,daemon.env}`（仅当文件不存在时创建，权限 0600）
- `~/.local/share/wrone/models.toml`（模型清单，供 `wrone models` 使用）
- `~/.local/share/wrone/install-manifest.txt`（卸载只删这里记录的文件）

然后获取模型并启动：

```bash
~/.local/bin/wrone doctor
# 三选一：联网下载 / 离线 bundle / 手动 import（详见“模型与配置”）
~/.local/bin/wrone models download asr-streaming-zipformer-bilingual-zh-en
~/.local/bin/wrone models bundle import /media/usb/asr-bundle
~/.local/bin/wrone models import asr-streaming-zipformer-bilingual-zh-en /path/to/model
# 其余 profile（sensevoice、Kokoro、LLM）按 doctor 提示处理
systemctl --user start wrone-daemon.service wrone-tray.service
```

`pipewire-bin` 与 `ibus` 由包依赖声明；GTK 运行时（`libgtk-4-1`、
`libadwaita-1-0 >= 1.4`）随 `wrone-settings` 一起声明，GTK/Adw 开发包不在
依赖里。`--mock` 只用于结构门禁，会生成 `wrone_<version>+mock_amd64.deb`，
不会静默替换正式包。卸载保留配置与模型：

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
菜单提供朗读选区、停止朗读、设置和退出；**不提供手动开始/停止听写**，
听写只由输入框焦点触发。点击走版本化 IPC。选区采集尚未实现，朗读选区
当前会显式返回错误，不会静默朗读其他文本。daemon 重启后托盘自动重连并
恢复状态。

`Settings` 启动与托盘同目录的 `wrone-settings`（安装后为
`~/.local/bin/wrone-settings`），第二个实例会激活已有窗口；只有启动失败时才
回退到通知。`Quit tray` 只退出托盘，不关闭 daemon。自动化证据见
`framework/evidence/W-017/`；GNOME 禁止自动截图，顶栏截图记为 `NOT_RUN`。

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

模型清单只记录身份、许可证与 SHA-256，模型文件不入 Git（F-05）。
`wrone models download` 使用受控 `curl` 子进程（ADR-014），只允许 HTTPS；
非回环 HTTP 在启动 curl 前即被拒绝。下载失败保留暂存文件以便续跑，校验失败
清理暂存，只有完整目录才会原子出现：

```bash
wrone models list                 # profile、许可证、大小、本地状态
wrone models list --verify        # 额外计算 SHA-256（大模型会慢）

# 1) 联网下载：ModelScope 主源，断点续传 + SHA-256/尺寸校验
wrone models download asr-streaming-zipformer-bilingual-zh-en

# 2) 内网镜像（HTTPS）或测试 fixture：显式覆盖 base URL
wrone models download asr-streaming-zipformer-bilingual-zh-en \
  --base-url https://mirror.example.invalid/models

# 3) 离线 bundle：在联网机器打包，在断网机器校验并导入
wrone models bundle create asr-streaming-zipformer-bilingual-zh-en \
  --output /media/usb/asr-bundle
wrone models bundle verify /media/usb/asr-bundle
wrone models bundle import /media/usb/asr-bundle

# 4) 手动 import：校验现有目录后创建符号链接
wrone models import asr-streaming-zipformer-bilingual-zh-en \
  /home/user/AndroidStudioProjects/naoacrtoc/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20
wrone models verify
```

`models import` 与 `bundle import` 会先校验每个文件的 SHA-256，再在
`$XDG_DATA_HOME/wrone/models/<profile-id>` 创建**符号链接**，不复制
`.onnx` / `.gguf`；因此离线 bundle 导入后必须保留 bundle 目录，或改用
`models download` 得到独立目录。bundle 的 `SHA256SUMS` 只证明内容完整性，
不证明来源真实性；第三方模型仍应从可信渠道获取。

清单搜索顺序为 `--manifest` → `WRONE_MODELS_MANIFEST` →
`$XDG_DATA_HOME/wrone/models.toml` → `framework/models.toml`；模型根目录可用
`WRONE_MODELS_DIR` 覆盖。缺少模型时 `wrone doctor` /
`wrone models list --verify` 会给出下载、bundle 或 import 的下一步命令；
daemon 运行期仍显式失败，不会回落 mock 或云端（F-02）。

### 图形设置窗口（W-022）

`wrone-settings` 是真实 GTK4/libadwaita 窗口，编辑音频、ASR、TTS、LLM、
隐私字段；保存先 `WroneConfig::validate`，未在界面暴露的模型路径/API key
会原样保留。daemon 运行时，窗口通过 IPC `SetConfig` 保存（ADR-015）：

- **已生效**：`asr.endpoint_silence_ms`、`tts.quality`、`tts.voice`、
  `tts.speed`、`privacy.log_transcripts`、`privacy.retain_history` 立即应用。
- **需重启**：模型路径、`audio.*`、`llm.*`、端口/密钥等写入文件，但当前
  进程继续使用旧值；窗口明确显示 `Saved for the next start`，不会伪装成已生效。
- **daemon 未运行**：仅当 socket 不存在时直接 0600 原子写盘，并提示下次启动
  生效。socket 存在但连接失败（stale socket）时只报错，不直接写文件。
- **自定义 `--config`**：默认不连接默认 daemon（避免把更新写进另一个文件）；
  需要同时传 `--socket` 指向用同一配置启动的 daemon，或按离线模式保存。

```bash
# 安装包已包含该二进制时
wrone-settings
# 源码构建：主机有 GTK 头文件时直接构建，否则使用 checked-in Docker 镜像
bash scripts/build-gui.sh
./target/release/wrone-settings --config ~/.config/wrone/config.toml
# 自定义配置 + 对应 daemon socket
./target/release/wrone-settings --config /tmp/wrone.toml --socket /run/user/1000/wrone/custom.sock
```

`gui` feature 是可选的，默认 workspace 构建不链接 GTK。`scripts/build-gui.sh`
在缺少 `pkg-config`/`libgtk-4-dev`/`libadwaita-1-dev` 时自动使用
`scripts/gtk-dev.Dockerfile`（Ubuntu 26.04 + GTK 4.22 + libadwaita 1.9）。
`--smoke-test` 仅用于 CI：创建并映射窗口后退出，返回 0 表示 GTK 正常初始化。
配置损坏时窗口显示错误页，不会用默认值覆盖原文件。

## 当前环境约束

本机 **没有 sudo**；有 GTK4/libadwaita 开发头文件（2026-11-10 实测），
但没有 dbus/asound 开发头文件。因此：

- `wrone-core`、`wrone-audio`、`wrone-asr`、`wrone-llm`、`wrone-tts`、`wrone-ime`、`wrone-cli` 必须能在**无系统开发头文件**的环境构建。
- 音频采集/播放优先使用已安装的 `pw-record` / `pw-play`。
- IBus 引擎使用纯 Rust D-Bus（zbus）实现，避免依赖 `libdbus-1-dev`。
- `wrone-ui` 的默认构建仍只含托盘（纯 Rust）；GTK 设置窗口在 `gui` feature 后，
  由 `scripts/build-gui.sh` 优先用主机工具链构建，缺头文件时回退 Docker。

## 许可

代码：`MIT OR Apache-2.0`，完整文本见 `LICENSE-MIT` 与 `LICENSE-APACHE`。
模型各自遵循其原始许可证，见 `framework/docs/PROJECT-000/02-architecture.md` 的模型登记表。
