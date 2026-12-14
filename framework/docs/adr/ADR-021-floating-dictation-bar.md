# ADR-021：IBus 浮窗单句/连续听写（移除快捷键）

- 状态：Accepted（产品已确认 2026-12-14；ARCH/IME 起草；QA/SEC 复核见签字表）
- 日期：2026-12-14
- 决策者：ARCH、IME、UI、SEC
- 产品确认：用户，2026-12-14（浮窗交互、开始/停止、连续勾选、移除快捷键、
  开始按钮突出、连续勾选框小巧、敏感字段 raw 模式、原生字号近似）
- 取代：ADR-020 第 2 节（快捷键入口）与第 4 节中“连续听写只能由快捷键启动”的
  入口；ADR-013 的 F-11 由本 ADR 再次修订；F-09 补充 IBus lookup table 浮窗
- 关联任务卡：W-041

## 背景

W-040/ADR-020 的入口是 `Super+Alt+R`：Wrone 为当前 IBus 引擎时，用户在
白名单应用里按一次开始连续听写，再按一次停止并提交最后一句。真实使用后，
用户明确要求改成输入法自己的浮窗：

1. Wrone 作为当前输入法时，每个文本输入点聚焦后默认出现浮窗；
2. 浮窗有“开始/停止”和“连续输入”勾选；
3. 不勾连续：点开始 → 说一句 → VAD 自动停、提交 → 按钮回到开始；
4. 勾连续：点开始 → 连续听写；点停止或取消勾选 → 收尾提交 → 按钮回开始；
5. 单句听写是输入法的基础能力，在终端、非白名单应用等地方也必须能用；
   这些地方只隐藏/禁用“连续输入”，不能隐藏“开始”；
6. 移除 `Super+Alt+R`，不再要求用户记快捷键；
7. 不自动切换输入法：只有 Wrone 已经是当前输入法时才显示浮窗；
8. 开始按钮要醒目，连续勾选框要小。

宿主是 Ubuntu 26.04 / GNOME Shell 50.1 Wayland / IBus 1.5.34。F-09 明确不
依赖 `wlr-layer-shell`；独立 GTK 浮窗被点击时会抢走应用焦点，IBus 随即发出
`FocusOut`，现有引擎会取消听写。因此不能用普通窗口实现。

## 决策

### 1. 用 IBus lookup table 作为浮窗

- 浮窗是 GNOME Shell 的 IBus 候选框，即引擎通过
  `org.freedesktop.IBus.Engine.UpdateLookupTable` 发送的 lookup table。
  不新增 GNOME Shell 扩展，不使用 `wlr-layer-shell`，不使用 XWayland
  override-redirect 窗口，不创建抢焦点的 GTK 窗口。
- 浮窗只在 Wrone 是当前 IBus 引擎、且收到该引擎的
  `FocusIn`/`FocusInId` 时显示；`FocusOut`/`Disable` 立即隐藏。应用在
  同一输入框内点击时发出的 `Reset` 不是焦点变化：它取消会话、关闭连续
  勾选，但保留焦点并重新渲染浮窗。原因是 GNOME Shell 会因该点击关闭候选
  框，而 `Reset` 之后没有 `FocusIn`；若同时清掉焦点，浮窗就会永久消失。
  启动请求在途（`Starting`）时收到的 `Reset` 视为候选框关闭的副产物：
  不撤销已发出的启动请求，只重绘浮窗，避免 daemon 继续录音而引擎丢掉
  结果。不做 `SetGlobalEngine` 自动切换，也不恢复上一个输入法。
- lookup table 使用 `IBUS_ORIENTATION_VERTICAL`，一行一个候选，共两行：

  ```text
  [ ▶ 开始听写 ]      ← 选中态，accent 背景，较宽
  [ ☐ 连续     ]      ← 前置小复选框，较短
  ```

  第一行是“开始/停止”按钮；第二行是连续输入开关。第一行通过
  `cursor_pos=0`、`cursor_visible=true` 获得 IBus 的选中高亮，并用较长
  文案形成宽度；第二行只放一个 Unicode 复选框字形和“连续”，形成
  “开始大、连续小”的视觉层级。索引标签用零宽空格隐藏；连续行的索引
  标签放 `☐`/`☑`，因此复选框本身是小号灰色字形。
- GNOME Shell 的候选框统一字号，无法单独把“开始”那一行放大。上面这种
  “宽 + 高亮 + 长文案”是原生 IBus 能做的最大强调；如果必须使用更大的
  字号，只能改为 GNOME Shell 扩展，本 ADR 不采用。
