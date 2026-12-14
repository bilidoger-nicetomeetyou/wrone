# ADR-020：快捷键开关的连续听写与应用白名单

- 状态：Superseded（2026-12-14，第 2 节快捷键入口与第 4 节连续入口由 ADR-021 取代；连续采集/白名单/焦点守卫仍有效）
- 日期：2026-12-13
- 决策者：ARCH、IME、SEC
- 产品确认：用户，2026-12-13
- 取代：ADR-013 第 1、2、4、5 节与 ADR-019 全部
- 关联冻结面：F-01、F-03、F-04、F-09、F-10、F-11
- 关联任务卡：W-040（承接 W-038 的分支）

## 背景

ADR-013/ADR-019 让“焦点进入输入框”自动开麦，并在同一焦点内逐句重新开麦。
真实宿主使用后，用户明确表示该行为不可接受：

1. 只要点进任意文本框就会录音，无法预测、也无法单手快速停止；
2. 连续模式没有整段会话上限，但停止依赖再次聚焦或 3 秒静音，长会议中
   麦克风实际一直开着；
3. 终端听写开关会把语音送进 shell，风险过高；
4. 用户希望只有自己批准的应用可以使用语音输入，并且用
   `Win/Super+Alt+字母` 一键切换。

用户同时要求：“按下松开开始，再次按下松开结束提交”。即快捷键是开关，
不是按住说话；第二次按下后要把最后一句说完、提交并关闭麦克风。用户还
明确区分“单手鼠标操作”和“连续录音输入”是两种不同的输入方式，本 ADR
只处理后者，不假设鼠标侧键、宏或手势存在。

## 决策

### 1. 取消聚焦自动录音

- 删除 `DictationMode::Focus` 和所有由 `FocusIn`/`FocusInId` 启动录音的
  路径。焦点事件只用于三件事：记录当前应用/上下文、取消不属于新焦点的
  会话、阻止向新焦点提交旧文本。
- `DictationMode` 保留 `Toggle`（托盘/旧接口手动开关）、`PushToTalk`
  和新的 `Continuous`。IPC 协议版本不变；daemon 与引擎同包发布。
- 托盘不再提供新的连续听写入口；快捷键是唯一的产品入口。诊断用的
  `Toggle` 模式保留给既有 CLI/测试，不改变其语义。

### 2. 快捷键语义

- 新配置 `ime.continuous_hotkey`，默认 `Super+Alt+R`。只接受
  `Super`/`Win`/`Meta`/`Mod4` + `Alt`/`Mod1` + 一个 ASCII 字母；大小写、
  空格和重复修饰键按严格规则处理，非法值在配置校验时拒绝。
- 快捷键由 Wrone 的 IBus 引擎在 `ProcessKeyEvent` 中识别，不注册 XDG
  `GlobalShortcuts` portal，也不依赖合成器全局抓键。前提是 Wrone 为当前
  IBus 引擎；切换到其他输入法时快捷键不生效，这是有意的最小权限设计。
- 第一次“按下→松开”启动连续会话；第二次“按下→松开”停止并提交最后一句。
  按键按下期间的自动重复被吞掉，必须松开后才能再次切换，避免长按导致
  麦克风快速开关。
- 非白名单应用、终端、密码/PIN/隐藏文本字段、非空闲流水线状态下，快捷键
  被忽略，不弹错误、不开麦。

### 3. 连续会话语义

- 一次连续会话只打开一次采集流，麦克风保持开启，直到用户第二次按快捷键
  或发生取消条件（焦点/应用切换、排除字段、错误、采集失败）。
- 连续模式强制启用 VAD，即使 `audio.vad_enabled=false`。每个
  `asr.endpoint_silence_ms`（默认 600 ms）停顿切分一句；切分点之后的采样
  必须交给下一个检测器，禁止静默丢弃。
- 每句独立执行流式 ASR、可选 LLM 改写和提交；一句提交后流水线回到
  `Listening`，不释放单飞槽位，下一句继续使用同一采集流。
