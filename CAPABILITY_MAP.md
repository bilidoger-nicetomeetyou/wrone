# Wrone 能力地图与架构基线（Capability Map）

- 状态：**DRAFT — 基线；触发方式已由 ADR-020 取代**
- 基线：`WRONE-000`
- 日期：2026-11-09
- 目标平台：Ubuntu 26.04 LTS / GNOME 50 Wayland / IBus 1.5.34
- 一句话：**完全离线的 Ubuntu 语音输入法**——IBus 直接提交，流式 ASR 实时预编辑，llama.cpp 本地润色，Kokoro 本地朗读。

> **2026-12-13 触发方式说明**：本文件保留 WRONE-000 基线原文，其中
> “输入框聚焦即自动听写”已被 ADR-020 取代。当前产品行为是：焦点不会开麦；
> 仅当 Wrone 为当前 IBus 引擎时，`Super+Alt+<letter>` 在
> `ime.continuous_apps` 白名单应用内开关连续听写。冻结面以
> `framework/freeze/FROZEN-baseline.yaml` 的 F-11 为准。

> 本文件只定义能力边界、依赖方向与构建顺序。**评审通过前不写模块规格、不写实现代码。**
> 评审通过后，按模块逐个执行 Specify → Plan → Tasks → Implement；任务卡与门禁沿用 naoacrtoc 体例并适配桌面。

---

## 0. 已确认决策

| 决策点 | 取值 | 理由 |
|---|---|---|
| 文本提交 | **IBus 引擎** | GNOME 原生；`commit_text` 直接写入焦点应用；Wayland 下最稳定 |
| 触发方式 | **IBus 焦点触发（历史；已由 ADR-020 改为快捷键开关）** | Wrone 为当前输入法时，可编辑输入框聚焦即自动听写；不注册全局快捷键，不依赖 uinput/ydotool |
| ASR | **流式 zipformer + 停止后 SenseVoice 二次识别** | 边说边出字；停止后用更高质量模型重解码，兼顾延迟与准确率 |
| TTS | **Kokoro 低延迟档 / Qwen3-TTS HQ 档（auto 优先 HQ）** | 默认高质量；模型缺失/显存不足时显式降档并提示，不回落系统 TTS |
| llama.cpp | **llama-server 边车** | 复用现有 CUDA 二进制；崩溃隔离；模型热切换；HTTP 回环 |
| 治理 | **沿用 naoacrtoc 体例** | 冻结面 F-xx + ADR 双签 + 任务卡状态机 + 门禁断言 + `STATUS.yaml` |

### 0.1 “全局高质量语音”补充要求（用户直授 2026-10-30）

1. **任意应用聚焦即用（历史；已被 ADR-020 取消自动开麦）**：Wrone 作为当前 IBus 输入法时，焦点进入可编辑输入框
   即自动开始听写；不注册全局快捷键，也不需要先切换引擎。
   - 密码、PIN、终端等敏感上下文由 `ContentType` 排除，不自动开麦。
   - 焦点离开立即取消，未提交文本不得落到其他应用。
2. **高质量 ASR**：两遍识别。
   - 第一遍：流式 zipformer，仅用于 preedit 中间结果与端点判断。
   - 第二遍：停止后把整段音频交给 SenseVoice（默认高质量档）重解码；第二遍失败/超时则使用第一遍 final，不阻断提交。
   - 可选 `max` 档：Whisper large-v3-turbo / SenseVoice 大模型；必须实测 RTF 与 CER 后才可进默认档。
3. **高质量 TTS**：
   - `tts.quality = "auto"`：若 Qwen3-TTS 模型已配置且内存预检通过，优先 `llama-tts` HQ；否则 Kokoro。
   - `tts.quality = "high"`：只用 Qwen3-TTS，缺模型/显存不足显式失败。
   - `tts.quality = "fast"`：只用 Kokoro。
   - 任何档位都禁止静默回落系统 TTS（F-02）。
4. **全局状态可见**：托盘显示 `Idle / Listening / Finalizing / Rewriting / Speaking / Error`；全局触发时给一次性提示音/通知。