- 点击由候选框的 `CandidateClicked(index, button, state)` 信号送回引擎：
  - 只接受 `button == 1`（标准左键）且无修饰键的点击；
  - 忽略中键、右键、侧键、宏键和触摸板手势；
  - 忽略启动请求未确认（`Starting`）和收尾请求未完成（`Stopping`）时的
    重复点击；不依赖固定时间去抖；
  - `CandidateClicked` 由 `ibus-daemon` 转发到聚焦引擎，因此只接受来自
    当前 `org.freedesktop.IBus` 名称所有者的调用，并检查浮窗仍对应当前
    引擎、当前焦点 epoch；迟到点击不得启动新会话。
- 浮窗上方用 `UpdateAuxiliaryText` 显示状态，不写入应用文本：
  - 启动中：`正在启动麦克风…`
  - 单句听写：`听写中… 说完自动提交`
  - 连续听写：`连续听写中… 点停止或取消勾选结束`
  - 收尾：`正在收尾…`
  - 失败：`启动失败，请重试`，同时保留现有通知。
- 浮窗不改变应用的 preedit 语义；听写中的 partial 仍按现有流程提交
  preedit，敏感字段除外（见第 5 节）。

### 2. 单句听写

- 新增 `DictationMode::Single`。单句模式**强制 VAD**，即使
  `audio.vad_enabled=false`；检测到一句结束就停止采集、走现有两遍 ASR/
  可选 LLM、提交，然后回到 `Idle`。用户也可以点“停止”提前收尾。
- 单句模式不检查 `ime.continuous_apps`。只要 Wrone 是当前引擎、焦点
  属于当前输入框、引擎空闲，就可以开始。终端、非白名单应用、普通输入框
  都走这一条路径。
- 单句仍受现有焦点/epoch/`CurrentInputContext` 提交守卫约束；焦点切换、
  `FocusOut`、`Disable`、`Reset` 必须取消并丢弃迟到文本。
- 同一时刻只允许一个听写会话；启动请求未确认前显示“启动中”，忽略重复
  点击；daemon 返回错误时回到“开始”并显示失败状态。

### 3. 连续听写

- 连续模式沿用 `DictationMode::Continuous` 和 W-040 的采集/提交解耦、
  有界队列、强制 VAD、每句提交、第二次停止收尾语义。
- “连续”勾选框只在同时满足以下条件时显示：
  1. `ime.continuous_apps` 与当前前台应用身份匹配；
  2. 当前 `ContentType` 不是终端、PASSWORD、PIN，且不含
     `PRIVATE`/`HIDDEN_TEXT`；
  3. 当前应用身份唯一、非终端、非 `gnome-shell` 等占位名。
  否则第二行整行隐藏；不显示灰色可点击的假开关。
- 勾选状态**每次重置为关闭**：新焦点、`FocusOut`、`Disable`、`Reset`、
  单句结束、连续停止、错误、应用切换都清除勾选。
- 勾选后点“开始”才发送 `StartDictation { mode: Continuous }`；只勾选
  不点开始不会开麦。
- 连续听写中取消勾选等同于点“停止”：立即发送 `StopDictation`，排空
  队列、提交最后一句、关麦；按钮回“开始”，勾选回关闭。
- 应用/焦点/`ContentType` 变化时按 W-040 的规则取消连续会话；取消后
  浮窗仍留在当前焦点（如果仍属于 Wrone），但勾选为关闭、连续行按新
  上下文决定是否显示。

### 4. 移除快捷键

- 删除 `ime.continuous_hotkey` 配置、`parse_hotkey_letter`、引擎
  `ProcessKeyEvent` 里的 `Super+Alt+<letter>` 匹配、自动重复抑制状态、
  设置窗口的快捷键输入框、配置示例、README/CHANGELOG 中的快捷键说明。
- 旧 TOML 里的 `ime.continuous_hotkey` 按键被 Serde 忽略，不恢复旧行为；
  不保留“隐藏但仍可用”的快捷键。
- `Escape` 仍只在听写/预编辑活动时用于取消；空闲时交给应用。不得注册
  XDG `GlobalShortcuts`、合成器全局抓键、uinput/ydotool/剪贴板注入，
  不恢复托盘/宏/侧键入口。
- 托盘只保留状态、朗读最近转写、停止朗读等非听写入口；不得从托盘启动
  单句或连续听写，避免绕过 IME 策略。

### 5. 安全边界与敏感字段

- 单句听写由用户在当前焦点浮窗上的显式左键点击启动，不是焦点触发，
  也不是全局热键；麦克风在点击前保持关闭。
- 连续听写的白名单、终端永久排除、PASSWORD/PIN/PRIVATE/HIDDEN_TEXT
  排除保持不变；只对连续入口生效。
- 单句在终端和非白名单应用可用，这是用户明确要求，也是输入法的基础
  能力；终端里的文本仍走 IBus 唯一提交路径，不走剪贴板/ydotool。
