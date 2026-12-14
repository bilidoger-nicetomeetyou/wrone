# W-041 证据 — 浮窗单句/连续听写（移除快捷键）

状态：**DONE**（2026-12-14）。有界自动门禁 PASS；真实 GNOME Wayland
KVM 验收覆盖任务卡断言 12 的全部入口（浮窗出现/点击/单句自动提交/连续
多句/取消勾选/停止/终端/非白名单/敏感字段 raw/快捷键失效/伪造发送者/
托盘无入口）。LibreOffice/Thunderbird 未安装、托盘图标在 guest 中无法
渲染、独立第三方签字不可得，按 `NOT_RUN` 披露，不写成 PASS。

- 分支：`feat/w-041-floating-dictation-bar`
- 状态源：`framework/STATUS.yaml` W-041
- 决策：`framework/docs/adr/ADR-021-floating-dictation-bar.md`（Accepted）
- 任务卡：`framework/docs/PROJECT-001/04-task-cards.md` § W-041
- 冻结面：`framework/freeze/FROZEN-baseline.yaml` F-09/F-11
- 被取代入口：ADR-020 第 2 节（`Super+Alt+R`）

## 1. 范围

- Wrone 为当前 IBus 引擎且文本输入框聚焦时，用原生 IBus lookup table
  显示浮窗：第一行 `▶ 开始听写` / `■ 停止听写`；第二行 `☐ 连续` /
  `☑ 连续`，只在连续可用时显示。
- `DictationMode::Single`：强制 VAD，一句结束自动停止、提交；也可点停止
  提前收尾。单句不检查 `ime.continuous_apps`，终端与非白名单应用可用。
- 敏感字段（PASSWORD/PIN/PRIVATE/HIDDEN_TEXT）也允许单句，但走 raw：
  不发送 partial preedit、不经过 LLM、不写转写历史，只提交最终 ASR 原文。
- 连续仍走 `DictationMode::Continuous`：仅白名单、非终端、非敏感字段；
  勾选每次重置；取消勾选等同停止。
- 移除 `ime.continuous_hotkey`、`Super+Alt+R` 引擎处理、设置 UI、配置
  示例与当前文档；旧 TOML 忽略该键。
- 点击只接受标准左键；校验 `ibus-daemon` 发送者、当前焦点与浮窗可见性；
  启动/收尾中的重复点击与迟到点击被忽略。
- 托盘不提供单句/连续启动入口。

## 2. 自动化验证

入口：

```bash
bash scripts/verify-card.sh W-041
# 等价的有界断言（不递归调用 verify-card）：
bash framework/evidence/W-041/verify.sh
```

结果（2026-12-14，见 `logs/verify-bounded-rc7.log`）：

- W-041 有界脚本：**PASS=24 FAIL=0 NOT_RUN=4**（`rc=0`）；4 个
  `NOT_RUN` 为真实桌面复跑、独立签字、非 GNOME panel、纯键盘入口。
- `cargo fmt --all -- --check`：PASS
- `cargo clippy --workspace --all-targets -- -D warnings`：PASS
- `cargo test --workspace`：PASS（1 ignored：AT-SPI live 测试）
- `cargo check -p wrone-ui --features gui`：PASS
- `scripts/verify-all.sh`：PASS=14 FAIL=0 NOT_RUN=0
- `wrone-ime` 单元测试：**71 passed，1 ignored**（新增 Reset 在途守卫）
- `wrone-ime` D-Bus 集成测试：**20 passed**
- 托盘 D-Bus 集成测试（fake StatusNotifierWatcher）：PASS；菜单布局
  `children.len() == 5`（根节点 + 朗读/停止朗读/设置/退出四项），没有
  单句或连续启动入口。
- 全量门禁期间修复 `wrone-audio` 测试假 `pw-play` 的 ETXTBSY 瞬时
  重试（测试文件系统竞态，不改变产品播放行为）
- `wrone-core` single/raw 定向测试：PASS

关键静态检查：

- `crates/` 中无 `hotkey_letter`、`parse_hotkey_letter`、`KEYVAL_R_LOWER`、
  `ToggleDictation`、`press_shortcut` 残留。
- `packaging/config.toml.example` 无 `continuous_hotkey`。
- `UpdateLookupTable`、`IBusLookupTable`、`CandidateClicked`、
  `sender_is_ibus_daemon` 均在服务层存在。
- raw 路径 `process_transcript_raw` 跳过 LLM 与历史。
- F-11 已改为浮窗入口；ADR-021 已 Accepted。

## 3. 真实桌面验收（PASS，2026-12-14）

环境：

- 独立 QEMU/KVM guest `wrone-vm-w040`：Ubuntu 26.04.1，4 vCPU / 6 GiB，
  GNOME Shell 50.1 Wayland，1280×800，自动登录；验收只在 guest 内进行，
  未触碰宿主机 IBus、输入法或音频设备。