- 没有整段会话时长上限，可覆盖会议长度的连续使用。单句仍受
  `audio.max_recording_seconds`（默认 60 s）约束；达到上限会结束当前句并
  继续下一句，不结束整段会话。
- 采集泵与提交循环解耦：提交上一句时继续读取音频，避免麦克风停顿。
  两者之间是有界队列；队列溢出必须以显式错误中止会话，禁止静默丢音频。
  当前上限为 8192 个 20 ms chunk（约 164 s），足以覆盖一次 LLM 提交，
  同时给出明确的内存边界。
- 第二次按快捷键后，停止读取、排空已排队音频、对最后一句执行
  `finish()`/提交，然后回到 `Idle` 并关闭麦克风；最后一句为空时不提交。
- 空转写不提交；单句失败按既有错误路径结束会话并通知用户。会话结束的
  `Idle` 是唯一终态，中间句不会把引擎误判为会话结束。

### 4. 应用白名单

- 新配置 `ime.continuous_apps`，默认包含 GNOME Text Editor、LibreOffice
  Writer 与 Thunderbird 的原生名、Flatpak ID 及 LibreOffice 二进制名。
  用户可以在设置窗口或 `wrone config set` 中增删；空列表拒绝所有应用。
- 只有以下条件同时满足才允许启动：
  1. 当前焦点属于 Wrone 引擎，且 `ContentType` 允许；
  2. 前台应用身份与 `ime.continuous_apps` 中某项精确匹配（忽略大小写）；
  3. 该身份不是终端。
- 终端身份永久排除：`ptyxis`、`gnome-terminal`、`kgx`、`xterm`、`kitty`、
  `alacritty`、`wezterm`、`konsole`、`foot` 等（完整列表见
  `crates/wrone-foundation/src/apps.rs`）。配置校验直接拒绝把终端写入
  `continuous_apps`，不提供“默认关闭但可开启”的开关。
- `PASSWORD`、`PIN` 以及含 `PRIVATE`/`HIDDEN_TEXT` hint 的字段永久排除，
  与白名单无关。启动后才到达的排除 `ContentType` 必须立即取消并丢弃。
- 应用身份来源：
  - IBus 明确给出命名客户端时（`gtk4-im:<program>`、`gtk3-im:<program>`、
    Flatpak ID、可执行文件路径），直接使用 `FocusInId` 的 client；
  - GNOME Wayland 对所有 Wayland 文本输入上报 `gnome-shell`，此时使用
    AT-SPI 观测到的前台应用根名称；
  - 两者都不可用时失败关闭，不使用 `gnome-shell`/`Qt`/`xim` 等占位名匹配。
- AT-SPI 监视器只读取应用名和 `ACTIVE` 状态位，不读取文本、
  输入值或选区。默认每 250 ms 查询一次；连接失败、注册表为空或没有
  活动窗口时发布空身份，引擎按“未知”处理。
- 会话开始时记录当时的应用身份。若会话期间前台应用变化（包括变成未知或
  终端），立即发送 `Cancel`、清空预编辑并关闭麦克风；不允许跨应用提交。
  若 AT-SPI 同时报告多个 `ACTIVE` 应用（切换瞬间常见），身份视为不唯一，
  启动请求被拒绝、活动会话立即取消。焦点切换仍按 ADR-013 的
  epoch/`CurrentInputContext` 规则独立取消。

### 5. 配置读取与生效

- `ime.continuous_hotkey` 与 `ime.continuous_apps` 列入 ADR-015 热更新
  字段；daemon 的 `SetConfig` 会报告为已应用。`wrone-ibus` 继续每 2 s
  检查配置文件 mtime/size 并热加载策略。
- 删除 `ime.continuous_dictation` 与 `ime.allow_terminal`。旧配置文件中的
  这两个键会被 TOML 反序列化忽略，不会恢复旧行为；终端听写没有替代开关。
- 配置校验拒绝非法快捷键格式、超过 64 个应用、长度不在 1..=128 的条目、
  控制字符，以及任何终端身份。

## F-11 修订文本

原句（ADR-019 修订版）：

