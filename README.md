# Wrone

**Offline voice input for Ubuntu.** IBus-native dictation with streaming Chinese/English recognition (sherpa-onnx), local rewriting with llama.cpp, and local speech output with Kokoro. Audio, transcripts, and prompts stay on your machine: no cloud, no account, no telemetry.

- **Platform:** Ubuntu 26.04 LTS · GNOME 50 Wayland · IBus 1.5.34+
- **Status:** 1.2.0 stable (GA). The floating dictation bar replaces the `Super+Alt+R` shortcut (ADR-021/W-041): click `▶ 开始听写` for one sentence, or check `连续` first for continuous dictation. Only a standard primary-button click is accepted; side buttons and macro keys are ignored. Real GNOME Wayland KVM acceptance passed assertions 1–18; LibreOffice/Thunderbird and tray-icon rendering remain NOT_RUN and are disclosed in the release notes. Known limits are in [RELEASE-NOTES.md](RELEASE-NOTES.md).
- **Download:** [v1.2.0 release](https://github.com/bilidoger-nicetomeetyou/wrone/releases/tag/v1.2.0) — signed `.deb`, no model weights.
- **Install:** user-level `.deb`, no sudo — see “安装与卸载” below, then run `wrone doctor` and download the models.
- **Docs:** [architecture](framework/docs/PROJECT-000/) · [privacy](PRIVACY.md) · [changelog](CHANGELOG.md) · [release notes](RELEASE-NOTES.md)
- **中文说明:** 见下方 [中文说明](#中文说明)。

---

## 中文说明

**Ubuntu 离线语音输入法**：IBus 直接提交，sherpa-onnx 流式识别，llama.cpp 本地润色，Kokoro 本地朗读。

- 平台：Ubuntu 26.04 LTS / GNOME 50 Wayland / IBus 1.5.34+
- 状态：**1.2.0 稳定版（GA）**。用 IBus 浮窗的“开始听写”按钮和“连续”
  勾选取代 `Super+Alt+R`：单句点一下即可，连续先勾选再开始；只接受标准
  左键，不使用鼠标侧键或宏键。真实 GNOME Wayland KVM 断言 1–18 PASS；
  LibreOffice/Thunderbird 与托盘图标渲染为 NOT_RUN，按发布说明披露。
  安装步骤、验证范围与已知限制见 [`RELEASE-NOTES.md`](RELEASE-NOTES.md)。
- 下载：[v1.2.0 Release](https://github.com/bilidoger-nicetomeetyou/wrone/releases/tag/v1.2.0)
  — 已签名 `.deb`，不含模型权重。
- 变更记录：[`CHANGELOG.md`](CHANGELOG.md)
- 隐私政策：[`PRIVACY.md`](PRIVACY.md)（英文；无遥测、本地数据、模型下载与权限边界）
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

## Localization / 本地化

Wrone 的 CLI、托盘和 GTK 设置窗口使用 GNU gettext 目录文件（`po/en.po`、
`po/zh_CN.po`），由 `wrone-foundation` 在构建时编译并内嵌，无需系统安装
`msgfmt`/`gettext`。运行时按 gettext 优先级解析 `WRONE_LOCALE`、`LANGUAGE`、
`LC_ALL`、`LC_MESSAGES`、`LANG`，并优先加载安装的
`/usr/share/locale/<lang>/LC_MESSAGES/wrone.mo` 或
`$XDG_DATA_HOME/wrone/locale/<lang>/LC_MESSAGES/wrone.mo`：

```bash
LANG=en wrone --help
LANG=zh_CN wrone --help
WRONE_LOCALE=zh_CN wrone --help
python3 scripts/check-i18n.py            # 校验目录完整性与占位符
cargo test -p wrone-cli --test i18n      # locale 切换与外部 .mo 覆盖测试
```

翻译流程与目录格式见 [`po/README.md`](po/README.md)。

## Shell 补全

`wrone completions <shell>` 把补全脚本打印到 stdout，支持 `bash`、`zsh` 和
`fish`（其他 shell 会报错并以非零状态退出）。安装示例：

```bash
wrone completions bash > ~/.local/share/bash-completion/completions/wrone
wrone completions zsh  > ~/.zsh/completions/_wrone        # fpath 中的目录
wrone completions fish > ~/.config/fish/completions/wrone.fish
```

## 发布（W-032 / W-021）

当前产物是 `wrone_1.2.0_amd64.deb`。`1.2.0` 用 IBus 浮窗取代
`Super+Alt+R`：单句点“开始听写”，连续先勾选再开始；只接受标准左键，
不使用侧键或宏键。连续白名单、raw 敏感字段和托盘无听写入口保持不变。
W-041 的 KVM 验收证据见 `framework/evidence/W-041/`，发布说明见
[`RELEASE-NOTES.md`](RELEASE-NOTES.md)。

发布构建必须显式重建真实引擎包（`package-deb.sh` 默认拒绝覆盖已有制品）：

```bash
bash scripts/package-deb.sh --force
bash scripts/release-check.sh
(cd dist && sha256sum -c SHA256SUMS)
cat dist/wrone-1.2.0-release-manifest.txt
```

已知限制（8 h 墙钟、HQ 首包、内网镜像、GA 密钥信任锚等）见
[`RELEASE-NOTES.md`](RELEASE-NOTES.md)。

## 发布签名与可复现构建（W-030 / W-032）

GA 制品使用项目 GA 密钥 `7B4E482A8080B7C3D31512BB74B5BC393D9F1B04`
（`Wrone Release (GA 2026)`）签名。公钥随 Release 提供；私钥只在本机
`~/.gnupg`，不入库、不写入证据。该密钥是本机项目信任锚，不是 HSM、外部 CA
或第三方公证。

下载 Release 资产后（`sha256sum -c` 需要 `SHA256SUMS` 中列出的全部资产）：

```bash
gpg --import wrone-release-key.asc
gpg --fingerprint 7B4E482A8080B7C3D31512BB74B5BC393D9F1B04
gpg --verify SHA256SUMS.asc SHA256SUMS
sha256sum -c SHA256SUMS
```

`--require-reproducible` 只用于确实来自可复现构建的 GA 制品；发布门禁生成
manifest、provenance 与 SBOM，并做分离签名。

## 使用：浮窗听写（ADR-021 / W-041）

> 1.2.0 用 IBus 浮窗取代 `Super+Alt+R`。W-041 的 KVM 验收证据见
> `framework/evidence/W-041/`。

Wrone 不注册 XDG 全局快捷键，也不会因为输入框获得焦点而自动录音。把
Wrone 选为当前 IBus 输入法后，任何文本输入框获得焦点时，IBus 候选浮窗
显示两行：

- `▶ 开始听写`：主按钮，选中高亮；听写中变为 `■ 停止听写`。
- `☐ 连续`：只在连续听写可用时显示；勾选后变为 `☑ 连续`。

单句听写（默认）：

1. 安装并启动 `wrone-daemon.service` 与 `wrone-tray.service`（见下文）。
2. 在 GNOME“键盘 → 输入源”中添加 Wrone，并切换到它（IBus engine 名
   `wrone`）。
3. 点进任意文本输入框，点击 `▶ 开始听写`；托盘状态变为 `Listening`
   后直接说话。
4. 说完一句后 VAD 自动停止、提交并关闭麦克风，按钮回到
   `▶ 开始听写`。也可在说完前点击 `■ 停止听写` 提前收尾。
5. 单句不检查 `ime.continuous_apps`，终端和非白名单应用也能用。

连续听写（可选）：

1. 先勾选 `☐ 连续`，再点击 `▶ 开始听写`。
2. 每个停顿（`asr.endpoint_silence_ms`，默认 600 ms）自动提交一句，麦克风
   保持开启。没有整段会话时长上限；单句仍受
   `audio.max_recording_seconds`（默认 60 s）约束。
3. 点击 `■ 停止听写` 或取消勾选：停止采集、排空已排队音频、提交最后一句
   并关闭麦克风；最后一句为空时不提交。勾选每次重置为关闭。
4. 连续听写只允许 `ime.continuous_apps` 白名单应用，并排除终端和
   PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 字段；这些字段里第二行不显示。

敏感字段（PASSWORD/PIN/PRIVATE/HIDDEN_TEXT）仍可单句听写，但使用 raw
模式：不显示 partial 预编辑、不经过本地润色、不写转写历史，只提交最终
ASR 原文。终端单句是普通模式，不是 raw。

默认白名单与修改方式：

```bash
# 查看当前白名单
wrone config get ime.continuous_apps

# 数组使用 JSON；留空数组表示拒绝所有应用
wrone config set ime.continuous_apps '["gnome-text-editor","thunderbird"]'
```

默认白名单包含 GNOME Text Editor、LibreOffice Writer 和 Thunderbird 的
原生名、Flatpak ID 与 LibreOffice 二进制名；精确匹配，忽略大小写。
LibreOffice 在 AT-SPI 中只暴露 `soffice`/`soffice.bin` 一个应用名，无法
区分 Writer、Calc、Impress；默认白名单会允许整个 LibreOffice 套件。

连续听写的永久排除，与白名单无关：

- 终端（Ptyxis、GNOME Terminal、kgx、xterm、kitty、alacritty、wezterm、
  konsole、foot 等）。把终端写入 `ime.continuous_apps` 会被配置校验直接
  拒绝；没有“允许终端”的开关。
- IBus `ContentType` 的 purpose 为 `PASSWORD`、`PIN`，或 hints 含
  `PRIVATE`、`HIDDEN_TEXT`。

该判定依赖客户端上报 `ContentType`。如果某个应用从不报告输入用途，引擎
无法把它与普通输入框区分：单句仍按普通模式工作，连续模式也可能被当作
普通字段而可用。需要在敏感字段里严格隔离时，请使用单句或切回其他输入法。

应用身份来源：

- IBus 明确给出命名客户端时（`gtk4-im:<program>`、`gtk3-im:<program>`、
  Flatpak ID、可执行文件路径），使用 `FocusInId` 的 client。
- GNOME Wayland 对所有 Wayland 文本输入上报 `gnome-shell`，此时使用
  AT-SPI 观测到的前台应用根名称（只读应用名与 `ACTIVE` 状态位，不读取
  文本或输入值）。
- 两者都无法命名应用时失败关闭：不会因为 `gnome-shell`、`Qt`、`xim`
  等占位名而开麦。关闭辅助功能总线或应用不暴露 AT-SPI 时，连续听写
  无法识别该应用，只能使用命名客户端（X11 或设置了
  `GTK_IM_MODULE=ibus` 的 GTK 应用）。AT-SPI 同时报告多个 `ACTIVE` 应用
  时按身份不唯一处理：拒绝启动，已开始的会话立即取消。

浮窗只在 Wrone 已是当前输入法时出现，不会自动切换输入法，也不会在
离开后恢复。点击由 IBus 转发给 Wrone 引擎；只接受标准左键，中键、右键、
侧键、宏键和带修饰键的点击都被忽略，并会校验点击来源、当前焦点和浮窗
可见性。浮窗不提供纯键盘启动入口（已知 a11y 缺口）。

删除的旧键：`ime.continuous_hotkey`、`ime.continuous_dictation` 与
`ime.allow_terminal`。旧配置文件中的这些键会被忽略；`Super+Alt+R`
不再启动或停止听写，也不会恢复自动录音或终端连续听写。新配置由
`wrone-ibus` 在约 2 秒内热加载，不需要重启 IBus。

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

连续模式与 VAD：

- 连续模式强制启用 VAD，即使 `audio.vad_enabled = false`；停顿就是句子
  边界。检测器在切分点之后的采样会交给下一句，不会静默丢弃。
- 不说话时保持 `Listening` 但不提交，没有旧的 3 秒无语音退出；麦克风
  只在用户第二次按键或取消条件出现时关闭。
- 采集与提交解耦，提交上一句时继续读取音频。积压队列有界；溢出会显式
  报错并中止会话，不会静默丢音频。
- 单句达到 `audio.max_recording_seconds` 时结束该句并继续下一句，不结束
  整段会话。

单手鼠标操作只需要标准左键单击；不假设鼠标侧键、宏键或额外按键存在。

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
兼容 no-op，仅用于旧自动化脚本，不影响浮窗听写。

## 安装与卸载（W-018）

### 从 Release 安装（推荐）

Release 资产包含已签名 `.deb`、`SHA256SUMS`、manifest、SBOM 与公钥；模型
不在包内。下载**全部**资产后校验并安装（无需 sudo）：

```bash
mkdir -p ~/Downloads/wrone-1.2.0 && cd ~/Downloads/wrone-1.2.0
git clone --depth 1 --branch v1.2.0 https://github.com/bilidoger-nicetomeetyou/wrone.git
cd wrone
mkdir -p dist
gh release download v1.2.0 --repo bilidoger-nicetomeetyou/wrone --dir dist
gpg --import dist/wrone-release-key.asc
gpg --verify dist/SHA256SUMS.asc dist/SHA256SUMS
(cd dist && sha256sum -c SHA256SUMS)

# 安装器与 Release 同一 tag；--from-deb 从 .deb 读取二进制，不编译源码
bash scripts/install-user.sh --from-deb "$PWD/dist/wrone_1.2.0_amd64.deb"
~/.local/bin/wrone doctor
```

没有 `gh` 时，用浏览器下载
[v1.2.0 源码压缩包](https://github.com/bilidoger-nicetomeetyou/wrone/archive/refs/tags/v1.2.0.tar.gz)
解压，把全部 Release 资产放进 `dist/`，再执行同样的校验/安装命令。只校验
`.deb` 可用 `(cd dist && sha256sum --ignore-missing -c SHA256SUMS)`，但这不会
校验 manifest/SBOM。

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
# 机器可读报告（wrone.doctor.v1；路径已用 $HOME 脱敏）：
~/.local/bin/wrone doctor --json | jq .
# 三选一：联网下载 / 离线 bundle / 手动 import（详见“模型与配置”）
~/.local/bin/wrone models download asr-streaming-zipformer-bilingual-zh-en
~/.local/bin/wrone models bundle import /media/usb/asr-bundle
~/.local/bin/wrone models import asr-streaming-zipformer-bilingual-zh-en /path/to/model
# 其余 profile（sensevoice、Kokoro、LLM）按 doctor 提示处理
systemctl --user start wrone-daemon.service wrone-tray.service
```

卸载默认保留配置与模型；`--purge-data` 才清理配置、缓存和 model symlink
（symlink 的目标不会被删除）：

```bash
bash scripts/uninstall-user.sh
```

安装器不会把卸载脚本复制到 `~/.local/bin`；保留上面的 clone，或单独下载
[`uninstall-user.sh`](https://raw.githubusercontent.com/bilidoger-nicetomeetyou/wrone/v1.2.0/scripts/uninstall-user.sh)
（该脚本独立运行，不依赖源码树）。

### 从源码构建（开发）

普通用户不需要 Rust/GTK 工具链，直接用上面的 Release 安装。`.deb` 默认构建
真实引擎（`sherpa,llama`），随包携带 sherpa-onnx 运行库，但不包含任何模型；
源码构建与用户级安装：

```bash
bash scripts/package-deb.sh
dpkg-deb --info dist/wrone_1.2.0_amd64.deb
dpkg-deb --contents dist/wrone_1.2.0_amd64.deb

# 无 sudo，安装到 ~/.local；不会覆盖已有 config.toml/daemon.env
bash scripts/install-user.sh --from-deb dist/wrone_1.2.0_amd64.deb
```

`pipewire-bin` 与 `ibus` 由包依赖声明；GTK 运行时（`libgtk-4-1`、
`libadwaita-1-0 >= 1.4`）随 `wrone-settings` 一起声明，GTK/Adw 开发包不在
依赖里。`--mock` 只用于结构门禁，会生成 `wrone_<version>+mock_amd64.deb`，
不会静默替换正式包。系统级 `/usr` 安装不在 W-018 范围；`dpkg -i` 需要
sudo，本机不可用。

## 隐私与安全（W-020）

完整英文隐私政策见 [`PRIVACY.md`](PRIVACY.md)（`.deb` 与用户级安装也会在文档目录
放置副本）；技术威胁模型与残余风险见
[`framework/docs/PROJECT-000/03-security.md`](framework/docs/PROJECT-000/03-security.md)。

- **无账号、无遥测、无云端上传**：音频、转写文本和 prompt 只在本机处理；
  默认只有模型下载需要联网，也可改用离线 bundle 或手动 import。
- **默认不记录内容**：不保存音频或转写全文；日志只记录长度、耗时、状态和
  错误码。`privacy.log_transcripts` / `privacy.retain_history` 控制历史，
  `tts.cache_enabled=false` 可关闭 TTS 缓存。
- **权限边界**：用户级安装到 `~/.local`，不需要 sudo，也不写 `/usr`；
  runtime 目录 0700、socket/pid 0600、配置 0600、TTS 缓存 0700/0600。
- **麦克风只在听写时打开**：不注册 XDG 全局快捷键，不在输入框聚焦时自动
  录音；单句结束或停止/取消连续听写后关闭麦克风。
- **本地 LLM 只连回环**：`llama-server` 绑定 `127.0.0.1`，随机端口和每次
  启动的 API key；模型缺失或 SHA-256 不匹配时显式失败，不回落到云端。
- 威胁模型、残余风险与审计步骤见
  [`framework/docs/PROJECT-000/03-security.md`](framework/docs/PROJECT-000/03-security.md)；
  可复跑 `bash scripts/audit-security.sh`。

## 常见问题

- **`wrone doctor` 提示模型缺失？** 模型不入包。运行
  `wrone models download <profile>` 或导入离线 bundle；`wrone models list --verify`
  可核对 SHA-256/尺寸。
- **安装需要 sudo 吗？** 不需要；Release 安装器写入 `~/.local`。不要用
  `dpkg -i`（系统级安装不在支持范围）。
- **卸载会删除配置或模型吗？** 默认不会；`scripts/uninstall-user.sh` 只删安装清单
  中的文件，保留 `~/.config/wrone` 和模型。需要彻底清理时显式加
  `--purge-data`（仍不会删除模型 symlink 的目标）。
- **IBus 里看不到 Wrone？** 确认已重新登录或重启 IBus 会话，并检查
  `~/.local/share/ibus/component/wrone-ibus.component.xml` 是否存在；
  `wrone-ibus` 通常约 2 秒热加载。
- **托盘图标不显示？** 需要 `org.kde.StatusNotifierWatcher`（Ubuntu 的
  AppIndicator 扩展）；没有 watcher 时托盘会记录 warning，daemon 仍可用。
- **升级会覆盖配置吗？** 不会；安装器只在文件不存在时创建
  `config.toml`/`daemon.env`。升级后按发布说明重启 IBus/daemon 以加载同版本。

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

全部配置键的类型、默认值、取值范围以及是否需要重启，见
[Configuration reference](docs/config.md)。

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

## Contributing / 贡献

Wrone is maintained by one person and welcomes focused contributions. Read
[CONTRIBUTING.md](CONTRIBUTING.md) for the development setup, design rules,
DCO sign-off, and review process. Start with a `good first issue`, or open a
Discussion for usage help. Report security issues privately according to
[SECURITY.md](SECURITY.md), and follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

贡献：请先读 [CONTRIBUTING.md](CONTRIBUTING.md)；安全问题按
[SECURITY.md](SECURITY.md) 私下报告；行为准则见
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)。

## 许可

代码：`MIT OR Apache-2.0`，完整文本见 `LICENSE-MIT` 与 `LICENSE-APACHE`。
模型各自遵循其原始许可证，见 `framework/docs/PROJECT-000/02-architecture.md` 的模型登记表。
