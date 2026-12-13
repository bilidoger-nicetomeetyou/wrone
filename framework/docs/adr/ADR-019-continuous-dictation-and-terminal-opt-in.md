# ADR-019：连续听写与终端显式开关

- 状态：Superseded（由 ADR-020 取代；终端显式开关被移除，连续模式改为
  快捷键开关，禁止聚焦自动录音）
- 日期：2026-11-27
- 决策者：ARCH、IME
- 产品确认：用户，2026-11-27
- 修订：ADR-013 第 2、4、5 节及 F-11 替代条款中的 TERMINAL 与“每次聚焦
  只处理一句话”部分
- 关联冻结面：F-03、F-04、F-09、F-10、F-11
- 关联任务卡：W-038

## 背景

v1.0.0 按 ADR-013 实现“每次聚焦只处理一句话”：`FinalText` 提交后引擎清空
`dictation_active`，只有再次收到 `FocusIn` 才创建新的待启动项。宿主实测
（2026-11-26，GNOME Text Editor + `wrone` IBus 引擎）确认一句话可以提交，
但提交后必须把焦点移出再移回才能说下一句。用户明确要求连续听写。

同一实测还确认：`IBUS_INPUT_PURPOSE_TERMINAL` 被 ADR-013 无条件排除；用户
希望在有风险提示、默认关闭的前提下，允许在 Ptyxis / GNOME Terminal 等图形
终端中显式开启语音输入。纯文本 TTY 仍不支持，因为 IBus 不参与该界面。

本 ADR 只改变 IME 的准入与再启动策略。ASR/LLM/TTS 流水线、IBus 提交路径、
焦点安全校验和隐私默认值不变。

## 决策

### 1. 连续听写（默认开启）

- 新增 `ime.continuous_dictation`，默认 `true`。
- 只有同时满足以下条件才在提交后自动再启动：
  1. 本次会话由聚焦触发（`DictationMode::Focus`）；
  2. `FinalText` 非空且已通过焦点/epoch 校验；
  3. 同一 `input_context_path` 仍保持焦点；
  4. 引擎仍是当前选中的 `wrone` IBus 引擎；
  5. 该上下文的 `ContentType` 在启动时仍被允许。
- 再启动仍走既有 `Request::StartDictation { mode: Focus }`；不新增 IPC
  字段，daemon 与 engine 同包发布。
- 再启动在 daemon 报告 `StateChanged(Idle)` 后发出，避免与
  `Committing`/`Finishing` 状态竞态。
- 空文本、错误、`FocusOut`/`Disable`/`Reset`、手动 `Toggle` 会话、以及
  非 `Idle` 的迟到状态都不会再启动。
- 既有 3 s 无语音预算不变：提交后若 3 s 内没有新的语音，会话结束并回到
  `Idle`，不会无限循环开麦；用户再次聚焦即可继续说。这是“连续说多句”，
  不是“永久占用麦克风”。
- 失败关闭：策略关闭、焦点变化、上下文不再允许时立即停止再启动。

### 2. 终端听写（默认关闭，显式开启）

- 新增 `ime.allow_terminal`，默认 `false`。
- `false` 时行为与 v1.0.0 完全一致：`TERMINAL` purpose 不启动听写。
- `true` 时仅放开 `IBUS_INPUT_PURPOSE_TERMINAL`。以下情况仍然禁止：
  - `IBUS_INPUT_PURPOSE_PASSWORD(8)`；
  - `IBUS_INPUT_PURPOSE_PIN(9)`；
  - `hints & (PRIVATE(2048) | HIDDEN_TEXT(4096)) != 0`；
  - `ContentType` 在启动后才到达且判定为排除时，立即 `Cancel` 并丢弃。
- 终端内的风险必须明示：语音转写会作为普通文本提交到 shell，可能触发
  `sudo` 提示、删除命令或任意命令执行。Wrone 不解析 shell 语义，也不对
  终端内容做命令白名单。该开关只能由用户在设置窗口或
  `wrone config set ime.allow_terminal true` 中主动打开。
- 客户端可以不上报 `ContentType`。不上报时按 `FREE_FORM` 处理；
  `ime.allow_terminal` 只覆盖显式上报 `TERMINAL` 的上下文，不能承诺
  “所有终端都已纳入控制”。纯文本 TTY 无法使用 IBus，仍不在支持范围。

### 3. 配置读取与生效

- 引擎进程启动时读取 `~/.config/wrone/config.toml`；读取失败时记录告警并
  使用默认策略，不阻止引擎启动。
- 引擎每 2 s 检查配置文件元数据（mtime + size），变化时重新解析并在
  下一个 D-Bus 事件前应用。`ime.*` 修改不需要重启 IBus 或 daemon。
- `ime.continuous_dictation`、`ime.allow_terminal` 列入 ADR-015 的热更新
  字段，`ConfigApplied.applied` 会如实报告；daemon 不直接使用这两个值，
  但 `GetConfig` 必须反映当前已生效文件。
- 已开始的会话不追溯改变策略；下一次再启动或下一次聚焦使用新值。

