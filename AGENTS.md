# AGENTS.md — Wrone 项目总纲

> 所有参与 Agent 开工前必须读：本文件 → `CAPABILITY_MAP.md` → 自己的任务卡。
> 本文件与角色指令冲突时，以本文件的冻结面为准。

## 0. 项目一句话

Ubuntu 26.04 / GNOME 50 Wayland 上的**完全离线语音输入法**：
IBus 直接提交，sherpa-onnx 流式中英识别，llama.cpp 本地润色，Kokoro 本地朗读。

## 1. 角色与模块所有权

| 角色 | 负责模块 / 任务卡 | 允许修改 |
|---|---|---|
| ARCH（总指挥） | 基线、ADR、冻结面、集成、`core`/`cli` | 全局，但冻结面变更必须走 ADR |
| IME | `ime`，W-004/W-005 | `crates/wrone-ime/**`, `packaging/wrone-ibus.component.xml` |
| VOICE | `audio`/`asr`，W-006..W-009 | `crates/wrone-audio/**`, `crates/wrone-asr/**` |
| LLM | `llm`，W-010/W-011 | `crates/wrone-llm/**` |
| TTS | `tts`，W-012/W-013 | `crates/wrone-tts/**` |
| UI | `ui`/模型管理/打包，W-016..W-018 | `crates/wrone-ui/**`, `packaging/**`, `scripts/package-*` |
| QA | 门禁、性能、安全，W-019/W-020 | `scripts/verify-*`, `framework/evidence/**` |

**模块间零直连**：适配器只依赖 `wrone-foundation` 的契约；`core` 负责编排；`ime`/`ui` 只通过 IPC 访问 `core`。

## 2. 环境事实（不要重复踩坑）

- Ubuntu 26.04.1 LTS，GNOME Shell 50.1，Wayland，IBus 1.5.34-rc2。
- Rust 1.99.0；CMake 4.4.5；GCC 15.2；PipeWire 1.6.2。
- RTX 3060 Laptop 6GB VRAM；14GB RAM；237GB 可用磁盘。
- `llama-server` / `llama-tts`：`/home/user/llama.cpp/App/`，v0.6.0-dev build 11467，CUDA。
- `pw-record`、`pw-play` 可用；`pactl`/`parec`/`wl-paste` 未安装。
- **没有 sudo**；有 `pkg-config`、GTK4 4.22.4、libadwaita 1.9.1 开发头文件；
  没有 dbus/asound 开发头文件（2026-11-10 实测）。
- XDG `GlobalShortcuts` portal 存在；Ubuntu AppIndicator 扩展存在。
- HuggingFace 既有环境不可达；ModelScope 可用。
- 现有模型资产在 `/home/user/AndroidStudioProjects/naoacrtoc/models/` 与 `/home/user/qttts-spike/`，通过导入引用，不复制进 Git。

## 3. 冻结面（F-01..F-13）

违反任一条即门禁失败，必须停机回报。

| id | 条款 |
|---|---|
| F-01 | IBus 是唯一文本提交路径；禁止剪贴板/ydotool/uinput 注入作为主路径 |
| F-02 | 全离线；禁止云端/系统 ASR/TTS 静默回落；模型缺失显式失败 |
| F-03 | 默认不记录音频/转写全文/prompt；日志脱敏；IPC socket 目录 0700、socket 0600 |
| F-04 | 推理不得在 IBus/D-Bus/主线程执行；ASR/TTS 各自独立工作线程；音频回调实时无锁 |
| F-05 | 模型不入 Git；SHA-256 + 许可证清单；ModelScope 主源 |
| F-06 | LLM 无工具/无文件/无网络副作用；语音命令在 LLM 之前确定性解析；LLM 输出校验与原文回退 |
| F-07 | `llama-server` 仅绑定 127.0.0.1；随机端口 + API key；禁止 shell 字符串拼接 |
| F-08 | 性能预算按发布实测：ASR RTF、LLM p95、TTS 首包、峰值 RSS/VRAM；不达标不得进默认档 |
| F-09 | GNOME Wayland 优先；不依赖 `wlr-layer-shell`；反馈用 IBus preedit + 托盘 + 通知 |
| F-10 | 任务卡未过门禁不得 `DONE`；`NOT_RUN` 不得写 `PASS`；证据必须可复现 |
| F-11 | 禁止聚焦触发自动录音；听写仅由 Wrone 为当前 IBus 引擎时浮窗的“开始”按钮启动；单句可用于任意字段，敏感字段走 raw（无 partial preedit、无 LLM、无历史）；连续仅 `ime.continuous_apps` 白名单应用可启动，终端身份与敏感字段永久排除；`Super+Alt+R`/`ime.continuous_hotkey` 已移除；浮窗只接受标准左键并校验 `ibus-daemon`（当前 `org.freedesktop.IBus` 所有者）发送者、焦点与可见性；焦点/应用切换必须取消且不得跨应用提交；采集队列溢出必须显式报错并中止 |
| F-12 | 高质量二次 ASR 不得阻塞 partial；失败/超时沿用流式 final，并记录原因 |
| F-13 | HQ TTS 不静默降档；`auto` 降档必须可见；任何档位禁止回落系统 TTS |

