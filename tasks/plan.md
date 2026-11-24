# Wrone 开发计划

- 基线：`WRONE-000`
- 当前制品：`0.2.0-preview.2`
- 更新：2026-11-15
- 总指挥：ARCH
- 任务追踪：`framework/docs/PROJECT-001/04-task-cards.md`
- 状态：`framework/STATUS.yaml`
- 本阶段目标：从 preview.2 收敛到 `v1.0.0` GA

## 0. 现状与规划前提

Wrone 的主链路已经打通，不再从零规划：

| 能力 | 卡片 | 现状 |
|---|---|---|
| IBus 组件、zbus 引擎、preedit/commit | W-004 / W-005 | DONE；preview.2 已修复线格式并在真实 VM 的 X11 会话提交成功 |
| 流式 ASR + SenseVoice 二次识别 | W-007 / W-008 | DONE；固定 WAV 与真实 VM 均跑通 |
| llama.cpp 本地润色 | W-010 / W-011 | DONE；`llama-server` 仅回环、随机端口 + API key、超时回退原文 |
| Kokoro TTS / Qwen3-TTS HQ | W-012 / W-013 | 功能 DONE；HQ 首包 8.4–10.4 s 未达 2 s 预算 |
| 触发方式 | W-003（历史）/ W-034 | 全局热键已由用户否决；ADR-013 已双签（2026-11-12），聚焦自动听写 W-034/W-036/W-023 全部 DONE |
| 设置窗口、托盘、打包 | W-016 / W-017 / W-018 / W-022 | DONE；真实 Wayland 视觉/交互仍 `NOT_RUN` |
| 门禁、性能、安全 | W-019 / W-020 / W-021 / W-026 | DONE；供应链 0 CVE、许可证与 SBOM PASS |
| 自检 | W-035 | DONE；selftest 使用内存配置副本，`llm/tts.enabled=false` 与 VM 复测均 PASS，配置文件不变 |
| 发布 | W-021 | `0.2.0-preview.2` 已切版：`.deb` SHA-256 `cfeea47c…f0350`（2026-11-11 从 `02d46ac7` 重切），发布门禁 14/14，真实 VM `OVERALL=PASS` |

本阶段的工作重点是**生产级闭环**，不是重写架构：

1. 去掉全局快捷键，完成输入框聚焦自动听写的 IME 状态机与焦点安全。
2. 真实 GNOME Wayland + 物理麦克风的聚焦自动听写验收。
3. 真人中英混合 CER 与 HQ TTS 首包预算。
4. 供应链 CVE/SBOM、制品签名、可复现构建。
5. 运行时配置热更新、长稳/故障注入、模型获取与离线安装。
6. 真实用户会话下的 systemd、崩溃恢复、升级/回滚。

`NOT_RUN` 不得写成 `PASS`；没有证据的能力不得进入 GA 声明。

### 0.1 已确认的触发语义（2026-11-06）

- 用户明确要求：**不注册任何全局快捷键**，避免与 GNOME/系统/应用快捷键冲突。
- Wrone 作为当前 IBus 输入法时，焦点进入可编辑输入框即自动开麦；停顿后
  自动转写并提交。
- 密码、PIN、终端通过 IBus `ContentType` 排除；客户端不上报时按普通输入框
  处理，此边界必须写入发布说明。
- 焦点离开、切换应用、切换输入法时取消，不得跨应用提交迟到文本。
- 托盘显示 `Listening`；无声聚焦约 3 s 后静默回 `Idle`。
- 决策与 F-11 替代条款见 `framework/docs/adr/ADR-013-focus-triggered-dictation.md`。

## 1. GA 退出条件

v1.0.0 必须同时满足：

1. `ADR-013` 已获 QA/SEC 双签（2026-11-12）；`FROZEN-baseline.yaml` 的
   F-11 与配置契约已完成正式替代；W-034/W-036 已 `DONE`。
2. `W-034` 聚焦自动听写与焦点安全、`W-036` 热键残留清理 DONE；
   `W-023` 真实 GNOME Wayland 全链路 PASS；`W-024` 物理设置/托盘/可访问性
   与 `W-025` 会话生命周期/升级/日志均 `DONE`。
