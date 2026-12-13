# W-040 非作者 SEC 复核 — 终端/白名单边界与连续采集

- **复核角色：** SEC（acting；单代理环境）
- **日期：** 2026-12-13
- **复核对象：** `feat/w-040-continuous-shortcut` 工作树，基线提交
  `9756583` 加本卡未提交变更集。
- **范围：** F-01、F-03、F-04、F-11；快捷键触发、应用白名单、终端永久
  排除、PASSWORD/PIN/PRIVATE/HIDDEN_TEXT、AT-SPI 身份来源、有界队列、
  IPC `Continuous` 模式、配置校验、日志与隐私。
- **方法：** 只读源码/ADR/冻结面/证据，定向测试与静态 grep；未做渗透测试、
  未运行真实桌面 guest。发现的可修复项由本会话修复后复测；本文件是
  **acting SEC** 复核，不是独立第三方审计。

## 1. 结论

**SIGN-OFF（限 W-040 有界自动范围）；复核当时真实 GNOME Wayland KVM
验收 NOT_RUN，W-040 保持 IN_PROGRESS（后续结果见 §6）。**

没有发现默认配置下“终端听写”或“聚焦自动开麦”的可用路径；仍有三项需要
在真实桌面或后续卡片中确认/收紧的残余风险（SEC-2、SEC-3、SEC-4）。

## 2. 安全发现

| ID | 严重度 | 发现 | 状态/处置 |
|---|---|---|---|
| SEC-1 | 中 | 终端排除依赖 `TERMINAL_APPS` 名单 + `ContentType::TERMINAL`。名单覆盖 Ptyxis、GNOME Terminal、kgx、xterm、kitty、alacritty、wezterm、konsole、foot 等，但不是所有终端。用户若把未列入名单的终端加入白名单，运行时无法凭名字识别。 | 残余。默认白名单不含任何终端；配置校验拒绝已知终端。后续建议用 AT-SPI 窗口角色或进程身份补充，不以完整枚举冒充绝对保证。 |
| SEC-2 | 中/低 | AT-SPI 应用名不是经过认证的身份。同一会话内的应用可以把 accessible name 设为白名单中的应用名；恶意本地应用理论上可借此让 Wrone 开麦。 | 残余。威胁模型是同一用户会话内的可信桌面应用；默认白名单是 Text Editor/LibreOffice/Thunderbird。后续可校验 PID/总线名/可执行文件。当前实现至少不读文本、不读选区。 |
| SEC-3 | 中 | AT-SPI 轮询 250 ms，切换瞬间可能保留旧身份或同时看到多个 `ACTIVE` 应用。旧实现“任意一个命中即允许”会 fail-open。 | 已修复多值 fail-open：`environment_apps.len() != 1` 拒绝启动并取消活动会话。旧身份窗口仍存在（≤约 250 ms）；真实 KVM 快速切换验收必须覆盖。 |
| SEC-4 | 低 | IPC 的 `StartDictation { mode: Continuous }` 对任何能访问用户 socket 的同用户进程开放，daemon 不重新校验应用白名单；白名单只在 IBus 引擎内执行。 | 已接受。socket 目录 0700、socket 0600；同用户进程本来就能请求 `Toggle` 开麦，未新增信任边界。若未来把同用户进程视为敌对，需要 daemon 侧令牌/角色。 |
| SEC-5 | 信息 | 队列上限 8192 个 20 ms chunk（约 164 s；约 10.5 MB float 样本）。溢出设置显式错误并中止，消费者排空后再次检查标志，VAD 切分尾部交给下一句。 | PASS。无静默丢音频路径；内存有界。 |
| SEC-6 | 信息 | `PASSWORD`/`PIN`、`PRIVATE`/`HIDDEN_TEXT` 在启动时拒绝；启动后到达的排除 `ContentType` 立即 `Cancel` 并丢弃；上下文/引擎缓存达到上限后 fail-closed。 | PASS。新增空句事件只清 preedit，不提交。 |
| SEC-7 | 信息 | AT-SPI 只读取应用名与 `ACTIVE` 位；不读取文本、输入值或选区。日志只记录应用数量/字符数，不记录转写全文。 | PASS。ADR/README/verify 注释中“窗口角色”的错误表述已修正。 |
| SEC-8 | 信息 | 配置校验拒绝非法快捷键、超过 64 个白名单条目、长度不在 1..=128、控制字符和已知终端；空白名单拒绝所有应用。 | PASS。 |
| SEC-9 | 低 | `DictationMode::Focus` 删除、`Continuous` 新增，但 `PROTOCOL_VERSION` 仍为 1。新旧二进制混用时请求会因未知枚举/版本而失败关闭，不会录音。 | 已接受（ADR-020 同包发布）。发布说明补充“升级后重启 IBus/会话”；这是可用性提示，不是隐私绕过。 |
| SEC-10 | 信息 | 提交前仍查询 `CurrentInputContext` 并与焦点上下文比对；250 ms 超时/不一致丢弃。stock IBus 的“核对→发送”TOCTOU 窗口仍存在。 | PASS（按 F-11 已披露的残余，不宣称绝对零跨应用提交）。 |

