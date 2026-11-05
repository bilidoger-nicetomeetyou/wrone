# Wrone 开发计划

- 基线：`WRONE-000`
- 更新：2026-11-05
- 总指挥：ARCH
- 任务追踪：`framework/docs/PROJECT-001/04-task-cards.md`
- 状态：`framework/STATUS.yaml`

## 1. 当前阶段

S0：先把“契约 + 假流水线 + IBus 提交 + 门禁”走通，再并行推进真实模型适配。

S0 退出条件：

1. `cargo fmt --check`、`clippy -D warnings`、`cargo test --workspace` 全绿。
2. `wrone-cli selftest` 通过。
3. IBus 引擎可在 GNOME 文本框中提交固定文本（W-004/W-005 最小闭环）。
4. 冻结面、ADR、任务卡、证据目录、`STATUS.yaml` 齐备。

## 2. 并行工作流

| 工作流 | Agent | 分支 / worktree | 卡片 | 交付 |
|---|---|---|---|---|
| 核心与集成 | ARCH | `feat/w-002-core-daemon` / `wrone-arch` | W-002, W-003, W-014, W-015 | IPC daemon、portal、两遍流水线、装配 |
| 输入法 | IME | `feat/w-004-ime` / `wrone-ime` | W-004, W-005 | IBus 组件、zbus 引擎、preedit/commit |
| 语音 | VOICE | `feat/w-006-voice` / `wrone-voice` | W-006, W-007, W-008 | 采集/VAD、流式 ASR、二次识别 |
| 文本润色 | LLM | `feat/w-010-llm` / `wrone-llm` | W-010, W-011 | llama-server 管理、润色客户端 |
| 朗读 | TTS | `feat/w-012-tts` / `wrone-tts` | W-012, W-013 | Kokoro、Qwen3-TTS HQ |
| 界面与打包 | UI | `feat/w-018-packaging` / `wrone-ui` | W-016, W-017, W-018 | 设置 CLI、托盘、`.deb` |
| 质量 | QA | `feat/w-021-release` / `wrone-qa` | W-019, W-020, W-021 | 门禁、性能、隐私审计、发布候选 |

## 3. 依赖与顺序

```text
W-001 基线
  ├─ W-002 IPC daemon ─────────────┐
  ├─ W-004 IBus 组件 → W-005 引擎 ─┤
  ├─ W-006 采集 → W-007 流式 ASR → W-008 二次识别 ─┐
  ├─ W-010 llama-server → W-011 润色 ──────────────┤
  ├─ W-012 Kokoro → W-013 HQ TTS ──────────────────┤
  └─ W-016/17/18 设置/托盘/打包 ───────────────────┤
                                                  ▼
                                    W-014 两遍流水线 → W-015 daemon 装配
                                                  ▼
                                    W-019/W-020 门禁/安全 → 发布
```

- W-005 可以在 W-002 完成前按 `wrone-foundation/src/ipc.rs` 契约开发，用本地假服务测试。
- W-014 依赖 W-007/W-008 的 trait，不依赖其实现；用 mock 先行。
- W-015 依赖 W-002/W-010/W-012/W-014，已于 2026-11-04 完成装配与真实 E2E。

## 4. 集成规则

1. 每个 Agent 只改自己模块与 `framework/evidence/W-xxx/`。
2. 不修改 `Cargo.toml` 的 workspace 依赖白名单；需要新依赖先在任务卡说明并由 ARCH 合并。
3. 不修改 `wrone-foundation` 的公共契约；需要变更先开 ADR。
4. 每个 Agent 至少提交一次，提交信息 `feat(<module>): <summary> [W-xxx]`。
5. 合并顺序：foundation 契约（ARCH）→ audio/asr → llm/tts → ime → core → ui → qa。
6. 每次合并后 ARCH 跑全量门禁；失败则回退该分支，不继续叠加。

## 5. 验收节奏

| 节点 | 检查 |
|---|---|
| 每日 | 各 worktree `cargo test -p <crate>`；证据目录更新 |
| 合并前 | `cargo fmt --check`、`clippy -D warnings`、`cargo test --workspace` |
| 里程碑 | `bash scripts/verify-all.sh` + 手工 GNOME 验收 |
| 发布前 | 性能预算、隐私审计、`.deb` 安装、卸载、崩溃恢复 |

## 6. 首批派单（本次）

- IME：W-004、W-005
- VOICE：W-006、W-007、W-008
- LLM：W-010、W-011
- TTS：W-012、W-013
- UI：W-016、W-017、W-018、W-022
- QA：W-019、W-020
- ARCH：W-001 收尾、W-002、W-003、W-014

W-009 待真人语料；W-015 已完成。W-016 的配置/模型 CLI、W-017 托盘、W-018
打包/无 sudo 安装与 W-022 GTK4/libadwaita 设置窗口已完成；窗口通过 Docker
构建、Xvfb 映射冒烟与打包检查，真实 GNOME 桌面视觉复核记 NOT_RUN，托盘截图
因 GNOME 权限记 NOT_RUN。W-019 门禁与性能基线已完成（默认档 7/7 预算达标，
`llama-server` 增加 `ctx_size` 后显存 4.7GB→993MB）。W-020 隐私与安全审计已完成：
生产代码 58 个文件静态扫描 0 违规，runtime 0700/socket 0600/pid 0600/config 0600，
`WRONE_LOG=debug` 听写日志无文本/密钥，安全测试 8/8、校验测试 9/9、原文回退通过。
W-021 发布候选门禁已完成（`PASS=1 FAIL=0 NOT_RUN=0`）：`bash scripts/release-check.sh`
聚合全量门禁、真实 `.deb` 隔离安装/卸载、默认档性能和隐私审计，并生成
校验和/manifest。0.2.0 只作为 preview/RC，不是 GA；物理热键回放、真实应用提交、
GTK 窗口真实桌面视觉复核、托盘截图、W-009 CER、W-013 HQ 首包等仍为
`NOT_RUN`/`FAIL`，GA 前必须逐项补证。
残余风险 R-01..R-09 见 `framework/docs/PROJECT-000/03-security.md`，发布检查表见
`framework/docs/PROJECT-000/05-release-readiness.md`。