### 已实测环境事实

| 项 | 实测值 |
|---|---|
| 系统 | Ubuntu 26.04.1 LTS，内核 7.0.0-42 |
| 桌面 | GNOME Shell 50.1，Wayland |
| 输入法 | IBus 1.5.34-rc2，系统默认 |
| GPU | NVIDIA RTX 3060 Laptop，6144 MiB，驱动 595.112.07 |
| 内存 / 磁盘 | 14 GiB RAM / 237 GiB 可用 |
| 音频 | PipeWire 1.6.2；`pw-play`、`pw-record` 可用；`pactl`/`parec` 未安装 |
| 工具链 | Rust 1.99.0、CMake 4.4.5、GCC 15.2、Python 3.14.7 |
| llama.cpp | `/home/user/llama.cpp/App/llama-server`，v0.6.0-dev build 11467，含 CUDA 与 `llama-tts` |
| 现有模型 | sherpa zipformer 中英 73MB；SenseVoice 231MB；Kokoro v1.1 409MB；Melo VITS 183MB；Qwen3-0.6B 397MB；Gemma4 E2B 3.0GB；Qwen3-TTS 0.6B（`~/qttts-spike`） |
| 系统能力 | IBus 1.5.34 `FocusInId`/`FocusOutId` 与 `ContentType`；Ubuntu AppIndicator 扩展存在 |
| 缺失依赖 | GTK4/libadwaita dev headers、`pkg-config`、`wl-clipboard` 未安装（apt 候选可用） |
| 供应链 | 既有环境 HuggingFace 不可达；ModelScope 可用，作为默认模型源 |
| 版本控制 | 当前目录为空，尚未初始化 Git |

---

## 1. 目标与非目标

### 1.1 v1 目标

1. **任意应用聚焦触发（历史；已被 ADR-020 取代）**：Wrone 是当前 IBus 输入法时，焦点进入可编辑输入框即自动开始听写；不注册全局快捷键，不提供托盘手动开始/停止听写。
2. 说话时在焦点输入框内用 IBus preedit 实时显示中间结果；停止后**两遍识别**，高质量 final 在 1 秒内提交；中英混合可用。
3. 本地 LLM 做标点、断句、去口水词；LLM 超时/失败时**回退原始转写**，不阻断输入。
4. 托盘“朗读选中文本/最近一次听写”与“停止朗读”可用；`auto` 档优先 Qwen3-TTS HQ，失败则显式降档 Kokoro；可随时停止。
5. 全离线；模型可替换、可导入、可校验；不依赖系统 ASR/TTS，不依赖云端。
6. 生产级交付：`.deb`、systemd 用户服务、IBus 组件注册、崩溃恢复、脱敏日志、自动化门禁、性能基线。

### 1.2 v1 非目标

- 不做通用语音助手/聊天机器人；LLM 只做“听写后处理”，不回答用户问题。
- 不做云端 ASR/TTS；不做系统 TTS/ASR 静默回落。
- 不做移动端、Windows、macOS。
- v1 不做 Fcitx5 插件；通过 `ime` 适配层为后续留口。
- v1 不做 GNOME Shell 悬浮动画/波形窗口；直播式反馈用 IBus preedit + 托盘状态。
- v1 不做声音克隆；Qwen3-TTS 仅作为可选高质量 TTS 后端预研。

---

## 2. 能力地图

模块 id 为稳定标识；后续规格、任务卡、分支、门禁均按 id 选择，不再改名。