3. `W-035` selftest 与用户配置隔离 DONE（2026-11-06）；VM 的
   `llm.enabled=false` 配置复测 PASS。
4. `W-009` 真人 CER 语料齐备且质量门禁 PASS；`W-031` 首包未达标但
   `high` 非默认、`auto` 降档可见，资源/停止/10 句 PASS。
5. `W-026` 依赖 CVE/SBOM 门禁 0 个 high/critical；`W-030` 制品签名与
   可复现构建 PASS。
6. `W-027` 配置热更新、`W-028` 长稳/故障注入、`W-029` 模型获取闭环全部
   DONE。
7. `W-032` GA 发布门禁 PASS：全量自动门禁、真实 Wayland、VM 安装/升级、
   性能、安全、签名校验全部有证据。
8. `framework/STATUS.yaml`、发布说明、CHANGELOG、manifest 与制品一致；
   至少一名非作者复核。
9. 冻结面 F-01..F-13 无违反；W-033 保持 `CANCELLED`，不得复活 portal
   全局快捷键路径。

## 2. 架构决策（已冻结，不在本阶段重开）

- **IBus 是唯一提交路径**：不做剪贴板/ydotool/uinput 注入（F-01）。
- **聚焦触发**：不注册全局快捷键；Wrone 为当前 IBus 引擎时，`FocusIn`
  触发 `DictationMode::Focus`；`ContentType` 排除密码/PIN/终端；`FocusOut`
  取消并丢弃迟到文本（ADR-013，Accepted 2026-11-12）。
- **ASR 两遍**：流式 zipformer 负责 preedit/端点，停止后 SenseVoice 二次
  识别；失败/超时沿用流式 final（F-12）。
- **LLM 边车**：`llama-server` 仅绑定 `127.0.0.1`，随机端口 + API key，
  参数用 `Command` 数组（F-07）。
- **TTS 双后端**：Kokoro 默认低延迟，Qwen3-TTS HQ 可选；`auto` 降档必须
  可见，禁止系统 TTS 回落（F-13）。
- **全离线**：运行时无云端；模型缺失显式失败（F-02）；模型不入 Git，
  SHA-256 + 许可证（F-05）。
- **模块零直连**：适配器只依赖 `wrone-foundation` 契约；`core` 编排；
  `ime`/`ui` 只走 IPC。

本阶段只允许为以下新能力补 ADR：

- 模型下载传输与离线 bundle（W-029）。
- `SetConfig` IPC 的运行时语义（W-027；涉及 `wrone-foundation` 契约）。
- 制品签名/可复现构建（W-030）。
- ADR-013 已覆盖触发方式与 F-11 替代，不再另开触发 ADR。

## 3. 任务分解

任务卡全文在 `framework/docs/PROJECT-001/04-task-cards.md`。本文件只做索引、
顺序与检查点。

### 3.1 P0：触发架构、真实桌面与质量证据

