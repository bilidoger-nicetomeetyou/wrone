# Wrone 0.2.0-preview.2 发布说明（预览版）

> **状态：preview / release candidate。不是 GA 发布。**
>
> 版本：`0.2.0-preview.2`
>
> 平台：Ubuntu 26.04 LTS / GNOME Shell 50 Wayland / IBus 1.5.34+
>
> 产物：`dist/wrone_0.2.0-preview.2_amd64.deb`（真实 `sherpa,llama`
> 引擎，不含模型）
>
> 上一版：`0.2.0-preview.1`。该制品的 `wrone-ibus` 发送裸字符串
> `CommitText`/`UpdatePreeditText`，真实 `ibus-daemon` 会拒绝并丢弃信号，
> 因此 preview.1 不能用于语音输入。本版用 `4e7a1e2` 修复了线格式。
>
> **本版修复（W-005）**：`CommitText` 体改为 `(v)`、preedit 体改为
> `(vubu)`，variant 内是序列化的 `IBusText`（`(sa{sv}sv)`）及其
> `IBusAttrList`（`(sa{sv}av)`）。真实 VM 中 `Ctrl+Alt+Space` → 真实
> ASR → GTK4 输入框提交通过，`IBUS_SERIALIZATION_CRITICALS=0`；preview.1
> 的 A/B 失败证据仍在 `framework/evidence/W-022/vm-usage/`。
>
> **制品范围**：本文件描述的是已发布的 `0.2.0-preview.2` 制品。仓库后续
> 提交已按 ADR-013 改为“输入框聚焦自动听写、不注册全局快捷键”；该行为
> **不在** preview.2 制品中，将在 v1.0.0 发布时另行给出发布说明。
> preview.2 仍是唯一可分发的预览制品。2026-11-11 该制品因构建脚本误覆盖
> 而从同一源码提交 `02d46ac7` 重切；新 SHA-256 见 `dist/SHA256SUMS` 与
> release manifest。文件清单与控制信息与原构建一致，字节因未固定
> `SOURCE_DATE_EPOCH` 而不同；事故与防护记录见
> `framework/evidence/_gates/preview2-artifact-incident-20261111.md`。

Wrone 是一个完全离线的中英语音输入法。已发布的 preview.2 制品通过全局
热键触发；当前源码改为输入框聚焦自动听写（见下节）。两种方式都由 IBus
直接把文本提交到焦点应用；可选本地 llama.cpp 润色，Kokoro/Qwen3-TTS
朗读。语音、润色和朗读都在本机完成，不调用云端服务。

## 当前源码（未发布）的触发方式

仓库后续源码已按 ADR-013（2026-11-12 起 Accepted）改为：

- 不注册任何全局快捷键，不调用 `SetGlobalEngine`，不再安装 desktop entry。
- 把 Wrone 选为当前 IBus 输入法后，焦点进入可编辑输入框即自动开麦；停顿后
  自动转写并经 IBus 提交到同一输入框；`Esc` 取消。
- `PASSWORD` / `PIN` / `TERMINAL` 与 `PRIVATE` / `HIDDEN_TEXT` 上下文不自动
  开麦；判定依赖客户端上报 `ContentType`，不上报的客户端无法区分。
- 3 秒无语音静默回 `Idle`；VAD 关闭时用能量门限判断（连续 3 个 20 ms
  chunk 超门限才对语音放行），不硬截断有声语音；持续超过 60 ms 的噪声仍
  可能锁存到最长录音预算。
- 焦点离开立即取消并清空预编辑；`CommitText` 发送前会核对 ibus-daemon 的
  `CurrentInputContext`，不一致、无焦点、查询失败或超过 250 ms 未响应即
  丢弃。Stock IBus 全局引擎模式下核对与发送之间仍有无法原子消除的
  TOCTOU 窗口；该残余按次数有界（每次听写最多一个已生成的 final 文本），
  时间窗没有硬实时上界，250 ms 只限制查询，不能承诺绝对零跨应用提交。
  该边界需由 W-023 真实 Wayland 压力测试记录实测次数并持续披露。
