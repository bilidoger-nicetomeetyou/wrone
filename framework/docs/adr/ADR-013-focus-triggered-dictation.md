# ADR-013：输入框聚焦触发听写，取消全局快捷键

- 状态：Superseded（触发与连续再启动条款由 ADR-020 取代；焦点安全、
  epoch、`CurrentInputContext` 校验与失败关闭条款继续有效）
- 日期：2026-11-06
- 决策者：ARCH、IME
- 产品确认：用户，2026-11-06
- 修订：ADR-019 曾修订第 2、4、5 节；ADR-020 进一步取消聚焦自动录音，
  改为 `Super+Alt+<letter>` 快捷键开关的连续会话。
- 取代：ADR-002（XDG GlobalShortcuts portal 全局热键）
- 关联冻结面：F-01、F-03、F-04、F-09、F-10、F-11（替代条款见下）
- 关联任务卡：W-003（历史）、W-023、W-033（取消）、W-034、W-036

## 背景

Wrone 原设计用 XDG `GlobalShortcuts` portal 注册 `Ctrl+Alt+Space` /
`Ctrl+Alt+R` / `Ctrl+Alt+S`，再通过 `SetGlobalEngine("wrone")` 切换到 Wrone
引擎后开麦（ADR-002、F-11）。preview.2 在本机验收时，portal 注册的全局
快捷键与宿主 GNOME 的现有快捷键发生冲突，导致用户系统快捷键失效。用户明确
要求：

1. **不注册任何全局快捷键**；
2. Wrone 作为当前 IBus 输入法时，**焦点进入可编辑输入框就自动开始语音输入**；
3. 停顿后自动转写并提交，不需要记忆或按下快捷键；
4. 密码框、PIN、终端默认不自动录音；托盘显示“正在听”；
5. 焦点离开后不得把文本提交到其他应用；全局引擎模式下以提交前
   `CurrentInputContext` 校验 + 失败关闭实现，残余窗口必须在 F-11 与发布
   说明中披露（见下）。

因此 ADR-002 的“portal 热键 → 切换引擎 → 确认 → 开麦”路径不再成立。
W-033 为 portal app-id 注册所做的修复也随之取消；该工作不得合并。

### 技术事实（IBus 1.5.34，已在本机核对）

- `org.freedesktop.IBus.Engine` 暴露只写属性 `ContentType`，类型 `(uu)`：
  `purpose`（`IBusInputPurpose`）与 `hints`（`IBusInputHints`）。
- 引擎在输入上下文获得焦点时收到 `FocusIn`，失去焦点时收到 `FocusOut`；
  切换输入法时收到 `Enable` / `Disable`，上下文重置时收到 `Reset`。
- 本机枚举值：`PASSWORD = 8`、`PIN = 9`、`TERMINAL = 10`；
  `IBUS_INPUT_HINT_PRIVATE = 2048`、`IBUS_INPUT_HINT_HIDDEN_TEXT = 4096`。
- Ubuntu 默认 `org.freedesktop.ibus.general use-global-engine=true`。此模式下
  IBus daemon **只创建一个引擎代理**，在焦点切换时把这个代理挂到不同输入
  上下文；`Factory.CreateEngine` 可能只被调用一次，`FocusIn` / `FocusOut`
  **不带上下文 id**。因此“每个输入上下文一个引擎对象”在全局引擎模式下
  不成立，不能作为隔离手段。非全局模式下 daemon 才会按上下文创建代理，
  但实现必须同时覆盖两种模式。
- 引擎把只读属性 `FocusId` 声明为 `true` 后，IBus daemon 改发
  `FocusInId(input_context_path, client)` / `FocusOutId(input_context_path)`。
  这是全局引擎模式下唯一可靠的上下文身份：`ContentType`、焦点和听写缓存
  必须按 `input_context_path` 隔离，不能按引擎对象路径隔离。
- `FocusId` 属性在 IBus 的 XML 中写作 `(b)`，但 daemon 的代理代码按
  `Properties.Get` 返回的 variant 内的 `b` 读取；实现必须返回裸布尔值，
  并用真实 bus 内省/读取测试锁定。
- IBus 可能在读取 `FocusId` 之前先发出一次无 id 的 `FocusIn`，属性读取完成
  后再对同一焦点补发 `FocusInId`。引擎必须把这次补发视为**同一焦点的
  id 升级**：沿用当前会话与 epoch，只把上下文 id 从合成值替换为真实路径，
  不得取消或重启听写。
