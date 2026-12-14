# Wrone v1.1.0 发布说明

> **版本**：`1.1.0`
>
> **平台**：Ubuntu 26.04 LTS / GNOME Shell 50 Wayland / IBus 1.5.34+
>
> **产物**：`dist/wrone_1.1.0_amd64.deb`（真实 `sherpa,llama` 引擎，不含模型）
>
> **上一版**：`1.0.1`（GA；聚焦自动听写）
>
> **发布状态**：v1.1.0。W-040 已在真实 GNOME Wayland KVM guest 完成
> 10/10 验收；发布门禁与签名结果以本 Release 资产和
> `framework/evidence/W-021/`、`W-026/`、`W-030/` 为准。8 h 墙钟长稳仍按
> ADR-017 披露为未直接测量，不写成 8 h PASS。

<!-- wrone-release-channel: ga -->

> **未发布变更（ADR-021 / W-041）**：本文描述稳定版 1.1.0。后续分支用
> IBus 浮窗的“开始听写”按钮和“连续”勾选取代 `Super+Alt+R`；快捷键与
> `ime.continuous_hotkey` 已移除。浮窗行为见 [README.md](README.md) 与
> `framework/docs/adr/ADR-021-floating-dictation-bar.md`。


Wrone 是一个完全离线的中英语音输入法。它通过 IBus 把文本直接提交到焦点
应用，使用 sherpa-onnx 流式识别、可选的 SenseVoice 二次识别、llama.cpp
本地润色，以及 Kokoro 本地朗读。语音、润色和朗读都在本机完成，不调用
云端服务，也不会静默回落到系统 ASR/TTS。

## 触发方式变更（升级前必读）

**1.1.0 删除了聚焦自动录音和终端听写。** 把 Wrone 选为当前 IBus 输入法后：

- 按 `Win/Super+Alt+R`（默认值，可在设置或 `ime.continuous_hotkey` 中改
  字母）开始连续听写；再按一次停止。
- 只有 `ime.continuous_apps` 白名单中的应用可以启动；默认是 GNOME Text
  Editor、LibreOffice Writer、Thunderbird。
- 终端永久排除，与白名单无关；把终端写进白名单会被配置校验拒绝。
- 每个停顿（`asr.endpoint_silence_ms`，默认 600 ms）自动提交一句；没有
  整段会话时长上限，单句仍受 `audio.max_recording_seconds` 约束。
- 第二次按键会停止采集、排空已排队音频、提交最后一句并关闭麦克风。
- 前台应用切换、未知应用或 AT-SPI 不可用时取消会话，不把文本提交到新应用。

删除了旧键 `ime.continuous_dictation` 与 `ime.allow_terminal`；旧配置
文件保留这两个键也能加载，但会被忽略。`DictationMode::Focus` 已删除，
daemon 与 IBus 引擎必须来自同一版本；升级后请重启 IBus/GNOME 会话或重新
登录。新旧二进制混用时请求会被拒绝并显示错误，不会开麦录音。

## 新增

- `ime.continuous_hotkey`（默认 `Super+Alt+R`）快捷键连续听写。
- `ime.continuous_apps` 应用白名单；空数组拒绝所有应用。
- AT-SPI 前台应用识别，用于 GNOME Wayland 下所有 Wayland 文本输入都上报
  `gnome-shell` 的场景；只读应用名与 `ACTIVE` 状态位，不读取文本或输入值。
- `wrone completions bash|zsh|fish`：输出 shell 补全脚本。
- `wrone doctor --json`：机器可读的诊断输出。
- 配置参考文档，覆盖 35 个配置键。

## 修复

- 卸载现在是完整的：`apt remove wrone` 只删除 `/usr` 文件，per-user 安装
  会留下运行中的服务。`wrone-uninstall` 会停止/禁用 user units、结束残留
  daemon、tray 与 `llama-server` 进程、删除 manifest 管理的文件、IBus
  component 与注册项；`--purge-data` 可同时删除配置、缓存和模型符号链接。
- 采集与提交解耦为有界队列；溢出会显式报错并中止会话，不会静默丢音频。
- 连续模式强制启用 VAD，检测器在切分点之后的采样交给下一句，不丢弃。

## 安装

先校验制品与 manifest，再安装到当前用户（无需 sudo）：

```bash
(cd dist && sha256sum -c SHA256SUMS)
bash scripts/install-user.sh --from-deb dist/wrone_1.1.0_amd64.deb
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

- **W-040**：独立 QEMU/KVM guest（Ubuntu 26.04.1，4 vCPU / 6 GiB，GNOME
  Shell 50.1 Wayland）10/10 PASS：热键开始、多句提交、第二次停止并排空、
  非白名单拒绝、终端拒绝、PASSWORD/PIN 拒绝、应用切换取消、设置窗口、
  20 次提交/45 s 静音、AT-SPI 不可用时失败关闭。
- **W-021 / W-018 / W-019 / W-026 / W-030**：发布构建、隔离安装/卸载、
  真实模型性能、供应链、可复现构建与签名；结果以本次 Release 的
  `framework/evidence/` 和资产为准。
- **W-023 / W-024 / W-025 / W-028 / W-031**：焦点安全、设置/托盘/
  可访问性、登录/自启/升级、长稳/故障注入、HQ TTS 预算；详细报告见
  `framework/evidence/`。
- **W-009**：ASCEND 20 条真人录音的 CER 范围见“已知限制”。

## 已知限制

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

- 从 `1.0.1` 升级：直接安装 `wrone_1.1.0_amd64.deb`；配置与模型保留。
  升级后不再聚焦自动开麦；按 `Super+Alt+R` 开始连续听写。重启 IBus/GNOME
  会话或重新登录，确保 daemon 与 IBus 引擎同版本。
- 从 `0.2.0-preview.2` 升级：同一路径；`[hotkeys]` 表会被忽略。
- 回滚：停止并禁用 `wrone-tray.service` / `wrone-daemon.service`，安装
  `1.0.1` 的 `.deb`，或运行 `wrone-uninstall` 后重装。卸载默认保留
  `~/.config/wrone/` 与 `~/.local/share/wrone/models/`。

## 隐私

- 默认不记录音频、转写全文或 prompt；日志只记录长度、耗时、状态和错误码。
- IPC runtime 目录 0700，socket/pid 0600；配置 0600；TTS 缓存目录 0700、
  文件 0600。
- `llama-server` 只绑定 `127.0.0.1`，使用随机端口和每次启动的 API key。
- `privacy.retain_history=false` 不保留历史；`Read latest transcript`
  使用最近一次提交文本，仅内存、不落盘、不写日志，重启即失。
- 模型资产不入 Git；缺失或 SHA-256 不匹配时显式失败，不回落到云端。

## 证据

- W-040 连续听写：`framework/evidence/W-040/`（KVM 结果、驱动与 SHA256SUMS）
- GA 门禁与残余：`framework/evidence/W-032/`
- 发布候选/打包/性能/安全：`framework/evidence/W-021/`、`W-018/`、
  `W-019/`、`W-020/`
- 签名/可复现：`framework/evidence/W-030/`
- 供应链：`framework/evidence/W-026/`
- 焦点安全/设置/登录/长稳：`W-023/`、`W-024/`、`W-025/`、`W-028/`
- HQ TTS 预算：`framework/evidence/W-031/`
