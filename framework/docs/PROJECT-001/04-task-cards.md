# PROJECT-001 任务卡（唯一追踪表）

- 基线：`WRONE-000`
- 更新：2026-11-05
- 维护者：ARCH（Agent 不直接编辑本文件）
- 状态机：`DRAFT → READY → IN_PROGRESS → REVIEW → DONE`；失败回 `BLOCKED`
- 证据目录：`framework/evidence/<W-xxx>/`
- 通用门禁：G0..G5，见 `framework/freeze/FROZEN-baseline.yaml`

> 规则：每张卡只允许 owner 修改“触达文件”列出的路径。跨模块改动必须先报告 ARCH。
> `NOT_RUN` 不得写成 `PASS`。证据必须包含命令、退出码、关键输出。

---

## W-001 工作区、契约与 CLI 基线

- owner：ARCH
- 状态：DONE
- 依赖：无
- 分支：`main`

**范围**

- Cargo workspace 与 9 个 crate 骨架。
- `wrone-foundation`：错误、路径、配置、IPC、模型清单、日志脱敏。
- `wrone-core`：状态机与假流水线。
- `wrone-cli`：`doctor`、`selftest`、`config-path`。
- 治理文件：`AGENTS.md`、冻结基线、ADR、任务卡、`STATUS.yaml`、验证脚本。

**非范围**

- 真实模型推理（属 W-007/W-008/W-010/W-012/W-013）。
- GUI。

**触达文件**

- `Cargo.toml`、`Cargo.lock`、`README.md`、`AGENTS.md`、`CAPABILITY_MAP.md`
- `crates/wrone-foundation/**`、`crates/wrone-core/**`、`crates/wrone-cli/**`
- `framework/**`、`scripts/**`、`tasks/**`

**验收断言**

1. `cargo fmt --all -- --check` 退出码 0。
2. `cargo clippy --workspace --all-targets -- -D warnings` 退出码 0。
3. `cargo test --workspace` 全绿，至少覆盖配置校验、IPC 版本、状态机非法跳转、LLM 回退、WAV 往返。
4. `cargo run -p wrone-cli -- selftest` 输出 `selftest PASS`。
5. `cargo run -p wrone-cli -- doctor` 列出 audio/asr/llm/tts 与 `pw-record`/`pw-play` 状态。
6. 冻结面 F-01..F-13 与 ADR-001..008 存在。
7. 默认构建不启用 `sherpa`/`llama` feature，不依赖 GTK/dbus/asound 开发头文件。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo fmt --all -- --check
RUSTUP_TOOLCHAIN=stable cargo clippy --workspace --all-targets -- -D warnings
RUSTUP_TOOLCHAIN=stable cargo test --workspace
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- selftest
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- doctor
bash scripts/verify-all.sh
```

**证据**

- `framework/evidence/W-001/`：fmt/clippy/test/selftest/doctor 日志与退出码。

---

## W-002 IPC daemon 骨架

- owner：ARCH
- 状态：DONE
- 依赖：W-001
- 分支：`feat/w-002-core-daemon`

**范围**

- Unix socket 服务端：JSON Lines 帧、请求/响应/事件、协议版本校验。
- socket 目录 0700、socket 0600（F-03）。
- 单连接串行请求 + 广播事件；客户端断开不影响 daemon。
- `Request::{Hello,GetState,StartDictation,StopDictation,Cancel,Speak,StopSpeaking,GetConfig,SetConfig,ListModels,Shutdown}` 的最小处理。
- `wrone-cli daemon --foreground` 与 `wrone-cli status`。

**非范围**

- 真实推理；portal；systemd。

**触达文件**

- `crates/wrone-core/src/daemon.rs`、`crates/wrone-core/src/lib.rs`
- `crates/wrone-cli/src/main.rs`
- `crates/wrone-foundation/src/ipc.rs`（仅必要修正）

**验收断言**

1. 两个并发客户端可同时 `Hello` 并收到 `protocol_version == 1`。
2. 错误版本请求返回 `Error { code: "protocol" }`，连接不崩溃。
3. socket 权限实测为 `srw-------`，目录为 `drwx------`。
4. `Shutdown` 后进程在 2s 内退出并删除 socket。
5. 事件 `StateChanged` 能广播给所有已连接客户端。
6. 单测使用临时 `XDG_RUNTIME_DIR`，不污染真实环境。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core -p wrone-cli
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- daemon --foreground &
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- status
```

**证据**

- `framework/evidence/W-002/`：socket 权限 `stat` 输出、并发客户端测试、关闭日志。

---

## W-003 全局热键 portal 与引擎切换

- owner：ARCH
- 状态：DONE（历史；触发机制已由 ADR-013/W-034 取代，不再作为当前验收依据）
- 依赖：W-002
- 分支：`feat/w-003-global-shortcut`

**范围**

- 连接 `org.freedesktop.portal.Desktop`，创建 `GlobalShortcuts` 会话。
- 注册 `toggle_dictation`、`speak_selection`、`stop_speaking` 三个 shortcut。
- 处理 `Activated` 信号；`Ctrl+Alt+Space` 触发 `ToggleDictation`。
- 调用 IBus `SetGlobalEngine("wrone")`，轮询 `GetGlobalEngine` 确认（500ms 超时）。
- 失败/超时：不录音，发 `Error` 事件与桌面通知。
- portal 不可用：降级为引擎内热键，记录一次警告。

**非范围**

- 自定义热键 UI（W-016）。
- GNOME Shell 扩展。

**触达文件**

- `crates/wrone-core/src/portal.rs`、`crates/wrone-core/src/ibus_control.rs`
- `crates/wrone-core/src/lib.rs`
- `crates/wrone-foundation/src/config.rs`（仅 `hotkeys` 字段）

**验收断言**