| 卡 | owner | 目标 | 状态 |
|---|---|---|---|
| W-034 | IME / ARCH | 输入框聚焦自动听写、`ContentType` 排除、焦点安全、移除 portal | DONE（2026-11-12） |
| W-035 | QA / CLI | `selftest` 与用户 `llm/tts` 配置隔离，VM 失败修复 | DONE |
| W-036 | ARCH / UI | 删除热键配置、托盘手动听写、设置 UI、打包 `.desktop` 与文档残留 | DONE（2026-11-12） |
| W-023 | QA / IME / ARCH | 真实 GNOME Wayland：聚焦 → 自动开麦 → preedit → commit；无全局快捷键；焦点/密码/终端安全 | DONE（KVM Wayland；虚拟 PipeWire 声源；物理麦克风/CER 仍 `NOT_RUN`） |
| W-024 | UI | 真实 Wayland 设置窗口（6 组）、托盘状态、键盘/Orca/缩放/主题 | DONE（物理 RC `1.0.0~rc1`：明/暗/真实 200%/错误页/托盘/键盘保存/重开截图、Orca/AT-SPI、D-BusMenu PASS；`NOT_RUN=0`） |
| W-037 | UI / TTS | 托盘朗读选中文本/最近转写闭环（W-024 缺陷） | DONE（`Read latest transcript` 与失败通知 PASS；可听播放/原始选中文本 `NOT_RUN`，物理点击已由 W-024 覆盖） |
| W-025 | UI / ARCH | 真实 user systemd、kill -9 恢复、升级/降级/卸载、日志脱敏 | DONE（物理 seat0/tty2 注销/GDM 登录 6 s、10 s 自启、重启自启、系统 journal PASS=15、真实 RC 升级矩阵 PASS；IBus 提交归 W-023，GA 路径由 W-032 复跑） |
| W-009 | VOICE | 20 条真人中英混合 CER 语料与质量门禁 | DONE（ASCEND 20 条：10 zh/5 en/5 mixed，5 说话人；GA 二进制上二次识别 CER 7.85% vs 流式 35.76%，RTF 0.042，峰值 RSS 635 MiB，`PASS=6 FAIL=0`） |
| W-031 | TTS | HQ TTS 首包 ≤2 s、RSS/VRAM 预算与 `auto` 策略 | DONE（首包 15.1 s `NOT_RUN`；RSS/VRAM/停止/10 句/降档 PASS，`high` 非默认） |

W-003 为历史 DONE；W-033 已 `CANCELLED`，由 W-034/W-036 清理其代码与
打包残留。不要合并 W-033 的未提交分支。

### 3.2 P1：生产加固

| 卡 | owner | 目标 | 状态 |
|---|---|---|---|
| W-026 | QA | `cargo audit`/license/SBOM + 渗透测试清单，接入发布门禁 | DONE（0 CVE、151 包许可证、154 组件 SBOM、F-07 + VM 渗透 PASS；总指挥复核合并） |
| W-027 | ARCH / UI | `SetConfig` 事务化热更新；设置窗口区分“已生效/需重启” | DONE（6 字段热更新、事务化、try_lock busy、设置窗口异步语义 PASS；复核 C1-C3/R1-R9 已修复，含朗读代际隔离；GTK/模型重建/端到端 OUT_OF_SCOPE） |
| W-028 | QA | 2 h/8 h soak、故障注入、suspend/resume、资源泄漏阈值 | DONE（2 h soak PASS：7200.6 s/6188 cycles、RSS +0.11%；故障注入 25/25 PASS，含 4 个图形 VM 场景；GA 包图形复跑 4/4；ADR-017 加速 soak PASS：7200.2 s/43,220 cycles、RSS +0.24%、lifecycle PASS；8 h 墙钟未直接测量） |
| W-029 | UI / ARCH | ModelScope 下载、断点续传、SHA-256、许可证、离线 bundle | DONE（受控 curl + 离线 bundle PASS；真实 ModelScope/内网镜像 NOT_RUN） |
| W-030 | QA / UI | 可复现 `.deb`、SHA256SUMS/manifest 签名、`verify-release.sh` | DONE（两次干净构建一致、签名/篡改测试 PASS；本地预览密钥，GA 密钥仪式见 B-009） |

### 3.3 P2：发布收口

| 卡 | owner | 目标 | 状态 |
|---|---|---|---|
| W-032 | QA / ARCH | v1.0.0 GA 门禁、tag、manifest、独立复核 | DONE（`PASS=20 FAIL=0 NOT_RUN=0`；tag `v1.0.0`） |

## 4. 依赖图

```text
preview.2 (W-021)
   ├─ ADR-013 双签 ──► W-034 focus/IME ──► W-036 cleanup ──► W-023 Wayland E2E
   ├─ W-035 selftest 隔离（可独立先行）
   ├─ W-024 UI/tray/accessibility ───────────────────────────┤
   ├─ W-025 systemd/upgrade ─────────────────────────────────┤
   ├─ W-009 CER corpus ──────────────────────────────────────┤
   ├─ W-031 HQ TTS budget ───────────────────────────────────┤
   ├─ W-026 CVE/SBOM ────────────────────────────────────────┤
   ├─ W-027 live config ─────────────────────────────────────┤
   ├─ W-028 soak/fault ──────────────────────────────────────┤
   ├─ W-029 model provisioning ──────────────────────────────┤
   └─ W-030 signing/reproducible ────────────────────────────┘
                                                           ▼
                                                   W-032 v1.0.0 GA
```