- 单句在终端、非白名单应用、普通输入框可用；在
  PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 字段中也允许，但必须走 raw 模式：
  - 不发送 partial preedit；
  - 不经过 LLM 润色，只提交最终 ASR 原文；
  - 不写入转写历史（即使 `privacy.retain_history=true`）；
  - 浮窗只显示开始/停止，不显示连续行；
  - 在 ADR 和发布说明中记录该边界，并由 SEC 复核。
- raw 模式由引擎在 `StartDictation` 请求中显式标记；daemon 只在该会话内
  生效，不改变全局配置，也不影响下一次普通听写。
- 浮窗是 GNOME Shell 的受信 UI，普通应用不能在上面画按钮；引擎仍校验
  信号发送者、当前焦点和浮窗可见性，防止伪造点击或迟到点击。
- daemon/托盘/CLI 不得提供绕过上述策略的连续启动入口；CLI 的
  `Toggle`/`PushToTalk` 仅作为诊断/自动化，不作为产品入口。

### 6. 配置契约

删除：

| 键 | 原因 |
|---|---|
| `ime.continuous_hotkey` | 快捷键入口移除；旧 TOML 忽略该键 |

保留：

| 键 | 说明 |
|---|---|
| `ime.continuous_apps` | 连续听写白名单；只控制连续勾选是否显示/可用 |

不新增“记住连续勾选”“自动切换输入法”“恢复上一个输入法”配置；连续
勾选每次重置为关闭，浮窗只在 Wrone 已是当前引擎时出现。

### 7. 冻结面修订

F-09 追加：

> 允许使用 IBus lookup table 作为输入法浮窗；浮窗只在 Wrone 为当前 IBus
> 引擎且输入框聚焦时显示，不依赖 `wlr-layer-shell`，不创建抢焦点窗口，
> 不做自动输入法切换。

F-11 改为：

> 禁止聚焦触发自动录音。单句听写仅由用户在 Wrone 浮窗上显式点击“开始”
> 启动，强制 VAD，一句结束自动提交；在 PASSWORD/PIN/PRIVATE/HIDDEN_TEXT
> 字段中单句必须走 raw 模式：不发送 partial preedit、不经过 LLM、不写入
> 转写历史，只提交最终 ASR 原文。连续听写仅由用户勾选“连续”后点击
> “开始”启动，仅限 `ime.continuous_apps` 白名单应用且非终端、非
> PASSWORD/PIN/PRIVATE/HIDDEN_TEXT；点“停止”或取消勾选必须停止采集、
> 提交最后一句并关闭麦克风。`Super+Alt+<letter>` 快捷键已移除，不得恢复
> 全局热键、托盘、宏或侧键入口。浮窗点击必须校验 `ibus-daemon`（当前
> `org.freedesktop.IBus` 所有者）发送者、当前焦点和浮窗可见性，不得绕过白名单或焦点守卫。采集队列溢出必须
> 显式报错并中止。

## 状态机

```text
Idle
  ├─ 点击开始（未勾连续） → Starting(Single) → Listening(Single)
  │     ├─ VAD 一句结束 → Finalizing → Committing → Idle
  │     └─ 点击停止       → Stopping → Finalizing → Committing → Idle
  ├─ 勾选连续（允许时）   → Idle（只改勾选，不开麦）
  └─ 点击开始（已勾连续） → Starting(Continuous) → Listening(Continuous)
        ├─ 每句 VAD → Finalizing → Committing → Listening(Continuous)
        ├─ 点击停止 / 取消勾选 → Stopping → 排空 → 提交最后一句 → Idle
        └─ 焦点/应用/ContentType 变化 → Cancel → Idle
```

- `Starting`：已发送启动请求，等待 `StateChanged(Listening)`；重复点击
  忽略，按钮显示“启动中”。
- `Listening(Single)`：按钮“停止”；连续行隐藏。
- `Listening(Continuous)`：按钮“停止”；连续行显示且勾选。
- `Stopping`：已发送停止请求，等待最后一句提交/`Idle`；按钮“收尾中”。
- `Idle`：按钮“开始”；连续行按可用性显示，勾选为关闭。
- `Error`：回到 `Idle` 的视觉状态，显示失败状态/通知；下一次点击可重试。

## 后果

### 正面

- 输入法自己的浮窗，位置跟随光标，点击不抢焦点，不依赖 Shell 扩展。
- 单句入口覆盖所有应用；连续入口仍受白名单/敏感字段保护。
- 用户不再需要记快捷键；开始/停止/连续都是一个可见控件。
- 具体的安全边界不变：IBus 唯一提交、焦点/epoch 守卫、终端/密码连续
  排除、无全局热键。

### 代价与已知边界