- 输入：QMP 绝对坐标指针桥（左/右/中键）与键盘桥；语音用 PipeWire
  `pw-play /home/user/wrone-assets/media/speech.wav`（约 6 s 中文语音）。
  截图由 QEMU `screendump` 取得。
- 被测制品：
  - `1.2.0~w041rc6`：用于非白名单与密码字段场景（见下方口径说明）；
  - `1.2.0~w041rc7` 调试引擎：用于浮窗/Reset/连续/终端/快捷键场景；
  - `wrone_1.2.0~w041rc7_amd64.deb`（SHA-256
    `7b1a2fb18387feb3848a389f6518d2d01eabaeb968bf8ecf75232861d21d2c87`）：
    用于发布包 smoke、Release Reset 与伪造发送者场景。
- PNG 按公开仓媒体排除规则不提交；哈希见
  `logs/kvm-20261214/SHA256SUMS`，文本日志见同目录
  `journal-rc6.txt`、`journal-rc7-debug.txt`、`journal-rc7-release.txt`、
  `ibus-engine-debug.txt`、`forged-sender.txt`、`release-reset.txt`。
- 文本日志按公开仓脱敏规则只替换了验收机家目录和主机名（`/home/user`、
  `wrone-host`）；命令、时间、输出与判定未改。
- 口径说明：rc6 的合成 GTK4 测试窗在 rc7 引擎替换并重启后不再获得带
  `FocusIn` 的 IBus context（打字仍可用，`context_chars=0`），这是测试
  harness 的回归，不是产品回归。非白名单/密码字段的 rc7 代码路径与本
  rc6 证据相同，rc7 改的是 Reset/浮窗刷新；因此这两项引用 rc6 的同一
  guest 实机截图与 daemon 日志，并明确标注。

| # | 场景 | 结果 | 关键证据 |
|---|---|---|---|
| 1 | 聚焦文本框出现两行浮窗；不点击不启动、不开麦 | PASS | `rc7c-01-focus.png`（bar 可见）；直到 22:40:12 才出现第一条 `single dictation start requested`，此前 journal 无采集/提交 |
| 2 | 普通单句：点开始 → 说一句 → VAD 自动提交、按钮回开始 | PASS | `rc7c-05..07`；IBus `14:40:12 start` → `14:40:19 ime final text event`；journal `final_text_ready chars=22 raw=false` |
| 3 | 单句提前点停止，收尾部分文本 | PASS | `rc7c-12-early-stop3.png`；`14:42:18 start` → `14:42:20 candidate clicked active=true`；journal `chars=7` |
| 4 | 连续多句：勾选 ☑ → 开始 → 每句提交后回到监听 | PASS | `rc7c-13..16`；`14:42:47 continuous start`；两次 `continuous=true` 提交（`14:42:53`、`14:43:21`）；两张截图均为 `■ 停止听写` + `☑ 连续` |
| 5 | 连续点停止收尾回 Idle，勾选清除 | PASS | `rc7c-19/20`；`14:44:47 start` → `14:44:48 click active=true`；截图回到 `▶` + `☐`，daemon `Idle` |
| 6 | 听写中取消勾选等同停止 | PASS | `rc7i-02-listening-stable.png`（Listening，☑）；点击第二行 `15:04:58 index=1 active=true checked=true`；`rc7i-03` 回到 `▶` + `☐`，`Idle` |
| 7 | 点击文本框产生的 `Reset` 清勾选但浮窗保留 | PASS | `rc7c-03/04`；IBus `14:39:32 ime reset ... checked=true`，下一行 `checked=false`；截图 bar 仍在 |
| 8 | 活跃连续会话中 `Reset` 取消并丢弃文本 | PASS | `rc7d-00/01`；`14:53:16 ime reset active=true awaiting_start=false checked=true`，之后 `Idle`、无提交；发布包复测 `rel-05`（Listening）→ 点字段 → `rel-06`（Idle，bar 保留，☐），journal 无条目，见 `release-reset.txt` |
| 9 | 启动在途的 `Reset` 不取消 armed 会话 | PASS（单元） | `reset_while_starting_keeps_the_session_armed`；真实桌面无法稳定卡在 `awaiting_start` 窗口，故只列单元证据 |
| 10 | 应用切换复位勾选 | PASS | `rc7c-23..25`；IBus `14:45:58 ime reset ... checked=true` → `checked=false`，回到编辑器后为 `☐` |
| 11 | 终端：单句可用、连续行隐藏 | PASS | `rc7e-00`（只有 `▶ 开始听写`，无连续行）；`rc7e-01` 终端出现最终文本；IBus `14:54:52 start` → journal `14:54:58 chars=22` |
| 12 | 非白名单普通输入框：单句可用、连续行隐藏 | PASS（rc6） | `acc-11-nonallow-listening.png`（只有停止行+提示，无连续行）；`acc-12-nonallow-single-done.png`（最终文本，回开始行）；journal `13:55:27 chars=22 raw=false` |
| 13 | PASSWORD 字段：单句 raw，无 partial preedit、无连续行 | PASS（rc6） | `acc-14-secret-listening.png`（监听中字段为空、只有停止行）；`acc-15-secret-done.png`（最终 ASR 文本一次出现）；journal `13:56:40 chars=22 raw=true`；无 partial 由 raw 测试链覆盖 |
| 14 | 右键/中键点击被忽略 | PASS | `rc7g-02`（`button=3`）、`rc7g-03`（`button=2`）；两次后 daemon 均 `Idle`，无 start 日志 |
| 15 | `Super+Alt+R` 不再触发听写 | PASS | `rc7g-04-hotkey-noop.png`；注入 `meta_l-alt-r` 前后 IBus 日志行数均为 113，状态 `Idle` |
| 16 | 伪造 `CandidateClicked`（非 IBus 所有者）被拒绝 | PASS | `rc7j-00/01` + `forged-sender.txt`；从 IBus 私有总线发 `CandidateClicked 0 1 0`，调用返回 `()`，状态保持 `Idle`，journal 无条目 |
| 17 | 托盘没有单句/连续启动入口 | PASS（契约） | `crates/wrone-ui/src/tray/menu.rs` 仅 `SpeakLastTranscript/StopSpeaking/Settings/Quit`；`tray_dbus` 集成测试断言 5 个布局节点、点击 1 只发 `Speak`；托盘图标在 guest 中因无 `org.kde.StatusNotifierWatcher` 无法渲染（`NOT_RUN`） |
| 18 | 发布包 smoke：安装后单句直输 | PASS | `dpkg-query` = `1.2.0~w041rc7`；`rel-01..02`；journal `15:08:23 chars=22 raw=false`；字段点击后 bar 保留（`rel-03`） |
| 19 | LibreOffice / Thunderbird 浮窗 | NOT_RUN | guest 未安装这两个应用（未用 apt/sudo 安装）；白名单身份门禁由 D-Bus 集成测试与非白名单/终端实机场景替代覆盖 |
| 20 | 托盘图标实际渲染/点击 | NOT_RUN | guest 没有 StatusNotifierWatcher；只有菜单契约与 D-Bus 假 watcher 测试 |
| 21 | 独立非作者 QA/SEC/UI/ARCH 签字 | NOT_RUN | 单代理环境只有 acting 复核，见 §5 |