- IBus 1.5.34 的 daemon 把 `ContentType` 缓存挂在 **engine proxy** 上，并按
  值去重：下一个输入上下文的 `(purpose, hints)` 与缓存相同，就不再调用
  `Properties.Set`。因此引擎不能假设每个上下文都会收到一次
  `ContentType`。引擎必须按 `input_context_path` 保存显式上报值，并把
  **该引擎对象最近一次收到的 `ContentType`** 作为从未上报上下文的回退；
  否则从一个密码框切到另一个同值密码框时，新上下文会因未收到 Set 而被
  误判为 `FREE_FORM`。`FocusOut` 不得清空任一缓存。
- 客户端可以不上报 `ContentType`。不上报时无法可靠识别密码框；只能按
  `FREE_FORM` 普通输入框处理。这是本决策的已知边界，不能宣称“所有密码框
  都能识别”。

## 决策

### 1. 触发源只保留 IBus 焦点

- 删除 XDG `GlobalShortcuts` 会话、`Activated` 信号处理、portal app-id
  注册和 `dev.wrone.Wrone.desktop`。
- 删除引擎内 `Ctrl+Alt+Space` / `Ctrl+Alt+R` / `Ctrl+Alt+S` 绑定；不再拦截
  这些组合键。保留 `Escape` 作为听写中的取消键（只在 Wrone 引擎有焦点且
  听写/预编辑活跃时消费）。
- 唯一自动触发是：Wrone 是当前 IBus 引擎，且收到某个输入上下文的
  `FocusInId`（或无 id 的 `FocusIn` 回退）。
- 引擎声明只读属性 `FocusId = true`，并使用 `FocusInId` / `FocusOutId`
  的 `input_context_path` 作为缓存键。`Factory.CreateEngine` 每次调用仍须
  返回唯一路径（覆盖非全局模式），但上下文隔离**不依赖**对象路径；所有
  引擎对象共享一个听写核心、命令队列和 IPC 连接。可见 effect 发到发起
  会话的那个引擎对象路径，并携带生成时的 `focus_epoch`；迟到的
  `CommitText` 在焦点变化后因 epoch 过期被丢弃。
- `Enable` 本身不启动听写；它只表示引擎被选中。IBus 在首次聚焦时可能先发
  `FocusIn` 再发 `Enable`，因此 `Enable` 只允许完成已经挂起的 `FocusIn`，
  不能单独触发。
- IBus 对同一输入上下文重复 `FocusIn` / `FocusInId` 会去重；自动听写按
  输入上下文焦点变化触发，不是每次光标移动都触发。这是预期行为。
- 无 id 的 `FocusIn` 使用合成上下文 id；同一引擎随后收到 `FocusInId` 时
  原地升级，不得把同一次聚焦拆成两次会话。
- 托盘不再提供“开始/停止听写”。托盘点击会让焦点离开目标输入上下文，
  Wayland 下无法证明文本会提交回原应用；v1.0.0 只保留托盘状态显示、
  朗读最近文本、停止朗读、设置和退出。若未来要恢复手动听写，必须另开
  ADR，引入 `FocusInId`/`FocusOutId` 上下文绑定并证明跨应用安全。

### 2. `ContentType` 准入

引擎按 `input_context_path` 保存每个上下文最近 `ContentType` 的 `purpose` /
`hints`，并在该上下文收到 `FocusInId` / `FocusIn` 时标记为“本次焦点尚未
刷新”。每个焦点后最多等待 `FOCUS_CONTENT_TYPE_GRACE = 50 ms`：

- 收到新的 `ContentType`：按新值判定，并标记为已刷新；
- `FocusOut` / `Disable` / `Reset`：取消待启动，不开麦；
- 超时未收到新值：优先沿用**该上下文**最近一次显式 `ContentType`；该上下文
  从未上报过时，沿用**该引擎对象**最近一次收到的 `ContentType`；两者都没
  有才按 `FREE_FORM` 处理。

`FocusOut` **不清空**该上下文的最近 `ContentType`，只清除焦点标记并推进
epoch。这与 IBus 的 engine-proxy 缓存语义一致：同一内容类型不会重复发送，
清空会导致密码框在第二次聚焦时漏判。不同输入上下文的显式缓存必须隔离；
在全局引擎模式下它们共用同一个引擎对象，因此缓存键必须是 `FocusInId` 的
上下文路径，而不是对象路径。“从未收到过”不等于“普通输入框”：新密码
上下文可能继承上一个密码上下文的 `PASSWORD`，实现必须用该引擎对象的最近
值回退，不能用 `FREE_FORM` 默认放行。上下文表必须有上限；超出上限时拒绝
启动新听写并记录告警，不得无界增长或跳过排除判定。