- 托盘不提供手动开始/停止听写；朗读选区因选区采集未实现仍会显式失败。

W-034 的私有 D-Bus 集成测试覆盖上下文一致时提交、上下文不匹配时丢弃，
以及无焦点、查询错误、250 ms 超时、合成 context 和查询期间 epoch 推进的
拒绝路径。跨应用残余不能由私有 D-Bus 集成测试证明，只能由 W-023 在真实
GNOME Wayland 下实测。W-023 已在 KVM GNOME Wayland guest 通过：140 次
切换中 66 次落在 `FinalText` 后 0–240 ms 的 `commit` 桶，未观察到跨应用
插入（不是绝对零；另有 5 次 `CommitText` 在 `FocusOutId` 前 2–6 ms 发出后
被客户端丢弃），负向控制 20/20 失败关闭，见 `framework/evidence/W-023/`。

## 模型获取（当前源码，W-029）

preview.2 制品不包含本节命令；它们随 v1.0.0 源码提供。

- `wrone models download <profile>` 通过受控 `curl` 子进程从 HTTPS 获取
  ModelScope 主源（或 `--base-url` 指定的镜像），支持断点续传、尺寸与
  SHA-256 校验；失败保留暂存以便续跑，校验失败清理暂存，只有完整目录会
  原子出现。
- `wrone models bundle create|verify|import` 提供离线安装路径：bundle 包含
  `bundle.toml`、`LICENSE.txt`、`SHA256SUMS` 与文件；verify 拒绝符号链接、
  路径穿越、尺寸/哈希不符；import 校验后创建符号链接。
- 非回环 HTTP 在启动 curl 前被拒绝；bundle 的校验和只证明内容完整性，
  不证明来源真实性。运行时仍完全离线，缺模型显式失败（F-02）。
- `.deb` 增加 `curl` 依赖；没有 curl 时下载命令显式失败，但仍可用离线
  bundle 或手动 import。

## 安装 preview.2 制品（无 sudo）

先构建真实引擎包并校验校验和。推荐直接跑发布门禁，它会构建包并生成
`dist/SHA256SUMS`：

```bash
bash scripts/release-check.sh
(cd dist && sha256sum -c SHA256SUMS)
```

只做开发构建时可运行 `bash scripts/package-deb.sh`；该命令不生成发布校验和
（manifest 是 W-021 发布门禁的产物）。

然后安装到当前用户：

```bash
bash scripts/install-user.sh --from-deb dist/wrone_0.2.0-preview.2_amd64.deb
~/.local/bin/wrone doctor
```

导入模型（模型不入包，路径按本机实际位置替换）：

```bash
~/.local/bin/wrone models import asr-streaming-zipformer-bilingual-zh-en \
  /path/to/streaming-zipformer
~/.local/bin/wrone models import asr-sensevoice-small-int8 /path/to/sensevoice
~/.local/bin/wrone models import tts-kokoro-multi-lang-v1-1-fp32 /path/to/kokoro
~/.local/bin/wrone models list --verify
```

启动用户服务：

```bash
systemctl --user start wrone-daemon.service wrone-tray.service
systemctl --user status wrone-daemon.service
```

安装器会保留已有的 `~/.config/wrone/config.toml` 和 `~/.config/wrone/daemon.env`。
`llama-server`、模型目录和 GPU 层数在 `config.toml` / `daemon.env` 中配置；
模型缺失时 daemon 显式失败，不会回落到 mock 或云端。

## preview.2 已验证内容（历史制品）

- 全离线 daemon、IPC 协议 v1、mock 与真实引擎装配。
- IBus 引擎的 zbus 合同测试；真实 IBus 提交已在 `0.2.0-preview.2`
  发布包上通过：真实 Ubuntu 26.04 VM 中 `Ctrl+Alt+Space` → 真实 ASR →
  GTK4 输入框提交，`IBUS_SERIALIZATION_CRITICALS=0`。该热键路径属于
  preview.2 历史制品，当前源码已删除。preview.1 的 `DICTATION_COMMIT=FAIL`
  对照见 `framework/evidence/W-022/vm-usage/`。