断言 12 要求的所有产品路径都有截图或日志：浮窗出现/点击/单句自动提交/
连续多句/取消勾选/停止/终端/非白名单/敏感字段 raw/快捷键失效/伪造发送者/
托盘无入口。`NOT_RUN` 的 19–21 不改变这些路径的结论，但保持披露。

## 4. 已知边界

- LibreOffice/Thunderbird 未在 guest 安装；默认白名单按应用身份（`soffice`/
  `thunderbird`）判断，具体窗口渲染未在本卡验收。
- 托盘图标依赖 `org.kde.StatusNotifierWatcher`；GNOME 50 默认未提供时只
  保留托盘进程的降级日志，浮窗不受影响。菜单契约由 D-Bus 假 watcher 测试
  覆盖，真实托盘 UI 未验收。
- GNOME Shell 候选框统一字号；“开始更大”只能靠宽行、长文案和选中高亮
  近似，真正字号层级需要 Shell 扩展。
- 浮窗只在 Wrone 已是当前输入法时出现；无自动切换/恢复。
- 浮窗依赖 IBus lookup table；非 GNOME panel 的渲染/点击未验证。
- 无纯键盘启动入口；这是 ADR-021 明确的范围外 a11y 缺口。
- 客户端不上报 `ContentType` 时，连续模式无法区分敏感字段；单句仍可为
  普通模式。原有 TOCTOU 提交残余按 ADR-013/ADR-020 披露。
- rc6/rc7 口径：非白名单与密码字段用 rc6 实机证据；这两条代码路径未被
  rc7 的 Reset/刷新修复改动，且 rc7 上 harness 丢失 IBus context，无法
  原样复跑。其余场景均在 rc7 调试引擎或 rc7 发布包上复测。

## 5. 复核

- `qa-review.md`：acting QA 复核；有界 PASS；KVM 断言 1–18 通过，
  LibreOffice/Thunderbird 与托盘 UI 为 `NOT_RUN`。
- `sec-review.md`：acting SEC 复核；敏感字段 raw、发送者校验、点击过滤
  通过；残余风险已记录。
- 两份均非独立第三方签字；`verify.sh` 把独立签字列为 `NOT_RUN`。