以下情况**不得启动**听写：

- `purpose ∈ {PASSWORD(8), PIN(9), TERMINAL(10)}`；
- `hints & (PRIVATE(2048) | HIDDEN_TEXT(4096)) != 0`。

若 `ContentType` 在听写启动后才到达并标记为排除，引擎必须立即发送
`Cancel`，清空 preedit，丢弃该会话的 partial/final；不得提交。

### 3. 焦点安全与迟到结果

- `EngineCore` 维护单调递增的 `focus_epoch`。`FocusIn`、`FocusOut`、
  `Disable`、`Reset` 都推进 epoch。
- 所有可见 effect（`UpdatePreedit`、`HidePreedit`、`CommitText`）携带生成
  时的 epoch 与目标引擎对象路径；`emit_effects` 在真正发 D-Bus 信号前比对
  当前 epoch 与当前焦点对象，过期或不匹配的 effect 直接丢弃。
  `HidePreedit` 是唯一例外：焦点失效后，即使新焦点已推进 epoch，也允许
  向旧引擎对象补发隐藏 effect；标准 IBus 客户端会在 `FocusOut` 时清理
  预编辑，该例外是防御非标准客户端与信号丢失，但若目标就是当前活跃引擎
  对象且新会话已有 preedit，则必须丢弃，禁止清掉新预编辑。
  `CommitText` / `UpdatePreedit` 在引擎发送前严格受 epoch/目标约束；但两者
  都不携带上下文 id，daemon 路由仍可能把它们送到切换后的上下文。
  `CurrentInputContext` 查询只保护 `CommitText`；`UpdatePreedit` 的同类窗口
  由 W-023 观察并披露，本 ADR 不宣称所有可见 effect 跨应用安全。
  全局引擎模式没有按 context 原子的提交接口：`CommitText` 在 epoch 检查
  通过后仍可能与 daemon 侧焦点切换竞态。实现必须在发送前查询
  `CurrentInputContext` 并要求与当前焦点上下文一致；不一致、查询失败或
  超过 250 ms 未响应则丢弃。该检查只能缩小窗口，无法归零；这不是时间上
  有硬上界的窗口，而是“每次听写最多一个已生成 final 文本、任一校验失败
  即丢弃”的失败关闭残余。
- `FocusOut`：立即 `Cancel` 活跃听写、清空 preedit、清除焦点标记、推进
  epoch；保留最近一次 `ContentType` 供下次聚焦判定。即使 daemon 随后送来
  `FinalText`，也不得提交。
- `Disable` / `Reset`：与 `FocusOut` 相同；切换输入法或上下文重置不得留下
  可提交文本。
- 无 id 的 `FocusOut` 无法区分上下文，按“当前会话已失效”处理。宁可多取消
  一次，也不允许把文本提交到未知应用。
- 带 id 的 `FocusOutId(context)` 只失效该上下文：若当前焦点、待启动项和
  活跃会话都属于另一个上下文，迟到信号必须被忽略，不推进 epoch。否则
  `FocusOut(A)` 会永久清掉 `FocusInId(B)` 的待启动项，而重复的
  `FocusInId(B)` 又被去重，B 将永远无法开始。合成上下文尚未升级时仍按
  同引擎 fail-closed 处理。
- 不同上下文即使共用同一个全局引擎对象，也按新的焦点处理（推进 epoch、
  取消旧会话、重建待启动项），不得把 `FocusInId(C)` 当作 `FocusInId(B)`
  的重复事件；否则 C 的 `ContentType` 会写进 B 的缓存。

### 4. 聚焦会话的无声超时

自动聚焦听写使用新的 `DictationMode::Focus`（IPC 枚举的加法扩展）：

- VAD 端点静音仍为配置值（默认 600 ms），说完即转写/提交；
- 若 `FOCUS_NO_SPEECH_TIMEOUT = 3000 ms` 内没有检测到语音，静默结束并回到
  `Idle`，不弹错误通知；避免每次点击输入框都把麦克风占用到 60 s；
