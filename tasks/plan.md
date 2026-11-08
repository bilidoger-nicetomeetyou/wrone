# Wrone 开发计划

- 基线：`WRONE-000`
- 当前制品：`0.2.0-preview.2`
- 更新：2026-11-05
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
| 全局热键与引擎切换 | W-003 / W-005 | 自动测试 DONE；真实 GNOME Wayland 物理按键仍 `NOT_RUN` |
| 设置窗口、托盘、打包 | W-016 / W-017 / W-018 / W-022 | DONE；真实 Wayland 视觉/交互仍 `NOT_RUN` |
| 门禁、性能、安全 | W-019 / W-020 / W-021 | DONE；依赖 CVE/SBOM 仍缺 |
| 自检 | W-035 | DONE；selftest 使用内存配置副本，`llm/tts.enabled=false` 与 VM 复测均 PASS，配置文件不变 |
| 发布 | W-021 | `0.2.0-preview.2` 已切版：`.deb` SHA-256 `f9b6ccc3…62d9b`，发布门禁 14/14，真实 VM `OVERALL=PASS` |

因此，本阶段的工作重点是**生产级闭环**，不是重写架构：

1. 真实 GNOME Wayland + 物理热键 + 物理麦克风的实机验收。
2. 真人中英混合 CER 与 HQ TTS 首包预算。
3. 供应链 CVE/SBOM、制品签名、可复现构建。
4. 运行时配置热更新、长稳/故障注入、模型获取与离线安装。
5. 真实用户会话下的 systemd、崩溃恢复、升级/回滚。

`NOT_RUN` 不得写成 `PASS`；没有证据的能力不得进入 GA 声明。

## 1. GA 退出条件

v1.0.0 必须同时满足：

1. `W-023` 真实 GNOME Wayland 全链路、`W-024` 设置/托盘、`W-025` 会话生命周期全部 DONE。
2. `W-009` 真人 CER 语料齐备且质量门禁 PASS；`W-031` HQ TTS 首包达标，或明确非默认档且降档可见。
3. `W-026` 依赖 CVE/SBOM 门禁 0 个 high/critical；`W-030` 制品签名与可复现构建 PASS。
4. `W-027` 配置热更新、`W-028` 长稳/故障注入、`W-029` 模型获取闭环全部 DONE。
5. `W-032` GA 发布门禁 PASS：全量自动门禁、真实 Wayland、VM 安装/升级、性能、安全、签名校验全部有证据。
6. `framework/STATUS.yaml`、发布说明、CHANGELOG、manifest 与制品一致；至少一名非作者复核。
7. 冻结面 F-01..F-13 无违反；需要变更的，先有 ADR 和双签。

## 2. 架构决策（已冻结，不在本阶段重开）

- **IBus 是唯一提交路径**：不做剪贴板/ydotool/uinput 注入（F-01）。
- **全局触发**：XDG `GlobalShortcuts` portal → `SetGlobalEngine("wrone")` 确认激活 → 才开麦（F-11）。
- **ASR 两遍**：流式 zipformer 负责 preedit/端点，停止后 SenseVoice 二次识别；失败/超时沿用流式 final（F-12）。
- **LLM 边车**：`llama-server` 仅绑定 `127.0.0.1`，随机端口 + API key，参数用 `Command` 数组（F-07）。
- **TTS 双后端**：Kokoro 默认低延迟，Qwen3-TTS HQ 可选；`auto` 降档必须可见，禁止系统 TTS 回落（F-13）。
- **全离线**：运行时无云端；模型缺失显式失败（F-02）；模型不入 Git，SHA-256 + 许可证（F-05）。
- **模块零直连**：适配器只依赖 `wrone-foundation` 契约；`core` 编排；`ime`/`ui` 只走 IPC。

本阶段只允许为以下新能力补 ADR：

- 模型下载传输与离线 bundle（W-029）。
- `SetConfig` IPC 的运行时语义（W-027；涉及 `wrone-foundation` 契约）。
- 制品签名/可复现构建（W-030）。

## 3. 任务分解

任务卡全文在 `framework/docs/PROJECT-001/04-task-cards.md`。本文件只做索引、顺序与检查点。

### 3.1 P0：真实桌面与质量证据