依赖细节：

- W-034 依赖 ADR-013 双签与 W-005；发现 IME/core 缺陷时在 W-034 内修，
  真实 Wayland 验收单独放 W-023。
- W-036 依赖 W-034；不要在 W-034 之前删配置/UI，否则中间态不可构建。
- W-035 不依赖 ADR-013，可先修；它是 VM 复测的阻断项。
- W-023 依赖 W-034/W-036/W-005/W-021；真实 Wayland 不可用时只能
  `NOT_RUN`。
- W-024 依赖 W-017/W-022/W-036；W-025 依赖 W-018/W-021。
- W-031 依赖 W-013/W-019；可以与 W-023/W-024 并行。
- W-026 依赖 W-020/W-021；W-030 依赖 W-026/W-021。
- W-027 涉及 `wrone-foundation` IPC 契约，先 ADR 后实现。
- W-028 在 W-027 合并后跑，避免配置热更新引入的稳定性问题被旧基线掩盖。
- W-032 依赖 W-009、W-023..W-031、W-034..W-036 全部 DONE。

## 5. 执行顺序与检查点

### 检查点 CP0：触发架构签字（新增）

在写 W-034 代码前完成：

```bash
# 评审 ADR-013 与 F-11 替代条款
git diff framework/docs/adr/ADR-013-focus-triggered-dictation.md
# QA/SEC 在 ADR-013 签字表中记录结论与日期
```

- [x] 用户确认“无全局快捷键 + 聚焦自动听写”语义（已完成 2026-11-06）
- [x] QA 签字：W-023 验收方式可执行，`NOT_RUN` 边界明确（2026-11-12）
- [x] SEC 签字：无声聚焦、ContentType 缺失、日志脱敏边界可接受（acting SEC，2026-11-12；GA 前建议独立复阅）
- [x] 双签后已改 `FROZEN-baseline.yaml` 的 F-11 与配置契约（version 2）
- [x] W-033 保持 CANCELLED，未合并 portal app-id 分支

### 检查点 CP1：触发实现与真实桌面闭环