- VAD 关闭时，Focus 模式仍使用同一 3 s 预算，并以轻量能量门限
  （默认 VAD `energy_threshold = 0.012`）判断是否听到语音；必须连续 3 个
  20 ms chunk（60 ms）超过门限才算听到语音，单个键盘/环境噪声 chunk 不得
  锁存整段录音。该 60 ms 滞回短于默认 VAD 的 120 ms `speech_start_ms`，
  仅用于无 VAD 路径的聚焦超时保护。没有能量门限就会把 3 s 当作硬截断，
  截断正常语音；没有 VAD 端点检测时，检测到语音后仍录音到最长录音上限，
  这是既有 `vad_enabled=false` 语义；持续超过 60 ms 的噪声仍可能锁存到
  最长录音预算，发布说明不得宣称噪声免疫；
- 托盘不提供手动入口；CLI/测试通过 IPC 启动的会话仍使用
  `DictationMode::Toggle`，保留既有“最长录音时间”行为，不作为用户可见
  触发路径；
- `Mode` 是 IPC JSON 的加法枚举值，engine/daemon 同包发布，协议版本仍为 1。

### 5. 删除与保留

**删除：**

- `crates/wrone-core/src/portal.rs` 中所有 GlobalShortcuts 代理、会话、
  `HotkeyService`、`Shortcut`、`HOST_APP_ID`、触发字符串归一化；
- `runtime.rs` 的 `hotkeys` 选项、hotkey task、watch channel；
- `ibus_control.rs` 的 `SetGlobalEngine` 确认门（`activate_engine`、
  `IbusEngineControl` 的写侧）；保留 `doctor` 需要的
  `GetGlobalEngine` 只读查询与地址解析；
- `WroneError::PortalUnavailable`（无剩余调用方）；
- `HotkeyConfig`、`WroneConfig.hotkeys`、设置页 Hotkeys 组、示例配置中的
  `[hotkeys]`、打包/安装脚本里的 `.desktop` 安装、`portal_app_id` 契约测试。

**保留：**

- `Notifier` / `CommandNotifier` 桌面通知，迁移到独立模块（如
  `wrone-core/src/notify.rs`），不再依赖 portal；
- 托盘 7 状态显示与 `Listening` 状态；
- 托盘的“朗读最近文本”“停止朗读”“设置”“退出”动作；
- `Escape` 取消；
- `--no-hotkeys` 在 v1.0.0 期间保留为隐藏的兼容 no-op，避免历史证据脚本
  立即失效；文档不再宣传该参数，v1.1 再移除。

## F-11 替代条款

冻结面 `F-11` 由：

> 全局热键先确认引擎：portal 热键必须先 SetGlobalEngine("wrone") 并确认
> 激活，再开麦；切换失败不得录音。

替换为：

> **聚焦触发与焦点安全**：自动听写只能由 Wrone 作为当前 IBus 引擎时的
> `FocusInId` / `FocusIn` 触发；不得注册任何全局快捷键，托盘不得提供手动
> 开始/停止听写。引擎必须声明 `FocusId=true` 并把 `ContentType` 缓存按
> 输入上下文 id 隔离；全局引擎模式下多个上下文共用一个引擎对象，不得用
> 对象路径代替上下文 id，也不得跨上下文复用判定结果。`ContentType` 为
> PASSWORD/PIN/TERMINAL 或含 PRIVATE/HIDDEN_TEXT hint 时不得启动；若启动后
> 才收到排除型 `ContentType`，必须立即取消并丢弃未提交文本。
> `FocusOut`/`Disable`/`Reset` 必须取消并丢弃未提交文本。全局引擎模式下
> 每次提交 `CommitText` 前必须查询 ibus-daemon 的
> `CurrentInputContext`，并与当前焦点输入上下文比对；不一致、无焦点、
> 查询失败或超过 250 ms 未响应时必须丢弃该提交。Stock IBus 1.5.34 的
> `CommitText` 信号不携带输入上下文 id，查询 `CurrentInputContext` 与发送
> `CommitText` 之间无法原子化。该残余按次数有界——每次听写最多一个已生成
> 的 final 文本可能被错误投递，且任一校验失败即丢弃——但时间窗没有硬实时
> 上界：250 ms 只限制查询本身，查询返回后 daemon 的调度延迟不受引擎控制。
> 实现不得宣称绝对零跨应用提交；W-023 必须在真实 GNOME Wayland 下做快速
> 焦点切换压力测试，记录切换总数、窗口内切换数和观测到的跨应用提交数，
> 并在发布说明中披露该边界。客户端从未上报 `ContentType` 且该引擎对象也
> 没有最近值时，按普通输入框处理；此限制必须在发布说明中明示。