| 模块 id | 职责 | 依赖 | 首个可验收产物 |
|---|---|---|---|
| `foundation` | 配置、路径、错误模型、日志脱敏、IPC 协议、模型注册表/下载器、测试夹具 | — | `wrone-cli doctor`；配置与模型清单可读 |
| `audio` | PipeWire/ALSA 采集、设备选择、重采样、环形缓冲、VAD、按住/切换录音 | `foundation` | `wrone-cli record --wav out.wav` 产出 16k 单声道 |
| `asr` | 流式 zipformer 中间结果 + 停止后 SenseVoice 高质量二次识别；端点、语言 Profile | `foundation`, `audio` | 固定 WAV → 两遍文本，CER 门禁 |
| `llm` | llama-server 生命周期、健康检查、prompt、润色、超时/回退、输出校验 | `foundation` | 固定文本 → 润色文本；超时回退 |
| `tts` | Kokoro 低延迟合成 + Qwen3-TTS HQ 档；句级流式、播放队列、停止、缓存 | `foundation` | 固定文本 → WAV/扬声器；可停止 |
| `core` | 听写状态机、会话编排、取消、历史、TTS 与听写互斥 | `foundation`, `audio`, `asr`, `llm`, `tts` | `wrone-cli selftest` 全链路（fake 模型） |
| `ime` | IBus 引擎、组件 XML、快捷键连续听写、preedit、commit、取消 | `core`（IPC） | 白名单应用内 `Super+Alt+<letter>` 多句提交 |
| `ui` | GTK4/libadwaita 设置、托盘、状态、模型/设备/历史、诊断 | `core`（IPC） | 设置页可改设备并持久化 |
| `cli` | 无头命令：transcribe / rewrite / speak / bench / doctor / selftest | `core` | CI 可跑的全链路门禁 |
| `packaging` | 构建、`.deb`、systemd user service、IBus 注册、自启动、卸载、文档 | 全部 | 新机器安装后 3 条命令可用 |

### 2.1 依赖方向（无环）

```mermaid
graph TD
    F[foundation] --> A[audio]
    F --> L[llm]
    F --> T[tts]
    A --> S[asr]
    F --> C[core]
    A --> C
    S --> C
    L --> C
    T --> C
    C --> I[ime]
    C --> U[ui]
    C --> CLI[cli]
    I --> P[packaging]
    U --> P
    CLI --> P
```

约束：

- `audio` / `asr` / `llm` / `tts` 只依赖 `foundation` 暴露的契约，**不反向依赖 `core`**。
- `core` 通过 trait 编排适配器；适配器之间零直连。
- `ime` 与 `ui` 只通过版本化 IPC 访问 `core`，不加载推理库。
- `packaging` 是唯一允许知道所有模块安装布局的模块。

### 2.2 构建顺序（纵向切片）

| 阶段 | 交付 | 退出条件 |
|---|---|---|
| S0 走通骨架 | `foundation` + `core` 假流水线 + `cli` + `ime` 提交固定文本 | GNOME 文本框出现固定文本；`wrone-cli selftest` 过 |
| S1 语音→文本 | `audio` + `asr` + preedit + commit | 固定 WAV CER 达标；真人 5 秒听写 <1s 提交 |
| S2 文本润色 | `llm` 边车 + prompt + 校验 + 回退 | 润色 p95 <900ms（质量档实测 806ms）；断网/超时仍可提交原文 |
| S3 文本→语音 | `tts` + 播放/停止 + 选中文本/最近听写 | 中英各出音频；停止 <200ms；无爆音 |
| S4 产品化 UX | `ui` + 托盘 + 模型管理 + 历史 | 设置持久化；模型缺失有可操作提示 |
| S5 生产交付 | `packaging` + 性能/安全/恢复/文档 | `.deb` 新机安装可用；门禁全绿 |

并行建议：S1 的 `audio`/`asr` 与 S2/S3 的 `llm`/`tts` 可在 `foundation` 契约冻结后并行；`ime` 在 IPC 契约冻结后即可开工。

---

## 3. 进程与数据流

```text
┌──────────────────┐        Unix socket         ┌────────────────────────────────────┐
│ wrone-ibus       │◄──────────────────────────►│ wrone-daemon                       │
│ (IBus engine)    │  preedit / commit / state   │  core state machine                │
└────────┬─────────┘                             │  audio → ASR → LLM → TTS           │
         │ commit_text / update_preedit          │  model manager / history / config  │
         ▼                                       └───────┬───────────────────┬────────┘
   焦点应用                                               │                   │
                                                  ┌───────▼────────┐   ┌──────▼─────────┐
                                                  │ llama-server   │   │ sherpa-onnx    │
                                                  │ (LLM 边车)      │   │ ASR/TTS/VAD    │
                                                  └────────────────┘   └────────────────┘
┌──────────────────┐        Unix socket
│ wrone-settings   │◄──────────────────────────►  daemon
│ (GTK4/Adw+tray)  │
└──────────────────┘
```