## 3. 关键安全路径复核

### 3.1 终端

- 启动路径顺序：`ContentType` 允许 → 命名客户端终端检查 → 白名单精确匹配；
  `app_allowed` 还会先对所有身份做终端族检查，因此把 `ptyxis` 写进白名单
  也不会通过。
- 配置校验在保存/加载时拒绝已知终端，避免用户误以为“写入即可开启”。
- `ime.allow_terminal` 已从代码、示例配置和设置窗口删除；旧配置中的键被
  TOML 忽略，不会恢复终端听写。
- 残余：未知终端名（SEC-1）。

### 3.2 敏感输入框

- purpose 8/9 与 hints 11/12 永久拒绝；不依赖白名单。
- 迟到排除值按输入上下文 id 隔离，命中活动上下文时立即取消。
- 上下文/引擎 ContentType 缓存都有上限，溢出后对新上下文 fail-closed。
- 未上报 `ContentType` 的客户端仍可能被当作普通输入框（B-007）；这是产品
  已披露边界，不是 W-040 引入的回归。

### 3.3 应用身份与切换

- 命名客户端可用时走 `FocusInId`；GNOME Wayland 的 `gnome-shell` 占位名
  不作为身份，改用 AT-SPI 应用根名称。
- 无身份、空身份、终端身份、多值身份均拒绝；活动会话在身份变化/变空/变
  多值时取消。
- 焦点切换仍由 ADR-013 的 epoch/`CurrentInputContext` 规则独立取消，不
  依赖 AT-SPI。
- 残余：AT-SPI 名称可伪造（SEC-2）与 250 ms 陈旧窗口（SEC-3）。

### 3.4 连续采集与停止

- 第二次按键只设置停止标志，worker 停止读取、排空队列、`finish()` 最后
  一句、提交并 `end_continuous()`；空句不提交。
- 队列满时 `try_send` 失败 → 显式 `WroneError::Audio`；消费者在 join 后
  再次检查，避免把溢出当干净停止。
- 会话没有整段硬上限，但单句受 `audio.max_recording_seconds` 约束；这是
  产品要求，不是安全缺陷。

## 4. 隐私

- 不新增网络路径；AT-SPI 走本地会话总线。
- AT-SPI 只读应用名和 `ACTIVE`；不读文本/值/选区。
- 空句事件不包含文本；正常 `FinalText` 仍按既有 IPC/预编辑路径处理。
- 日志不记录转写全文；证据中的 AT-SPI live 日志只有应用名 `ptyxis`。

## 5. 放行意见

- 有界自动范围：**SIGN-OFF**。
- 默认配置下未发现终端听写或聚焦自动开麦路径。
- SEC-1/SEC-2/SEC-3 为已披露残余；SEC-3 的多值 fail-open 已修复。
- 真实 GNOME Wayland KVM 验收完成前，W-040 不得标记 DONE；完成时至少
  复测快速应用切换、终端白名单拒绝、关闭辅助功能总线后的失败关闭、第二次
  按键收尾。

## 6. 追加：真实 KVM 验收（2026-12-13）

真实 GNOME Wayland KVM guest 的 10 项验收全部 PASS（
`logs/kvm-20261213/results.jsonl`）：终端配置校验拒绝且运行时拒绝、非白名单
应用拒绝、应用切换取消且迟到文本 0 字符、辅助功能总线被真正阻断时热键失败
关闭、恢复后可重新开始。未发现新的安全阻断项；SEC-1/SEC-2 仍为已披露残余。