F-11 的标题同步改为“聚焦触发与焦点安全”。

## 配置契约变更

- 从 `FROZEN-baseline.yaml` 的 `contracts.config.keys_frozen` 删除
  `hotkeys.toggle_dictation`；`hotkeys` 表整体不再属于配置契约。
- 旧 `config.toml` 中的 `[hotkeys]` 表按未知字段忽略，不导致启动失败；
  `wrone config list` 不再显示该表。
- v1.0.0 不新增自动听写开关。停用自动听写的办法是切换到其他 IBus 输入法。
  若后续需要托盘级暂停或 `ime.auto_dictation` 配置，另开 ADR。

## 后果

- 不再与 GNOME/系统/应用快捷键争夺组合键；portal 权限对话框和 app-id
  依赖消失。
- Wrone 必须被选为当前 IBus 输入法才会自动听写；这是产品语义，不是缺陷。
- 每次聚焦普通输入框会短暂开麦。3 s 无声超时、托盘 `Listening` 状态和
  不落盘音频（F-03）共同限制影响；用户可切换输入法停用。
- 不上报 `ContentType` 的密码框仍可能触发短暂录音；引擎会在迟到
  `ContentType` 到达时取消并丢弃，但无法保证零采集。此边界必须写入
  README 与发布说明。
- 上下文缓存随应用/窗口增长；实现必须有上限并在超出时失败关闭，不能无界
  增长。
- 多个输入上下文的 `FocusOut` 可能乱序到达；引擎选择“任何 `FocusOut` 都
  取消活跃会话”的失败关闭策略，可能偶尔取消一次刚开始的听写。迟到信号
  靠 epoch 与当前焦点对象丢弃；`CommitText` 发送前还会核对 daemon 的
  `CurrentInputContext`。Stock IBus 全局引擎模式下核对与发送之间仍有
  无法原子消除的 TOCTOU 窗口；该残余按次数有界（每次听写最多一个已生成
  的 final 文本），但时间窗没有硬实时上界，250 ms 只限制查询。因此承诺是
  “失败关闭 + 次数有界”，不是绝对零跨应用提交，也不是“250 ms 内一定
  安全”。W-023 必须在真实 GNOME Wayland 下做快速焦点切换压力测试并记录
  观测结果；发布说明必须披露该边界。
- `FocusId` 读取是异步的；首次聚焦可能先按无 id 回退开始。实现必须支持
  合成 id 到真实上下文路径的原地升级，否则会在升级时误取消一次听写。
- 托盘仍是状态显示和朗读入口；v1.0.0 不提供托盘手动开始/停止听写。
- 手动开始若在 Wayland 顶栏点击时丢失焦点，无法证明提交目标；恢复该能力
  需要上下文 id 绑定，另开 ADR。
- W-033 的 portal app-id 修复作废；其未提交代码由 W-034 删除，不得合并。

## 备选方案（未采用）

| 方案 | 未采用原因 |
|---|---|
| 保留 portal 全局热键 | 用户明确拒绝；已导致宿主快捷键失效 |
| 托盘开启“语音模式”后再自动听写 | 多一步操作；用户要求聚焦即用 |
| 应用白名单自动听写 | 维护成本高，且无法覆盖所有输入框 |
| AT-SPI / GNOME Shell 扩展监听焦点 | 需要额外权限/桌面耦合；IBus 已提供 FocusIn |
| 监听全局键盘事件触发 | 与全局快捷键同类冲突，且 Wayland 不允许 |
| 始终监听麦克风、语音活动检测触发 | 隐私不可接受，违背 F-03 最小化原则 |

## 复核修订（2026-11-10）

首次独立 QA/SEC 复核给出 `BLOCK`，指出四个实现缺陷；本 ADR 的文字与实现
已同步修正：

1. `FocusInId(C)` 在全局引擎对象上不再被当作 `FocusInId(B)` 的重复事件；
   不同上下文一律开启新焦点，避免 C 的 `ContentType` 污染 B 的密码判定。
2. 带 id 的 `FocusOutId(A)` 只失效 A；迟到信号不推进 epoch、不清除 B 的
   待启动项或活跃会话。无 id `FocusOut` 与未升级的合成焦点仍 fail-closed。