- GNOME Shell 候选框统一字号；“开始更大”只能靠宽度、长文案和选中
  高亮近似。真正的字号层级需要 Shell 扩展。
- 浮窗在每次聚焦时出现，可能遮挡光标下方内容；这是用户明确要求的
  默认行为，后续可按反馈增加自动隐藏/位置偏好（不在本 ADR）。
- 候选框的键盘可访问性有限；移除快捷键后，纯键盘用户没有启动入口。
  这是已知 a11y 缺口，保留给后续任务/GFI，不在 W-041 中假装解决。
- 非 GNOME 的 IBus panel 可能不显示 lookup table 或点击行为不同；W-041
  的验收范围是 Ubuntu 26.04/GNOME Shell 50 Wayland。
- 终端/非白名单应用的单句听写仍经过 ASR/可选 LLM，可能改写命令；需要
  精确命令的用户应关闭 LLM 或使用键盘。连续模式仍不允许终端。
- 如果 AT-SPI 不可用或应用身份不唯一，连续勾选隐藏；单句仍可用。

## 备选方案（未采用）

| 方案 | 未采用原因 |
|---|---|
| GNOME Shell 扩展画真正的按钮/复选框 | 可做字号层级，但新增 GJS 扩展、安装启用、GNOME 版本维护和升级兼容范围 |
| XWayland override-redirect 置顶窗口 | 依赖 XWayland，未来 GNOME 可能失效；仍可能被合成器策略影响 |
| 普通 GTK4 浮窗 | 点击抢焦点，IBus `FocusOut` 会取消听写 |
| 只做 IBus 顶栏菜单 | 不满足“每个输入点聚焦时出现”的浮窗要求 |
| 保留 `Super+Alt+R` 作为辅助入口 | 用户明确要求移除；且与浮窗入口重复 |
| 自动 `SetGlobalEngine("wrone")` | 用户只要求 Wrone 被选为输入法时显示；自动切换会改变用户输入法状态，超出范围 |
| 连续勾选状态持久化 | 用户明确要求每次重置为关闭 |
| 敏感字段也直接走普通 preedit/LLM | 密码可能出现在屏幕/LLM/历史中；如放开必须走 raw 模式 |

## 验证

- `crates/wrone-ime/src/lib.rs`：浮窗状态机、单句/连续启动、勾选重置、
  停止/取消勾选、左键过滤、迟到点击拒绝、焦点取消。
- `crates/wrone-ime/src/service.rs`：`IBusLookupTable` 序列化签名、
  `UpdateLookupTable`/`HideLookupTable`/`UpdateAuxiliaryText` 信号、
  `CandidateClicked` 订阅与 sender 校验。
- `crates/wrone-foundation/src/ipc.rs`：`DictationMode::Single` 往返。
- `crates/wrone-core/src/runtime.rs`：`Single` 强制 VAD、一句自动结束、
  停止提前收尾；现有 `Continuous` 行为不回归。
- `crates/wrone-foundation/src/config.rs`、`wrone-core/src/config_apply.rs`：
  删除 `ime.continuous_hotkey` 后旧 TOML 仍可加载；热更新字段数更新。
- `crates/wrone-ui/src/settings/*`：快捷键输入框移除、白名单说明更新；
  连续勾选/浮窗不新增配置。
- `crates/wrone-ui/src/tray/*`：托盘无听写启动入口。
- 真实 GNOME Wayland（KVM guest）：安装 Wrone、设为当前 IBus 引擎，
  在文本框/终端/白名单/非白名单/密码框验证浮窗出现、左键开始/停止、
  单句自动提交、连续多句、取消勾选收尾、快捷键不再生效、托盘无绕过。
  截图按公开仓媒体排除规则不提交，哈希入 `framework/evidence/W-041/`。

## 实现前检查

- 产品已确认：敏感字段采用 raw 模式；开始按钮接受原生 IBus 近似。
- ARCH 开分支前确认 F-09/F-11 修订与 `04-task-cards.md` 合并。
- SEC 在实现后复核 raw 模式（无 preedit、无 LLM、无历史）与点击来源校验。
- QA 在真实 GNOME Wayland KVM 中复核浮窗点击不抢焦点、单句自动提交和
  连续取消勾选收尾。

## 签字

| 角色 | 结论 | 日期 | 备注 |
|---|---|---|---|
| 用户/产品 | 已确认 | 2026-12-14 | 浮窗交互、移除快捷键、敏感字段 raw 模式、原生字号近似 |
| ARCH | 待复核 | | 冻结面修订与任务卡合并 |
| IME | 待复核 | | 浮窗状态机与 IBus 序列化 |
| UI | 待复核 | | 设置窗口入口清理 |
| SEC | 待复核 | | raw 模式与点击来源 |
| QA | 待复核 | | 真实 GNOME Wayland 验收 |