| 卡 | owner | 目标 | 状态 |
|---|---|---|---|
| W-023 | QA / IME / ARCH | 真实 GNOME Wayland：物理热键 → 引擎切换 → 开麦 → preedit → commit；Escape/焦点切换安全 | READY |
| W-024 | UI | 真实 Wayland 设置窗口、托盘、7 状态、键盘/Orca/缩放/主题验收 | READY |
| W-025 | UI / ARCH | 真实 user systemd、kill -9 恢复、升级/降级/卸载、日志脱敏 | READY |
| W-009 | VOICE | 20 条真人中英混合 CER 语料与质量门禁 | BLOCKED（缺语料） |
| W-031 | TTS | HQ TTS 首包 ≤2 s、RSS/VRAM 预算与 `auto` 策略 | READY |
| W-035 | QA / CLI | `selftest` 与用户 `llm/tts` 配置隔离，VM 失败修复 | DONE |

### 3.2 P1：生产加固

| 卡 | owner | 目标 | 状态 |
|---|---|---|---|
| W-026 | QA | `cargo audit`/license/SBOM + 渗透测试清单，接入发布门禁 | READY |
| W-027 | ARCH / UI | `SetConfig` 事务化热更新；设置窗口区分“已生效/需重启” | READY |
| W-028 | QA | 2 h/8 h soak、故障注入、suspend/resume、资源泄漏阈值 | READY |
| W-029 | UI / ARCH | ModelScope 下载、断点续传、SHA-256、许可证、离线 bundle | READY |
| W-030 | QA / UI | 可复现 `.deb`、SHA256SUMS/manifest 签名、`verify-release.sh` | READY |

### 3.3 P2：发布收口

| 卡 | owner | 目标 | 状态 |
|---|---|---|---|
| W-032 | QA / ARCH | v1.0.0 GA 门禁、tag、manifest、独立复核 | DRAFT（依赖全部关闭） |

## 4. 依赖图

```text
preview.2 (W-021)
   ├─ W-023 Wayland E2E ───────────────┐
   ├─ W-024 UI/tray/accessibility ─────┤
   ├─ W-025 systemd/upgrade ───────────┤
   ├─ W-009 CER corpus ────────────────┤
   ├─ W-031 HQ TTS budget ─────────────┤
   ├─ W-026 CVE/SBOM ──────────────────┤
   ├─ W-027 live config ───────────────┤
   ├─ W-028 soak/fault ────────────────┤
   ├─ W-029 model provisioning ────────┤
   └─ W-030 signing/reproducible ──────┘
                                      ▼
                              W-032 v1.0.0 GA
```

依赖细节：

- W-023 依赖 W-003/W-005/W-021；发现 IME/portal 缺陷时，另开模块修复卡，不在验收卡里静默改代码。
- W-024 依赖 W-017/W-022；W-025 依赖 W-018/W-021。
- W-031 依赖 W-013/W-019；可以与 W-023/W-024 并行。
- W-026 依赖 W-020/W-021；W-030 依赖 W-026/W-021。
- W-027 涉及 `wrone-foundation` IPC 契约，先 ADR 后实现。
- W-028 在 W-027 合并后跑，避免配置热更新引入的稳定性问题被旧基线掩盖。
- W-032 依赖 W-009、W-023..W-031 全部 DONE。

## 5. 执行顺序与检查点

### 检查点 CP1：真实桌面闭环

执行 W-023、W-024、W-025，然后：

```bash
bash framework/evidence/W-023/verify.sh
bash framework/evidence/W-024/verify.sh
bash framework/evidence/W-025/verify.sh
```

- [ ] 真实 GNOME Wayland 物理热键 → IBus 提交 PASS
- [ ] 设置窗口/托盘/Orca/200% 缩放 PASS，或明确 `NOT_RUN` 并阻止 GA
- [ ] systemd 真实会话、kill -9 恢复、升级/回滚 PASS
- [ ] 三张卡的证据均落盘并由非作者复核

### 检查点 CP2：质量预算

执行 W-009、W-031，然后：

```bash
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- bench asr --manifest "$WRONE_CER_MANIFEST"
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- bench --tts-quality high --require-all
```

- [ ] 20 条真人语料齐备，CER 达标，二次识别不劣于流式
- [ ] HQ 首包 ≤2 s；否则 `high` 保持非默认档，`auto` 降档可见
- [ ] 报告中包含流式/二次识别两列、RTF、RSS、VRAM

### 检查点 CP3：生产加固

执行 W-026、W-027、W-028、W-029、W-030，然后：