3. 焦点失效或跨上下文取消时按新 epoch 发出 `HidePreedit`；`HidePreedit`
   允许跨 epoch 补发，仅当目标是当前活跃引擎且已有新 preedit 时丢弃；
   文本类 effect 仍严格受 epoch/目标约束。`CommitText` 发送前查询
   `CurrentInputContext` 并要求与当前焦点上下文一致，失败/超时丢弃。
   回归测试覆盖第二个 epoch 推进前送达、新 preedit 保护、旧引擎对象不被
   新 preedit 阻塞，以及上下文不匹配、无焦点、查询错误、250 ms 超时、
   合成 context 和查询期间 epoch 推进的提交拒绝。
4. `DictationMode::Focus` 的 3 s 无语音超时不再依赖 VAD 开启；VAD 关闭时
   用能量门限判断，并要求连续 3 个 20 ms chunk 超门限，避免单块噪声锁存
   或 3 s 硬截断正常语音。

回归测试覆盖上述四条，详见 `framework/evidence/W-034/README.md`。

## 复核修订（2026-11-12）

W-023 在 KVM guest 的真实 GNOME Wayland 会话（stock IBus 1.5.34-rc2，
`use-global-engine=true`，虚拟 PipeWire 声源）完成验收：

- 140/140 次切换；`commit` 桶 80 次中 66 次落在 `FinalText` 后 0–240 ms
  （阈值 ≥60）；20/20 对照提交到 A；20/20 负向控制失败关闭。
- 140 次中未观察到跨应用插入；`FocusOut` 后无迟到 A 插入。
- 5 次 `CommitText` 在 `FocusOutId` 前 2.2–5.5 ms 发出，被客户端丢弃，
  未插入任何窗口；这是次数有界残余的外沿，不是跨应用插入。
- `IBUS_SERIALIZATION_CRITICALS=0`（排除 GNOME `translate_purpose` 噪声）；
  GNOME Text Editor 实测 `FocusIn` → `Listening` 205 ms 并成功提交 63 字节。
- SEC 限定范围复核记录见 `framework/evidence/W-023/sec-review.md`；
  所有 README 数字均从 JSONL 复算通过。

QA 签字依据：`framework/evidence/W-023/verify-20261111-170626.log`
（`PASS=1 FAIL=0 NOT_RUN=0`）、`framework/evidence/W-023/verify.sh` 及
`framework/evidence/_gates/verify-all-20261111-170712.log`
（`PASS=14 FAIL=0 NOT_RUN=0`，workspace 276 tests）。

## 签字

| 角色 | 结论 | 日期 | 备注 |
|---|---|---|---|
| 用户/产品 | 已确认 | 2026-11-06 | 无全局快捷键；聚焦自动听写；密码/PIN/终端排除 |
| ARCH | 已起草 | 2026-11-06 | 负责冻结面与集成 |
| IME | 已实现并自测 | 2026-11-09 | 40 单元 + 5 私总线集成测试；engine-proxy 最近值回退与 epoch 复聚焦已覆盖 |
| QA | 已签 | 2026-11-12 | W-023 真实 Wayland 验收 PASS；140 次切换、66 次 commit 窗口样本、20/20 对照与负向控制；证据见 `framework/evidence/W-023/` |
| SEC | 已签（acting，限定 F-11） | 2026-11-12 | 证据复算通过；残余边界与“不宣称绝对零”表述已确认；GA 前建议独立复阅 |

**生效状态**：QA 与 SEC 已于 2026-11-12 签字，本 ADR 生效。F-11 与
`contracts.config.keys_frozen` 已按本 ADR 更新；W-034/W-036 已按
W-034 → W-036 顺序收口。

## 修订（2026-11-27，ADR-019）

本 ADR 第 2 节的 TERMINAL 准入与第 4/5 节的“每次聚焦只处理一句话”由
[ADR-019](ADR-019-continuous-dictation-and-terminal-opt-in.md) 修订：

- `ime.continuous_dictation` 默认开启：非空 `FinalText` 提交后，在同一焦点、
  同一允许上下文且 daemon 回到 `Idle` 时自动再启动；3 s 无语音预算仍然
  生效，长停顿后需重新聚焦。
- `ime.allow_terminal` 默认关闭：仅在用户显式开启时允许
  `IBUS_INPUT_PURPOSE_TERMINAL`；PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 仍永久
  排除。
- F-11 文字已同步更新；其余焦点安全、epoch 与 `CurrentInputContext` 校验
  条款不变。