> 自动听写仅由 Wrone 为当前 IBus 引擎时的 FocusInId/FocusIn 触发；禁止任何
> 全局快捷键……TERMINAL 仅当 `ime.allow_terminal=true` 时允许……

改为：

> 禁止焦点触发自动录音。连续听写仅允许用户在 Wrone 为当前 IBus 引擎时
> 按下并松开配置的 Super/Win+Alt+字母快捷键开启；再次按下并松开必须停止
> 采集、提交最后一句并关闭麦克风。连续会话保持麦克风开启，每个 VAD 停顿
> 自动提交一句；无整段会话时长上限，单句受 `audio.max_recording_seconds`
> 约束；采集队列溢出必须显式报错并中止，禁止静默丢音频。仅
> `ime.continuous_apps` 中的应用可以启动；终端身份永久排除，即使写入配置
> 也无效；PASSWORD/PIN 或含 PRIVATE/HIDDEN_TEXT hint 时不得启动。
> ContentType 必须按输入上下文 id 隔离；启动后才到达的排除值必须立即取消
> 并丢弃。焦点切换、应用切换、FocusOut/Disable/Reset 必须取消并丢弃未
> 提交文本。全局引擎模式下每次 CommitText 前必须查询
> CurrentInputContext 并与当前焦点上下文比对；不一致、无焦点、查询失败或
> 超过 250 ms 未响应即丢弃。该残余按次数有界（每次听写最多一个已生成的
> final 文本），时间窗无硬实时上界，不得宣称绝对零跨应用提交。

F-11 标题同步改为“连续听写快捷键与焦点安全”。

## 配置契约变更

| 键 | 类型 | 默认 | 热更新 | 说明 |
|---|---|---|---|---|
| `ime.continuous_hotkey` | string | `Super+Alt+R` | 是 | 开关连续听写的 IBus 引擎快捷键 |
| `ime.continuous_apps` | string[] | 编辑器/Writer/Thunderbird | 是 | 允许启动的应用身份；终端永久排除 |

删除：

| 键 | 原因 |
|---|---|
| `ime.continuous_dictation` | 连续模式改由快捷键显式开关，不再自动再启动 |
| `ime.allow_terminal` | 终端听写永久取消 |

这两个键不属于最小冻结键表；删除后旧 TOML 仍可加载。新键也不加入
`FROZEN-baseline.yaml` 的 `contracts.config.keys_frozen`。

## 后果

### 正面

- 麦克风不再因为点进输入框而自动开启；用户对开始/结束有明确控制。
- 会议长度使用不受整段时限影响；每句延迟提交，最后一句在第二次按键后
  立即收尾。
- 终端 shell 注入面被彻底移除；白名单限制到用户批准的应用。
- 单句处理和采集解耦，提交期间不丢麦克风音频；溢出边界明确。

### 代价与已知边界

- 快捷键依赖 Wrone 为当前 IBus 引擎，且依赖 GNOME/合成器把
  `Super+Alt+字母` 送到 IBus `ProcessKeyEvent`。被系统占用的组合需要在
  `ime.continuous_hotkey` 中改字母；真实宿主投递尚未在本机验证。
- AT-SPI 是 GNOME Wayland 下识别前台应用的必要条件。关闭辅助功能总线、
  应用不暴露 AT-SPI 根节点或注册表暂时不可用时，连续模式失败关闭；此时
  只能用命名客户端（X11、设置 `GTK_IM_MODULE=ibus` 的 GTK 应用）。
- LibreOffice 的 AT-SPI 应用名只有 `soffice`/`soffice.bin`，无法区分
  Writer、Calc、Impress 等同进程模块；默认白名单因此会允许整个
  LibreOffice 套件，而不是仅 Writer。要只允许 Writer，需要额外的窗口级
  身份（本 ADR 未实现）。
- 250 ms 轮询在极端快速切换应用时可能短暂滞后；应用切换一旦被观测到就
  取消会话。IBus 焦点切换本身仍会立即取消。
- 单句上限仍可能截断超长句；这是既有 `audio.max_recording_seconds` 语义，
  不是整段会话上限。