### 3.1 进程职责

- **`wrone-daemon`**：常驻用户服务；tokio 运行时；持有状态机、模型、音频、历史；监听 Unix socket；管理 `llama-server` 子进程。
- **`wrone-ibus`**：极薄 IBus 引擎；只做键事件、preedit、commit、焦点；**不做推理、不阻塞 D-Bus**。崩溃不拖垮 daemon。
- **`wrone-settings`**：GTK4/libadwaita 设置与托盘；按需启动，关闭后 daemon 仍在。
- **`wrone-cli`**：无头验收与脚本入口；CI 与现场诊断的主力。
- **`llama-server`**：外部边车；仅绑定 `127.0.0.1`；随机端口 + 每次启动生成的 API key；健康检查、指数退避重启。
- **`sherpa-onnx`**：以静态库链入 daemon；ASR/TTS/VAD 在独立工作线程，不占 IBus 线程。

### 3.2 IPC

- Unix domain socket：`$XDG_RUNTIME_DIR/wrone/daemon.sock`，目录 `0700`，socket `0600`。
- 协议：JSON Lines，首行 `hello` 带 `protocol_version`；未知版本拒绝。
- 校验：`SO_PEERCRED` 只允许同 UID；不监听 TCP。
- 事件：`state_changed`、`partial_text`、`final_text`、`error`、`model_progress`、`playback_state`。
- 命令：`start_dictation`、`stop_dictation`、`cancel`、`speak`、`stop_speaking`、`get_state`、`get_config`、`set_config`、`list_models`、`download_model`、`import_model`。

### 3.3 IBus 行为

- 组件 XML：engine name `wrone`，language `zh`，rank 50，symbol/icon 走主题图标。
- 默认键位：
  - `Esc`：取消当前听写（仅 Listening/Rewriting 阶段）。
- 触发：Wrone 为当前 IBus 输入法时，`FocusInId`（或无 id 的 `FocusIn`）自动开始听写；密码/PIN/终端与 `PRIVATE`/`HIDDEN_TEXT` 上下文不启动。
- 听写中：partial 文本进 preedit（带下划线）；final 文本 `commit_text` 后清空 preedit。
- 焦点丢失：若已有 final 文本则提交，否则取消；不把半成品提交到错误窗口。
- daemon 不可用：preedit 显示错误提示 + 托盘通知；引擎自动重连，不崩溃。
- **不使用** `ydotool`/`uinput`/剪贴板注入作为主路径；IBus 是唯一文本提交面。

### 3.4 为什么不做悬浮窗

GNOME/Mutter 不实现 `wlr-layer-shell`，Wayland 下无法可靠地做全局置顶悬浮窗。v1 用：

- IBus preedit 在焦点输入框内实时显示；
- AppIndicator 托盘显示状态；
- 错误用 `notify-rust` 通知。

后续若确实需要波形悬浮层，单独立项做 GNOME Shell 扩展，不污染核心。

### 3.5 触发方式

> ADR-020 已取代本节：焦点不再自动开麦；连续听写由
> `Super+Alt+<letter>` 在 Wrone 为当前 IBus 引擎时开关，并受应用白名单与
> 终端永久排除约束。以下为 WRONE-000 基线原文。

- 唯一自动触发：Wrone 作为当前 IBus 输入法时的输入框焦点。
- 不注册 XDG `GlobalShortcuts`，不切换全局引擎，不依赖 uinput/ydotool。
- 托盘只保留状态显示、朗读选中文本、停止朗读、设置与退出。

---

## 4. 模型与运行时预算