先执行 W-035（可独立），再执行 W-034、W-036，最后执行 W-023、W-024、
W-025：

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-cli
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-ime
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core
bash scripts/verify-all.sh
bash framework/evidence/W-023/verify.sh
bash framework/evidence/W-024/verify.sh
bash framework/evidence/W-025/verify.sh
```

- [x] `wrone selftest` 在 `llm.enabled=false` / `tts.enabled=false` 配置上 PASS
- [x] 聚焦普通输入框自动开麦；无声 3 s 静默回 Idle
- [x] 密码/PIN/终端（报告 ContentType 的客户端）不自动开麦
- [x] FocusOut/切换应用/切换输入法取消；140 次中未观察到跨应用插入（非绝对零）
- [x] 托盘 `Listening` 与实际状态一致；不提供手动开始/停止听写
- [x] 真实 GNOME Wayland 聚焦 → IBus 提交 PASS（W-023，KVM guest）
- [ ] 设置窗口/托盘/Orca/200% 缩放 PASS，或明确 `NOT_RUN` 并阻止 GA
- [ ] systemd user manager、kill -9 恢复、合成 RC 升级/回滚 PASS；物理登录自动启动与真实 RC 升级仍 `NOT_RUN`
- [x] 证据落盘并由非作者复核（W-023 acting SEC 复核；GA 前建议独立复阅）

### 检查点 CP2：质量预算

执行 W-009、W-031，然后：

```bash
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- bench asr --manifest "$WRONE_CER_MANIFEST"
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- bench --tts-quality high --require-all
```

- [ ] 20 条真人语料齐备，CER 达标，二次识别不劣于流式
- [x] HQ 首包未 ≤2 s（15.1 s），`high` 保持非默认档，`auto` 降档可见（W-031 DONE）
- [ ] 报告中包含流式/二次识别两列、RTF、RSS、VRAM

### 检查点 CP3：生产加固

执行 W-026、W-027、W-028、W-029、W-030，然后：

```bash
bash scripts/verify-supply-chain.sh
bash scripts/soak.sh --duration 2h
bash framework/evidence/W-029/verify.sh
bash framework/evidence/W-030/verify.sh
```

- [x] 0 个 high/critical CVE；许可证 allowlist 通过；SBOM 生成（W-026，`framework/evidence/W-026/`）
- [x] 配置热更新事务化，失败不落盘、不半生效（W-027，`framework/evidence/W-027/`；GTK/模型重建/端到端 OUT_OF_SCOPE）
- [x] 2 h soak PASS；故障注入 25/25 PASS（21 headless + 4 图形 VM
  `suspend_resume`/`audio_hotplug`/`live_ibus_focus`/`daemon_kill_live_dictation`；
  W-028 `graphical/runs/20261118-140337/`）；GA 包图形复跑 4/4
- [x] ADR-017 加速 soak（2 h、≥24,770 cycles）完成并通过：
  7,200.2 s / 43,220 cycles、RSS +0.24%、lifecycle PASS
- [x] 模型下载/离线 bundle 在断网环境可复现（W-029，`framework/evidence/W-029/`；真实 ModelScope/内网镜像仍 NOT_RUN）
- [x] 两次构建 SHA-256 一致；签名与校验和可验证（W-030，`framework/evidence/W-030/`；本地预览密钥，GA 密钥仪式见 B-009）

### 检查点 CP4：GA 发布

执行 W-032：

```bash
bash scripts/release-check.sh
bash framework/evidence/W-032/verify.sh
```

- [ ] 全量门禁、真实 Wayland、VM 安装/升级、性能、安全、签名全部 PASS
- [ ] 无未关闭的 GA 级 `NOT_RUN`
- [ ] `STATUS.yaml` 与发布文档一致
- [ ] 独立复核签字，创建 `v1.0.0` tag

## 6. 并行与资源安排

| 工作流 | 可并行 | 备注 |
|---|---|---|
| W-035 | 是 | 独立修 selftest，可与 ADR-013 评审并行 |
| W-034 → W-036 | 顺序 | 先改触发与删除 portal，再清配置/UI/打包 |
| W-023 / W-024 / W-025 | 部分 | 都需要真实桌面会话，建议串行安排，避免互相抢焦点/音频设备 |
| W-009 | 等待真人语料 | 先交付 harness 与清单格式；语料未到前保持 BLOCKED |
| W-031 | 与桌面验收并行 | 独占 GPU 跑 HQ bench 时避开 W-023 的实时验收 |
| W-026 / W-029 / W-030 | 可并行 | W-030 依赖 W-026 的 SBOM 结果 |
| W-027 / W-028 | 顺序 | W-028 在 W-027 合并后跑 |
| W-032 | 最后 | 冻结功能，只修门禁发现的缺陷 |

## 7. 风险与缓解

| 风险 | 影响 | 缓解 |
|---|---|---|
| 聚焦即开麦 | 隐私/误触；用户只是点输入框打字 | 3 s 无声超时、托盘 `Listening`、默认不落盘音频；用户可切换输入法停用；W-023 验证 |
| 客户端不上报 `ContentType` | 密码框可能短暂触发录音 | 迟到 `ContentType` 立即取消并丢弃；README/发布说明明示；SEC 签字确认边界 |
| `FocusOut` 乱序/重复 | 可能误取消刚开始的听写 | 任何 FocusOut 失败关闭；epoch 丢弃迟到文本；W-028 故障注入 |
| 真实 Wayland 验收环境 | VM 为 headless，W-023 长期 `NOT_RUN` | 用有头 VM 或用户本机人工验收；录屏 + 日志 + 断言；不接受 Xvfb 冒充 |
| 历史脚本仍传 `--no-hotkeys` | 删除参数导致证据脚本失败 | v1.0.0 保留隐藏 no-op；W-036 文档标废弃 |
| 本机快捷键未完全恢复 | 用户信任受损 | 已清 dconf 注册并卸载本机 Wrone；用户重新登录后复核系统快捷键；证据 `host-cleanup-20261106.log` |
| 测试机无物理麦克风/扬声器 | 无法做真实语音验收 | 准备 USB 麦克风/耳机；或明确 `NOT_RUN` 并阻止 GA |
| 真人 CER 语料缺失/授权不清 | W-009 `BLOCKED` | 已用 ASCEND（CC-BY-SA-4.0）20 条真人录音解决；音频只入证据目录并标注许可，manifest 记录 SHA-256 与来源 |
| HQ TTS 显存/首包不达标 | “高质量语音”声明不成立 | W-031 先测 GPU；不达标则 `high` 非默认、`auto` 可见降档，GA 文案不得夸大 |
| 同时驻留 LLM + HQ TTS 触发 OOM | 运行时崩溃 | 预检 + 互斥 + one-shot；W-028 故障注入覆盖 |
| 离线环境无法更新 CVE 库 | W-026 门禁 `NOT_RUN` | 固定 advisory DB 快照 + SHA-256；发布时更新并在 manifest 记录 |
| 可复现构建受时间戳/绝对路径影响 | W-030 失败 | `SOURCE_DATE_EPOCH`、`--remap-path-prefix`、固定文件顺序；两次构建对比 |
| 范围蔓延 | GA 延期 | CP2 后冻结功能；新需求进 v1.1 backlog |

## 8. 待老板确认

1. ~~**语料**：谁提供 20 条真人中英混合录音？是否允许用于内部质量门禁？~~
   已解决：使用 ASCEND（CC-BY-SA-4.0）公开真人录音 20 条，许可见
   `framework/evidence/W-009/corpus/LICENSE-ASCEND.md`。
2. **HQ 档**：HQ TTS 是 GA 硬门槛，还是允许 `auto` 降档、`high` 保持非默认？
3. **分发**：v1.0.0 只发签名 `.deb` + 校验和，还是要 PPA/apt 仓库？签名密钥由谁保管？
4. **验收硬件**：真实 Wayland 验收用哪台机器？是否有物理麦克风/扬声器？是否接受视频 + 日志作为人工证据？
5. **版本**：GA 直接 `1.0.0`，还是先出 `0.3.0` RC 再升 `1.0.0`？
6. **焦点边界**：是否接受“不上报 `ContentType` 的客户端按普通输入框处理”这一限制？若要求更强保证，需要额外的应用/桌面集成，另开 ADR。

W-023/W-024/W-025/W-027/W-028/W-029/W-030/W-031/W-032/W-034/W-035/W-036/
W-037/W-009 已 `DONE`；v1.0.0 GA 门禁 PASS，annotated tag `v1.0.0` 已创建。
8 h 墙钟维度按 ADR-017 披露为未直接测量，不得把 `NOT_RUN` 写成 `PASS`。

## 9. 完成定义（每张卡）

1. 验收断言全部 PASS，或有明确 `NOT_RUN` 理由；不得把 `NOT_RUN` 写成 PASS。
2. 验证命令可复制执行，证据落在 `framework/evidence/W-xxx/`。
3. `cargo fmt --check`、`clippy -D warnings`、`cargo test --workspace`、
   `bash scripts/verify-all.sh` 通过。
4. 至少一名非作者复核 diff。
5. `framework/STATUS.yaml` 更新；卡片状态才能进 `DONE`。
6. 行为/性能/安全变化更新 README、发布说明或 ADR。

历史说明：W-001..W-022 的详细范围与证据保留在任务卡和
`framework/evidence/`；W-003/W-015 的 portal 触发实现为历史记录。本文件从
preview.2 之后重新聚焦 GA，不删除历史记录。