```bash
bash scripts/verify-supply-chain.sh
bash scripts/soak.sh --duration 2h
bash framework/evidence/W-029/verify.sh
bash scripts/verify-release.sh dist/wrone_1.0.0_amd64.deb
```

- [ ] 0 个 high/critical CVE；许可证 allowlist 通过；SBOM 生成
- [ ] 配置热更新事务化，失败不落盘、不半生效
- [ ] 2 h soak + 故障注入 PASS；8 h soak 在 GA 前补跑
- [ ] 模型下载/离线 bundle 在断网环境可复现
- [ ] 两次构建 SHA-256 一致；签名与校验和可验证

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
| W-023 / W-024 / W-025 | 部分 | 都需要真实桌面会话，建议串行安排，避免互相抢焦点/音频设备 |
| W-009 | 等待真人语料 | 先交付 harness 与清单格式；语料未到前保持 BLOCKED |
| W-031 | 与桌面验收并行 | 独占 GPU 跑 HQ bench 时避开 W-023 的实时验收 |
| W-026 / W-029 / W-030 | 可并行 | W-030 依赖 W-026 的 SBOM 结果 |
| W-027 / W-028 | 顺序 | W-028 在 W-027 合并后跑 |
| W-032 | 最后 | 冻结功能，只修门禁发现的缺陷 |

## 7. 风险与缓解

| 风险 | 影响 | 缓解 |
|---|---|---|
| 真实 Wayland 物理按键无法自动化 | W-023 可能长期 `NOT_RUN` | 人在环验收：录屏 + 日志 + 断言脚本；不接受 Xvfb 结果冒充 |
| 测试机无物理麦克风/扬声器 | 无法做真实语音验收 | 准备 USB 麦克风/耳机；或明确 `NOT_RUN` 并阻止 GA |
| 真人 CER 语料缺失/授权不清 | W-009 持续 `BLOCKED` | 先定 20 条语料协议与授权；音频不入 Git，只提交 manifest + SHA-256 |
| HQ TTS 显存/首包不达标 | “高质量语音”声明不成立 | W-031 先测 GPU；不达标则 `high` 非默认、`auto` 可见降档，GA 文案不得夸大 |
| 同时驻留 LLM + HQ TTS 触发 OOM | 运行时崩溃 | 预检 + 互斥 + one-shot；W-028 故障注入覆盖 |
| 离线环境无法更新 CVE 库 | W-026 门禁 `NOT_RUN` | 固定 advisory DB 快照 + SHA-256；发布时更新并在 manifest 记录 |
| 可复现构建受时间戳/绝对路径影响 | W-030 失败 | `SOURCE_DATE_EPOCH`、`--remap-path-prefix`、固定文件顺序；两次构建对比 |
| 范围蔓延 | GA 延期 | CP2 后冻结功能；新需求进 v1.1 backlog |

## 8. 待老板确认

1. **语料**：谁提供 20 条真人中英混合录音？是否允许用于内部质量门禁？
2. **HQ 档**：HQ TTS 是 GA 硬门槛，还是允许 `auto` 降档、`high` 保持非默认？
3. **分发**：v1.0.0 只发签名 `.deb` + 校验和，还是要 PPA/apt 仓库？签名密钥由谁保管？
4. **验收硬件**：真实 Wayland 验收用哪台机器？是否有物理麦克风/扬声器？是否接受视频 + 日志作为人工证据？
5. **版本**：GA 直接 `1.0.0`，还是先出 `0.3.0` RC 再升 `1.0.0`？

未确认前，W-023..W-031 保持 `READY` 但不派单；W-032 保持 `DRAFT`。

## 9. 完成定义（每张卡）

1. 验收断言全部 PASS，或有明确 `NOT_RUN` 理由；不得把 `NOT_RUN` 写成 PASS。
2. 验证命令可复制执行，证据落在 `framework/evidence/W-xxx/`。
3. `cargo fmt --check`、`clippy -D warnings`、`cargo test --workspace`、`bash scripts/verify-all.sh` 通过。
4. 至少一名非作者复核 diff。
5. `framework/STATUS.yaml` 更新；卡片状态才能进 `DONE`。
6. 行为/性能/安全变化更新 README、发布说明或 ADR。

历史说明：W-001..W-022 的详细范围与证据保留在任务卡和 `framework/evidence/`；本文件从 preview.2 之后重新聚焦 GA，不删除历史记录。