| 用途 | 默认模型 | 体积 | 运行时 | 估算内存 | 许可 |
|---|---|---|---|---|---|
| ASR 流式 | sherpa-onnx streaming zipformer bilingual zh-en int8 | 73MB | CPU | ~300MB | Apache-2.0 |
| ASR 高质量 final | SenseVoice small int8（zh/en/ja/ko/yue） | 231MB | CPU | ~600MB | Apache-2.0 |
| VAD | Silero VAD | ~2MB | CPU | ~50MB | MIT |
| LLM 质量档 | Gemma 4 E2B It Q4_0 | 3.0GB | llama-server CUDA | ~3GB VRAM | Apache-2.0 |
| LLM 低延迟备选 | Qwen3-0.6B Q4_K_M | 397MB | llama-server CUDA | ~1.5GB VRAM | Apache-2.0 |
| TTS 低延迟 | Kokoro multi-lang v1.1（int8/fp32） | 409MB | CPU | ~500MB | Apache-2.0 |
| TTS HQ | Qwen3-TTS 0.6B Q4 + mmproj | ~954MB | llama-tts CUDA/CPU | spike 实测 Max RSS 7.66GB | Apache-2.0 |
| 可选 TTS | Melo VITS zh-en | 183MB | CPU | ~300MB | 见模型 LICENSE |

默认组合目标（高质量模式）：**流式 ASR + SenseVoice final + Qwen3-TTS（若配置且预检通过）+ Gemma 4 E2B LLM → RSS <10GB，VRAM <5GB**。
轻量模式（Kokoro + 不带 HQ TTS）：**RSS <3GB，VRAM <2GB**。
在 RTX 3060 Laptop 6GB / 14GB RAM 上，启动前必须做显存与 RSS 预检；Qwen3-TTS 与 LLM 可错峰加载。

模型策略：

- 模型目录：`~/.local/share/wrone/models/<profile>/`；不提交 Git。
- 清单：`models.toml` 记录 URL、SHA-256、大小、许可证、文件列表；下载后校验，原子落盘，`.done` 标记。
- 源：ModelScope 主源 → GitHub Releases 备源 → 本地导入；HuggingFace 默认关闭（沿用既有环境事实）。
- 开发期可 `wrone-cli models import` 直接导入 `naoacrtoc/models` 中已验证资产，不复制、不硬编码。
- LLM 模型可热切换；ASR/TTS 切换在下一次请求生效，不打断当前会话。
- 模型缺失：显式失败并给出下载/导入指引；**禁止**静默回落系统 ASR/TTS。

### 4.0 两遍 ASR（全局高质量核心）

```text
按键开始
  │
  ├─ 流式 zipformer ──► partial preedit（约 100–300ms 一更）
  │
按键停止 / VAD endpoint
  │
  ├─ 保存整段 16k 单声道 PCM
  ├─ SenseVoice final 重解码（默认高质量档，预算 800ms）
  │     ├─ 成功：用 final 文本替换最后一次 partial
  │     └─ 失败/超时：沿用流式 final（记录原因，不阻断）
  ▼
LLM 润色 → commit
```

- 两遍共用同一段音频；不得因二次识别重新开麦。
- 第一遍必须持续输出 partial；第二遍在**独立线程**执行，不阻塞 preedit 清理。
- `asr.quality = "balanced" | "high" | "fast"`：
  - `balanced`（默认）：流式 final + SenseVoice 重解码。
  - `high`：SenseVoice 重解码 + 可选 Whisper large-v3-turbo；预算 1.2s。
  - `fast`：只用流式 final，不重解码。
- 换模型必须记录 CER、RTF、峰值 RSS；不达标不得进默认档（F-08）。

### 4.1 LLM 后处理约束

- 仅做：标点、断句、去口水词/重复、明显错字修正、保留原语言与语义。
- 系统提示明确“只返回清理后的文本，不回答、不解释、不翻译、不扩写”。
- `temperature=0`，短输出上限，p95 预算 900ms（实测 806ms）；超时/异常/空输出/长度异常/语言异常/内容被改写 → 原文提交。
- **命令解析在 LLM 之前**：`换行`、`删除上一句`、`清空` 等由确定性解析器处理，LLM 永远不产生可执行指令。
- LLM 无工具、无文件、无网络权限；最坏情况只是文本质量下降。