## 4. 技术红线

- 默认构建**不得依赖** GTK4/Adw/dbus/asound 开发头文件。
- IBus 引擎使用纯 Rust `zbus`；不要引入 `libdbus-1-dev` 依赖。
- 音频采集/播放使用 `pw-record`/`pw-play` 子进程；参数用 `Command` 数组，禁止 shell 拼接。
- `sherpa-onnx` 通过 Cargo 静态库接入，放在 feature `sherpa` 后面；默认构建必须仍可离线跑 mock 门禁。
- 不引入 GPL 运行时 TTS；默认 TTS 为 Kokoro（Apache-2.0）。
- 不提交 `models/`、`*.gguf`、`*.onnx`、大体积 WAV。
- 不修改 `target/`、不手动编辑生成物。
- 不用 `#[allow(dead_code)]`、`#[ignore]`、删除测试、放宽阈值来过关；确需例外写 ADR。
- 连续听写快捷键只在 Wrone 为当前 IBus 引擎时由 `ProcessKeyEvent` 处理；不注册 XDG `GlobalShortcuts` portal，不抓取合成器全局按键，不引入 uinput/ydotool/剪贴板注入。
- 需要真实模型的测试必须放在 `sherpa`/`llama` feature 或显式环境变量后；默认门禁不得跳过测试，也不得伪造 PASS。
- 冻结面以 `framework/freeze/FROZEN-baseline.yaml` 为准；本表与之同步维护。

## 5. 开发流程（闭环）

1. 开卡：任务卡状态 `DRAFT → READY`，写清范围、非范围、触达文件、验收断言、验证命令。
2. 实现：TDD；先写失败测试，再实现；小步提交。
3. 验证：
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   bash scripts/verify-all.sh
   ```
   卡片专属命令写入 `framework/evidence/W-xxx/`。
4. 评审：至少一名非作者 Agent 或总指挥复核 diff。
5. 关门：断言全 PASS + 证据落盘 + `framework/STATUS.yaml` 更新，才可 `DONE`。
6. 分支：`feat/w-xxx-<short>`；提交信息 `feat(<module>): <summary> [W-xxx]`。
7. 并行：每个 Agent 在独立 git worktree 工作；不得跨 worktree 改文件；合并由总指挥执行。

**任务列表目标**：`framework/docs/PROJECT-001/04-task-cards.md`（本项目指定的外部 tracker，不使用 `tasks/todo.md` 重复记录）。
**计划文档**：`tasks/plan.md`。

## 6. 命令白名单

> 本机没有可用的 `rust-toolchain.toml`（固定 1.99.0 会触发 rustup 网络同步失败）。
> 所有 cargo 命令统一加前缀 `RUSTUP_TOOLCHAIN=stable`。

```bash
RUSTUP_TOOLCHAIN=stable cargo fmt --all
RUSTUP_TOOLCHAIN=stable cargo clippy --workspace --all-targets -- -D warnings
RUSTUP_TOOLCHAIN=stable cargo test --workspace
RUSTUP_TOOLCHAIN=stable cargo build --workspace
bash scripts/verify-all.sh
bash scripts/verify-card.sh W-xxx
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- doctor
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- selftest
```

## 7. 交付物

- 代码 + 测试 + 任务卡证据。
- 涉及架构/依赖/模型/冻结面的变更：新增 ADR（ARCH + QA 双签；冻结面变更再加 SEC）。
- 行为变化：更新 README / `framework/docs/PROJECT-000/`。
- 性能变化：在卡内记录实测数字。

## 8. 冲突升级

发现文档与代码矛盾：以**实测代码/命令**为准，开缺陷卡，报告总指挥；禁止默默按自己理解改冻结面。