- 单手鼠标操作是独立的输入模式，本 ADR 不提供、不假设鼠标侧键或宏。

## 备选方案（未采用）

| 方案 | 未采用原因 |
|---|---|
| 继续用焦点触发，只加静音超时 | 无法解决“点进输入框就录音”的核心投诉 |
| XDG GlobalShortcuts portal 全局热键 | 与宿主 GNOME 快捷键冲突，ADR-002 已废弃；且需要额外权限 |
| 按住说话（Push-to-Talk） | 用户要求“按下松开开始，再次按下松开结束”，不是按住 |
| 用托盘菜单开关 | 需要鼠标移动到托盘，违背单手快速开关的目标 |
| 解析 D-Bus 信号发送者 PID 识别应用 | `FocusInId` 由 ibus-daemon 调用，发送者是 daemon，不是前台应用 |
| 读取 GNOME Shell Introspect 窗口列表 | GNOME 50 对非 portal 客户端返回 `AccessDenied` |
| 允许终端但默认关闭 | 用户明确要求终端永久排除，避免 shell 注入 |
| 整段会话硬上限 | 会议场景需要长时间使用；改为有界采集队列 + 显式溢出错误 |
| 丢弃 VAD 切分点之后的 chunk 尾部 | 会静默丢失下一句开头；已改为按 `Detection::consumed` 切分 |

## 验证

- `crates/wrone-foundation/src/apps.rs`：快捷键解析、终端识别、白名单精确
  匹配、空列表失败关闭。
- `crates/wrone-foundation/src/config.rs`：默认值、非法快捷键、终端条目、
  条目长度/数量限制。
- `crates/wrone-ime/src/lib.rs`：焦点不启动、快捷键启动/停止、自动重复、
  多句保持、应用切换取消、终端/密码/隐藏文本拒绝、AT-SPI 身份优先。
- `crates/wrone-ime/src/atspi.rs`：`ACTIVE` 状态位单元测试；
  `live_registry_reports_the_active_application` 为需要桌面的手工验收。
- `crates/wrone-ime/tests/focus_dictation_dbus.rs`：16 个 D-Bus 集成测试，
  覆盖快捷键、停止、焦点取消、提交守卫和容量上限。
- `crates/wrone-core/src/pipeline.rs` / `runtime.rs`：连续会话状态迁移、
  每句提交、强制 VAD、静音空闲、停止收尾、队列溢出。
- `crates/wrone-audio/src/vad.rs`：切分点尾部归属下一检测器的回归测试。
- `crates/wrone-core/src/config_apply.rs`：新键热更新分类与合并。
- `crates/wrone-ui/src/settings/*`：快捷键与白名单的往返保存。
- 真实 GNOME Wayland（KVM guest）验收：快捷键投递、AT-SPI 应用识别、
  多句提交、第二次按键收尾、非白名单/终端拒绝。2026-12-13 在独立 KVM
  guest 完成 10/10 PASS，证据见 `framework/evidence/W-040/README.md` §3。

## 签字

| 角色 | 结论 | 日期 | 备注 |
|---|---|---|---|
| 用户/产品 | 已确认 | 2026-12-13 | 快捷键开关、连续提交、白名单、终端永久排除 |
| ARCH | 已起草并实现 | 2026-12-13 | 负责冻结面与集成 |
| QA | 有界自动范围 PASS；真实桌面 NOT_RUN（复核当时） | 2026-12-13 | 见 `framework/evidence/W-040/qa-review.md`（acting） |
| SEC | SIGN-OFF（限有界自动范围） | 2026-12-13 | 见 `framework/evidence/W-040/sec-review.md`（acting）；复核当时真实 KVM 验收未运行 |

2026-12-13 追加：独立 GNOME Wayland KVM guest 的真实桌面验收 10/10 PASS
（快捷键开关、多句提交与收尾、白名单/终端/密码拒绝、应用切换取消、长会话、
a11y 总线不可用失败关闭），证据见 `framework/evidence/W-040/README.md` §3；
QA-11 由 `NOT_RUN` 更新为 PASS。