### 4.2 TTS 约束

- 朗读目标：选中文本（`wl-paste --primary`，缺失则提示）→ 最近一次提交 → 当前 preedit（可选）。
- 质量档：
  | 档位 | 引擎 | 首包预算 | 适用 |
  |---|---|---|---|
  | `fast` | Kokoro v1.1 | <800ms | 低延迟、低内存 |
  | `balanced` | Kokoro + 句级流水线 | <800ms | 默认轻量 |
  | `high` | Qwen3-TTS 0.6B（llama-tts） | <2s | 高质量、可接受更高内存 |
  | `auto` | 预检通过则 `high`，否则 `balanced` | 按实际档 | 默认推荐 |
- `high` 档缺模型/显存不足必须显式失败并给出安装/降档指引；`auto` 降档必须在托盘/日志说明原因。
- 句级切分后流式合成；停止 <200ms；听写开始自动停止/压低播放，避免麦克风回采。
- 缓存：`~/.cache/wrone/tts/<sha256>.wav`，可配置上限与清理；HQ 与 fast 缓存分开。
- 默认不自动朗读每次听写；只在托盘命令时播放。

---

## 5. 核心状态机

```text
Idle
  │ start_dictation
  ▼
Listening ──cancel──► Idle
  │ stop / VAD endpoint / max duration
  ▼
Finalizing
  │ final transcript
  ▼
Rewriting ──timeout/error──► Committing(raw)
  │ cleaned text
  ▼
Committing ──commit ack──► Idle
  └──error──► Error ──ack/retry──► Idle
```

- 单飞行会话：新会话开始前取消旧会话；所有事件带 `session_id`，过期事件丢弃。
- 录音上限 60s；停止后 ASR final 超时 2s；LLM 超时 1500ms；commit 超时 500ms。
- TTS 播放是独立 `PlaybackSession`，可与 Idle 并存；听写开始即 `stop_speaking`。
- 任何错误都必须回到可输入状态；不得卡在 Listening/Rewriting。
- 线程：IBus/D-Bus 回调只入队；ASR/TTS 各自专属线程；LLM 异步 HTTP；音频回调实时无锁、不分配。

---

## 6. 闭环任务卡机制

### 6.1 状态机

```text
DRAFT → READY → IN_PROGRESS → VERIFIED → DONE
                    ↘ BLOCKED（外部条件，需写明解除条件）
```

- `DONE` 的必要条件：验收断言全部实测通过 + 证据落盘 + fmt/clippy/test 通过 + `STATUS.yaml` 更新。
- 未实测一律 `NOT_RUN`；禁止把 `NOT_RUN` 写成 `PASS`。
- 禁止通过 `#[ignore]`、删除测试、放宽阈值、`allow(...)` 静默过关；确需例外走 ADR。
- 每张卡声明“触达模块/文件清单”；diff 超出清单即门禁失败。
- 每张卡必须有回滚方案；涉及模型/依赖升级必须记录 SHA-256 与许可证。

### 6.2 任务卡模板

