# Wrone v1.2.0 发布说明

> **版本**：`1.2.0`
>
> **平台**：Ubuntu 26.04 LTS / GNOME Shell 50 Wayland / IBus 1.5.34+
>
> **产物**：`dist/wrone_1.2.0_amd64.deb`（真实 `sherpa,llama` 引擎，不含模型）
>
> **上一版**：`1.1.0`（GA；`Super+Alt+R` 快捷键连续听写）
>
> **发布状态**：v1.2.0。W-041 已在真实 GNOME Wayland KVM guest 完成
> 1–18 项断言；LibreOffice/Thunderbird 与托盘图标渲染按 `NOT_RUN` 披露。
> 发布门禁与签名结果以本 Release 资产和 `framework/evidence/W-021/`、
> `W-026/`、`W-030/` 为准。8 h 墙钟长稳仍按 ADR-017 披露为未直接测量，
> 不写成 8 h PASS。

<!-- wrone-release-channel: ga -->

Wrone 是一个完全离线的中英语音输入法。它通过 IBus 把文本直接提交到焦点
应用，使用 sherpa-onnx 流式识别、可选的 SenseVoice 二次识别、llama.cpp
本地润色，以及 Kokoro 本地朗读。语音、润色和朗读都在本机完成，不调用
云端服务，也不会静默回落到系统 ASR/TTS。

## 触发方式变更（升级前必读）

**1.2.0 用 IBus 浮窗取代了 `Super+Alt+R`。** 把 Wrone 选为当前 IBus
输入法后：

- 任意文本输入框获得焦点时，IBus 候选浮窗显示两行：
  - `▶ 开始听写`：主按钮，宽行高亮；听写中变为 `■ 停止听写`。
  - `☐ 连续`：只在连续听写可用时显示；勾选后变为 `☑ 连续`。
- 单句听写：点 `▶ 开始听写` 开麦，说完一句后 VAD 自动停止、提交并关闭
  麦克风，按钮回到开始状态。单句适用于所有文本字段，包括终端和
  PASSWORD/PIN/PRIVATE/HIDDEN_TEXT。
- 连续听写：先勾选 `连续`，再点开始；每个停顿自动提交一句，麦克风保持
  开启。再点停止或取消勾选，会排空队列、提交最后一句并关闭麦克风。
- 连续听写仍只允许 `ime.continuous_apps` 白名单应用；终端、敏感字段和
  未知应用不能启用连续，第二行不会显示。
- 敏感字段的单句使用 raw 模式：不显示 partial 预编辑、不经过本地润色、
  不写转写历史，只提交最终 ASR 原文。
- 浮窗只接受标准左键；中键、右键、侧键、宏键和带修饰键的点击都被忽略，
  并校验 `ibus-daemon` 发送者、当前焦点和浮窗可见性。
- `ime.continuous_hotkey`、`ime.continuous_dictation` 与
  `ime.allow_terminal` 不再生效。旧 TOML 仍可加载，这些键会被忽略；
  `Super+Alt+R` 不再启动或停止听写。
- `ime.continuous_apps` 白名单、`asr.endpoint_silence_ms` 停顿阈值和
  `audio.max_recording_seconds` 单句上限沿用 1.1.0 的行为。

升级后请重启 IBus 或重新登录，确保 `wrone-ibus` 与 daemon 同版本。新旧
二进制混用时请求会被拒绝并显示错误，不会开麦录音。

## 新增

- 原生 IBus lookup-table 浮窗：宽行高亮的开始/停止按钮，以及紧凑的
  `连续` 勾选行；不需要 GTK 窗口，也不注册 XDG 全局快捷键。
- `DictationMode::Single`：强制 VAD 的单句听写，自动提交后回到 Idle。
- 敏感字段 raw 单句：无 partial preedit、无 LLM 改写、无转写历史。
- 点击安全校验：只接受 `ibus-daemon`（当前 `org.freedesktop.IBus` 所有者）
  转发的标准左键，并核对焦点 epoch、浮窗可见性和 UI generation。
- 焦点切换、`Reset`、应用切换和启动在途的迟到点击有明确处理：会话取消，
  勾选清除，不把文本提交到新应用。

## 变更

- 连续听写的入口从快捷键改为浮窗勾选 + 开始按钮；`Super+Alt+R` 与
  `ime.continuous_hotkey` 已删除。
- `Wrone` 不再是当前输入法、没有焦点或浮窗不可见时，点击不会启动听写。
- 托盘菜单保持四项：朗读最近转写、停止朗读、设置、退出；不提供单句或
  连续启动入口。
- 浮窗是鼠标优先的入口；当前版本不提供纯键盘启动方式（见已知限制）。

## 修复