1. 使用 fake portal（测试内 D-Bus 服务或 trait 注入）验证注册与 `Activated` 映射。
2. `SetGlobalEngine` 后若 500ms 内 `GetGlobalEngine != "wrone"`，返回 `WroneError::Timeout` 且不触发录音。
3. portal 缺失时返回可识别错误，daemon 进入降级模式而非崩溃。
4. 单元测试覆盖三个 shortcut 的 action 映射。
5. 证据包含真实 GNOME 会话下 `gdbus call` 注册/触发记录，或明确 `NOT_RUN` + 原因（F-10）。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core portal
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core ibus_control
WRONE_LIVE_IBUS=1 RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core live_ibus -- --nocapture
WRONE_LIVE_PORTAL=1 RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core live_portal -- --nocapture
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- doctor
NOT_RUN: BindShortcuts/Activated 真实触发需要 GNOME 快捷键确认对话框和物理按键；由 fake-portal 单测覆盖，见 framework/evidence/W-003/README.md
```

**证据**

- `framework/evidence/W-003/`：portal 注册日志、引擎切换确认、失败路径测试。

---

## W-004 IBus 组件注册

- owner：IME
- 状态：DONE
- 依赖：W-001
- 分支：`feat/w-004-ime`

**范围**

- `packaging/wrone-ibus.component.xml`：组件名 `org.freedesktop.IBus.wrone`，引擎名 `wrone`，语言 `zh`，布局 `us`，rank 50。
- `packaging/install-ime.sh`：无 sudo 安装到 `~/.local/share/ibus/component/`。
- `packaging/uninstall-ime.sh`。
- 组件 XML 的 `exec` 指向 `wrone-ibus`，并支持 `--ibus` 参数。

**非范围**

- 引擎逻辑（W-005）。
- `.deb`（W-018）。

**触达文件**

- `packaging/wrone-ibus.component.xml`
- `packaging/install-ime.sh`、`packaging/uninstall-ime.sh`

**验收断言**

1. XML 可被 Python `xml.etree.ElementTree` 解析。
2. 必需字段齐全：`name/language/license/author/layout/longname/description/rank/icon/exec`。
3. 引擎名唯一为 `wrone`，rank 为 50。
4. 安装脚本把 XML 放到 `$XDG_DATA_HOME/ibus/component/` 或 `~/.local/share/ibus/component/`。
5. 安装后 `ibus write-cache`（若存在）或 `ibus-daemon --reload` 被调用；失败不破坏已有文件。
6. 卸载脚本只删除本项目的 XML 与缓存，不删除其他引擎。

**验证命令**

```bash
python3 -c "import xml.etree.ElementTree as ET; ET.parse('packaging/wrone-ibus.component.xml')"
bash -n packaging/install-ime.sh packaging/uninstall-ime.sh
bash framework/evidence/W-004/verify.sh
bash scripts/verify-card.sh W-004
```

> IBus 1.5.34 没有 `ibus-daemon --reload`；实际用 `ibus write-cache` + systemd 用户服务重启
> （`--systemd-dropin`），见 `framework/evidence/W-004/README.md`。

**证据**

- `framework/evidence/W-004/`：XML 解析、脚本 dry-run、安装后 `ls` 输出。

---

## W-005 zbus IBus 引擎

- owner：IME
- 状态：DONE
- 依赖：W-002（契约）、W-004
- 分支：`feat/w-004-ime`

**范围**

- 新增二进制 `wrone-ibus`（crate `wrone-ime`）。
- 纯 Rust `zbus` 连接会话总线，按 IBus 1.5.34 接口实现引擎工厂与 `org.freedesktop.IBus.Engine`。
- `Enable/Disable/FocusIn/FocusOut/Reset/ProcessKeyEvent`。
- 按键：`Ctrl+Alt+Space` 切换听写，`Escape` 取消，`Ctrl+Alt+R` 朗读，`Ctrl+Alt+S` 停止朗读。
- IPC 客户端：`StartDictation`/`StopDictation`/`Cancel`/`Speak`/`StopSpeaking`；订阅事件。
- `PartialText` → `UpdatePreeditText`；`FinalText` → `CommitText` + 清空 preedit；`Error` → 通知。
- 所有 IPC 与推理在独立线程；D-Bus 回调只投递消息，不阻塞（F-04）。

**非范围**

- 引擎自动切换（W-003）。
- 候选词/联想。

**触达文件**

- `crates/wrone-ime/**`
- `crates/wrone-ime/Cargo.toml`（新增 `zbus`、`tokio`、`serde_json`）
- `packaging/wrone-ibus.component.xml`（仅 `exec` 对齐）

**验收断言**

1. `cargo test -p wrone-ime` 覆盖：按键映射、preedit 状态机、final 提交后清空、IPC 错误提示。
2. 引擎进程可通过 `gdbus introspect` 看到 `org.freedesktop.IBus.Engine` 方法。
3. 在 GNOME 文本编辑器（gedit/Text Editor）中激活 `wrone`，用测试 IPC 注入 `PartialText("你好")` 后能看到 preedit；`FinalText("你好，世界。")` 后文本进入输入框。
4. 回调中无 `block_on`、无文件 I/O、无模型加载。
5. `cargo clippy -p wrone-ime --all-targets -- -D warnings` 通过。
6. 证据包含真实 GNOME 提交截图或文本记录；无显示环境时明确 `NOT_RUN`。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-ime
RUSTUP_TOOLCHAIN=stable cargo clippy -p wrone-ime --all-targets -- -D warnings
RUSTUP_TOOLCHAIN=stable cargo build -p wrone-ime --bin wrone-ibus
bash framework/evidence/W-005/verify.sh
bash framework/evidence/W-005/live-switch.sh   # 真实 GNOME/IBus 会话，自动恢复原输入法
NOT_RUN: 真实应用焦点内文字落盘需要物理按键/输入注入；见 framework/evidence/W-005/README.md
```

**证据**

- `framework/evidence/W-005/`：单测日志、introspect 输出、GNOME 提交记录。

---

## W-006 采集、VAD、设备与最长时长

- owner：VOICE
- 状态：DONE
- 依赖：W-001
- 分支：`feat/w-006-voice`

**范围**

- `PwRecordSource` 增强：设备选择、启动失败诊断、子进程回收。
- 能量 VAD：起始/结束端点、静音裁剪、`endpoint_silence_ms` 可配。
- 最长录音 `max_recording_seconds` 强制停止并返回错误/事件。
- 环形缓冲或增量收集，避免整段音频在锁内拷贝。
- `wrone-cli record --wav out.wav --seconds N`。
- 采集线程与回调无锁（F-04）。

**非范围**

- 真实 ASR。
- 音频设备枚举 UI（W-016）。

**触达文件**

- `crates/wrone-audio/**`
- `crates/wrone-cli/src/main.rs`（仅 `record` 子命令）

**验收断言**

1. VAD 对静音/语音夹具给出正确 start/end；无语音时超时返回明确错误。
2. `max_recording_seconds` 到点后停止 `pw-record` 子进程，无孤儿进程。
3. `record` 产出 16 kHz 单声道 16-bit WAV，时长误差 <50ms。
4. 设备不存在时错误包含设备名与 `pw-record` 退出码。
5. 单测不依赖真实麦克风；真实采集证据明确标注环境。
6. `cargo test -p wrone-audio` 全绿。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-audio
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- record --wav /tmp/wrone-test.wav --seconds 2
```

**证据**

- `framework/evidence/W-006/`：VAD 单测、WAV 时长、子进程回收验证。

---

## W-007 流式 zipformer ASR

- owner：VOICE
- 状态：DONE
- 依赖：W-006
- 分支：`feat/w-006-voice`

**范围**

- 启用 `sherpa` feature 时实现 `SherpaStreamingAsr`：加载 zipformer transducer（encoder/decoder/joiner/tokens）。
- `AsrSession::accept` 每块返回变化后的 partial；`finish` 返回流式 final。
- 16 kHz、单声道、f32 输入校验；模型缺失显式 `ModelMissing`。
- 端点检测：可复用 `endpoint_silence_ms`。
- 模型路径来自 `asr.model_dir` 或环境 `WRONE_ASR_MODEL_DIR`。
- 现有模型：`/home/user/AndroidStudioProjects/naoacrtoc/models/` 下的 zipformer（导入引用，不复制）。

**非范围**

- SenseVoice 二次识别（W-008）。
- 模型下载（W-016）。

**触达文件**

- `crates/wrone-asr/**`

**验收断言**

1. 默认 feature 构建不链接 sherpa；`--features sherpa` 可编译。
2. 缺失模型返回 `ModelMissing`，不 panic。
3. 使用固定 WAV 夹具（16 kHz 单声道）产生非空 partial 与 final。
4. 真实模型测试通过环境变量启用；证据记录 encoder/decoder/joiner 路径与 SHA-256 前 12 位。
5. `cargo test -p wrone-asr` 与 `cargo test -p wrone-asr --features sherpa` 结果分别记录。
6. 记录 RTF 与峰值 RSS（可与 W-009 共用）。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-asr
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-asr --features sherpa
WRONE_ASR_MODEL_DIR=... RUSTUP_TOOLCHAIN=stable cargo test -p wrone-asr --features sherpa -- --nocapture
```

**证据**

- `framework/evidence/W-007/`：feature 构建、真实模型识别文本、RTF/RSS。

---

## W-008 SenseVoice 二次识别与回退

- owner：VOICE
- 状态：DONE
- 依赖：W-007
- 分支：`feat/w-006-voice`

**范围**

- `SenseVoiceFinalizer`（原卡名 `SherpaOfflineAsr`）：SenseVoice small int8 离线识别，
  整段 PCM → final，实现 `AsrFinalizer` 契约。
- 两遍编排（原卡名 `TwoPassAsr`）由 `wrone-core` 的 `Pipeline` 承担（W-014），
  `wrone-asr` 只提供 finalizer，避免模块间直连。
- 二次识别在独立线程；预算 800ms（balanced）/1200ms（high）；可取消。
- 失败/超时返回 `FinalPassOutcome { transcript, used_second_pass, reason }`，不阻断提交（F-12）。
- `asr.quality = fast|balanced|high` 配置解析。
- partial 不得等待二次识别。

**非范围**

- core 状态机（W-014）。
- Whisper max 档（后续卡）。

**触达文件**

- `crates/wrone-asr/**`
- `crates/wrone-foundation/src/config.rs`（仅新增 `asr.quality`）

**验收断言**

1. fake 流式引擎 + fake finalizer：二次识别成功时 final 被替换。
2. finalizer 返回错误时沿用流式 final，`reason` 非空。
3. finalizer 超时（sleep > 预算）时沿用流式 final，耗时不超过预算 +100ms。
4. `fast` 档不调用 finalizer。
5. 在 finalizer 运行时，`accept` 仍能返回 partial（用通道/并发测试证明）。
6. 真实 SenseVoice 模型证据：固定 WAV 的流式 vs 二次识别文本对比。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-asr
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-asr --features sherpa two_pass
```

**证据**

- `framework/evidence/W-008/`：成功/失败/超时三组测试、并发证明、真实模型对比。

---

## W-009 ASR 质量证据（CER/RTF）

- owner：VOICE
- 状态：BLOCKED
- 阻塞原因：缺少 20 条真人中英混合录音与参考文本
- 依赖：W-008
- 分支：`feat/w-009-asr-evidence`

**范围**

- `wrone-cli bench asr --manifest fixtures/asr/manifest.toml`：批量 WAV → CER（中文按字、英文按词）、RTF、RSS。
- 语料清单格式：`wav`、`reference`、`language`、`tags`。
- 报告输出 JSON + Markdown。
- 至少 10 条中文、5 条英文、5 条混合。

**非范围**

- 模型训练/微调。

**验收断言**

1. 清单缺失/路径越界时报错。
2. CER 计算有单测（插入/删除/替换）。
3. 报告包含流式 final 与二次识别两列，以及 RTF/RSS。
4. 20 条语料齐备后，二次识别 CER 不劣于流式；RTF 记录在案。
5. 未达成时状态保持 BLOCKED，不得写 PASS（F-10）。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-cli bench
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- bench asr --manifest fixtures/asr/manifest.toml
```

**证据**

- `framework/evidence/W-009/`：语料清单、报告、缺口说明。

---

## W-010 llama-server 生命周期

- owner：LLM
- 状态：DONE
- 依赖：W-001
- 分支：`feat/w-010-llm`

**范围**

- `LlamaServer::start`：`Command` 数组启动；`--host 127.0.0.1 --port 0`；随机 API key；`--model`、`--mmproj`、`--n-gpu-layers`。
- 从 stderr/stdout 解析实际端口；500ms 轮询 `/health`，总超时 10s。
- `Drop`/`shutdown` 回收子进程；daemon 退出时无孤儿。
- 端口、key 不落盘；日志只记录端口与 PID。
- 崩溃检测：`try_wait`，状态查询。
- 支持配置 `llm.extra_args`（逐项校验，禁止 `..`/控制字符）。

**非范围**

- 润色请求（W-011）。
- 模型下载。

**触达文件**

- `crates/wrone-llm/**`
- `crates/wrone-foundation/src/config.rs`（仅必要字段）

**验收断言**

1. 用 fake llama-server 脚本测试：随机端口、Bearer key、health 成功、shutdown 后进程消失。
2. 绑定地址非回环时启动前拒绝（F-07）。
3. 启动失败（二进制不存在/模型缺失/health 超时）返回可操作错误。
4. 日志中不出现 API key。
5. `cargo test -p wrone-llm --features llama` 全绿。
6. 真实 `llama-server` + `/home/user/AndroidStudioProjects/naoacrtoc/models/` Qwen3-0.6B 证据：PID、端口、health JSON。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-llm
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-llm --features llama
```

**证据**

- `framework/evidence/W-010/`：fake/真实启动日志、health、shutdown、key 脱敏检查。

---

## W-011 润色客户端、超时与校验

- owner：LLM
- 状态：DONE
- 依赖：W-010
- 分支：`feat/w-010-llm`

**范围**

- `LlamaRewriter`：`POST /v1/chat/completions`，Bearer key，system prompt 固定。
- 超时沿用 `llm.timeout_ms`（默认 1500ms；ADR-010）；取消请求。
- 请求固定 `chat_template_kwargs.enable_thinking=false`，兼容 Qwen3 等混合推理模板；
  解析 `choices[0].message.content`，空/仅 reasoning/异常返回明确错误。
- 复用 `sanitize_output`；语言翻转、长度爆炸、助手口吻、内容字符非子序列
  （改词/翻译/扩写）一律回退。
- 连接失败/非 2xx/JSON 错误分类。
- `temperature=0`、`max_tokens`；服务就绪后 warmup（30s 预算，不计入 p95）。

**非范围**

- 语音命令解析（core）。
- 多轮对话。

**触达文件**

- `crates/wrone-llm/**`

**验收断言**

1. 本地假 HTTP 服务验证路径、Authorization、JSON body、超时。
2. 超时在 `timeout_ms +100ms` 内返回；不泄漏请求体到日志。
3. 非 2xx、坏 JSON、空 content 分别返回明确错误。
4. `sanitize_output` 的现有测试保持全绿，并新增“英文回答中文输入”回退。
5. 真实 llama-server 证据：固定 5 条中英输入，记录 p50/p95 与输出；质量档
   Gemma 4 E2B p95 <900ms，超时 1500ms。
6. `cargo test -p wrone-llm --features llama` 全绿。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-llm
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-llm --features llama
```

**证据**

- `framework/evidence/W-011/`：假服务测试、真实 p50/p95、回退样例。

---

## W-012 Kokoro 低延迟 TTS

- owner：TTS
- 状态：DONE
- 依赖：W-001
- 分支：`feat/w-012-tts`
- 证据：`framework/evidence/W-012/`（首包 404–661 ms，峰值 RSS 573 MB，缓存命中/voice/speed miss，WAV 24 kHz）
- 决策：`framework/docs/adr/ADR-011-sherpa-tts-abi-vendor.md`（TTS ABI vendoring）

**范围**

- 启用 `sherpa` feature 时实现 `SherpaKokoroTts::synthesize`（sherpa-onnx offline TTS）。
- 模型路径：`tts.model_dir` 或 `WRONE_TTS_MODEL_DIR`；文件缺失显式失败。
- 句级切分：中英标点，逐句合成，首包优先。
- 缓存接入 `TtsCache`（voice/speed 参与 key）。
- 播放队列与 `stop`：停止 <200ms；听写开始时自动停止（与 core 协作）。
- 默认 24 kHz 单声道 f32。

**非范围**

- Qwen3-TTS（W-013）。
- 声音克隆。

**触达文件**

- `crates/wrone-tts/**`
- `crates/wrone-cli/src/main.rs`（仅 `speak` 子命令）

**验收断言**

1. 缺失模型返回 `ModelMissing`，不回落系统 TTS（F-02）。
2. 固定中文/英文文本产生非空音频，采样率 24 kHz。
3. 句子切分单测：中英混排、无标点、超长句。
4. 缓存命中不重复合成；voice/speed 改变导致 miss。
5. 真实 Kokoro 证据：首包 <800ms、峰值 RSS、WAV 可播放。
6. `cargo test -p wrone-tts` 与 `--features sherpa` 分别记录。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-tts
SHERPA_ONNX_LIB_DIR="$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib" \
  RUSTUP_TOOLCHAIN=stable cargo test -p wrone-tts --features sherpa
SHERPA_ONNX_LIB_DIR="$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib" \
  RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli --features sherpa -- \
  speak --model-dir "$WRONE_TTS_MODEL_DIR" "你好，世界。"
```

**证据**

- `framework/evidence/W-012/`：首包计时、RSS、缓存命中、WAV 信息。

---

## W-013 Qwen3-TTS HQ 档

- owner：TTS
- 状态：DONE
- 依赖：W-012
- 分支：main（`feat/w-012-tts` worktree 仍占用旧基线）
- 证据：`framework/evidence/W-013/`（策略矩阵、预检、8.4–10.4 s 真实合成、6.69 GB 峰值 RSS、缓存命中 17 MB）
- 决策：`framework/docs/adr/ADR-012-hq-tts-llama-tts-subprocess.md`
- 结论：功能 DONE；HQ 首包 <2 s 为 **NOT_RUN**（one-shot llama-tts 实测 8.4–10.4 s，WAV 仅在整句解码后写出）

**范围**

- `LlamaTtsEngine`：调用 `/home/user/llama.cpp/App/llama-tts` 子进程，参数数组，输出 WAV。
- `tts.quality = fast|balanced|high|auto` 策略层。
- 预检：模型存在、二进制可执行、可用内存阈值、端口可绑定。
- `auto`：预检通过用 HQ，否则 balanced；降档写日志 + `CoreEvent::Error`/通知。
- `high`：预检失败显式错误，不降档。
- HQ 缓存独立命名空间。

**非范围**

- 声音克隆。
- 模型下载。

**触达文件**

- `crates/wrone-tts/**`
- `crates/wrone-foundation/src/config.rs`（仅 `tts.quality`）

**验收断言**

1. 策略表单测：四种档位 × 预检通过/失败，行为符合 ADR-004。
2. `high` 缺模型返回错误，且不调用 Kokoro。
3. `auto` 降档产生可见事件/日志，包含原因。
4. llama-tts 子进程超时可终止，无孤儿。
5. 真实 Qwen3-TTS 证据（若显存/内存允许）：首包 <2s、峰值 RSS、WAV 可播放；不允许则明确 `NOT_RUN`。
6. 日志不包含待朗读全文（F-03）。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-tts quality
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- speak --quality high "测试"
```

**证据**

- `framework/evidence/W-013/`：策略矩阵、预检输出、真实/NOT_RUN 说明。

---

## W-014 core 两遍流水线与取消

- owner：ARCH
- 状态：DONE
- 依赖：W-007/W-008 trait、W-011 trait、W-012 trait
- 分支：`feat/w-014-two-pass-core`

**范围**

- `DictationSession`：开始 → 采集线程 → 流式 partial → 停止 → 二次识别 → 润色 → 提交。
- 单飞：忙时再次触发返回 `Busy`，不叠加会话。
- 取消：任意阶段 `Cancel` 释放采集/推理资源，回到 Idle。
- 二次识别超时/失败回退（F-12）。
- LLM 超时/失败回退（F-06）。
- TTS 与听写互斥：开始听写停止播放；朗读时开始听写先停朗读。
- 事件：StateChanged/PartialText/FinalText/PlaybackStateChanged/Error。
- 历史：默认只在内存保留最近 N 条，不写全文日志（F-03）。

**非范围**

- 真实模型实现；daemon 装配。

**触达文件**

- `crates/wrone-core/**`
- `crates/wrone-foundation/src/contracts.rs`（仅必要新增）

**验收断言**

1. 用 mock 流式/二次/润色/TTS 覆盖 happy path，最终文本 = 二次识别 + 润色。
2. 二次识别失败/超时回退流式 final。
3. LLM 失败/超时回退原文。
4. `Cancel` 在 listening/finalizing/rewriting 都回到 Idle，且不会提交文本。
5. 并发触发只有一个会话；第二个返回 `Busy`。
6. 状态机无非法跳转；所有路径最终回 Idle 或 Error→Idle。
7. `cargo test -p wrone-core` 全绿。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- selftest
```

**证据**

- `framework/evidence/W-014/`：路径矩阵、取消/并发测试、事件顺序。

---

## W-015 daemon 装配与自启动

- owner：ARCH
- 状态：DONE
- 依赖：W-002、W-003、W-010、W-012、W-014
- 分支：`feat/w-015-daemon-wiring`

**范围**

- 把 audio/asr/llm/tts/pipeline/portal 装配进 `wrone-daemon`。
- 启动顺序：路径/配置 → 模型校验 → LLM 预热（后台）→ IPC → portal。
- 优雅关闭：停止采集、TTS、llama-server，删除 socket。
- systemd user unit `packaging/wrone-daemon.service`（`Restart=on-failure`）。
- 崩溃恢复：重启后回到 Idle，不复用半截会话。
- `wrone-cli daemon` 默认后台/`--foreground`。

**非范围**

- 模型下载 UI。
- `.deb`（W-018）。

**触达文件**

- `crates/wrone-core/src/daemon.rs`、`crates/wrone-core/src/runtime.rs`
- `crates/wrone-cli/src/main.rs`
- `packaging/wrone-daemon.service`

**验收断言**

1. `systemd-analyze verify` 通过（若可用）。
2. daemon 启动后 socket 可用，`wrone status` 返回 Idle。
3. SIGTERM 后 2s 内退出，无 `pw-record`/`llama-server` 孤儿。
4. 模型缺失时启动失败并给出明确错误，不进入半可用状态（F-02）。
5. 端到端：portal 触发 → 引擎切换 → 5s WAV → final → LLM → commit 事件。
6. 重启 daemon 后无残留 socket/pid 文件。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core -p wrone-cli
bash scripts/verify-card.sh W-015
systemctl --user status wrone-daemon
```

**证据**

- `framework/evidence/W-015/`：启动/关闭日志、孤儿检查、端到端事件序列。
  最新卡片日志 `verify-20261104-140415.log`（PASS=1 FAIL=0），全量门禁
  `framework/evidence/_gates/verify-all-20261104-140514.log`（PASS=12）。
  物理 portal 按键回放记为 NOT_RUN（无 xdotool/ydotool），其余断言均 PASS。
- 2026-11-06 注：ADR-013 移除了 portal 启动项，改由输入框 `FocusIn` 触发；
  本卡历史实现与证据保留，当前行为以 W-034/W-036 为准。

---

## W-016 设置与模型管理（CLI 优先，GUI 预留）

- owner：UI
- 状态：DONE（CLI/模型管理 PASS；GTK 设置窗口由 W-022 交付）
- 依赖：W-002
- 分支：`feat/w-016-settings-cli`（原计划分支名 `feat/w-016-ui` 被现有 worktree 占用）

**范围**

- `wrone config get/set/list`：点号路径、类型校验、原子写。
- `wrone models list/import/verify`：读取清单、导入现有模型目录（引用/链接，不复制大文件）、SHA-256 校验。
- 设置模型：音频设备、ASR/TTS 档位、热键、隐私开关。
- GTK4/Adw 设置页放 feature `gui`；默认构建不依赖开发头文件。
- 模型缺失/校验失败给出可操作提示。

**非范围**

- 托盘（W-017）。
- `.deb`（W-018）。
- 模型下载器（后续卡）。

**触达文件**

- `crates/wrone-ui/**`
- `crates/wrone-cli/src/main.rs`（config/models 子命令接线）
- `crates/wrone-cli/src/config_cmd.rs`、`models_cmd.rs`
- `crates/wrone-foundation/src/config.rs`（仅必要字段）

**验收断言**

1. `config set llm.timeout_ms 900` 持久化并可读回；非法值拒绝且不写文件。
2. 原子写：模拟中断不产生半个 TOML。
3. `models import` 对目录创建引用并校验 SHA-256；不复制 `.onnx`/`.gguf`。
4. `models list` 显示 profile、许可证、文件大小、校验状态。
5. 默认构建不链接 GTK；`--features gui` 在缺少头文件时给出清晰构建错误。
6. `cargo test -p wrone-ui -p wrone-cli` 全绿。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-ui -p wrone-cli
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- config set llm.timeout_ms 900
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- models list
```

**证据**

- `framework/evidence/W-016/`：配置读写、原子写测试、模型导入校验。
  最新卡片日志 `verify-20261104-145939.log`（PASS=1 FAIL=0 NOT_RUN=1），
  全量门禁 `framework/evidence/_gates/verify-all-20261104-145952.log`（PASS=12）。
  `config`/`models` 与真实 ASR 符号链接导入均 PASS；GTK 窗口因本机缺少
  `pkg-config`/`libgtk-4-dev`/`libadwaita-1-dev` 记 NOT_RUN，`gui` feature
  的缺失头文件构建错误已被脚本断言。

---

## W-017 托盘状态指示

- owner：UI
- 状态：DONE（截图 NOT_RUN，注册与状态变化已用 DBus 实测）
- 依赖：W-002
- 分支：`feat/w-017-tray`

**范围**

- 纯 Rust `zbus` 实现 StatusNotifierItem + DBusMenu，注册到 `org.kde.StatusNotifierWatcher`。
- 状态映射：Idle/Listening/Finalizing/Rewriting/Committing/Speaking/Error → 图标/提示文本。
- 菜单：开始/停止听写、朗读选区、停止朗读、设置、退出。
  （W-036 已删除开始/停止听写；保留朗读选区、停止朗读、设置、退出，
  焦点触发是唯一听写入口。）
- 订阅 daemon 事件更新状态；断线重连。
- 无 GTK 依赖。

**非范围**

- GNOME Shell 扩展。
- 悬浮波形。

**触达文件**

- `crates/wrone-ui/src/tray/status.rs`、`menu.rs`、`sni.rs`、`ipc.rs`、`service.rs`
- `crates/wrone-ui/src/bin/wrone-tray.rs`
- `crates/wrone-ui/tests/tray_dbus.rs`
- `crates/wrone-ui/Cargo.toml`、`Cargo.lock`

**验收断言**

1. 无 `org.kde.StatusNotifierWatcher` 时优雅降级（日志提示，不崩溃）。
2. 状态映射单测覆盖 7 个状态。
3. 菜单项触发正确 IPC 请求。
4. 在 Ubuntu AppIndicator 扩展下托盘中可见，状态随 daemon 事件变化。
5. `cargo test -p wrone-ui` 全绿。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-ui
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-ui --bin wrone-tray
bash scripts/verify-card.sh W-017
```

**证据**

- `framework/evidence/W-017/`：单测、私有总线集成测试、真实 session bus 注册、
  菜单点击与状态变化、断线重连、截图 `NOT_RUN` 说明。
  最新卡片日志 `verify-20261104-153206.log`（PASS=1 FAIL=0 NOT_RUN=1），
  全量门禁 `framework/evidence/_gates/verify-all-20261104-153214.log`（PASS=12）。
  截图因 GNOME Shell 50 返回 `AccessDenied: Screenshot is not allowed` 记 NOT_RUN；
  其余断言均 PASS。

---

## W-018 打包与无 sudo 安装

- owner：UI
- 状态：DONE
- 依赖：W-004、W-015、W-016
- 分支：`feat/w-018-packaging`

**范围**

- `scripts/package-deb.sh`：构建 `wrone_<version>_amd64.deb`，包含 `wrone`/`wrone-daemon`/`wrone-ibus`/`wrone-tray`、component XML、systemd user unit、默认配置、许可证。
- `wrone-daemon` 是 `wrone daemon --foreground` 的兼容启动器，兼容旧 unit 与脚本。
- 正式包默认构建真实引擎（`sherpa,llama`），随包携带 sherpa-onnx 运行库到 `/usr/lib/wrone`，二进制使用 `$ORIGIN/../lib/wrone`；`--mock` 仅供结构门禁并生成 `+mock` 版本。
- `scripts/install-user.sh` / `uninstall-user.sh`：无 sudo 安装到 `~/.local`，启用 `wrone-daemon.service` 与 `wrone-tray.service`，用 manifest 精确卸载。
- 依赖声明：`pipewire-bin`、`ibus`；不依赖 GTK 开发包。
- 模型不入包；安装后 `wrone models import` 指引；配置文件与模型在升级/卸载时保留。
- `dpkg-deb --contents` 与 `--info` 自检。

**非范围**

- PPA/签名。
- 系统级 `/usr` 安装。

**触达文件**

- `scripts/package-deb.sh`、`scripts/install-user.sh`、`scripts/uninstall-user.sh`
- `packaging/**`（component、unit、默认配置、`wrone-daemon` 启动器、copyright）
- `LICENSE-MIT`、`LICENSE-APACHE`
- `framework/evidence/W-018/**`

**验收断言**

1. `dpkg-deb --info` 显示包名/版本/依赖正确。
2. `dpkg-deb --contents` 包含全部二进制、XML、service、许可证。
3. 用户级安装脚本在临时 HOME 中可重复执行（幂等）。
4. 卸载脚本删除本包文件，不删除用户配置与模型。
5. 安装后 `wrone doctor` 可运行；`systemctl --user` unit 存在。
6. 包内无 `.onnx`/`.gguf`/大体积 WAV。

**验证命令**

```bash
bash scripts/package-deb.sh
dpkg-deb --info dist/wrone_*.deb
dpkg-deb --contents dist/wrone_*.deb
bash -n scripts/install-user.sh scripts/uninstall-user.sh
bash scripts/verify-card.sh W-018
```

**证据**

- `framework/evidence/W-018/`：包信息、内容清单、真实引擎链接、临时 HOME 安装/幂等/卸载记录。
- 最新卡片日志与全量门禁日志在 `framework/evidence/W-018/README.md` 登记。

---

## W-019 门禁与性能基线

- owner：QA
- 状态：DONE
- 依赖：W-001
- 分支：`feat/w-019-qa`

**范围**

- `scripts/verify-all.sh`：G0/G1/G2 + 证据目录完整性。
- `scripts/verify-card.sh W-xxx`：读取卡片验证命令，运行并写 `framework/evidence/<id>/verify.log`。
- `wrone-cli bench`：ASR RTF、LLM p50/p95、TTS 首包、停止延迟、RSS/VRAM 采样。
- CI：`.github/workflows/ci.yml` 跑 fmt/clippy/test（默认 feature）。
- 性能预算表与失败阈值。

**非范围**

- 真实模型质量判定（W-009）。
- 安全审计（W-020）。

**触达文件**

- `scripts/verify-all.sh`、`scripts/verify-card.sh`
- `crates/wrone-cli/src/main.rs`（仅 bench 子命令）
- `crates/wrone-foundation/src/config.rs`、`crates/wrone-llm/src/server.rs`
  （W-019 发现 `llama-server` 未限制上下文导致显存超预算，新增 `llm.ctx_size`）
- `packaging/config.toml.example`
- `framework/docs/PROJECT-000/04-performance-budgets.md`
- `.github/workflows/ci.yml`
- `framework/evidence/W-019/**`

**验收断言**

1. `verify-all.sh` 在干净 worktree 可重复运行，失败返回非 0。
2. `verify-card.sh W-001` 生成日志并包含每条命令退出码。
3. `NOT_RUN` 在汇总中单独计数，不能显示为 PASS。
4. CI 配置语法有效（`python3 -c yaml.safe_load` 或 actionlint 若可用）。
5. bench 输出 JSON 可被 `jq` 解析，包含预算与实际值。
6. 证据记录一次完整运行的耗时。

**验证命令**

```bash
bash scripts/verify-all.sh
bash scripts/verify-card.sh W-001
python3 -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml'))"
```

**证据**

- `framework/evidence/W-019/`：门禁日志、bench JSON、CI 语法检查。

---

## W-020 隐私与安全审计

- owner：QA
- 状态：DONE
- 依赖：W-002、W-010、W-014
- 分支：`feat/w-020-qa`

**范围**

- 审计 F-02/F-03/F-06/F-07：
  - 日志不含音频、转写全文、prompt、API key。
  - socket 目录 0700、socket 0600。
  - llama-server 仅回环、随机端口、API key、无 shell 拼接。
  - 子进程参数数组化，无 `sh -c`。
  - LLM 输出校验与原文回退。
- `scripts/audit-security.sh`：静态扫描 + 运行时权限检查。
- 威胁模型与残余风险清单。

**非范围**

- 渗透测试、第三方依赖 CVE 全量扫描（可另开卡）。

**触达文件**

- `scripts/audit-security.sh`
- `framework/docs/PROJECT-000/03-security.md`
- `framework/evidence/W-020/**`
- `crates/wrone-foundation/src/{logging,config}.rs`
- `crates/wrone-core/src/{runtime,daemon}.rs`
- `crates/wrone-llm/src/{server,rewriter}.rs`
- `crates/wrone-tts/src/{cache,llama}.rs`
- `packaging/config.toml.example`

**验收断言**

1. 扫描 `sh -c`、`Command::new("sh")`、`Command::new("bash")` 无生产命中（测试脚本除外，需白名单）。
2. 运行时创建 socket 后 `stat` 权限符合 F-03。
3. 以 `WRONE_LOG=debug` 跑一次听写，grep 日志无测试文本/密钥。
4. 配置非回环 host 被拒绝的测试存在且通过。
5. 报告列出残余风险与缓解措施。
6. 所有断言有命令与输出，`NOT_RUN` 单独标注。

**验证命令**

```bash
bash scripts/audit-security.sh
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-foundation -p wrone-core -p wrone-tts security
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-llm --features llama security
```

**证据**

- `framework/evidence/W-020/`：扫描结果、权限 stat、脱敏日志样例、风险清单。
- `audit-latest/static-scan.txt`、`security-tests.log`、`daemon.log`、`ipc-client.log`。
- `README.md`：验收断言与证据对照、残余风险摘要。

---

## W-021 发布候选打包与验收

- owner：QA
- 状态：DONE
- 依赖：W-018、W-019、W-020
- 分支：`feat/w-021-release`

**范围**

- 以 `0.2.0` 生成预览版发布候选：真实 `sherpa,llama` `.deb`（含
  `wrone-settings`）、校验和与 release manifest。
- `scripts/release-check.sh` 聚合全量门禁、W-018 打包/隔离安装/卸载、W-019
  真实性能基线、W-020 安全审计。
- 发布文档：`CHANGELOG.md`、`RELEASE-NOTES.md`、
  `framework/docs/PROJECT-000/05-release-readiness.md`。
- 明确区分“自动化门禁通过”和“GA 仍需人工桌面验收”，不得把
  `NOT_RUN` 写成 PASS。
- CI 增加 mock 包结构检查与发布脚本语法检查。

**非范围**

- 宣布 v1 GA；物理全局热键、真实应用内提交、托盘截图的人工验收。
- W-009 真人 CER、W-013 HQ 首包达标、W-022 真实桌面视觉验收。
- 依赖 CVE 全量扫描、渗透测试、包签名/PPA。

**触达文件**

- `scripts/release-check.sh`
- `framework/evidence/W-021/**`
- `CHANGELOG.md`、`RELEASE-NOTES.md`
- `framework/docs/PROJECT-000/05-release-readiness.md`
- `README.md`、`tasks/plan.md`、`framework/STATUS.yaml`
- `.github/workflows/ci.yml`

**验收断言**

1. 发布源码路径无未提交改动；`Cargo.toml` 版本与 `CHANGELOG.md`、
   `RELEASE-NOTES.md` 一致。
2. `scripts/verify-all.sh` 通过且 `NOT_RUN=0`。
3. W-018 真实 `.deb`、隔离安装、幂等重装、`doctor`、卸载通过。
4. W-019 默认档 7/7 预算通过，`bench-real.json` 无 `not_run`/`failed`。
5. W-020 审计 `PASS=20 FAIL=0 NOT_RUN=0`。
6. 包内为真实引擎、无模型/音频资产；RUNPATH 仅 `$ORIGIN/../lib/wrone`，
   不含构建机绝对路径；`SHA256SUMS` 校验通过并生成 manifest。
7. 发布说明明确标注 preview/非 GA，并列出 W-003/W-005/W-009/W-013/W-016/
   W-017/W-020/W-022 限制。
8. 所有断言有命令与输出；人工桌面项以 `GA_BLOCKER` 记录，不混入自动门禁。

**验证命令**

```bash
bash scripts/release-check.sh
```

**证据**

- `framework/evidence/W-021/verify-*.log`：完整门禁输出。
- `framework/evidence/W-021/SHA256SUMS-0.2.0.txt`、`release-manifest-0.2.0.txt`、
  `deb-info-0.2.0.txt`、`deb-files-0.2.0.txt`。
- `README.md`：断言对照、产物校验和、GA 阻塞项与复现命令。

---

## W-022 GTK4/Adwaita 设置窗口

- owner：UI
- 状态：DONE（自动构建与 Xvfb 映射 PASS；真实桌面视觉复核 NOT_RUN）
- 依赖：W-016、W-018
- 分支：`feat/w-022-gtk-settings`

**范围**

- `wrone-ui` 的 `gui` feature 接入真实 GTK4/libadwaita 依赖；默认 workspace
  构建仍不链接 GTK、不需要开发头文件。
- 新增 `wrone-settings` 二进制：音频设备/采样率/VAD、ASR 档位/语言/线程/
  端点静音、TTS 开关/档位/音色/语速/缓存、LLM 开关、四个热键、隐私开关，
  通过 `WroneConfig::validate` 与原子 `save` 写回 TOML。
- 未在界面暴露的字段（模型路径、API key、端口、extra_args 等）保存时原样保留。
- 配置损坏时显示错误窗口，不静默用默认值覆盖。
- 托盘 `Settings` 菜单启动同位目录的 `wrone-settings`；启动失败才回退通知。
- `.deb`/用户安装包含 `wrone-settings`，声明 `libgtk-4-1`、`libadwaita-1-0 (>= 1.4.0)`；
  GTK 开发包不进入运行时依赖。
- 提供 `scripts/build-gui.sh` 与 `scripts/gtk-dev.Dockerfile`，在无 sudo、
  无 GTK 开发头文件的主机上通过 Docker 构建。

**非范围**

- 运行时热切换 daemon 配置；保存后提示重启 daemon 生效。
- 热键捕获控件（当前为文本编辑，沿用配置字符串）。
- 音频设备枚举、模型下载页面。
- 真实桌面（GNOME Wayland）人工视觉验收与截图。

**触达文件**

- `crates/wrone-ui/Cargo.toml`、`build.rs`、`src/lib.rs`
- `crates/wrone-ui/src/settings/**`、`src/bin/wrone-settings.rs`
- `crates/wrone-ui/src/tray/service.rs`
- `scripts/build-gui.sh`、`scripts/gtk-dev.Dockerfile`
- `scripts/package-deb.sh`、`scripts/install-user.sh`、`scripts/uninstall-user.sh`
- `Cargo.lock`
- `framework/evidence/W-022/**`

**验收断言**

1. 默认 `cargo tree -p wrone-ui -e normal` 不含 `gtk4`/`libadwaita`；
   默认 workspace 构建通过。
2. `--features gui` 在 GTK4 4.22.4 / libadwaita 1.9.1 环境编译通过，
   `cargo clippy --features gui --all-targets -- -D warnings` 通过。
3. 设置草稿保留未暴露字段，解析失败与越界值返回配置错误；保存为 0600 原子写。
4. `wrone-settings --smoke-test` 在 Xvfb 下创建并映射窗口后退出 0；
   有效配置不被修改。
5. 损坏配置打开显式错误窗口，不覆盖原文件。
6. 发布二进制链接 `libgtk-4.so.1`/`libadwaita-1.so.0`，无绝对 RUNPATH。
7. 打包/安装/卸载脚本包含 `wrone-settings` 且运行时依赖不含 GTK 开发包。
8. 人工桌面视觉复核未执行时明确记 `NOT_RUN`，不写成 PASS。

**验证命令**

```bash
bash scripts/verify-card.sh W-022
```

**证据**

- `framework/evidence/W-022/verify-*.log`：默认构建、GUI 构建、clippy、
  Xvfb 有效/损坏配置 smoke、打包脚本检查。
- `framework/evidence/W-022/README.md`：断言对照与复现说明。

---

## W-023 真实 GNOME Wayland 输入框聚焦自动听写与 IBus 提交验收

- owner：QA（IME/ARCH 协助）
- 状态：DONE（2026-11-12；KVM GNOME Wayland 验收 PASS，证据见下）
- 依赖：W-005、W-021、W-034、W-036
- 分支：`test/w-023-wayland-e2e`

**范围**

- 在真实 Ubuntu 26.04 / GNOME Shell 50.1 Wayland 会话中，把 Wrone 选为
  当前 IBus 输入法，**不使用任何快捷键**。会话可以是 KVM 虚拟机，但必须
  有真实图形控制台、真实 GNOME Wayland 会话、stock `ibus-daemon`
  （`use-global-engine=true`）和真实 IBus 客户端；虚拟 PipeWire 声源可用于
  F-11 焦点/提交验收，物理麦克风只对 W-009 CER 必需。
- 聚焦 GNOME Text Editor 的可编辑输入框，验证自动开麦、托盘
  `Listening`、preedit、停顿后 final/commit 到同一焦点应用。
- 验证 Wrone 不再注册全局快捷键：`org.gnome.settings-daemon.global-shortcuts
  applications` 不含 Wrone，dconf 无 `dev.wrone.Wrone` 节点，不出现 portal
  授权对话框，`dev.wrone.Wrone.desktop` 不是运行依赖。
- 验证 F-11 替代条款：`ContentType` 为 `PASSWORD` / `PIN` / `TERMINAL` 或
  hints 含 `PRIVATE` / `HIDDEN_TEXT` 时不得自动开麦；使用会报告
  `ContentType` 的真实客户端（GTK 密码框、PIN 框、VTE 终端）逐项验证。
  客户端不上报 `ContentType` 时按普通输入框处理，记录为已知边界，不判失败。
- 验证焦点安全：听写/收尾期间 `FocusOut`、切换应用、切换 IBus 输入法、
  `Reset`/`Disable`，均取消且不提交。按 ADR-013 的“失败关闭 + 次数有界”
  条款记录实测：提交前 `CurrentInputContext` 校验、≥100 次快速焦点切换
  （其中 ≥60 次落在 `FinalText` 后 0–240 ms 的提交窗口）、20 次无切换
  对照、超时/无焦点负向控制；任一次跨应用插入即失败，零次也只能报告
  “N 次中未观察到”，不得写成绝对零残余。
- 验证键盘共存：Wrone 选中时普通 ASCII 输入不被吞；`Escape` 只在听写/预编辑
  活跃时取消，空闲时交还应用。
- 验证无声超时：聚焦普通输入框但不说话，约 3 s 后静默回 `Idle`，不弹错误
  通知，`pw-record` 子进程退出，托盘回到非 Listening。
- 更新 `scripts/verify-wayland-e2e.sh`：采集会话信息、`ibus engine`、
  `ContentType` 日志、daemon 状态、焦点切换、portal/dconf 断言；人工步骤
  以清单 + 录屏/截图补证。

**非范围**

- 修复本卡发现的 IME/core 缺陷；缺陷另开模块卡，不在此卡静默改代码。
- 设置窗口/托盘视觉（W-024）、systemd/升级（W-025）、CER（W-009）。
- 用 Xvfb、容器、AT-SPI 伪造或 IPC 直接调用代替真实 Wayland 焦点与提交。

**触达文件**

- `framework/evidence/W-023/**`
- `scripts/verify-wayland-e2e.sh`
- `framework/docs/PROJECT-000/05-release-readiness.md`（仅状态行）

**验收断言**

1. 环境断言：logind 会话 `Type=wayland` 且 `Active=yes`（SSH 的
   `XDG_SESSION_TYPE` 可能是 `tty`，不能据此判定）、GNOME Shell 50.x、
   IBus 1.5.34-rc2、安装的是包含 W-034/W-036 的新制品；否则 `NOT_RUN`。
2. 无全局快捷键：`applications` 数组不含 Wrone；dconf 无
   `/org/gnome/settings-daemon/global-shortcuts/dev.wrone.Wrone`；无
   `dev.wrone.Wrone.desktop` 运行依赖；daemon 日志无 GlobalShortcuts 会话。
3. 聚焦 Text Editor 输入框后，日志顺序为 `FocusIn` → `StartDictation` →
   `state=Listening`；未按任何键；无 `SetGlobalEngine` 调用。
4. 固定中英混合句产生可见 preedit，并提交到同一焦点应用；
   `IBUS_SERIALIZATION_CRITICALS=0`。
5. 密码/PIN/终端客户端报告排除型 `ContentType` 后无 `pw-record` 启动；
   离开后再次聚焦同一密码框（客户端不重发相同值）仍不得开麦；若
   `ContentType` 迟到，引擎取消且无提交。
6. 听写中 `FocusOut`/切换应用/切换输入法后无 `CommitText` 到新焦点；
   `Escape` 取消后同样无迟到提交。提交窗口压力矩阵按上文执行并逐次记录
   `expected_context` / `actual_context` / `commit_emitted` / `inserted_in`；
   对照组必须 20/20 提交到原应用。
7. 普通 ASCII 输入不被吞；无声聚焦 3 s 内静默结束且无错误通知；
   `FocusInId` 必须将合成 context 升级为真实路径，否则提交会失败关闭。
8. 证据包含：会话信息（`loginctl`/`gnome-shell --version`/`ibus version`/
   `gsettings get ... use-global-engine`）、`ibus engine` 前后值、
   `ContentType` 记录、daemon 与 `dbus-monitor` 日志、`pw-record` 进程检查、
   `stress.jsonl`、超时/无焦点控制日志、输入框前后截图/录屏、制品 SHA-256。
9. 无真实 Wayland 图形会话时本卡只能记 `NOT_RUN` + 原因；不得用
   Xvfb、无头容器、SSH-only 会话或 IPC 直接调用伪造结果。有图形控制台的
   KVM 虚拟机不算伪造，可使用虚拟音频；物理麦克风缺失不阻塞 F-11。

**验证命令**

```bash
bash scripts/verify-wayland-e2e.sh --checklist
bash framework/evidence/W-023/verify.sh
```

**证据**

- `framework/evidence/W-023/README.md`：场景、人工步骤、结果与 `NOT_RUN` 边界。
- `framework/evidence/W-023/logs/`：`ContentType`、IBus、`dbus-monitor`、
  `stress.jsonl`、daemon、`ibus engine` 前后值、`pw-record` 进程检查、
  dconf/portal 断言、超时/无焦点负向控制。
- `framework/evidence/W-023/media/`：聚焦启动、preedit、commit、焦点切换、
  密码/终端排除的截图/录屏。
- `framework/evidence/W-023/verify-*.log`：脚本输出与退出码。

**实现结果（2026-11-12）**

- 环境：KVM guest，Ubuntu 26.04.1，GNOME Shell 50.1 Wayland，logind
  session 70 `Type=wayland/Active=yes`，stock IBus 1.5.34-rc2
  `use-global-engine=true`，输入源仅 `wrone`；候选 `0.2.0-preview.2-w023d`
  SHA-256 `f041fa7c…2746`（分发件 preview.2 `cfeea47c…f0350` 未变）。
- 收集器 `verify-wayland-e2e.sh --checklist`：`PASS=20 FAIL=0`
  （`logs/verify-wayland-e2e.log`），矩阵阈值全部满足；`IBUS_SERIALIZATION_CRITICALS=0`。
- 对照 20/20 提交到 A（commit p50 721 ms / p95 750 ms）；压力矩阵
  140/140 次切换，`commit` 桶 80 次中 66 次落在 `FinalText` 后
  0–240 ms（阈值 ≥60）；`post` 桶 19/19 也提交到 A；`finalizing`/
  `listening` 共 40 次切换全部取消。跨应用插入 0 次（“140 次中未观察到”，
  不是绝对零），`FocusOut` 后迟到 A 插入 0 次，失败 0 次。
- 5 次 `CommitText` 在 `FocusOutId` 前 2.2–5.5 ms 发出并被客户端丢弃，
  未插入任何窗口；已作为次数有界残余外沿披露。
- 负向控制 20/20 PASS：10 次无焦点 0 提交；10 次 `CurrentInputContext`
  查询超时均有 FinalText、0 CommitText、0 插入（失败关闭）。
- 冒烟 8/8 PASS；密码/PIN/终端首次与重新聚焦均 `Idle`、0 插入；
  `pw-record` 只在 Listening 期间运行，静默后停止，密码框不启动。
- 输入法切换到 `xkb:us::eng` 取消且 0 插入，切回后恢复聚焦听写；
  GNOME Text Editor `FocusIn` → `Listening` 205 ms，`Ctrl+S` 保存
  63 字节并提交成功。
- SEC 限定范围复核见 `framework/evidence/W-023/sec-review.md`。

---

## W-024 真实 Wayland 设置窗口、托盘与可访问性验收

- owner：UI
- 状态：**DONE**（2026-11-16 物理 seat0/tty2 Wayland 会话在真实
  `1.0.0~rc1` 上完成截图、Orca/AT-SPI、仅键盘保存、托盘菜单与 200% 缩放；
  `verify-card.sh W-024` 为 `PASS=1 FAIL=0 NOT_RUN=0`）
- 依赖：W-017、W-022、W-036
- 分支：`test/w-024-ui-acceptance`

**范围**

- 在真实 GNOME Wayland 会话中打开安装后的 `wrone-settings`，检查 6 组设置
  （Audio / Recognition / TTS / Local polish / Privacy / Configuration）。
  Hotkeys 组已由 W-036 删除，不再属于验收范围。
- 交互闭环：修改至少 4 个字段（音频设备、端点静音、TTS 档位、隐私
  开关）→ 保存 → 关闭 → 重开，确认持久化；未暴露字段（模型路径、API key、
  端口、`extra_args`）原样保留；配置文件权限 0600。
- 错误路径：非法值显示可读错误，配置文件字节不变（保存前后 SHA-256 相同）。
- 托盘：图标在 GNOME 顶栏可见；菜单可朗读最近文本、停止朗读、打开设置、
  退出；**不提供手动开始/停止听写**（焦点触发是唯一入口）。7 个状态
  （Idle/Listening/Finalizing/Rewriting/Speaking/Error 等）与实际状态一致。
- 可访问性：仅键盘完成一次设置保存；控件有可读标签/角色（Orca 或
  accessibility inspector）；100% 与 200% 缩放、明/暗主题下无截断。
- 截图/录屏落盘；GNOME 拒绝截图时用手机拍照或录屏替代并注明。

**非范围**

- 运行时配置热更新（W-027）；新增设置字段；托盘重新设计。
- 修复核心/daemon 缺陷；此类问题另开卡。

**触达文件**

- `crates/wrone-ui/**`
- `framework/evidence/W-024/**`
- `scripts/verify-ui-desktop.sh`
- `framework/docs/PROJECT-000/05-release-readiness.md`（仅状态行）

**验收断言**

1. 设置窗口可从托盘和 `/usr/bin/wrone-settings` 打开；6 组全部渲染，
   560×760 布局在 100% 缩放下无截断。
2. 4 个字段保存后重开仍生效；未暴露字段值保持不变；文件权限为 0600。
3. 非法值被拒绝并显示错误；保存前后配置文件 SHA-256 相同。
4. 托盘图标可见；朗读最近文本、停止朗读、设置、退出全部可执行；
   托盘不提供手动开始/停止听写；状态变化与 daemon 事件一致。
5. 仅键盘可完成“修改一个字段并保存”；Orca/可访问性检查能读出关键控件。
6. 200% 缩放与暗色主题下无文本截断/控件重叠。
7. 证据包含明/暗/200% 截图、托盘截图、错误页截图、录屏与文件权限输出。
8. 真实 Wayland/Orca 不可用时明确记 `NOT_RUN`。

**验证命令**

```bash
bash scripts/verify-ui-desktop.sh --checklist
bash framework/evidence/W-024/verify.sh
```

**证据**

- `framework/evidence/W-024/README.md`：交互矩阵、可访问性结果、物理证据与
  边界说明。
- `framework/evidence/W-024/physical/`：2026-11-16 物理 RC 证据——明/暗/
  200% 截图、错误页、托盘菜单、键盘保存 toast、重开持久化，以及
  `keyboard-save.log`、`atspi-readout.log`、`orca-focus.log`、`scale.log`、
  `tray-dbusmenu.log`、配置哈希与 `SHA256SUMS`。
- `framework/evidence/W-024/logs/`：`--smoke-test`、配置哈希、权限、托盘/daemon 日志。
- `framework/evidence/W-024/harness/`：AT-SPI、托盘、错误路径、缩放与安装复现脚本；
  `harness/physical/` 为物理会话的显示模式、指针点击、AT-SPI/D-BusMenu 与
  Orca 摘录探针。

**实现结果（2026-11-10）**

- 制品：`dist/wrone_0.2.0-preview.2-w024-local_amd64.deb`，
  SHA-256 `664a2a26...`；VM 干净重装后 `wrone-settings` 来自该包，
  `doctor` 退出码 0（仅 IBus bus 告警），`config list` 无 hotkey 键。
  发布制品 `dist/wrone_0.2.0-preview.2_amd64.deb` 保持
  `f9b6ccc3...`，未被替换。
- 可访问性：确认 `Adw.SpinRow` 在 AT-SPI 缺失、`Adw.ComboRow` 选择接口
  不可用（RED，8 个控件缺失/不可用）；改为 `Adw.ActionRow` +
  `GtkSpinButton` / `GtkComboBoxText` 后 GREEN，6 个数字控件与两个质量
  下拉均可读写，保存后重开值一致，临时配置 0600。
- 保存/错误：10 个字段保存并重开一致；`llm.api_key`、`llm.port`、
  `llm.extra_args`、模型路径、`capture_command` 保持；只读目录保存显示
  `Cannot save: I/O error: Permission denied (os error 13)` 且 SHA-256 不变；
  非法 `sample_rate=100` 加载显示可读错误并可关闭。
- 托盘：SNI 在 GNOME Shell AT-SPI 中可见为 `menu: 'Wrone'`；
  Stop/Settings/Quit 可执行，无手动听写；7 个状态与图标/状态一致。
- W-037 已闭环：删除 `Read selection aloud`，替换为
  `Read latest transcript`；提交前拒绝并显示通知，提交后接受。W-024 断言 4
  改判 PASS，证据见 `framework/evidence/W-037/`。
- 视觉/录屏（2026-11-14）：用 `wrone_0.2.0-preview.2-w024-local3` 在 nested
  GNOME Shell 录制 light/dark（1920×1080）与 scale2/dark2（2880×1800）及错误页；
  200% 通过 `org.gnome.Mutter.DisplayConfig.ApplyMonitorsConfig` 真实生效
  （`display_before=scale=1` → `display_after=scale=2`），明/暗均无截断。
- 门禁（nested 证据）：`cargo test --workspace` 通过；`verify-all.sh`
  `PASS=14 FAIL=0 NOT_RUN=0`。

**物理验收（2026-11-16，RC `1.0.0~rc1`）**

- 会话：`wrone-vm` 的真实 `seat0`/`tty2` Wayland 会话
  （`Type=wayland`、`Class=user`、`Active=yes`）；安装
  `dist/wrone_1.0.0~rc1_amd64.deb`（SHA-256 `fcad84b3...`），
  `wrone --version` 输出 `wrone 1.0.0-rc.1`。
- 视觉：明色/暗色 1920×1080、真实 200%（native 3840×2160 + Mutter
  `DisplayConfig.ApplyMonitorsConfig` scale 2）、错误页、托盘菜单、键盘
  保存 toast、重开持久化共 7 张 PNG；无文本截断/控件重叠。200% 不是
  `GDK_SCALE`，`scale.log` 记录 1→2→1。
- 仅键盘保存：26 次 `Shift+Tab` 到麦克风字段，`Tab`/`Up` 修改
  `sample_rate=17000`、`max_recording_seconds=61`、`num_threads=3`、
  `endpoint_silence_ms=650`、`speed=1.05`、`history_limit=110`；`Space`
  不保存（哈希不变 `2ad683bd...`），`Enter` 保存（`be3a6868...`，mode
  600），toast 显示 `Applied now: ... Saved for the next ...`。
- 可访问性：Orca 50.3 / AT-SPI2 2.60.4 在 Wayland 下聚焦
  `Sample rate (Hz)`；`atspi-readout.log` 读全所有键控件与 `Save`。
  Orca 的可听控制语音未录音，按卡片允许的 accessibility inspector
  判定断言 5 为 PASS。
- 托盘：D-BusMenu 实际标签为 `Read latest transcript`、`Stop speaking`、
  `Settings`、`Quit tray`；物理点击用 Mutter RemoteDesktop
  `NotifyPointerButton`（BTN_LEFT，evdev 272）打开菜单；无手动开始/停止
  听写。
- 错误路径：`Cannot load configuration` +
  `configuration error: audio.sample_rate must be between 8000 and 48000`，
  可访问 `Close` 按钮；坏配置哈希保持 `4fb114ac...`。
- 门禁：`verify-card.sh W-024` 为 `PASS=1 FAIL=0 NOT_RUN=0`。
- 制品归档：guest `w024-physical-evidence.tar.gz` SHA-256
  `2092af4e...`；提交子集在 `framework/evidence/W-024/physical/`，
  `SHA256SUMS` 可复核。

---

## W-025 真实 user systemd、崩溃恢复与升级/回滚

- owner：UI（ARCH 协助）
- 状态：**DONE**（2026-11-16 物理 seat0/tty2 注销/登录、重启自启与系统
  journal 证据完成；真实 IBus 提交属 W-023，GA `1.0.0` 路径由 W-032 复跑；
  `verify-card.sh W-025` 为 `PASS=1 FAIL=0 NOT_RUN=2`）
- 依赖：W-018、W-021
- 分支：`test/w-025-session-lifecycle`（基于 W-024 `227439f`）；
  RC 制品分支 `release/w-025-rc1`

**范围**

- 在真实登录会话中执行 `systemctl --user enable --now wrone-daemon.service
  wrone-tray.service`，验证 `is-enabled`/`is-active`、进程属主、socket 权限。
- 注销/重新登录、重启后自动启动；不得出现重复 daemon/tray。
- 崩溃恢复：`kill -9` daemon，验证 `Restart=on-failure` 在 5 s 内拉起；
  下一次听写可正常提交。tray 同样验证。
- 升级/回滚：preview.2 → v1.0.0 RC `.deb` 覆盖安装，配置、模型、API key
  保留，版本正确；再降级回 preview.2；卸载后配置/模型保留。
- journald 日志脱敏：听写后 journal 中无转写全文、无 API key；错误信息
  包含可操作的恢复提示。

**非范围**

- 重写安装器；除非发现阻断性缺陷，改动仅限 unit/安装脚本必要部分。
- 真实 Wayland 热键/提交（W-023）、设置窗口视觉（W-024）。

**触达文件**

- `packaging/wrone-daemon.service`、`packaging/wrone-tray.service`
- `scripts/install-user.sh`、`scripts/uninstall-user.sh`
- `framework/evidence/W-025/**`
- `framework/docs/PROJECT-000/05-release-readiness.md`（仅状态行）

**验收断言**

1. 真实登录会话中 enable/start 成功；`systemctl --user is-enabled` 输出
   `enabled`，`is-active` 输出 `active`。
2. 注销/登录与重启后服务自动恢复；daemon/tray 各只有一个实例。
3. `kill -9` daemon 后 5 s 内恢复；恢复后 `wrone status` 正常、下一次
   焦点触发听写可提交（真实 IBus 提交由 W-023 验收）。
4. 升级/降级/卸载矩阵全部通过；配置与模型保留；socket 目录 0700、
   socket 0600。
5. journald 无转写全文/API key；F-03 脱敏保持。
6. 证据包含 `systemctl` 输出、journal 片段、升级前后版本、文件校验和、
   录屏或截图。

**验证命令**

```bash
bash framework/evidence/W-025/verify.sh
```

**证据**

- `framework/evidence/W-025/README.md`：会话、崩溃、升级/回滚矩阵与物理边界。
- `framework/evidence/W-025/logs/`：systemctl、journal、版本、权限、哈希。
- `framework/evidence/W-025/physical/`：2026-11-16 物理 seat0/tty2
  注销/GDM 登录、重启后开机自启、系统 journal 审计、开机桌面截图与
  `SHA256SUMS`。
- `framework/evidence/W-025/harness/`：systemd、journal、升级矩阵复现脚本；
  `systemd.sh --physical` 与 `journal-redaction.sh --physical` 为物理流程。

**实现结果（2026-11-15）**

- 会话/崩溃/journald 证据制品：
  `dist/wrone_0.2.0-preview.2-w025-local_amd64.deb`，
  SHA-256 `64e18eee...`；canonical 分发件
  `dist/wrone_0.2.0-preview.2_amd64.deb` 为 `cfeea47c...` 且未被替换。
- 服务：真实 user systemd 259 上 `enable --now` 成功，两个 unit 均
  `enabled`/`active`；uid 1000，运行目录 0700，socket/pid 0600；重复 start
  不产生第二实例；停止后 0.21 s 内退出。
- 崩溃恢复：`kill -9` daemon 后 2.08 s 拉起，`wrone status` 9.11 s 可用
  （模型加载，单独记录）；tray 3.10 s 恢复。
- 升级/回滚：从 `release/w-025-rc1` `736332b` 源码构建真实
  `dist/wrone_1.0.0~rc1_amd64.deb`（SHA-256 `fcad84b3...`，Cargo 源码版本
  `1.0.0-rc.1`，二进制作 `wrone --version` 输出 `wrone 1.0.0-rc.1`）。
  canonical preview.2 → RC → preview.2 → 卸载 → 重装全通过；配置字节、
  API key 哨兵、388 个模型文件保持。断言 4 的跨版本升级部分改判 PASS。
- journald：mock 听写后无 partial/final/rewritten 文本、无测试 API key；
  缺模型错误原先无恢复命令，已改为追加
  `wrone models list` / `wrone models import <profile> <source>`，先写失败
  测试后修复。
- 观察：`dpkg -r` 不删除用户创建的 enable 符号链接；`systemctl --user
  is-enabled` 在 unit 缺失时返回 `not-found`，重装后链接继续有效。
- 门禁：`verify-card.sh W-025` 结果见 `framework/evidence/W-025/verify-*.log`；
  `cargo test --workspace` 与 `verify-all.sh` 结果记入主机门禁日志。

**物理验收（2026-11-16，canonical preview.2）**

- 会话：真实 `seat0`/`tty2` Wayland 会话（`Id=11`）；运行
  `gnome-session-quit --logout --no-prompt` 注销到 GDM greeter，通过
  W-023 QMP 输入桥发送测试密码后 6 s 建立新会话（`Id=15`，仍为
  wayland）；新 daemon/tray PID 为 14319/14326，10 s 内自动启动，
  `graphical-session.target=active`，各只有一个实例，运行目录 0700、
  socket/pid 0600。
- `systemd.sh --physical`：`RESULT PASS=44 FAIL=0 NOT_RUN=1`，唯一
  `NOT_RUN` 是真实 IBus 焦点听写提交（W-023）。
- 崩溃恢复（物理复跑）：daemon 2.09 s 恢复，`wrone status` 5.39 s
  可用，tray 3.06 s 恢复。
- 重启自启：新 `boot_id 5b2cc2ec...`、`uptime: up 0 minutes`；
  `wrone-daemon`/`wrone-tray` 均 `enabled`/`active`，MainPID
  6791/6792；`state: Idle`；桌面截图
  `physical/boot-autostart-1280x800.png`。
- 系统 journal：`journal-redaction.sh --physical` 为
  `RESULT PASS=15 FAIL=0 NOT_RUN=0`；用户 journal 与系统 journal 中
  `你好`/`你好世界`/`你好，世界。`/`w025-journal-sentinel` 计数均为 0。
- 测试密码只从 `WRONE_VM_PASSWORD` 读取，日志统一脱敏为
  `sent ['<redacted-test-password>']`。
- 真实 RC 升级矩阵（2026-11-15）保持 PASS；GA `1.0.0` 升级路径尚未
  发布，需由 W-032 在 GA 制品上复跑。断言 1/2/4/5/6 全部 PASS，断言 3
  的进程/IPC 部分 PASS、真实 IBus 提交归 W-023。
- 证据归档：`framework/evidence/W-025/physical/`，含 `SHA256SUMS`。

---

## W-026 依赖 CVE、SBOM 与供应链门禁

- owner：QA
- 状态：DONE（总指挥复核通过；0 CVE、许可证/SBOM、F-07 与 VM 渗透全 PASS）
- 依赖：W-020、W-021
- 分支：`feat/w-026-supply-chain`

**范围**

- 在 `cargo audit` 与 `cargo deny` 中选择一个（开工时由 ARCH 定，不新增
  运行时依赖），接入离线 advisory DB 快照；记录数据库版本与 SHA-256。
- 许可证 allowlist：MIT / Apache-2.0 / BSD / ISC 等；拒绝 GPL 运行时依赖
  （Kokoro 为 Apache-2.0）。生成 Rust 依赖与打包 native 库
  （sherpa-onnx、onnxruntime、llama.cpp 相关）的 SBOM。
- `scripts/verify-supply-chain.sh`：发现 high/critical CVE、非 allowlist
  许可证、缺失校验和即失败；输出 JSON/Markdown 报告。
- 接入 `scripts/release-check.sh` 与 CI；数据库缺失时明确 `NOT_RUN`，不得
  静默跳过。
- 渗透测试清单：F-07 回环/API key、IPC 权限、模型导入路径穿越/符号链接、
  日志注入、超大输入 DoS、恶意 WAV/模型文件；逐项给出命令与结果。
- 已知风险/例外写入 ADR 或 `03-security.md`，不得口头豁免。

**非范围**

- 外部渗透测试公司/红队；制品签名（W-030）；模型训练供应链。
- 运行时新增网络服务。

**触达文件**

- `scripts/verify-supply-chain.sh`、`scripts/release-check.sh`
- `deny.toml` 或 `audit.toml`（二选一）
- `framework/evidence/W-026/**`
- `framework/docs/PROJECT-000/03-security.md`
- `.github/workflows/ci.yml`

**验收断言**

1. 干净构建：0 个 high/critical CVE；0 个非 allowlist 许可证；SBOM 覆盖
   所有 Rust 依赖和打包 native 库。
2. 固定 fixture 中注入一个已知 advisory，门禁必须失败；恢复后通过。
3. 离线模式使用固定数据库快照；数据库缺失时门禁 `NOT_RUN` 并阻止发布。
4. 渗透测试清单全部 PASS，或有 ADR 批准的例外；F-07 回环/API key 实测。
5. 发布门禁与 CI 均调用该脚本；报告与 SBOM 的 SHA-256 落盘。

**验证命令**

```bash
bash scripts/verify-supply-chain.sh
bash scripts/release-check.sh
```

**证据**

- `framework/evidence/W-026/README.md`：工具选择、数据库快照、例外。
- `framework/evidence/W-026/cve-report.json`、`sbom.cdx.json`、`licenses.txt`。
- `framework/evidence/W-026/pentest-checklist.md`：逐项命令与结果。

**结果（2026-11-10）**

- 工具：`cargo-audit 0.22.2`；RustSec 快照 1410 条，tarball SHA-256
  `7075116dc3d5ffe7d91c1cb3e999d9680c6a613253cf9c3d0c11f143df8f6a2b`。
- CVE：0 个漏洞；3 条 unmaintained 警告（`zbus_names`、`zvariant`、
  `zvariant_derive`），记录在 `03-security.md` R-09，不冒充 0 警告。
- 许可证：151 个包，0 拒绝；`option-ext 0.2.0` 的 `MPL-2.0` 为记录例外。
- SBOM：CycloneDX 1.5，154 个组件（151 Rust + sherpa-onnx + onnxruntime +
  外部 llama.cpp）。
- 门禁：fixture 注入 advisory 后 FAIL（1 finding）；移除后 PASS；
  数据库缺失时 `NOT_RUN`，`--require` 退出 2。
- F-07 真实 `llama-server`：127.0.0.1 随机端口；无 key 401、有 key 200；
  退出后端口关闭（9/9 PASS）。
- VM 渗透：23/23 PASS（IPC 0700/0600、1 MiB+ 超长行、`../escape`、
  哈希不符、symlink `--force`、日志注入、转写不落 journal）。
- 修复两个缺陷：IPC 无界行读取；manifest profile id 路径穿越。
- 打包：新增 `LICENSE-SHERPA-ONNX`、`LICENSE-ONNXRUNTIME` 与 Debian
  `copyright` 段落；Gemma 模型许可证修正为 `Gemma Terms of Use`。
- 本地包 `dist/wrone_0.2.0-preview.2-w026-local_amd64.deb` SHA-256
  `f7e5df328a6eaf1a4fc855dbf7f764d91cbf106467a0457ffbbbf324221b63d1`。
- 原 `preview.2` 保持 `f9b6ccc3…` 不变；它早于本卡，缺 native 许可证文本，
  不能作为 GA 制品（`03-security.md` R-10）。
- `framework/evidence/W-026/verify.sh` 49 项检查 PASS；外部红队、签名与
  v1.0.0 出包属于范围外，单独标注 `OUT_OF_SCOPE`。

---

## W-027 运行时配置热更新与设置保存闭环

- owner：ARCH（UI 协助）
- 状态：DONE
- 依赖：W-016、W-022
- 分支：`feat/w-027-live-config`

**范围**

- 定义 `SetConfig` 的字段矩阵：
  - **hot-apply**：`asr.endpoint_silence_ms`、`tts.quality`、`tts.voice`、
    `tts.speed`、`privacy.log_transcripts`、`privacy.retain_history`。
  - **restart-required**：模型路径、`audio.device`、`audio.sample_rate`、
    `llm.*`、端口/密钥等。
  - `hotkeys.*` 已由 ADR-013/W-036 从配置契约删除，不在热更新矩阵内。
- 事务化应用：validate → 应用 → 以 0600 原子写盘；任一步失败回滚内存状态，
  文件字节不变。听写/朗读进行中返回 `busy`，不得半生效。
- IPC 响应增加 `applied` / `restart_required` / `rejected` 语义；设置窗口
  如实显示，不把“需重启”写成“已生效”。
- 全局快捷键已移除；不再有 portal 注册/注销或“旧热键保留”语义。
- 涉及 `wrone-foundation` IPC 契约变更，先写 ADR 并由 ARCH/QA 双签。

**非范围**

- 新增设置字段；模型/音频设备动态枚举；GUI 下载页。
- 无需重启即可切换模型后端（明确记为 restart-required）。

**触达文件**

- `crates/wrone-foundation/src/ipc.rs`
- `crates/wrone-core/src/daemon.rs`、`crates/wrone-core/src/pipeline.rs`
- `crates/wrone-ui/src/settings/**`
- `framework/evidence/W-027/**`
- `framework/docs/adr/ADR-015-runtime-config-hot-apply.md`

**验收断言**

1. 字段矩阵有单测：hot-apply 立即生效；restart-required 返回明确响应且
   不部分应用。
2. 非法配置返回 `rejected`，旧配置继续生效，文件 SHA-256 不变。
3. 听写/朗读中 `SetConfig` 返回 `busy`；结束后可正常应用。
4. hot-apply 字段立即生效；restart-required 字段返回明确响应且不半生效；
   配置中不再出现 `hotkeys.*`。
5. 设置窗口提示与 daemon 响应一致；无“假成功”。
6. 集成测试覆盖保存 → 行为变化 → 重开设置窗口 → 值持久化。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core config
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-ui settings
bash framework/evidence/W-027/verify.sh
```

**证据**

- `framework/evidence/W-027/README.md`：字段矩阵与事务语义。
- `framework/evidence/W-027/logs/`：非法配置、busy、restart-required、成功应用。
- ADR 文件与双签记录。

**实现结果（2026-11-12）**

- 决策：`framework/docs/adr/ADR-015-runtime-config-hot-apply.md`（Accepted；
  ARCH 决策，QA acting 复核）；实现提交 `da60995`，非作者复核修复 `709e4c0`，
  R4 停止竞态 `affe49f`，朗读代际隔离 `bf4138f`。
- 字段矩阵：`crates/wrone-core/src/config_apply.rs` 的 `HOT_APPLY_FIELDS`
  仅含 6 个字段；其余字段默认 restart-required。`Pipeline::apply_config`
  按 validate → `try_lock` busy 检查 → TTS 预检/重建 → 0600 原子写盘 →
  内存提交执行；任一步失败都不改内存，写盘失败文件字节不变。并发更新返回
  `busy`；朗读合成/播放期间不再持有配置更新锁。朗读用单调代际号隔离并发
  合成：`stop_speaking` 与每次进入 `Speaking` 都推进代际，合成返回后在播放
  锁内同时校验状态与代际，已取消的合成不会启动播放或覆盖新朗读。
- daemon：`DaemonOptions.config_path` 由 CLI `--config` 贯通，`SetConfig` 在
  `spawn_blocking` 执行并写回实际加载的文件；返回
  `Response::ConfigApplied { applied, restart_required, notices }`；拒绝沿用
  `Response::Error` 的 `config`/`busy`/`tts`/`unsupported`，写盘 I/O 与 TTS
  模型缺失均映射到文档内错误码。
- 设置窗口：默认配置自动使用默认 socket；自定义 `--config` 默认离线保存，
  需显式 `--socket` 才通过对应 daemon 应用。保存走后台线程 + GTK 定时轮询，
  按钮在请求期间禁用；`SetConfig` 使用 30 s 总超时。saving 语义如实显示
  “已生效/需重启/被拒绝”，旧的“重启 daemon 或重新登录”提示已删除。
- 测试：热/冷字段矩阵 4 项；pipeline 事务/重建/busy/历史/并发/取消 12 项；
  daemon SetConfig 集成 6 项；settings 语义 16 项；`wrone-settings` 参数 5 项；
  IPC 超时 2 项；GTK feature 编译 PASS。
- 门禁：`bash framework/evidence/W-027/verify.sh` PASS；
  `bash scripts/verify-card.sh W-027` PASS=1 FAIL=0 NOT_RUN=0。
- 范围外证据（`OUT_OF_SCOPE`，非本卡 NOT_RUN）：真实 GTK 点击/可访问性截图
  由 W-024 负责；真实模型 TTS 档位热重建由 W-031/W-032 复验；真实
  daemon+设置窗口跨进程端到端录屏属于 W-032 GA 门禁。边界见
  `framework/evidence/W-027/README.md` 第 8 节。

---

## W-028 长稳、故障注入与资源回归

- owner：QA
- 状态：IN_PROGRESS（2 h soak PASS：7 200.6 s / 6 188 cycles，RSS +0.11%，
  fd/线程无增长，daemon 退出 0；故障注入 PASS=25/25（21 headless + 4 图形
  VM）；图形 VM 4/4 PASS：真实 S3 睡眠 5.41 s、音频热插拔、实时 IBus 焦点、
  听写中 kill daemon；8 h GA soak 未运行）
- 依赖：W-014、W-015、W-019
- 分支：`main`
- 实现提交：`fdf8fb8`（soak/IPC 驱动）、`2255a35`（pw-play 启动失败显式化）、
  `943352d`（ONNX/token 结构校验）、`b56c0bf`（daemon 生命周期与 socket 清理）、
  `963c3ef`（IME daemon 故障恢复回归）、`d8b9dfa` + `dfe8541`（故障注入驱动与 IPC 测试）、
  `c0f07fe`（假 `pw-play` 测试串行化，修复并行 `ETXTBSY` 偶发）、
  `00246af`（IME IPC 在 daemon 断开后重连）、`01171c7`（图形 VM 场景 harness 与证据）

**范围**

- `scripts/soak.sh`：2 h CI 冒烟 + GA 前 8 h；循环真实/固定 WAV 听写、
  TTS、LLM 润色、焦点切换；每 30 s 采样 RSS、VRAM、fd、线程数、子进程。
- 资源阈值：warmup 后 RSS 增长 ≤10%，VRAM ≤5%，fd/线程不持续增长；
  无崩溃/挂起；退出后无残留 `llama-server`/`llama-tts`/`pw-record`/`pw-play`。
- `scripts/fault-inject.sh`：模型缺失/损坏、`llama-server` 崩溃/挂起、
  `pw-record`/`pw-play` 失败、磁盘满、socket 权限错误、daemon `kill -9`；
  另加焦点故障：`FocusIn` 后 daemon 不可用、`FocusOut` 与启动竞态、
  迟到/重复 `ContentType`、听写中切换输入法。断言显式错误、自动恢复或
  明确失败，不静默回退 mock/云端。
- suspend/resume、音频设备热插拔、网络关闭（离线仍可用）。
- 输出 JSON 时间序列 + Markdown 摘要；失败样本保留日志。

**非范围**

- 性能优化；新功能；外部压测集群。
- 真人 CER（W-009）与 HQ 首包优化（W-031）。

**触达文件**

- `scripts/soak.sh`、`scripts/fault-inject.sh`
- `framework/evidence/W-028/**`
- `framework/docs/PROJECT-000/04-performance-budgets.md`（仅阈值说明）

**验收断言**

1. 2 h soak PASS；GA 前 8 h soak PASS；无崩溃/挂起/状态机卡死。
2. 资源增长在阈值内；200 次听写后无残留子进程。
3. 每个故障注入用例都有明确错误/恢复结果；不得静默回退或丢失用户文本。
4. suspend/resume 后音频与 IPC 恢复；设备热插拔后下一次听写使用可用设备。
5. 网络关闭时离线功能不受影响；任何代码路径不访问云端。
6. 证据包含原始采样 JSON、摘要、失败用例日志与复现命令。

**验证命令**

```bash
bash scripts/soak.sh --duration 2h
bash scripts/fault-inject.sh
WRONE_VM_REBOOT=1 bash framework/evidence/W-028/graphical/run-graphical.sh
bash framework/evidence/W-028/verify.sh
bash scripts/soak.sh --duration 8h --ga
```

**证据**

- `framework/evidence/W-028/README.md`：场景、阈值、结果与残余。
- `framework/evidence/W-028/soak-2h/soak-20261113-121008.{json,md}`：2 h
  mock soak（7 200.6 s / 6 188 cycles / RSS +0.11% / lifecycle PASS）。
- `framework/evidence/W-028/soak-20261113-120606.{json,md}`：200-cycle
  资源回归（42.7 s，不是时长门禁）。
- `framework/evidence/W-028/faults/faults-20261113-123131.{json,md}` 与
  `logs/`：故障注入结果、失败样本与 daemon 日志。
- `framework/evidence/W-028/graphical/runs/20261118-140337/`：
  `graphical-20261118-140337.{json,md}`、`run.log`、`logs/`、`final-screen.png`；
  4/4 场景、34 个 check、真实 S3 5.41 s；报告记录 IME 二进制 SHA-256、
  内核与显示设备。
- `framework/evidence/W-028/verify-20261118-141551.log`：卡片门禁
  （`PASS=1 FAIL=0 NOT_RUN=2`，headless 故障 25/25 PASS）。
- `framework/evidence/W-028/check_soak.py`、`verify.sh`：产物阈值校验与
  门禁（2 h 产物、25/25 故障用例、最新图形 JSON 复验；短烟测不会被当成
  2 h 门禁）。

---

## W-029 模型获取、离线 bundle 与首次安装闭环

- owner：UI（ARCH 协助）
- 状态：DONE（2026-11-12；受控 curl 下载/续传/校验/原子落盘、离线 bundle、
  doctor 指引与三条安装路径 PASS；真实 ModelScope 189.1 MiB 传输于
  2026-11-15 补证 PASS；内网镜像仍 `NOT_RUN`，见证据残余）
- 依赖：W-016、W-018
- 分支：`feat/w-029-model-provisioning`
- 实现提交：`7842da1`（`feat(models): add controlled downloads and offline bundles`）
- 决策：ADR-014（受控 curl + 离线 bundle，QA acting 复核）
- 卡片门禁：`PASS`（`bash scripts/verify-card.sh W-029`）

**范围**

- 新增 `wrone models download <profile>`：ModelScope 为主源，HTTPS、断点
  续传、进度、SHA-256/尺寸校验、许可证展示与记录、临时目录 + 原子重命名；
  失败不留半成品。
- 新增离线 bundle：`wrone models bundle create|verify|import`，包含 manifest、
  许可证、SHA-256；用于无网络机器；bundle 本身可校验。
- `wrone models list --verify` 与 `doctor` 对缺失模型给出下一步命令；运行时
  缺失模型仍显式失败，不回落 mock/云端（F-02）。
- 安装文档覆盖：联网下载、内网镜像/离线 bundle、手动 import 三条路径。
- 新增 HTTP 客户端依赖或使用受控子进程必须先写 ADR；不得 shell 拼接。

**非范围**

- 模型训练/转换；新模型家族；GUI 下载页面（可后续）。
- 运行时自动下载；GA 运行期仍完全离线。

**触达文件**

- `crates/wrone-cli/src/models_cmd.rs`
- `crates/wrone-foundation/src/models.rs`（下载/校验逻辑）
- `scripts/install-user.sh`、`README.md`
- `framework/evidence/W-029/**`
- ADR（如新增依赖）

**验收断言**

1. 新鲜 `HOME` 下载一个 fixture profile 成功；SHA-256/尺寸正确；中断后可
   续传，最终只有一个完整目录。
2. 错误哈希/尺寸失败并清理临时文件；路径穿越/符号链接被拒绝。
3. 离线 bundle create → verify → import 在断网环境成功；bundle 篡改后失败。
4. 许可证展示并写入 manifest/报告；F-05 满足。
5. 缺失模型时 `doctor`/daemon 明确报错并给出命令；无云端/mock 回落。
6. 默认测试用本地 HTTP fixture，不访问外网；发布门禁不依赖网络。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-cli models
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-cli --test config_models doctor_
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-foundation bundle
bash framework/evidence/W-029/verify.sh --offline
```

**证据**

- `framework/evidence/W-029/README.md`：设计、断言映射、三条安装路径、
  断点续传、离线 bundle、残余 `NOT_RUN`。
- `framework/evidence/W-029/verify.sh`：离线 fixture 门禁；静态检查 curl
  固定参数、无 shell、文档与 CLI 接线。
- `framework/evidence/W-029/verify-20261112-135424.log`：卡片门禁日志
  （`PASS=1 FAIL=0 NOT_RUN=0`）。
- 下载报告写入 `$WRONE_MODELS_DIR/<profile>/download.json`；bundle 的
  `bundle.toml` + `LICENSE.txt` + `SHA256SUMS` 记录许可证与校验和。
- 真实 ModelScope 传输（2026-11-15）：`logs/real-modelscope-download.log`
  记录 4 个文件、189.1 MiB、全部 HTTP 200，SHA-256/尺寸与 manifest 及
  `download.json` 一致，许可证 Apache-2.0；临时目录未入 Git。
- 残余：真实内网镜像为 `NOT_RUN`；bundle 校验和不提供来源真实性；
  W-030 可复现性门禁需在 GA 构建重跑。

---

## W-030 制品签名与可复现构建

- owner：QA（UI 协助）
- 状态：DONE（2026-11-12；两次干净构建字节一致，签名/验证/篡改测试 PASS；
  签名密钥是本地预览开发密钥，不是项目/第三方信任锚，GA 密钥仪式见 B-009）
- 依赖：W-021、W-026
- 分支：`feat/w-030-signed-release`（已合并）
- 源码提交：实现 `664bde05ce4bff63dbcfe151d0f3a173da26854a`；最近一次卡片
  门禁运行于 `12ebbdff6cd68dcda8a7cdcf22b076e3068a833a`
- 卡片门禁：`PASS`（`bash framework/evidence/W-030/verify.sh`）

**范围**

- 可复现 `.deb`：以源码提交时间设置 `SOURCE_DATE_EPOCH`，固定文件顺序/
  mtime，Rust 构建加 `--remap-path-prefix` 去除构建机路径；同一源码两次
  干净构建的 `.deb` SHA-256 必须一致。
- 发布签名：对 `SHA256SUMS` 与 release manifest 生成 GPG 分离签名
  （环境已有 `gpg`；如改用 minisign 先写 ADR）；公钥指纹写入 README/
  发布说明；私钥不入库。
- `scripts/verify-release.sh <deb>`：校验签名 → `SHA256SUMS` → manifest →
  包元数据/版本/引擎/无模型资产；任一失败退出非 0。
- SBOM 与构建 provenance 一并附在 `dist/` 与 W-030 证据中。
- 发布门禁接入可复现性检查与签名校验。

**非范围**

- PPA/apt 仓库托管；密钥仪式/HSM；外部公证。
- 修改运行时功能。

**触达文件**

- `scripts/package-deb.sh`、`scripts/release-check.sh`
- `scripts/verify-release.sh`
- `README.md`、`RELEASE-NOTES.md`
- `framework/evidence/W-030/**`

**验收断言**

1. 两次干净构建的 `.deb` SHA-256 完全一致；若平台工具导致差异，必须定位
   到具体文件并修复，不得只写“接受差异”。
2. `SHA256SUMS` 与 manifest 均有有效分离签名；公钥指纹可公开验证。
3. 篡改包/校验和/manifest/签名任一文件，`verify-release.sh` 必须失败。
4. 包内版本、引擎 feature、RUNPATH、无模型/音频资产断言仍通过。
5. SBOM 与 provenance 随制品发布并有 SHA-256。
6. 私钥未出现在仓库、日志或证据中。

**验证命令**

```bash
# 两次干净构建（卡片实际执行；独立空 target 目录）
WRONE_VERSION=0.2.0-preview.2-w030-local \
  bash scripts/package-deb.sh --reproducible --clean \
  --target-dir /tmp/opencode/w030-gate/target1 \
  --output /tmp/opencode/w030-gate/build1.deb
WRONE_VERSION=0.2.0-preview.2-w030-local \
  bash scripts/package-deb.sh --reproducible --clean \
  --target-dir /tmp/opencode/w030-gate/target2 \
  --output /tmp/opencode/w030-gate/build2.deb
sha256sum /tmp/opencode/w030-gate/build1.deb /tmp/opencode/w030-gate/build2.deb

# 签名（W-021/W-026 之后）与严格校验
WRONE_SIGNING_KEY=EEFCD0197069FF4C0EEE7A7590AA0E9B53319422 \
  bash scripts/sign-release.sh --deb <deb> --sbom <sbom> --reproducible
bash scripts/verify-release.sh <deb> \
  --public-key <dist>/wrone-release-key.asc \
  --fingerprint EEFCD0197069FF4C0EEE7A7590AA0E9B53319422 \
  --require-reproducible
```

**证据**

- `framework/evidence/W-030/README.md`：可复现步骤、签名密钥指纹、验证流程、
  篡改测试与残余项。
- `framework/evidence/W-030/build-1.sha256`、`build-2.sha256`：
  `85b35167fcd0822ae13bca6b33ef28d7f01a356f2068b713bb79498c024144d1`
  （11 840 772 bytes，`SOURCE_DATE_EPOCH=1794460204`）。
- `framework/evidence/W-030/sign.log`、`tamper.log`、`verify-release.log`。
- `framework/evidence/W-030/bundle/`：签名后的 manifest、provenance、SBOM、
  `SHA256SUMS` 及分离签名、公钥与指纹
  `EEFCD0197069FF4C0EEE7A7590AA0E9B53319422`。
- `framework/evidence/W-030/preview2/`：已发布 preview.2 的补签名包
  （包字节未变，`reproducible=False`）。
- 残余：签名密钥是本地预览开发密钥（非项目/第三方信任锚）；GA 密钥仪式/
  HSM/第三方公证不在本卡范围，见 `B-009`。
- `release-check.sh` 已接入 W-030 签名阶段，并新增旧制品守卫：manifest 的
  `sha256` 匹配但 `commit` 不是 HEAD 时拒绝继续，避免用当前 HEAD 重写旧制品
  provenance。preview.2 构建于 W-026 之前，缺 native 许可证文本，完整
  `release-check.sh` 端到端必须在 W-032 的 v1.0.0 全新构建上执行；证据见
  `framework/evidence/W-030/release-check-*.log`。

---

## W-031 HQ TTS 首包与资源预算

- owner：TTS
- 状态：DONE（2026-11-13；HQ 首包 15 125 ms 未达 2 s，按 `NOT_RUN` 保留；
  RSS/VRAM/停止延迟/10 句无孤儿/`auto` 可见降档 PASS；`high` 保持非默认）
- 依赖：W-013、W-019
- 分支：`feat/w-031-hq-tts-budget`

**范围**

- 在目标 RTX 3060 Laptop 上实测 Qwen3-TTS HQ：GPU/CUDA 路径、持久进程与
  one-shot 的对比；优化首包（分段流式、预热、缓存），目标 N-04 ≤2 s。
- 记录 HQ 峰值 RSS/VRAM，验证 N-06/N-07（HQ RSS <10 GB、VRAM <4 GB）；
  与 LLM 同时驻留时给出互斥/预检策略。
- 若 2 s 无法达成：`high` 保持非默认档，`auto` 只在预检通过时选 HQ，
  降档必须产生可见事件/通知；发布说明不得宣称 HQ 默认达标。
- 扩展 bench 报告 HQ 指标（如已有 `tts_first_packet_ms`，补充 RSS/VRAM
  与硬件/后端字段）；`--require-all` 能对 HQ 预算判定。
- 连续 10 句合成无孤儿进程；停止朗读 ≤200 ms。

**非范围**

- 声音克隆；模型训练；新 TTS 家族；Kokoro 默认档替换。
- 把 HQ 强设为默认档而不看实测。

**触达文件**

- `crates/wrone-tts/src/llama.rs`
- `crates/wrone-cli/src/bench.rs`
- `framework/evidence/W-031/**`
- `framework/docs/PROJECT-000/04-performance-budgets.md`

**验收断言**

1. HQ bench 在目标硬件上有可复现的首包数值；≤2000 ms 才可写 PASS。
2. HQ 峰值 RSS <10 GB、VRAM <4 GB；与 LLM 同时运行时预检/互斥明确。
3. `auto` 预检失败时可见降档并说明原因；`high` 不静默回落。
4. 连续 10 句无孤儿 `llama-tts`；停止 ≤200 ms。
5. 日志不含待朗读全文（F-03）。
6. 证据包含原始 stdout/JSON、硬件、模型哈希、失败样本。

**验证命令**

```bash
export WRONE_TTS_HQ_BINARY=$HOME/llama.cpp/App/llama-tts
export WRONE_TTS_HQ_MODEL=$HOME/qttts-spike/Qwen3TTS-0.6B-Q4_K_M.gguf
export WRONE_TTS_HQ_MMPROJ=$HOME/qttts-spike/mmproj-0.6B-f16.gguf
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli --features sherpa,llama -- bench \
  --tts-quality high \
  --json-out framework/evidence/W-031/bench-hq.json
bash framework/evidence/W-031/verify.sh
```

**证据**

- `framework/evidence/W-031/README.md`：硬件、后端、直接 `--perf` 分解、
  GPU/CUDA 对比、结论。
- `framework/evidence/W-031/bench-hq.json`、`bench-hq.stdout`。
- `framework/evidence/W-031/ten-sentences.txt`、`ten-sentences.sh`。
- `framework/evidence/W-031/raw/`：直接 `llama-tts` 计时、显存采样、
  `high` 失败与 `auto` 降档日志。
- `framework/evidence/W-031/verify.sh`：卡专属门禁；HQ 首包超预算时输出
  行首 `NOT_RUN:`，资源缺失/内存不足也不伪造 PASS。
- `framework/evidence/W-031/verify-20261114-113612.log`：卡片门禁日志
  （`PASS=1 FAIL=0 NOT_RUN=1`）。

**结果**

- `bench --tts-quality high`：首包 15 125 ms（预算 2 000 ms，**NOT_RUN**）；
  HQ 子进程峰值 RSS 6 531 MB（预算 10 240 MB，PASS）；同轮 VRAM 993 MB
  （预算 4 096 MB，PASS）；停止 0.80 ms（预算 200 ms，PASS）。
- 直接 `llama-tts --perf` 短句：模型 6.41 s（prompt 0.08 + generation 3.28
  + vocoder 3.06），wall 9.77 s；即使常驻预热也无法 ≤2 s。
- `-ngl 99` GPU 路：峰值显存 4 626 MiB，超过 4 096 MB；短句 wall 7.33 s，
  仍不达标，故保持 CPU-only。
- 连续 10 句（`ten-sentences.txt`）：10/10 exit 0、无孤儿 `llama-tts`，
  总墙钟 86.1 s，首包 7 639–11 224 ms、RSS 约 6.69 GB；`verify.sh` 门禁
  复测首包 14 668 ms / RSS 6 536 MB / VRAM 993 MB / 停止 0.7 ms。
- 卡片门禁 `PASS=1 FAIL=0 NOT_RUN=1`；唯一 `NOT_RUN` 是 HQ 首包超 2 s。
- `high` 缺模型显式失败、不触碰 Kokoro；`auto` 输出可见降档并成功用
  Kokoro 合成（首段 807 ms）。

---

## W-032 v1.0.0 GA 发布门禁

- owner：QA（ARCH 双签）
- 状态：DRAFT
- 依赖：W-009、W-023、W-024、W-025、W-026、W-027、W-028、W-029、W-030、
  W-031、W-034、W-035、W-036
- 分支：`release/w-032-ga`

**范围**

- 版本升至 `1.0.0`；更新 `Cargo.toml`、IBus component、CHANGELOG、
  RELEASE-NOTES、README、manifest 模板。
- 冻结功能；只修复 GA 门禁发现的阻断缺陷。
- 重跑全部自动门禁 + 真实 GNOME Wayland 验收 + 真实 VM 安装/升级 +
  2 h soak（GA 前 8 h）+ CVE/SBOM + 签名/可复现校验。
- `framework/STATUS.yaml` 所有 GA 卡 DONE；未关闭的 `NOT_RUN` 必须有
  ADR 批准且不在 GA 声明范围内。
- 创建 annotated tag `v1.0.0`，记录源码提交、证据提交、制品 SHA-256。

**非范围**

- 新功能；v1.1 backlog；外部应用商店/PPA 上架（如未确认）。
- 把 preview 阶段的人工项继续留到 GA 后。

**触达文件**

- `Cargo.toml`、`Cargo.lock`、`packaging/wrone-ibus.component.xml`
- `CHANGELOG.md`、`RELEASE-NOTES.md`、`README.md`
- `framework/STATUS.yaml`、`framework/evidence/W-032/**`
- `dist/`（制品与校验和）

**验收断言**

1. W-009、W-023..W-031、W-034..W-036 全部 DONE；W-033 为 `CANCELLED`；
   `STATUS.yaml` 无 GA 级 `NOT_RUN`。
2. `bash scripts/release-check.sh` `PASS=1 FAIL=0 NOT_RUN=0`。
3. 真实 GNOME Wayland：输入框聚焦自动听写、无全局快捷键、IBus 提交、
   设置/托盘、systemd 全部 PASS。
4. 真实 VM：安装、升级、降级、卸载、重启恢复 PASS。
5. 默认档 7/7 预算；HQ 达标或明确非默认；soak 无崩溃/泄漏。
6. 0 个 high/critical CVE；SBOM、签名、可复现构建校验 PASS。
7. 发布文档与制品/版本/manifest/SHA-256 一致；至少一名非作者复核。
8. tag `v1.0.0` 指向证据提交，manifest 记录源码提交与制品哈希。

**验证命令**

```bash
bash scripts/release-check.sh
bash framework/evidence/W-023/verify.sh
bash framework/evidence/W-024/verify.sh
bash framework/evidence/W-025/verify.sh
bash scripts/soak.sh --duration 8h --ga
bash scripts/verify-supply-chain.sh
bash scripts/verify-release.sh dist/wrone_1.0.0_amd64.deb
```

**证据**

- `framework/evidence/W-032/README.md`：GA 判定、依赖卡状态、残余风险。
- `framework/evidence/W-032/verify-*.log`、`SHA256SUMS-1.0.0.txt`、
  `release-manifest-1.0.0.txt`、`signatures/`。
- `framework/STATUS.yaml` 更新记录与 tag 说明。

---

## W-033 XDG GlobalShortcuts 宿主 app id 注册（已取消）

- owner：ARCH
- 状态：CANCELLED（被 ADR-013 取代；不得合并）
- 依赖：W-003、W-021
- 分支：`fix/w-033-portal-app-id`（不合并）
- 发现于：W-023 真实 GNOME Wayland 预检
- 取消原因：用户 2026-11-06 明确要求**不注册任何全局快捷键**，改为输入框
  聚焦自动听写。portal app-id、`GlobalShortcuts` 会话和
  `dev.wrone.Wrone.desktop` 均不再需要。

**取消处置**

- W-034 删除 `crates/wrone-core/src/portal.rs` 中的 GlobalShortcuts 代码，
  仅保留 `Notifier`（迁移到独立 `notify` 模块）。
- W-036 删除 `packaging/dev.wrone.Wrone.desktop`、
  `crates/wrone-core/tests/portal_app_id.rs` 及打包/安装脚本中的安装项。
- 当前工作区里 W-033 的未提交改动不得作为独立提交合并；由 W-034/W-036
  以“删除 portal 触发”为目标统一处理。
- 历史证据保留在 `framework/evidence/W-033/`，仅证明“portal app-id 修复曾
  可用”，不再作为当前验收依据。

**历史范围（不再执行）**

- 在 `GlobalShortcuts.CreateSession` 之前调用
  `org.freedesktop.host.portal.Registry.Register("dev.wrone.Wrone")`。
- 新增并安装 `packaging/dev.wrone.Wrone.desktop`。
- 旧版 portal 的 Registry 兼容降级与 app-id 契约测试。

**验收断言（历史，仅供审计）**

1. 在 xdg-desktop-portal 1.21 / GNOME 50 上，日志顺序为
   `host app id registered` → `global shortcut session ready`。
2. `.deb` 与用户级安装后，`.desktop` 文件位于标准 applications 目录。
3. 旧版 portal 无 Registry 接口时只记录 debug，不崩溃。
4. `cargo test -p wrone-core --test portal_app_id` 通过。
5. 真实 portal 的 `CreateSession` 与 `BindShortcuts` 成功。

**当前验证命令**

```bash
# 取消卡不进入发布门禁；以下仅用于审计历史证据
NOT_RUN: W-033 已取消，由 ADR-013/W-034/W-036 取代
```

**证据**

- `framework/evidence/W-033/README.md`：历史根因、portal 版本、修复日志。
- 取消依据：ADR-013、`framework/evidence/_gates/host-cleanup-20261106.log`。

---

## W-034 输入框聚焦自动听写与焦点安全（移除 portal 触发）

- owner：IME（ARCH 协助）
- 状态：DONE（2026-11-12；ADR-013 QA/SEC 已签，自动门禁与 W-023 验收 PASS）
- 依赖：W-005、ADR-013、W-033（取消）
- 分支：`feat/w-034-focus-dictation`

**范围**

- 在 `org.freedesktop.IBus.Engine` 上实现只写属性 `ContentType`（`(uu)`），
  按 `FocusInId` 的输入上下文路径保存 `purpose` / `hints`；用 zbus 内省
  测试确认 `access="write"`、`type="(uu)"`。
- 实现只读属性 `FocusId`，返回 `true`（裸布尔）；实现
  `FocusInId(object_path, client)` / `FocusOutId(object_path)`。Ubuntu 默认
  `use-global-engine=true` 时 daemon 只创建一个引擎对象并把
  `FocusInId`/`FocusOutId` 发给它，因此**上下文隔离必须按
  `input_context_path`，不能按引擎对象路径**。非全局模式下
  `Factory.CreateEngine` 仍须返回唯一路径，所有对象共享一个 `EngineCore`、
  命令队列和 IPC 连接。
- `EngineCore` 增加焦点状态：`enabled_for`、`focused { engine, context }`、
  每个上下文的 `purpose` / `hints` / `seen`、每个引擎对象最近一次收到的
  `ContentType` 回退、`focus_epoch`、`start_pending`、
  `active_engine` / `active_context` / `active_epoch`。
  上下文表有上限（`MAX_CONTEXTS`）；超限时拒绝新听写并告警，不得无界
  增长或跳过排除判定。所有方法保持无 I/O、无阻塞（F-04）。
- `FocusInId` / `FocusIn`：
  - 记录 `focused`，推进 `focus_epoch`，把该上下文标记为“本次焦点尚未
    刷新”（最近一次值仍保留，供超时回退）；
  - 在 `FOCUS_CONTENT_TYPE_GRACE = 50 ms` 内等待该上下文的
    `SetContentType`；收到新值则按新值判定；超时优先沿用该上下文最近一次
    `ContentType`；该上下文从未上报过时沿用该引擎对象最近一次收到的值；
    两者都没有才按 `FREE_FORM` 处理；
  - 允许时发送 `StartDictation { mode: Focus }`；`Enable` 本身不启动；
  - IBus 首次聚焦可能先发 `FocusIn` 再发 `Enable`：`FocusIn` 先挂起启动，
    `Enable` 只允许完成该挂起项；确认启动时要求 `enabled_for == engine`
    且焦点匹配；
  - IBus 可能先发无 id 的 `FocusIn`，再补发 `FocusInId`：同一引擎的合成
    上下文必须原地升级为真实路径，保留 epoch、待启动项和活跃会话，不得
    取消或重启；
  - IBus 对同一上下文重复 `FocusInId` 会去重，本卡按输入上下文焦点变化
    触发，不把“同一框内移动光标不重启”判为缺陷；
  - 若引擎已在 `Finalizing`/`Rewriting`/`Committing`，不启动新会话，避免与
    上一会话的提交竞争；状态回到 `Idle` 且仍聚焦时再尝试，下一次
    `FocusIn` 也会重试。
- 排除规则：`purpose ∈ {PASSWORD(8), PIN(9), TERMINAL(10)}`，或
  `hints & (PRIVATE(2048) | HIDDEN_TEXT(4096)) != 0`。
- `FocusOut` / `FocusOutId` / `Disable` / `Reset`：
  - 取消活跃听写（`Request::Cancel`）、清空本地 preedit、清除焦点/待启动，
    并按新 epoch 发出 `HidePreedit` 清除客户端上冻结的预编辑；
  - 带 id 的 `FocusOutId(A)` 只失效 A；当前焦点/待启动/活跃会话属于 B 时
    忽略迟到的 A 信号，不推进 epoch。无 id 的 `FocusOut` 与尚未升级的
    合成焦点仍按同引擎 fail-closed 处理；
  - 推进 `focus_epoch`；即使随后收到 `FinalText` 也不得提交；
  - **不清空**该上下文的最近 `ContentType`：IBus 客户端/daemon 按值缓存，
    同一密码框再次聚焦时不会重发，清空会导致漏判；不同上下文不共享缓存。
- 焦点安全：
  - 可见 effect（`UpdatePreedit` / `HidePreedit` / `CommitText`）携带生成
    时的 `focus_epoch` 与目标引擎对象路径；`emit_effects` 在发送前比对
    当前 epoch 与当前焦点对象，过期或目标不匹配则丢弃。唯一例外是焦点
    失效时按新 epoch 生成的 `HidePreedit`：它必须发出以清除客户端预编辑；
    `CommitText` / `UpdatePreedit` 不得越过焦点。
  - 不同上下文共用全局引擎对象时，`FocusInId(C)` 仍开启新焦点，不得被
    当成 `FocusInId(B)` 的重复事件；否则 C 的 `ContentType` 会写进 B 的
    缓存并可能误启动密码框。
  - `EngineCore::set_state` 不得仅凭 `StateChanged(Listening)` 重新把
    `dictation_active` 置为 true；只有引擎自己发出 `StartDictation` 才能
    授权提交。FocusOut 之后迟到的 `StateChanged(Listening)` 不得复活提交。
  - `FinalText` 仅在 `dictation_active` 为 true、目标上下文仍聚焦且 epoch
    匹配时提交。
- IPC 加法扩展 `DictationMode::Focus`（协议版本仍为 1）：
  - 该模式 3 s 内无语音时静默回 `Idle`，不弹错误通知；VAD 关闭时同样
    使用 3 s 预算与能量门限判断，不得退化为最长录音/硬截断语音；
  - CLI/测试 `Toggle` 模式保持既有最长录音/错误语义；托盘不提供手动入口；
  - daemon 的 `StartDictation` 处理必须把 mode 传给 `DictationDriver`。
- 引擎键位收敛：删除 `Ctrl+Alt+Space` / `Ctrl+Alt+R` / `Ctrl+Alt+S`
  绑定与对应 `ImeAction` 映射；仅保留 `Escape` 取消（活跃时消费）。
- 删除 portal 触发：
  - `crates/wrone-core/src/portal.rs` 的 GlobalShortcuts 会话、代理、
    `HotkeyService`、`Shortcut`、`HOST_APP_ID`、`normalize_trigger`；
  - `runtime.rs` 的 `hotkeys` 选项、hotkey task、watch channel；
  - `ibus_control.rs` 的 `SetGlobalEngine` 确认门与写侧 trait，保留
    `GetGlobalEngine` 只读查询供 `doctor` 使用；
  - `WroneError::PortalUnavailable`；
  - `crates/wrone-core/tests/portal_app_id.rs`（portal app-id 契约测试）；
  - `Notifier` / `CommandNotifier` 迁移到 `crates/wrone-core/src/notify.rs`，
    不依赖 portal。
- `wrone daemon --no-hotkeys` 改为隐藏兼容 no-op，避免历史证据脚本失效；
  输出 debug 日志说明参数已废弃。

**非范围**

- 删除 `HotkeyConfig` / 设置 UI / 打包 `.desktop`（W-036）。
- `selftest` 配置隔离（W-035）。
- 真实 Wayland 人工验收（W-023）；新增自动听写开关或托盘暂停（另开 ADR）。
- 修改冻结面由 ADR-013 统一执行（2026-11-12 已生效）；本卡不单独改。

**触达文件**

- `crates/wrone-ime/src/lib.rs`、`service.rs`、`ipc.rs`
- `crates/wrone-foundation/src/ipc.rs`
- `crates/wrone-core/src/runtime.rs`、`daemon.rs`、`portal.rs`、`ibus_control.rs`
- `crates/wrone-core/src/lib.rs`、`crates/wrone-core/src/notify.rs`（新）
- `crates/wrone-cli/src/main.rs`（仅 `--no-hotkeys` 兼容）
- `framework/evidence/W-034/**`

**验收断言**

1. 运行时内省显示 `ContentType` 为 `(uu)` 只写属性、`FocusId` 为只读
   `b`，并包含 `FocusInId` / `FocusOutId` 方法；`Properties.Get FocusId`
   返回 true。`Factory.CreateEngine` 连续调用返回不同对象路径。
2. 同一个引擎对象上交替 `FocusInId(context_a)` / `ContentType(普通)` /
   `FocusOutId`、`FocusInId(context_b)` / `ContentType(PASSWORD)` /
   `FocusOutId`，再 `FocusInId(context_a)` 且**不重发** ContentType：
   context_a 启动、context_b 永不启动，context_a 再次聚焦仍启动；
   密码上下文不得继承普通上下文的允许判定。`PRIVATE` / `HIDDEN_TEXT` /
   `PIN` / `TERMINAL` 同样排除。无 id `FocusIn` 后补发 `FocusInId` 必须
   原地升级，不产生 `Cancel` 或第二次 `StartDictation`。
3. `FocusIn` 后 50 ms 内到达的排除型 `ContentType` 取消待启动；迟到的
   排除型 `ContentType` 取消活跃会话并丢弃文本；超时无新值时优先沿用该
   上下文最近一次值；该上下文从未上报过时沿用该引擎对象最近一次收到的
   `ContentType`（IBus engine proxy 按值去重，不能默认按 `FREE_FORM`
   放行），两者都没有才按 `FREE_FORM`；上下文表超限时失败关闭。
4. `FocusOut` / `FocusOutId` / `Disable` / `Reset` 发送 `Cancel`；随后注入
   `FinalText` 不产生 `CommitText`；迟到的 `StateChanged(Listening)` 不得
   重新授权提交；已排队但未发送的 `CommitText` 因 epoch 过期或目标对象
   不匹配被丢弃。旧焦点上的迟到 `CommitText` 不会在新焦点上发出。
5. `Focus` 模式 3 s 无语音静默回 `Idle`，无错误通知；`Toggle` 模式行为
   不变。
6. `Escape` 仍取消；`Ctrl+Alt+Space/R/S` 不再被引擎消费，交还应用。
7. daemon 不再引用 portal / `SetGlobalEngine` / `.desktop`；无 session bus
   时启动、听写、通知均正常；`--no-hotkeys` 作为 no-op 可解析。
8. 单测覆盖上述状态机、双上下文隔离、迟到事件丢弃与目标路径；`cargo fmt`、
   `clippy -D warnings`、`cargo test --workspace`、`bash scripts/verify-all.sh`
   通过。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-ime
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-core
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-cli
RUSTUP_TOOLCHAIN=stable cargo clippy --workspace --all-targets -- -D warnings
bash scripts/verify-all.sh
```

**证据**

- `framework/evidence/W-034/README.md`：状态机、事件顺序、ContentType 边界、
  删除的 portal 路径。
- `framework/evidence/W-034/logs/`：单元测试、内省、CreateEngine 唯一路径、
  FocusId/FocusInId 序列、双上下文 ContentType 隔离、合成 id 原地升级、
  迟到 FinalText 丢弃、目标路径丢弃、无声超时。
- `framework/evidence/W-034/verify-*.log`：门禁输出与退出码。

---

## W-035 selftest 与用户配置隔离

- owner：QA（ARCH/CLI 协助）
- 状态：DONE
- 依赖：W-021
- 分支：`fix/w-035-selftest-config`

**范围**

- 复现 VM 失败：VM 配置 `llm.enabled=false` 时，`wrone selftest` 报
  `unexpected rewrite: 你好世界`。
- `selftest` 使用 `WroneConfig` 的**内存副本**强制 `llm.enabled=true`、
  `tts.enabled=true`，再注入 `MockRewriter` / `MockTts`；不得写回用户配置。
- 增加回归测试：临时配置 `llm.enabled=false` 且 `tts.enabled=false` 时，
  `selftest` 仍 PASS；配置文件 SHA-256 前后不变。
- 在 `wrone-vm` 的现有 `llm.enabled=false` 配置上重跑 `wrone selftest`，
  结果落盘。

**非范围**

- 改变 selftest 的测试内容（仍覆盖状态机、rewrite、playback）。
- 修改用户配置默认值；修复真实 LLM/TTS 模型缺失错误。
- 把 selftest 失败伪装成 PASS；用户配置本身非法时仍应显式失败。

**触达文件**

- `crates/wrone-cli/src/main.rs`
- `crates/wrone-cli/tests/**`（如需要拆出可测试入口）
- `framework/evidence/W-035/**`

**验收断言**

1. `wrone selftest` 在 `llm.enabled=false`、`tts.enabled=false` 的配置上
   PASS，输出 `selftest PASS`。
2. 默认配置与 `llm.enabled=true` 配置同样 PASS。
3. 运行前后配置文件字节不变（SHA-256 相同），权限不变。
4. VM 内同一失败配置复测 PASS；日志包含命令、退出码、配置路径。
5. 用户配置非法（TOML 错误/越界值）时 selftest 仍显式失败，不静默用默认值。
6. `cargo test --workspace` 与 `bash scripts/verify-all.sh` 通过。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-cli
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- selftest
bash framework/evidence/W-035/verify.sh
```

**证据**

- `framework/evidence/W-035/README.md`：根因、修复、VM 复测结果。
- `framework/evidence/W-035/logs/`：本机/VM selftest、配置哈希、退出码。

---

## W-036 移除热键配置、托盘手动听写、设置 UI 与打包残留

- owner：ARCH（UI 协助）
- 状态：DONE（2026-11-12；ADR-013 QA/SEC 已签，自动门禁通过）
- 依赖：W-034、ADR-013
- 分支：`chore/w-036-remove-hotkeys`（基于 W-034 `34b70ec`；W-036 提交见分支头）
- 日期：2026-11-10

**范围**

- `wrone-foundation/src/config.rs`：删除 `HotkeyConfig`、`WroneConfig.hotkeys`
  及所有引用；旧 `config.toml` 中的 `[hotkeys]` 按未知字段容忍，不导致
  启动失败。
- `wrone-cli`：`config list` 不再显示 `hotkeys.*`；`config set hotkeys.*`
  返回未知键错误；`--no-hotkeys` 在帮助中隐藏并保持兼容 no-op。
- `wrone-ui`：删除 `SettingsDraft` 的四个热键字段、GTK Hotkeys 组及相关
  测试；设置页保持 6 组。
- `wrone-ui/src/tray/menu.rs`：删除 `StartDictation` / `StopDictation`
  菜单动作、布局与测试；托盘保留 `SpeakSelection`、`StopSpeaking`、
  `Settings`、`Quit` 和状态显示。焦点触发是唯一听写入口。
- 打包/安装：删除 `packaging/dev.wrone.Wrone.desktop`、
  `scripts/package-deb.sh` 与 `scripts/install-user.sh` 中的安装项、
  `crates/wrone-core/tests/portal_app_id.rs`（若 W-034 未删）。
- 文档：更新 `README.md`、`CAPABILITY_MAP.md`、
  `framework/docs/PROJECT-000/00-vision.md`、`01-requirements.md`、
  `02-architecture.md`、`03-security.md`、`05-release-readiness.md`，
  删除“全局热键/portal/快捷键/托盘手动听写”描述，改为“聚焦自动听写 +
  无全局快捷键”；在 ADR-001 末尾注明触发方式由 ADR-013 更新，提交路径不变。
- 配置示例 `packaging/config.toml.example` 删除 `[hotkeys]`。
- ADR-013 于 2026-11-12 生效后，已更新 `framework/freeze/FROZEN-baseline.yaml`：
  删除 `contracts.config.keys_frozen` 中的 `hotkeys.toggle_dictation`；
  F-11 文案由 ADR-013 替代。

**非范围**

- 删除托盘朗读/停止功能；它们保留，只是不再有引擎内热键。
- 修改 ASR/LLM/TTS/音频配置字段。
- 删除历史证据或 `framework/evidence/W-003/`、`W-015/`、`W-033/` 记录。

**触达文件**

- `crates/wrone-foundation/src/config.rs`
- `crates/wrone-ui/src/settings/form.rs`、`gtk_ui.rs`
- `crates/wrone-cli/src/main.rs`
- `packaging/config.toml.example`、`packaging/dev.wrone.Wrone.desktop`
- `scripts/package-deb.sh`、`scripts/install-user.sh`、`scripts/uninstall-user.sh`
- `README.md`、`CAPABILITY_MAP.md`、`framework/docs/PROJECT-000/**`
- `framework/freeze/FROZEN-baseline.yaml`（仅签字后）
- `framework/evidence/W-036/**`

**验收断言**

1. `rg -n 'HotkeyConfig|hotkeys|GlobalShortcuts|dev\\.wrone\\.Wrone'` 在
   源码/脚本/示例配置中无残留（历史证据、ADR、任务卡除外）。
2. 含 `[hotkeys]` 的旧配置可正常加载；`wrone config list` 不显示该表；
   `wrone config set hotkeys.toggle_dictation ...` 返回明确未知键错误。
3. 设置窗口/设置模型为 6 组，无 Hotkeys 字段；相关单测更新并通过。
4. 托盘不显示“开始/停止听写”；朗读/停止朗读/设置/退出可执行，状态显示
   与 daemon 一致。`.deb` 不再安装 `.desktop`；`dpkg -L wrone` 无
   `dev.wrone.Wrone.desktop`；用户级安装/卸载也不再创建该文件。
5. `--no-hotkeys` 仍被接受但不产生任何 portal/热键行为，帮助文本默认不显示。
6. ADR-013 已双签（2026-11-12）；F-11 与配置契约与 ADR 一致，冻结面已更新。
7. 全量门禁通过；文档不再宣称全局快捷键。

**验证命令**

```bash
# 本机没有 rg，用 grep -rnE 等价替代。
grep -rnE -e 'HotkeyConfig' -e 'hotkeys' -e 'GlobalShortcuts' -e 'dev\.wrone\.Wrone' crates scripts packaging README.md CAPABILITY_MAP.md framework/docs/PROJECT-000
RUSTUP_TOOLCHAIN=stable cargo test --workspace
bash scripts/verify-all.sh
WRONE_VERSION=0.2.0-preview.2-w036-local bash scripts/package-deb.sh --force
dpkg-deb --contents dist/wrone_0.2.0-preview.2-w036-local_amd64.deb | grep -E 'desktop|applications' && exit 1 || true
# VM 干净安装证据见 framework/evidence/W-036/logs/vm-install.log（KVM guest）
```

**证据**

- `framework/evidence/W-036/README.md`：删除清单、旧配置兼容结果、打包清单。
- `framework/evidence/W-036/logs/`：残留扫描、配置兼容、设置页/托盘测试、
  `dpkg-deb --contents`、VM 安装与 `dpkg -L`、门禁日志。
- ADR-013 双签记录见 `framework/evidence/W-023/sec-review.md`；冻结面 diff 见
  `framework/freeze/FROZEN-baseline.yaml`（version 2，F-11 替代 + 删除
  `hotkeys.toggle_dictation`）。

**实现结果（2026-11-10；2026-11-12 收口）**

- 自动门禁：`cargo test --workspace` 274 passed；`verify-all.sh`
  `PASS=14 FAIL=0 NOT_RUN=0`；fmt/clippy 退出码 0。
- 首次 QA/SEC 复核 B5 已修复：README 增加聚焦自动听写使用方式、
  `ContentType` 排除边界与 VAD 关闭行为，托盘菜单不再宣称手动开始/停止
  听写；RELEASE-NOTES 把 preview.2 热键路径标为历史制品，并增加当前源码的
  聚焦触发说明与 W-023 验收阻塞项。
- 旧配置兼容：`[hotkeys]` 可加载，`config list` 不显示，
  `config set hotkeys.*` 返回 `unknown config key`，保存时丢弃该表。
- 设置窗口：`SETTINGS_GROUPS` 固定 6 组且无 Hotkeys；真实 GTK4/libadwaita
  `wrone-settings` 构建成功。真实桌面交互仍属 W-024 的 `NOT_RUN`。
- 托盘：5 个布局项（4 个动作 + 分隔符），无开始/停止听写；D-Bus 测试点击
  首项断言 `Request::Speak`。
- 打包：`.deb` 构建成功，`dpkg-deb --contents` 与 VM `dpkg -L wrone` 均无
  `.desktop`/`applications` 条目；VM 重装后 `doctor` 退出码 0（仅 IBus bus
  告警），`config list` 无 hotkey 键。
- 冻结面：ADR-013 生效后 `FROZEN-baseline.yaml` version 2 已更新 F-11 并删除
  `hotkeys.toggle_dictation`；本卡自身提交未夹带其他冻结面变更。

---

## W-037 托盘朗读选中文本/最近转写闭环（缺陷卡）

- owner：UI（TTS 协助）
- 状态：DONE（有界断言；可听播放、物理托盘点击与原始断言 1 为 `NOT_RUN`）
- 依赖：W-017、W-024
- 分支：`fix/w-037-tray-speech-selection`
- 发现于：W-024 托盘动作验收（2026-11-10）

**缺陷**

托盘菜单 `Read selection aloud` 对 daemon 发送
`Request::Speak { text: None, source: Selection }`，daemon 固定返回：

```text
IPC error: speak requires explicit text until selection capture lands (W-017)
```

菜单项可见、可点击，但永远不会朗读。`source=last_transcript` 在首次提交前
返回 `IPC error: no committed transcript is available yet`；托盘只把失败写入
日志，不向用户显示通知。W-024 断言 4 因此只能部分通过，不得记 PASS。

**范围**

- 实现只读的当前选中文本捕获，并在 `source=Selection` 时交给 TTS；捕获路径
  必须离线、经允许，且不得把剪贴板/ydotool/uinput 作为文本提交路径
  （F-01 仍只允许 IBus 提交）。
- 若 GNOME Wayland 下无法可靠捕获选中文本，产品决定可改为删除该菜单项或
  置灰并显示原因；不得保留“可点击但必然失败”的入口。该决定需写入 ADR 或
  任务卡记录，不得静默改菜单。
- `source=last_transcript` 在存在已提交转写时朗读最近一条；不存在时返回明确
  可读错误，托盘用通知或可见状态反馈，而不是只写日志。
- 隐私：选中文本与转写全文不进入日志、不落盘；仅在进程内存中传递（F-03）。
- 测试：菜单动作 → IPC 请求的单测；daemon 对 Selection/LastTranscript 的
  成功与无数据失败路径；托盘错误通知路径。

**非范围**

- 重新设计托盘菜单、状态图标或焦点自动听写（W-017/W-034/W-036）。
- 引入云 TTS、系统 TTS 回落或新的 GPL 运行时 TTS。

**触达文件**

- `crates/wrone-ui/src/tray/menu.rs`、`service.rs`
- `crates/wrone-core/src/daemon.rs`
- 如新增捕获适配器：`crates/wrone-tts/**` 或 `crates/wrone-foundation/**`
  （需 ARCH 评审模块边界）
- `framework/evidence/W-037/**`
- `framework/docs/PROJECT-001/04-task-cards.md`、`framework/STATUS.yaml`

**验收断言**

1. 有选中文本时，托盘 `Read selection aloud` 使本地 TTS 播放该文本；
   daemon/托盘日志不含文本全文。
   **（已被产品决定取代）**：GNOME Wayland 无可靠离线选中文本源，该入口删除，
   改为 `Read latest transcript`；断言 1 按原文记 `NOT_RUN`，不伪造 PASS。
2. 无选中文本或捕获不可用时，托盘显示可读通知；不得静默失败。
3. 最近转写存在时 `Read latest transcript`（或等价入口）可朗读；不存在时
   显示明确提示。
4. `Stop speaking` 可中断正在进行的朗读。
5. 无云/系统 TTS 回落；无剪贴板/ydotool/uinput 文本提交。
6. 单测、集成测试与全量门禁通过；证据可复现。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-ui -p wrone-core
bash scripts/verify-all.sh
bash scripts/verify-card.sh W-037
```

**证据**

- `framework/evidence/W-037/README.md`：缺陷复现、选定方案、隐私边界。
- `framework/evidence/W-037/logs/`：托盘动作、daemon 响应、TTS 播放与无数据
  通知日志。

**实现结果（2026-11-15）**

- 产品决定：GNOME 50 Wayland 没有可靠、离线、无需授权的选中文本捕获路径。
  按本卡范围中的备选条款删除 `Read selection aloud`，菜单项改为
  `Read latest transcript`（`MenuAction::SpeakLastTranscript`，
  `SpeakSource::LastTranscript`）；SNI 双击同步更新。
- daemon：`source=Selection` 显式返回 `unsupported`；`source=Explicit` 无文本
  返回 `ipc`；`source=LastTranscript` 有数据时调用本地 TTS，无数据时返回
  `ipc: no committed transcript is available yet`。
- 托盘：daemon 拒绝、响应异常或 socket 不可达时调用 `notify-send` 显示固定
  提示；daemon message 不写日志、不透传。`Stop speaking` 成功时不发失败通知。
- 隐私：`Pipeline.last_transcript` 仅在进程内存中保存最近一条，
  `privacy.retain_history=false` 时历史列表仍为空；文本不写日志、不落盘、
  不进入事件，daemon 重启即丢失（F-03）。
- 测试包：`dist/wrone_0.2.0-preview.2-w024-local3_amd64.deb`
  （`0.2.0-preview.2-w024-local3`，SHA-256 `71ffd874...`）。
- 假 daemon：`Read latest transcript` 被拒绝并产生 1 条通知，
  `Stop speaking` 接受且无额外通知。
- 真实 mock daemon：提交前 `notify_before=1` 且拒绝；提交后
  `notify_after=1` 且接受；`Stop speaking` 接受。
- 门禁：`cargo test -p wrone-ui` 37 passed、`cargo test -p wrone-core` 78 passed；
  `verify-card.sh W-037` 为 `PASS=1 FAIL=0 NOT_RUN=3`。
- 仍为 `NOT_RUN`：可听 TTS 播放、物理托盘点击/真实通知气泡、原始断言 1
  （选中文本朗读，已被产品决定取代）。

---

## W-038 连续听写与终端显式开关

- owner：IME（ARCH 集成与冻结面）
- 状态：SUPERSEDED（2026-12-13；连续再启动与终端显式开关由 W-040/ADR-020 取消；
  代码在 `feat/w-040-continuous-shortcut` 上重做）
- 依赖：W-004、W-005、W-034、W-036
- 分支：`feat/w-038-continuous-terminal`（历史；W-040 基于其末提交
  `9756583`）
- ADR：`framework/docs/adr/ADR-019-continuous-dictation-and-terminal-opt-in.md`
  （已被 ADR-020 取代）

**范围**

- 连续听写：`ime.continuous_dictation`（默认 `true`）。非空 `FinalText`
  提交后，在同一输入上下文、同一焦点且 daemon 回到 `Idle` 时自动发送新的
  `StartDictation { mode: Focus }`；空文本、错误、`FocusOut`/`Disable`/
  `Reset`、手动 Toggle、策略关闭时不重启。
- 终端听写：`ime.allow_terminal`（默认 `false`）。显式开启后仅放开
  `IBUS_INPUT_PURPOSE_TERMINAL`；PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 永久排除。
- 配置读取：`wrone-ibus` 启动时读取 `~/.config/wrone/config.toml`，每 2 s
  检查 mtime/size 并热更新策略；读取失败回退默认策略并告警。
- 设置窗口：新增“Dictation”分组，含连续听写与终端开关（终端开关显示风险
  说明）。
- 版本升至 `1.0.1`，构建新的 `.deb`；冻结的 `1.0.0` 制品不修改。

**非范围**

- 纯文本 TTY（Ctrl+Alt+F3 等）：IBus 不参与，不在支持范围。
- 密码/PIN/隐藏文本字段的终端例外：永久排除。
- 应用白名单、shell 命令确认、按应用禁用连续听写。
- 全局快捷键或托盘手动开始/停止听写（ADR-013 仍禁止）。

**触达文件**

- `crates/wrone-ime/src/lib.rs`、`crates/wrone-ime/src/main.rs`
- `crates/wrone-foundation/src/config.rs`
- `crates/wrone-core/src/config_apply.rs`
- `crates/wrone-ui/src/settings/form.rs`、`crates/wrone-ui/src/settings/gtk_ui.rs`
- `packaging/config.toml.example`、`packaging/wrone-ibus.component.xml`
- `Cargo.toml`、`Cargo.lock`
- `framework/docs/adr/ADR-019-*.md`、`framework/docs/adr/ADR-013-*.md`
- `framework/freeze/FROZEN-baseline.yaml`
- `CHANGELOG.md`、`RELEASE-NOTES.md`、`README.md`
- `framework/evidence/W-038/**`

**验收断言**

1. `ime.continuous_dictation=true` 时，单元测试证明一次非空提交后收到
   `Idle` 会再次发送 `Request::StartDictation { mode: Focus }`，且第二个
   会话可以再次提交。
2. `ime.continuous_dictation=false`、空文本、`FocusOut`、手动 Toggle、
   非 `Idle` 状态均不再启动。
3. `ime.allow_terminal=false` 时 `TERMINAL` 不启动；`true` 时启动；两种
   情况下 PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 都不启动。
4. `wrone-ibus` 在配置文件变化后 2–4 s 内应用新策略；读取失败不崩溃且
   记录脱敏告警。
5. 设置窗口可以往返保存两个新键，且“Dictation”分组可见；终端开关默认
   关闭并显示风险说明（GUI 冒烟证据）。
6. 真实 GNOME Wayland：GNOME Text Editor 连续两句提交；Ptyxis 在默认
   配置下不开麦，显式开启后开麦并提交；密码框仍不开麦。
7. `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets
   -- -D warnings`、`cargo test --workspace`、`bash scripts/verify-all.sh`
   全部 PASS；`bash scripts/verify-card.sh W-038` 无 FAIL。
8. `1.0.1` `.deb` 构建成功，`wrone --version` 为 `1.0.1`；安装后引擎和
   daemon 正常；`1.0.0` 制品 SHA-256 不变。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo fmt --all -- --check
RUSTUP_TOOLCHAIN=stable cargo clippy --workspace --all-targets -- -D warnings
RUSTUP_TOOLCHAIN=stable cargo test --workspace
bash scripts/verify-all.sh
bash scripts/verify-card.sh W-038
RUSTUP_TOOLCHAIN=stable cargo check -p wrone-ui --features gui
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- doctor
```

**证据**

- `framework/evidence/W-038/README.md`：范围、设计、宿主复现步骤与结果。
- `framework/evidence/W-038/verify.sh`：有界自动断言。
- `framework/evidence/W-038/logs/`：单元/集成测试、设置窗口冒烟、真实
  Wayland 连续提交与终端开关日志。
- `framework/evidence/W-038/qa-review.md`、`sec-review.md`：非作者复核。

---

## W-039 卸载完整性与用户级状态清理（缺陷卡）

- owner：UI（ARCH 复核）
- 状态：DONE（2026-12-05；ARCH 复核，QA/SEC 独立复核 NOT_RUN）
- 依赖：W-018、W-025
- 分支：`fix/w-039-complete-uninstall`（在 W-038 工作树内顺序提交）

**缺陷**

宿主用 `sudo apt remove wrone` 卸载后引擎仍在：`apt` 只拥有 `/usr`，无 sudo
安装写入 `~/.local/bin`、`~/.local/share/ibus/component`、用户 systemd 单元，
运行期还会写 `~/.config/wrone`、`~/.cache/wrone`、`~/.local/share/wrone` 与
IBus 注册表；包本身不带卸载器，也没有 `postrm` 提示，所以守护进程/托盘继续
运行、`ibus engine` 仍能选中 `wrone`。

**范围**

- `scripts/uninstall-user.sh`：新增 `--purge-data`；停止并 `disable --now`
  用户单元；结束本安装启动的 `wrone*` 进程与使用本目录模型的
  `llama-server`；按 `install-manifest.txt` 删除文件（白名单校验，清单视为
  不可信输入）；清理空目录；`ibus write-cache` 与 `systemctl --user
  daemon-reload`；`--dry-run` 只报告不改动；拒绝以 root 运行。
- 打包：`.deb` 安装 `/usr/bin/wrone-uninstall`；新增 `DEBIAN/postrm`，在
  `remove`/`purge` 时打印 dpkg 无权清理的路径与命令。
- 文档：README 卸载章节、CHANGELOG、RELEASE-NOTES 记录两条卸载路径。
- 自测：`scripts/test-uninstall-user.sh` 在临时 `HOME` 中验证全部行为。

**非范围**

- 系统级 `/usr` 文件的清理（由 dpkg 负责）。
- 删除模型软链接指向的真实模型数据。
- 修改 1.0.0 冻结制品。

**触达文件**

- `scripts/uninstall-user.sh`、`scripts/test-uninstall-user.sh`
- `scripts/package-deb.sh`
- `README.md`、`CHANGELOG.md`、`RELEASE-NOTES.md`
- `framework/evidence/W-039/**`

**验收断言**

1. 自测 PASS：`--dry-run` 不删除；普通卸载只删清单内文件并保留
   config/cache/models；重复执行幂等；`--purge-data` 删除 config、cache、
   data 与模型软链接，但不跟随软链接删除真实数据；`ibus write-cache` 被调用。
2. 重建的 `.deb` 含 `/usr/bin/wrone-uninstall`，`dpkg-deb --info` 列出
   `postrm`，且 `postrm` 在 `remove` 时输出用户级路径提示。
3. 本机真实卸载：用户单元为 disabled/inactive，残留 `wrone*` 进程为 0，
   清单文件与用户级 IBus 组件消失，`ibus engine` 不再列出 `wrone`；
   `--purge-data` 后 `~/.config/wrone`、`~/.cache/wrone`、
   `~/.local/share/wrone` 均不存在。
4. `bash scripts/verify-card.sh W-039` 无 FAIL。

**验证命令**

```bash
bash scripts/test-uninstall-user.sh
bash scripts/package-deb.sh --force --output dist/wrone_1.0.1_amd64.deb
dpkg-deb --info dist/wrone_1.0.1_amd64.deb | grep -E 'Package|Version'
dpkg-deb --contents dist/wrone_1.0.1_amd64.deb | grep wrone-uninstall
bash scripts/verify-card.sh W-039
```

**证据**

- `framework/evidence/W-039/README.md`：缺陷、修复、宿主卸载前后对照。
- `framework/evidence/W-039/verify.sh`：有界自动断言（自测 + 包内容 + 宿主）。
- `framework/evidence/W-039/logs/`：自测、包检查与本机卸载日志。

---

## W-040 快捷键连续听写与应用白名单

- owner：IME（ARCH 集成；SEC 复核终端/白名单边界）
- 状态：DONE（2026-12-13；代码、单元/集成门禁绿色；真实 GNOME Wayland
  KVM 验收 10/10 PASS，见 `framework/evidence/W-040/README.md` §3）
- 依赖：W-038（分支与连续采集设计）
- 分支：`feat/w-040-continuous-shortcut`，基于
  `feat/w-038-continuous-terminal` 的 `9756583`
- ADR：`framework/docs/adr/ADR-020-continuous-shortcut-and-app-allowlist.md`
  （取代 ADR-013 第 1/2/4/5 节与 ADR-019）

**范围**

- 删除聚焦自动录音、`DictationMode::Focus`、3 s 无语音预算与
  `ime.continuous_dictation`。
- 新增 `ime.continuous_hotkey`（默认 `Super+Alt+R`）：IBus
  `ProcessKeyEvent` 内的按下/松开开关；自动重复抑制。
- 新增 `ime.continuous_apps`：默认 GNOME Text Editor、LibreOffice Writer、
  Thunderbird；配置校验拒绝终端身份；空列表拒绝所有应用。
- 连续会话：一次采集、强制 VAD、每 `asr.endpoint_silence_ms` 自动提交
  一句、无整段时长上限；第二次按键排空并提交最后一句后回 `Idle`。
- 采集/提交解耦的有界队列；溢出显式报错；VAD 切分点尾部交给下一句。
- AT-SPI 前台应用监视器：GNOME Wayland 下用应用根名称替代
  `gnome-shell` 客户端名；应用切换取消会话；未知身份失败关闭。
- 删除 `ime.allow_terminal`；终端、密码/PIN、PRIVATE/HIDDEN_TEXT 永久
  排除。
- 设置窗口改为快捷键文本框 + 白名单文本框；热更新分类、示例配置、
  README、ADR、F-11 同步。

**非范围**

- 单手鼠标操作/鼠标侧键/宏（独立输入模式，未实现）。
- XDG GlobalShortcuts portal 或合成器全局抓键。
- 终端听写（永久取消）。
- 整段会话硬上限（按用户会议要求改为有界队列）。

**触达文件**

- `crates/wrone-foundation/src/apps.rs`、`config.rs`、`ipc.rs`、
  `contracts.rs`
- `crates/wrone-ime/src/{lib,service,main,atspi}.rs`
- `crates/wrone-ime/tests/focus_dictation_dbus.rs`
- `crates/wrone-core/src/{pipeline,runtime,config_apply,daemon}.rs`
- `crates/wrone-audio/src/vad.rs`
- `crates/wrone-ui/src/settings/{form,gtk_ui}.rs`
- `framework/docs/adr/ADR-013-*.md`、`ADR-019-*.md`、`ADR-020-*.md`
- `framework/freeze/FROZEN-baseline.yaml`、`README.md`、`CHANGELOG.md`、
  `packaging/config.toml.example`

**验收断言**

1. 聚焦任意输入框（包括白名单应用）不发送 `StartDictation`、不开麦。
2. `Super+Alt+R` 第一次按下/松开发送
   `StartDictation { mode: Continuous }`；第二次发送 `StopDictation`；
   按住产生的自动重复不重复切换。
3. 连续会话每句提交后回到 `Listening`，可提交至少两句；第二次按键后
   最后一句提交并回到 `Idle`。
4. 非白名单应用、终端、PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 上下文拒绝快捷
   键；终端条目被配置校验拒绝。
5. 焦点切换到另一上下文/应用、`FocusOut`、`Disable`、`Reset` 会取消并
   丢弃未提交文本；应用切换（AT-SPI 观测）同样取消。
6. 连续模式在 `audio.vad_enabled=false` 时仍按停顿切句；60 s 单句上限
   只结束当前句；采集队列溢出显式报错。
7. VAD 切分点之后的采样归属下一句，回归测试通过。
8. `ime.continuous_hotkey`/`ime.continuous_apps` 热更新分类与设置窗口
   往返保存通过。
9. `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets
   -- -D warnings`、`cargo test --workspace`、`bash scripts/verify-all.sh`
   全部 PASS；`bash scripts/verify-card.sh W-040` 无 FAIL。
10. 真实 GNOME Wayland（KVM guest）：快捷键投递、AT-SPI 识别、多句提交、
    第二次按键收尾、终端/非白名单拒绝。2026-12-13 已在独立 KVM guest
    完成 10/10 PASS（含密码框、应用切换、长会话与 a11y 失败关闭）。

**验证命令**

```bash
RUSTUP_TOOLCHAIN=stable cargo fmt --all -- --check
RUSTUP_TOOLCHAIN=stable cargo clippy --workspace --all-targets -- -D warnings
RUSTUP_TOOLCHAIN=stable cargo test --workspace
RUSTUP_TOOLCHAIN=stable cargo check -p wrone-ui --features gui
bash scripts/verify-all.sh
bash scripts/verify-card.sh W-040
# 需要桌面会话；不在无头门禁中运行：
cargo test -p wrone-ime --lib atspi -- --ignored --nocapture
```

**证据**

- `framework/evidence/W-040/README.md`：范围、设计、宿主复现步骤与结果。
- `framework/evidence/W-040/verify.sh`：有界自动断言。
- `framework/evidence/W-040/logs/`：有界门禁、宿主 AT-SPI 实时读取日志，
  以及 `kvm-20261213/` 的真实 KVM 10 项结果与驱动日志；截图按公开仓
  媒体排除规则不提交，哈希见 `framework/evidence/W-040/kvm/SHA256SUMS`。
- `framework/evidence/W-040/qa-review.md`、`sec-review.md`：非作者复核。

---

## 附录：状态汇总

| 卡 | owner | 状态 |
|---|---|---|
| W-001 | ARCH | DONE |
| W-002 | ARCH | DONE |
| W-003 | ARCH | DONE |
| W-004 | IME | DONE |
| W-005 | IME | DONE |
| W-006 | VOICE | DONE |
| W-007 | VOICE | DONE |
| W-008 | VOICE | DONE |
| W-009 | VOICE | BLOCKED |
| W-010 | LLM | DONE |
| W-011 | LLM | DONE |
| W-012 | TTS | DONE |
| W-013 | TTS | DONE |
| W-014 | ARCH | DONE |
| W-015 | ARCH | DONE |
| W-016 | UI | DONE |
| W-017 | UI | DONE |
| W-018 | UI | DONE |
| W-019 | QA | DONE |
| W-020 | QA | DONE |
| W-021 | QA | DONE |
| W-022 | UI | DONE |
| W-023 | QA | DONE |
| W-024 | UI | DONE（物理 Wayland RC 验收；`NOT_RUN=0`） |
| W-025 | UI | DONE（物理登录/自启/journal；IBus 提交归 W-023） |
| W-026 | QA | DONE |
| W-027 | ARCH | DONE |
| W-028 | QA | IN_PROGRESS（等待 GA 制品 8 h soak 与 GA 包图形场景复跑；2 h soak、25/25 故障用例、4/4 图形 VM 已 PASS） |
| W-029 | UI | DONE |
| W-030 | QA | DONE |
| W-031 | TTS | DONE（首包 `NOT_RUN`；`high` 非默认） |
| W-032 | QA | DRAFT |
| W-033 | ARCH | CANCELLED（被 ADR-013 取代） |
| W-034 | IME | DONE |
| W-035 | QA | DONE |
| W-036 | ARCH | DONE |
| W-037 | UI | DONE（有界断言；原始选中文本断言 NOT_RUN） |
| W-038 | IME | SUPERSEDED（由 W-040/ADR-020 取代） |
| W-039 | UI | DONE（卸载完整性；自测、打包接线与宿主清理 PASS） |
| W-040 | IME | DONE（快捷键连续听写 + 应用白名单；门禁绿色，KVM 验收 10/10 PASS） |
| W-041 | IME | DONE（浮窗单句/连续听写；ADR-021；KVM 断言 1–18 PASS，两个环境项 NOT_RUN） |

---

## W-041 浮窗单句/连续听写（移除快捷键）

- owner：IME（UI 协作；QA/SEC 复核）
- 状态：DONE（2026-12-14；ADR-021 Accepted；有界门禁 PASS=24 FAIL=0
  NOT_RUN=4；真实 GNOME Wayland KVM 断言 1–18 PASS。LibreOffice/
  Thunderbird 未安装、托盘图标无 StatusNotifierWatcher，均 `NOT_RUN`；
  独立第三方签字不可得）
- 依赖：W-040（连续听写、白名单、焦点守卫）
- 分支：`feat/w-041-floating-dictation-bar`
- ADR：`framework/docs/adr/ADR-021-floating-dictation-bar.md`

## 范围

- 在 Wrone 为当前 IBus 引擎且输入框聚焦时，用 IBus lookup table 显示
  两行浮窗：
  - 第一行：`▶ 开始听写` / `■ 停止听写`，选中高亮、较宽；
  - 第二行：`☐ 连续` / `☑ 连续`，小号复选框，只有连续可用时显示。
- 新增 `DictationMode::Single`：强制 VAD，一句自动停、提交；也支持
  用户点停止提前收尾。
- 单句不检查 `ime.continuous_apps`；终端、非白名单应用、普通输入框都可用。
- PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 字段也允许单句，但走 raw 模式：
  不发送 partial preedit、不经过 LLM、不写转写历史，只提交最终 ASR 原文；
  浮窗只显示开始/停止，不显示连续行。
- 连续仍走 `DictationMode::Continuous`，只在白名单应用、非终端、非
  PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 时显示勾选。
- 连续勾选每次重置为关闭；取消勾选等同停止。
- 移除 `ime.continuous_hotkey` 及 `Super+Alt+R` 的引擎处理、设置 UI、
  配置示例和文档；旧 TOML 忽略该键。
- 浮窗点击只接受标准左键；校验 `ibus-daemon`（当前 `org.freedesktop.IBus`
  所有者）发送者、当前焦点、浮窗可见性；忽略启动/收尾中的重复点击与
  迟到点击。
- 浮窗只在 Wrone 已是当前输入法时出现；不做自动切换/恢复输入法。
- 托盘不提供单句/连续启动入口，避免绕过 IME 策略。

## 非范围

- GNOME Shell 扩展、`wlr-layer-shell`、XWayland override-redirect 窗口。
- 自动 `SetGlobalEngine` 切换/恢复输入法。
- 连续勾选持久化、浮窗位置/自动隐藏偏好。
- 侧键、宏键、触摸板手势、托盘手势。
- 终端连续听写（仍永久排除）。
- 纯键盘启动入口/a11y 替代方案（已知缺口，后续任务/GFI）。

## 触达文件

- `crates/wrone-foundation/src/ipc.rs`：`DictationMode::Single`；
  `StartDictation { mode, raw }`（`raw` 带 serde 默认 false）及往返测试。
- `crates/wrone-foundation/src/config.rs`：删除 `continuous_hotkey`；
  `ImeConfig`/校验/默认值/测试更新；旧 TOML 兼容。
- `crates/wrone-foundation/src/apps.rs`：删除 `parse_hotkey_letter` 及测试
  （若不再被其他调用方使用）。
- `crates/wrone-ime/src/lib.rs`：浮窗状态、单句/连续启动、勾选重置、
  左键/迟到点击过滤、焦点取消、移除快捷键状态；敏感内容识别与 raw 标记；
  raw 会话不发送 `UpdatePreedit`。
- `crates/wrone-ime/src/service.rs`：`IBusLookupTable` 序列化、
  `UpdateLookupTable`/`HideLookupTable`/`UpdateAuxiliaryText` 效果、
  `CandidateClicked` 订阅与 sender 校验。
- `crates/wrone-ime/src/main.rs`：策略加载不再读取 hotkey；测试更新。
- `crates/wrone-ime/tests/focus_dictation_dbus.rs`：浮窗 D-Bus 集成测试。
- `crates/wrone-core/src/runtime.rs`：`Single` 强制 VAD、一句结束、
  停止收尾；raw 会话跳过 LLM/历史；既有 continuous 测试保持。
- `crates/wrone-core/src/pipeline.rs`：raw 路径复用现有状态迁移，但跳过
  `rewrite_or_passthrough` 与 `record_history`，`FinalText.used_llm=false`。
- `crates/wrone-core/src/daemon.rs`：`StartDictation { mode: Single, raw }`
  路由与测试；`DictationOperations::start_dictation` 签名更新。
- `crates/wrone-core/src/config_apply.rs`：热更新字段从 8 个改为 7 个；
  删除 hotkey 合并/测试。
- `crates/wrone-ui/src/settings/{form,gtk_ui}.rs`：删除快捷键输入框；
  更新连续白名单说明。
- `crates/wrone-ui/src/tray/*`：确认无听写启动入口（只保留状态/朗读）。
- `packaging/config.toml.example`、`README.md`、`CHANGELOG.md`、
  `RELEASE-NOTES.md`：入口/快捷键/浮窗说明。
- `framework/freeze/FROZEN-baseline.yaml`：F-09/F-11 修订。
- `framework/docs/adr/ADR-020-continuous-shortcut-and-app-allowlist.md`：
  标注第 2 节被 ADR-021 取代。
- `framework/evidence/W-041/`：证据与 KVM 验收索引。

## 验收断言

1. Wrone 为当前 IBus 引擎时，聚焦任意文本输入框会出现两行浮窗；
   不点击不发送 `StartDictation`、不开麦。
2. 未勾连续点“开始”发送 `StartDictation { mode: Single, raw: false }`
   （普通字段）；说一句后强制 VAD 自动停止、提交、按钮回“开始”；
   点“停止”可提前收尾。
3. 单句在终端、非白名单应用、普通输入框都可用；连续行在这些地方隐藏。
4. PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 字段可单句，但发送
   `StartDictation { mode: Single, raw: true }`；不产生 `UpdatePreedit`
   效果；不调用 LLM；`privacy.retain_history=true` 时也不写历史；
   `FinalText` 等于 ASR 原文；连续行隐藏。
5. 连续行只在前台应用匹配 `ime.continuous_apps`、非终端、非
   PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 时显示；勾选后点“开始”发送
   `Continuous`；每句提交后回到监听；点“停止”或取消勾选后收尾回 Idle。
6. 连续勾选在新焦点/`FocusOut`/`Disable`/`Reset`/单句结束/连续停止/
   错误/应用切换后为关闭。
7. 浮窗点击只接受 `button == 1`、无修饰键；中键/右键/侧键/宏键忽略；
   `CandidateClicked` 不是来自当前 `org.freedesktop.IBus` 所有者（由
   `ibus-daemon` 转发）时忽略；浮窗已隐藏或焦点 epoch 已变化时忽略。
8. `Super+Alt+R` 不再启动/停止听写；`ime.continuous_hotkey` 从配置、
   设置 UI、示例和文档移除；旧 TOML 仍能加载。
9. 托盘没有单句/连续启动入口；CLI 诊断入口不作为产品路径。
10. 焦点切换/`FocusOut`/`Disable`/`Reset`/应用切换取消并丢弃迟到文本；
    现有 epoch/`CurrentInputContext` 提交守卫不回归。
11. `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets
    -- -D warnings`、`cargo test --workspace`、`bash scripts/verify-all.sh`
    全部 PASS；`bash scripts/verify-card.sh W-041` 无 FAIL。
12. 真实 GNOME Wayland KVM：浮窗出现/点击/单句自动提交/连续多句/
    取消勾选/停止/终端/非白名单/敏感字段 raw/快捷键失效/托盘无绕过，
    全部有截图或日志证据（截图按媒体排除规则不提交）。

## 验证命令

```bash
RUSTUP_TOOLCHAIN=stable cargo fmt --all -- --check
RUSTUP_TOOLCHAIN=stable cargo clippy --workspace --all-targets -- -D warnings
RUSTUP_TOOLCHAIN=stable cargo test --workspace
RUSTUP_TOOLCHAIN=stable cargo check -p wrone-ui --features gui
bash scripts/verify-all.sh
bash scripts/verify-card.sh W-041
```

真实桌面验收复用 `framework/evidence/W-040/kvm/` 的 QEMU/GNOME Wayland
harness；新增鼠标点击桥（QMP 绝对坐标）与浮窗截图/OCR/提交断言。

## 证据

- `framework/evidence/W-041/README.md`：范围、设计、复现步骤、结果。
- `framework/evidence/W-041/verify.sh`：有界自动断言。
- `framework/evidence/W-041/logs/`：门禁与 KVM 日志。
- 截图按公开仓媒体排除规则不提交，哈希入 `SHA256SUMS`。
- `qa-review.md`、`sec-review.md`：非作者复核。