- 固定 WAV 的真实引擎端到端流水线（daemon 内部 ASR/TTS）；IBus 焦点
  应用落盘由上述 VM 测试覆盖。
- 默认性能档 7/7 预算通过（2026-11-05 0.2.0-preview.2 发布门禁复跑，
  RTX 3060 Laptop）：ASR RTF 0.053、二次识别 369 ms、LLM p95 154 ms、
  Kokoro 首包 688 ms、停止 0.80 ms、峰值 RSS 644.6 MB、峰值显存 993 MB。
- 真实 `.deb` 构建、隔离 `HOME` 安装、幂等重装、`wrone doctor`、卸载保留
  配置/模型、无模型/音频资产入包；包内包含 `wrone-settings`，运行时依赖
  `libgtk-4-1` 与 `libadwaita-1-0 (>= 1.4.0)`。
- GTK4/libadwaita 设置窗口（W-022）：音频/识别/TTS/润色/热键/隐私字段可编辑，
  保存复用 `WroneConfig::validate` 与 0600 原子写，未暴露字段原样保留；损坏的
  配置显示错误页而不是被默认值覆盖。Xvfb 下窗口映射冒烟通过；真实 GNOME 桌面
  视觉复核仍为 `NOT_RUN`。
- 发布包 RUNPATH 仅含 `$ORIGIN/../lib/wrone`，不含构建机绝对路径；本地开发构建
  仍保留绝对库路径，便于直接运行 `target/release/wrone`。
- 安全审计：58 个生产 Rust 文件静态扫描 0 违规；runtime 0700、socket 0600、
  pid 0600、config 0600；`WRONE_LOG=debug` 听写日志无转写文本/API key。
- 发布候选门禁：`bash scripts/release-check.sh`。

## 已知限制（GA 阻塞项）

| 项 | 状态 | 影响 |
|---|---|---|
| W-023 真实 Wayland 聚焦自动听写（当前源码） | `PASS`（KVM Wayland guest） | 在真实 GNOME Wayland 会话、stock IBus `use-global-engine=true` 下验证焦点触发、密码/PIN/终端排除、preedit/提交与 140 次切换压力矩阵；0 次观察到的跨应用插入（不等于绝对零），5 次提交在 `FocusOutId` 前 2–6 ms 发出后被客户端丢弃。使用虚拟 PipeWire 声源；物理麦克风/噪声环境与 W-009 CER 仍为 `NOT_RUN`。preview.2 制品不含聚焦触发 |
| W-003 物理全局热键（仅 preview.2 历史制品） | `NOT_RUN` | preview.2 仍通过 portal 热键触发，未在真实桌面按键上回放；当前源码已删除热键，该项不再适用于 v1.0.0 |
| W-005 真实应用提交 | `PASS`（VM X11）/ `PASS`（当前源码 Wayland，W-023） | `0.2.0-preview.2` 在真实 VM 中把 ASR 结果提交进 GTK4 输入框，0 个 IBus critical；当前源码的 Wayland 提交由 W-023 验证（GNOME Text Editor 提交 63 字节）。preview.1 的 FAIL 对照见 `framework/evidence/W-022/vm-usage/` |
| W-009 ASR 质量证据 | `BLOCKED` | 缺 20 条真人中英混合录音，CER 未测 |
| W-013 HQ TTS 首包 | `FAIL`（非默认档） | Qwen3-TTS one-shot CPU-only 实测 8.4–10.4 s，超过 2 s 预算；`high` 不是默认档 |
| W-016 / W-022 GTK 设置窗口 | 自动化 PASS；视觉复核 `NOT_RUN` | W-016 的 CLI 配置/模型管理已完成；W-022 的真实窗口已构建、打包并通过 Xvfb 映射冒烟，但真实 GNOME Wayland 下的布局、HiDPI、主题和输入焦点未人工验收 |
| W-017 托盘截图 | `NOT_RUN` | GNOME 拒绝自动截图；托盘功能有自动化 IPC 测试 |
| W-018 / W-025 真实 user systemd 与升级回滚 | 部分 | W-025 在真实 user manager（非图形登录）上验证 enable/start、单实例与崩溃恢复；注销/重启自动启动、真实 v1.0.0 RC 升级、截图/录屏仍为 `NOT_RUN` |
| W-020 依赖 CVE / 渗透测试 | `PASS`（W-026） | W-026 完成 0 CVE、151 包许可证、154 组件 SBOM、F-07 与 VM 渗透 23/23；W-020 审计自身的残余风险 R-01..R-09 继续单独披露 |
| W-034 / W-036 ADR-013 双签 | `PASS` | ADR-013 于 2026-11-12 由 QA/SEC 签署；F-11 已替换为聚焦触发与焦点安全，配置冻结面删除 `hotkeys.toggle_dictation`；W-023 真实验收 PASS。SEC 为 acting 复核，GA 前建议独立复阅 |
| W-030 制品签名与可复现构建 | `PASS`（当前源码卡片门禁） | 两次干净构建 SHA-256 一致；`verify-release.sh` 校验签名、校验和、manifest、SBOM/provenance 与包内容，篡改测试全部失败关闭。签名密钥是本地预览开发密钥（`EEFCD019…9422`），不是项目/第三方信任锚；GA 前需密钥仪式或发布负责人明确接受。preview.2 在 W-030 之前构建，未使用 `--reproducible` |
| 托盘朗读选区 | `FAIL` | 选区采集尚未实现，菜单动作会显式返回错误；不得记作可用的朗读入口 |