```markdown
### W-xxx 标题

- 模块：`asr`
- 触达：`crates/asr/**`, `crates/core/src/pipeline.rs`
- 依赖：W-00x
- 范围：...
- 非范围：...

**验收断言**

| 编号 | 断言（机械可测） | 验证命令 | 预期 |
|---|---|---|---|
| G-xx-001 | ... | `cargo test -p wrone-asr ...` | PASS |

**证据**：`framework/evidence/W-xxx/`
**回滚**：...
```

### 6.3 门禁承载

- `scripts/verify-card.sh W-xxx`：读取卡内验证命令并执行，输出写入 `framework/evidence/W-xxx/`。
- `scripts/verify-all.sh`：fmt + clippy + test + 卡片门禁 + 许可证/供应链扫描。
- 性能卡必须给出实测数字（ASR RTF、LLM p50/p95、TTS 首包、峰值 RSS/VRAM），不接受主观描述。
- UI/IME 卡必须有“自动断言 + 人工验收记录”两部分；人工记录写明 GNOME 版本、会话类型、步骤、结果。

### 6.4 冻结面（草案，评审后写入 `FROZEN-baseline.yaml`）

| id | 冻结内容 | 理由 |
|---|---|---|
| F-01 | IBus 是唯一文本提交路径；禁止剪贴板/ydotool 注入 | Wayland 稳定与权限最小化 |
| F-02 | 全离线；禁止云端/系统 ASR/TTS 静默回落；模型缺失显式失败 | 隐私与可解释性 |
| F-03 | 默认不记录音频/转写全文/prompt；日志脱敏；socket 0700 | 隐私 |
| F-04 | 推理不得在 IBus/D-Bus/主线程执行；ASR/TTS 独立线程 | 输入法不可卡顿 |
| F-05 | 模型不入 Git；SHA-256 + 许可证清单；ModelScope 主源 | 供应链 |
| F-06 | LLM 无副作用；命令在 LLM 之前确定性解析；输出校验/回退 | 安全 |
| F-07 | llama-server 仅回环 + API key；禁止 shell 拼接 | 本地服务安全 |
| F-08 | 性能预算按发布实测；不达标不得进默认档 | 体验 |
| F-09 | GNOME Wayland 优先；不依赖 wlr-layer-shell | 平台现实 |
| F-10 | 任务卡未过门禁不得 `DONE`；证据可复现 | 交付纪律 |
| F-11 | 禁止焦点触发自动录音；听写仅由 Wrone 为当前 IBus 引擎时浮窗的“开始”按钮启动；单句可用于任意字段，敏感字段走 raw（无 partial preedit、无 LLM、无历史）；连续仅 `ime.continuous_apps` 白名单应用可启动，终端与敏感字段永久排除；`Super+Alt+R`/`ime.continuous_hotkey` 已移除；浮窗只接受标准左键并校验 `ibus-daemon`（当前 `org.freedesktop.IBus` 所有者）发送者/焦点/可见性；焦点/应用切换必须取消且不得跨应用提交 | 防止文本丢到未知焦点，避免敏感输入被录音 |
| F-12 | 高质量二次 ASR 不得阻塞 partial；失败/超时沿用流式 final，并记录原因 | 质量与可用性平衡 |
| F-13 | HQ TTS 不静默降档；`auto` 降档必须可见；禁止回落系统 TTS | 质量契约与 F-02 |

---

## 7. 里程碑

| 里程碑 | 内容 | 出口 |
|---|---|---|
| M0 基线 | 本图评审、ADR-001..00x、冻结面、Cargo workspace、CI 骨架 | 文档批准；`cargo test` 空跑通过 |
| M1 走通 | daemon + fake pipeline + ibus + cli；固定文本提交 | GNOME 实测提交；`selftest` 通过 |
| M2 听写 | audio + 流式 asr + SenseVoice 二次识别 + preedit + commit | 中英混合各 10 条；5s 语音 <1s 提交；两遍 p95 记录 |
| M3 润色 | llama-server 管理 + prompt + 校验 + 回退 | 润色 p95 <900ms；断网/超时原文可用 |
| M4 朗读 | Kokoro + Qwen3-TTS HQ + 播放/停止 + 选中/最近 | Kokoro 首包 <800ms；HQ 首包 <2s；停止 <200ms |
| M5 全局产品 | 焦点自动听写 + settings/tray/model manager/history（触发方式已由 ADR-020 改为快捷键 + 白名单） | 任意可编辑输入框聚焦即用；密码框排除；焦点切换不跨应用提交 |
| M6 交付 | `.deb`、systemd、IBus 注册、性能/安全/恢复 | 新机安装 3 条命令可用；门禁全绿 |
| M6 交付 | `.deb`、systemd、IBus 注册、性能/安全/恢复 | 新机安装 3 条命令可用；门禁全绿 |

---

## 8. 主要风险与缓解

| 风险 | 影响 | 缓解 |
|---|---|---|
| Wrone 不是当前 IBus 输入法 | 用户以为自动听写失效 | 这是产品语义；README 与托盘说明当前输入法要求，切换到其他输入法即停用自动听写 |
| 客户端不上报 `ContentType` | 密码框可能被短暂录音 | 文档明示限制；迟到排除值到达时立即取消并丢弃；引擎继承最近 `ContentType` 以降低同值切换误判 |
| GNOME Wayland 无 layer-shell | 无法做悬浮波形 | v1 用 preedit + 托盘；悬浮层单独立项 Shell 扩展 |
| 6GB VRAM 共存 | LLM/TTS OOM | 流式 ASR/SenseVoice 走 CPU；质量档 LLM Gemma 4 E2B（3GB）/低延迟档 0.6B；HQ TTS 仅 `auto/high` 且预检；必要时错峰加载 |
| 两遍 ASR 增加延迟 | 停止后提交超过 1s | SenseVoice 独立线程 + 800ms 预算；超时沿用流式 final；实测 p95 |
| 焦点切换竞态 | 文本提交到新应用或旧上下文 | `FocusOut` 立即取消；可见 effect 按 `focus_epoch` + 目标引擎对象过滤；W-023 在快速切换下验收 |
| 流式 ASR 中文标点弱 | 提交文本可读性差 | LLM 润色 + 可选标点模型；LLM 失败保留原文 |
| LLM 延迟/幻觉 | 输入卡顿/文本被改写 | Gemma 4 E2B + 短 prompt + 1500ms 超时 + 子序列校验 + 原文回退 |
| 模型供应链 | 下载失败/被替换 | SHA-256、断点续传、ModelScope 主源、本地导入、许可证清单 |
| 音频设备差异 | 无声/爆音/采样率错 | cpal + PipeWire 后端；16k 重采样；设备选择与自检 |
| IBus 组件安装权限 | 开发/安装门槛 | 开发期 `IBUS_COMPONENT_PATH`；发布 `.deb` 装 `/usr/share/ibus/component` |
| 测试依赖真人 | 不可回归 | 固定 WAV 夹具 + `wrone-cli` 无头门禁 + mock LLM |
| 许可 | 分发风险 | 代码 MIT/Apache-2.0；模型逐项登记；避免 GPL TTS 运行时链接 |

---

## 9. 待确认 / 评审清单

请确认以下内容后，我再进入各模块规格与任务卡编写（本轮不写代码）：

1. **能力边界**：`foundation / audio / asr / llm / tts / core / ime / ui / cli / packaging` 十个模块 id 与依赖方向是否认可。
2. **v1 范围**：中英混合、IBus + GNOME Wayland 优先、不做 Fcitx5/云端/悬浮窗/声音克隆，是否认可。
3. **默认模型**：sherpa zipformer 流式中英 + Kokoro v1.1 + Gemma 4 E2B（质量档），Qwen3-0.6B 作为低延迟备选；见 ADR-010。
4. **代码许可**：建议 `MIT OR Apache-2.0`；模型按各自许可证登记。是否认可。
5. **项目命名/命名空间**：仓库名 `wrone`；D-Bus/服务前缀建议 `io.github.<USER>.wrone` 或 `dev.wrone`，请指定偏好。
6. **开发期模型复用**：允许通过 `wrone-cli models import` 引用现有 `naoacrtoc/models` 资产（不复制、不提交），是否认可。
7. **TTS 触发策略**：默认仅托盘命令触发朗读，不自动朗读每次听写，是否认可。
8. **触发方式**：不注册全局快捷键；Wrone 为当前 IBus 输入法时聚焦自动听写，`Esc` 取消，是否认可。（已由 ADR-020 取代：改为 `Super+Alt+<letter>` 开关 + 应用白名单。）

> 批准后下一步：建立 `PROJECT-000` 基线（ADR-001 进程拓扑、ADR-002 IBus 提交、ADR-003 模型与运行时、ADR-004 隐私与日志、ADR-005 任务卡门禁），然后按 S0 拆出 W-001..W-00x 任务卡。