- 修复连续会话在 `Reset`、焦点切换和启动在途时的状态竞态：迟到的
  `CandidateClicked` 与旧 UI generation 不再能恢复已取消的会话。
- 修复浮窗隐藏后旧点击仍可能被接受的问题；隐藏、焦点变化和版本切换都会
  使旧 generation 失效。
- 托盘菜单契约测试固定为 5 个布局节点，防止误加听写入口。

## 安装

### 从 Release 安装（推荐）

下载**全部** Release 资产后校验并安装到当前用户（无需 sudo）：

```bash
mkdir -p ~/Downloads/wrone-1.2.0 && cd ~/Downloads/wrone-1.2.0
git clone --depth 1 --branch v1.2.0 https://github.com/bilidoger-nicetomeetyou/wrone.git
cd wrone
mkdir -p dist
gh release download v1.2.0 --repo bilidoger-nicetomeetyou/wrone --dir dist
gpg --import dist/wrone-release-key.asc
gpg --verify dist/SHA256SUMS.asc dist/SHA256SUMS
(cd dist && sha256sum -c SHA256SUMS)
bash scripts/install-user.sh --from-deb "$PWD/dist/wrone_1.2.0_amd64.deb"
~/.local/bin/wrone doctor
```

没有 `gh` 时从
[v1.2.0 源码压缩包](https://github.com/bilidoger-nicetomeetyou/wrone/archive/refs/tags/v1.2.0.tar.gz)
解压，把全部 Release 资产放进 `dist/`，命令相同。只校验 `.deb` 可用
`(cd dist && sha256sum --ignore-missing -c SHA256SUMS)`，但这不会校验
manifest/SBOM。

### 从源码构建

先校验制品与 manifest，再安装到当前用户（无需 sudo）：

```bash
(cd dist && sha256sum -c SHA256SUMS)
bash scripts/install-user.sh --from-deb dist/wrone_1.2.0_amd64.deb
~/.local/bin/wrone doctor
```

模型不入包。使用 ModelScope 下载或离线 bundle 导入：

```bash
~/.local/bin/wrone models download asr-streaming-zipformer-bilingual-zh-en
~/.local/bin/wrone models download asr-sensevoice-small-int8
~/.local/bin/wrone models download tts-kokoro-multi-lang-v1-1-fp32
~/.local/bin/wrone models list --verify

# 或离线 bundle
~/.local/bin/wrone models bundle create <profile> --output /media/usb/wrone-bundle
~/.local/bin/wrone models bundle verify /media/usb/wrone-bundle
~/.local/bin/wrone models bundle import /media/usb/wrone-bundle
```

启动用户服务：

```bash
systemctl --user start wrone-daemon.service wrone-tray.service
systemctl --user status wrone-daemon.service
```

安装器保留已有的 `~/.config/wrone/config.toml` 与
`~/.config/wrone/daemon.env`。`llama-server`、模型目录和 GPU 层数在
`config.toml` / `daemon.env` 中配置；模型缺失时 daemon 显式失败，不会
回落到 mock 或云端。

## 验证范围

- **W-041 真实桌面验收**：独立 QEMU/KVM guest（Ubuntu 26.04.1，
  4 vCPU / 6 GiB，GNOME Shell 50.1 Wayland，1280×800）中，断言 1–18
  PASS：
  浮窗出现且不点击不开麦、普通单句自动提交、提前停止收尾、连续多句、
  停止收尾与勾选清除、听写中取消勾选、字段点击 `Reset` 保留浮窗、
  活跃会话 `Reset` 取消并丢弃文本、应用切换复位、终端单句且连续行隐藏、
  非白名单单句且连续行隐藏、PASSWORD raw 单句、右键/中键忽略、
  `Super+Alt+R` 失效、伪造 `CandidateClicked` 拒绝、托盘无听写入口、
  发布包安装后单句直输。
- **W-041 自动化门禁**：有界脚本 PASS=24 FAIL=0 NOT_RUN=4；`cargo fmt`、
  `cargo clippy -D warnings`、`cargo test --workspace`、`verify-all`
  PASS；`wrone-ime` 单元测试 71 passed / 1 ignored，D-Bus 集成测试
  20 passed。
- **W-021 / W-018 / W-019 / W-026 / W-030**：发布构建、隔离安装/卸载、
  真实模型性能、供应链、可复现构建与签名；结果以本次 Release 的
  `framework/evidence/` 和资产为准。
- **W-023 / W-024 / W-025 / W-028 / W-031**：焦点安全、设置/托盘/
  可访问性、登录/自启/升级、长稳/故障注入、HQ TTS 预算；详细报告见
  `framework/evidence/`。
- **W-009**：ASCEND 20 条真人录音的 CER 范围见“已知限制”。

## 已知限制

- **LibreOffice / Thunderbird 浮窗未实机复跑（NOT_RUN）**：KVM guest
  未安装这两个应用。连续白名单身份门禁由 D-Bus 集成测试、非白名单
  实机场景和终端实机场景替代覆盖；仍不把未安装应用写成 PASS。
- **托盘图标实际渲染未实机复跑（NOT_RUN）**：guest 没有
  `org.kde.StatusNotifierWatcher`，只有菜单契约与假 watcher 的 D-Bus
  测试。Ubuntu 桌面默认有 AppIndicator/StatusNotifier 支持。
- **无纯键盘启动入口**：浮窗点击是唯一入口；依赖键盘或屏幕阅读器的
  用户当前无法启动听写。这是已记录的 a11y 缺口，不是 PASS。
- **W-009 真人 CER 范围有限**：ASCEND 20 条真人录音（10 中文 / 5 英文 /
  5 中英混合，5 位说话人）二次识别 CER 7.85%、流式 CER 35.76%、
  RTF 0.042、峰值 RSS 635 MiB；语料为香港中英双语自发对话、安静近讲，
  不构成通用准确率承诺。
- **8 h 墙钟长稳未直接测量**：ADR-017 以 2 h / 43,220 cycles 替代；纯时间
  型退化（定时器、缓存过期、时钟漂移）与真实 GPU 长时间 VRAM 增长仍为
  `NOT_RUN`。
- **HQ TTS 首包未达 2 s**：`high` 保持非默认档，`auto` 只在预检通过时
  选择 HQ，降档会输出可见事件；默认 Kokoro `balanced` 满足首包预算。
- **真实内网 ModelScope 镜像未实测**：公开 ModelScope、离线 bundle 与
  SHA-256 校验已通过。
- **跨应用提交边界**：stock IBus 1.5.34 没有按上下文原子的提交接口，
  “核对→发送”之间仍有无法原子消除的 TOCTOU 窗口；按次数有界，W-023
  140 次切换压力测试未观察到跨应用插入，但不宣称绝对零。
- **AT-SPI 依赖**：关闭辅助功能总线或应用不暴露 AT-SPI 时，连续听写
  无法识别该应用，只能使用命名客户端（X11 或设置了 `GTK_IM_MODULE=ibus`
  的 GTK 应用）。
- **GA 签名密钥仪式**：GA 制品由项目 GA 密钥 `7B4E482A…` 签名；公钥与
  固定指纹随 Release 提供。该密钥是本机生成的项目信任锚，不是 HSM、外部
  CA 或第三方公证，不能证明独立第三方信任。
- **朗读不读取任意选区**：托盘只提供 `Read latest transcript`。

## 升级与回滚

- 从 `1.1.0` 升级：直接安装 `wrone_1.2.0_amd64.deb`；配置、白名单与模型
  保留。升级后 `Super+Alt+R` 不再生效，改用浮窗的开始按钮/连续勾选。
  重启 IBus/GNOME 会话或重新登录，确保 daemon 与 IBus 引擎同版本。
- 从 `1.0.1` 或 `0.2.0-preview.2` 升级：同一路径；`[hotkeys]` 表与已删除
  的 `ime.*` 键会被忽略。
- 回滚：停止并禁用 `wrone-tray.service` / `wrone-daemon.service`，安装
  `1.1.0` 的 `.deb`，或运行 `scripts/uninstall-user.sh` 后重装。卸载默认保留
  `~/.config/wrone/` 与 `~/.local/share/wrone/models/`。

## 隐私

- 默认不记录音频、转写全文或 prompt；日志只记录长度、耗时、状态和错误码。
- IPC runtime 目录 0700，socket/pid 0600；配置 0600；TTS 缓存目录 0700、
  文件 0600。
- `llama-server` 只绑定 `127.0.0.1`，使用随机端口和每次启动的 API key。
- `privacy.retain_history=false` 不保留历史；`Read latest transcript`
  使用最近一次提交文本，仅内存、不落盘、不写日志，重启即失。
- 敏感字段的 raw 单句不发送 partial preedit、不写转写历史，只在最终提交
  时把 ASR 原文交给焦点应用。
- 模型资产不入 Git；缺失或 SHA-256 不匹配时显式失败，不回落到云端。

## 证据

- W-041 浮窗听写：`framework/evidence/W-041/`（KVM 断言、日志、截图哈希）
- 发布候选/打包/性能/安全：`framework/evidence/W-021/`、`W-018/`、
  `W-019/`、`W-020/`
- 签名/可复现：`framework/evidence/W-030/`
- 供应链：`framework/evidence/W-026/`
- 焦点安全/设置/登录/长稳：`W-023/`、`W-024/`、`W-025/`、`W-028/`
- HQ TTS 预算：`framework/evidence/W-031/`