安全残余风险（同 UID IPC、API key 出现在 `llama-server` argv、TTS 缓存、
模型清单无签名等）见
[`framework/docs/PROJECT-000/03-security.md`](framework/docs/PROJECT-000/03-security.md)。

## 回滚与卸载

卸载只删除安装清单中的文件，保留配置和模型：

```bash
systemctl --user disable --now wrone-tray.service wrone-daemon.service
bash scripts/uninstall-user.sh
```

降级时直接安装旧版本 `.deb` 即可；安装器是幂等的，配置和模型不会被覆盖。
本项目没有数据库迁移或不可逆状态。

## 验证发布产物

```bash
bash scripts/release-check.sh
cat dist/SHA256SUMS
cat dist/wrone-0.2.0-preview.2-release-manifest.txt
(cd dist && sha256sum -c SHA256SUMS)
```

发布门禁会重跑全量门禁、W-018 打包/安装/卸载、W-019 真实性能基线和 W-020
安全审计，并把校验和与 manifest 写入 `framework/evidence/W-021/`。W-030
签名必须在 W-021/W-026 之后执行，因为这两个门禁会重写 `SHA256SUMS` 与
manifest。设置了 `WRONE_SIGNING_KEY` 时，`release-check.sh` 会自动签名并调用
`verify-release.sh`；`--require-signature` 把缺少签名密钥视为失败。
若 `dist/` 已有 manifest 且其 `sha256` 匹配当前包、`commit` 不是 HEAD，
`release-check.sh` 会拒绝继续，必须先重建制品；preview.2 是历史制品，完整的
签名门禁留给 v1.0.0 全新构建。
`--reproducible` 干净构建用于发布制品；未使用该选项的构建（包括 preview.2）
仍可能因构建时间产生不同字节，分发时必须使用同一次门禁产出的包与 manifest。
自动化门禁通过**不代表**上表中的手工桌面项已完成。preview.2
已修复 preview.1 的 IBus 提交缺陷并在真实 VM 中复验；当前源码已改为聚焦自动
听写，W-023 已在 KVM GNOME Wayland guest 通过；W-009 CER、W-013 HQ 首包、
真实桌面视觉复核等仍是 GA 阻塞项，v1.0.0 尚未发布。