### 4. 与 ADR-013 的关系

- ADR-013 第 2 节的 `purpose ∈ {PASSWORD, PIN, TERMINAL}` 改为：
  `PASSWORD`/`PIN` 永久排除；`TERMINAL` 由 `ime.allow_terminal` 控制。
- ADR-013 第 4、5 节中“每次聚焦只处理一句话”由本 ADR 的连续再启动取代；
  其余焦点安全、epoch、`CurrentInputContext` 查询和失败关闭条款不变。
- F-11 的冻结条款按本 ADR 修订（见下）。除 TERMINAL 准入外，F-11 的
  其余文字不变。

### 5. F-11 修订文本

原句：

> ContentType 必须按输入上下文 id 隔离；PASSWORD/PIN/TERMINAL 或含
> PRIVATE/HIDDEN_TEXT hint 时不得启动……

改为：

> ContentType 必须按输入上下文 id 隔离；PASSWORD/PIN 或含
> PRIVATE/HIDDEN_TEXT hint 时不得启动；TERMINAL 仅当
> `ime.allow_terminal=true` 时允许，且该开关默认关闭、必须在设置或配置中
> 显式开启；启动后才到达的排除值必须立即取消并丢弃。连续再启动仅允许在
> 同一焦点、同一允许上下文、非空提交且 daemon 回到 Idle 后发生；空文本、
> 错误、焦点失效或策略关闭时必须停止。

## 配置契约变更

| 键 | 类型 | 默认 | 热更新 | 说明 |
|---|---|---|---|---|
| `ime.continuous_dictation` | bool | `true` | 是 | 提交后在同一焦点继续听写 |
| `ime.allow_terminal` | bool | `false` | 是 | 允许 `TERMINAL` purpose |

旧配置不需要迁移：`#[serde(default)]` 会补上 `[ime]`，缺失时使用默认值。
`wrone config list` 自动显示新键；`wrone config set` 的布尔推断无需改动。
这两个键不加入 `FROZEN-baseline.yaml` 的 `contracts.config.keys_frozen`
（该列表是最小冻结集，不是完整键表）。

## 后果

- 用户在同一输入框可以连续口述多句，不必每句重新聚焦；长停顿超过 3 s
  后仍需重新聚焦，这是隐私与麦克风占用的折中。
- 终端听写有明确的命令执行风险；默认关闭，开启后风险由用户承担，并在
  设置窗口、README、发布说明中提示。
- 允许终端后，密码仍可能因为客户端不上报 `ContentType` 而无法识别；
  该已知边界继续按 ADR-013 披露，不因本 ADR 消失。
- 引擎每 2 s 只做一次元数据检查，配置未变时不解析文件；不引入推理或
  阻塞 D-Bus 回调。
- 版本从 1.0.0 升至 1.0.1；冻结的 1.0.0 制品不修改、不重签。

## 备选方案（未采用）

| 方案 | 未采用原因 |
|---|---|
| 每次提交后无条件重开麦直到焦点离开 | 无语音时会造成无限循环开麦，违背 F-03 最小采集 |
| 把 3 s 无语音预算改成永久 | 麦克风长期占用，隐私与功耗不可接受 |
| 终端默认开启 | 会把 `sudo` 密码、删除命令等直接送进 shell，风险不可接受 |
| 只改配置不改代码 | v1.0.0 没有连续再启动或终端开关的实现 |
| 纯文本 TTY 支持 | IBus 不参与 TTY，唯一替代是 uinput/剪贴板注入，违反 F-01 |

## 验证

- `crates/wrone-ime/src/lib.rs` 单元测试覆盖：正常再启动、关闭策略不
  再启动、空文本不重启、焦点丢失取消、手动 Toggle 不重启、终端显式
  策略、终端仍排除密码/PIN/隐藏文本、非 Idle 状态不重启。
- `crates/wrone-ime/src/main.rs` 单元测试覆盖配置到策略的映射。
- `crates/wrone-core/src/config_apply.rs` 覆盖两个 `ime.*` 键的热更新分类
  与合并。
- `crates/wrone-ui/src/settings/form.rs` 覆盖设置草稿往返与新增分组。
- 真实宿主验收（W-038）：GNOME Text Editor 连续两句提交；Ptyxis 在
  `allow_terminal=false` 时不开麦，设为 `true` 后开麦并能提交；密码框
  仍不开麦。

## 签字

| 角色 | 结论 | 日期 | 备注 |
|---|---|---|---|
| 用户/产品 | 已确认 | 2026-11-27 | 要求连续听写；接受终端显式开启、默认关闭 |
| ARCH | 已起草并实现 | 2026-11-27 | 负责冻结面与集成 |
| QA | 复核中 | 2026-11-27 | 以 W-038 证据与门禁为准 |
| SEC | 复核中 | 2026-11-27 | 重点复核终端命令注入风险与默认关闭 |

**生效状态**：产品与 ARCH 已确认；QA/SEC 复核完成并在
`framework/evidence/W-038/` 落盘后，F-11 修订才视为最终生效。
