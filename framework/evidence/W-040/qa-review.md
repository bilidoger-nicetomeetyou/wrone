# W-040 非作者 QA 复核 — 快捷键连续听写与应用白名单

- **复核角色：** QA（acting；单代理环境）
- **日期：** 2026-12-13
- **复核对象：** `feat/w-040-continuous-shortcut` 工作树，基线提交
  `9756583`（`feat(ime): continuous dictation, terminal opt-in, complete
  uninstall [W-038] [W-039]`）加本卡未提交变更集。
- **范围：** F-11、F-10；快捷键触发、连续采集/VAD 分句、应用白名单、终端
  与敏感上下文排除、AT-SPI 前台身份、队列边界、IPC 模式变更、配置/设置
  往返、证据与状态一致性。
- **方法：** 只读阅读源码、ADR、冻结面、任务卡与已有日志；用
  `git diff/status/log`、`grep` 和定向 `cargo test` 复核断言；未运行真实
  GNOME Wayland guest，未修改产品行为。首轮发现的 QA-2/QA-3 由本会话在
  复核后修复，并重跑定向测试；因此本文件是 **acting QA** 复核，不是独立
  第三方签字。

## 1. 结论

**有界自动范围 PASS；W-040 复核当时保持 IN_PROGRESS（后续 KVM 结果见 §6）。**

自动化断言、静态契约与定向测试均通过；真实 GNOME Wayland KVM 上的快捷键
投递、多句提交、第二次按键收尾和终端/非白名单拒绝仍是 `NOT_RUN`（见
QA-11）。在该项完成前不得把 W-040 标为 DONE，也不得把 `NOT_RUN` 写成
PASS。

## 2. 发现与处置

| ID | 严重度 | 发现 | 处置 |
|---|---|---|---|
| QA-1 | 门禁阻断 | `verify.sh` 要求 `qa-review.md` 与 `sec-review.md`，但两份文件均不存在，最近日志为 `PASS=19 FAIL=1 NOT_RUN=1`。 | 本文件与 `sec-review.md` 落盘；最终门禁复跑为 `FAIL=0`。 |
| QA-2 | 中 | `process_transcript_continuous` 在空转写时直接回到 `Listening`，不发送任何事件。若此前已有 partial preedit，界面会保留一句从未提交的旧文本，直到下一句 partial 或用户停止。 | 已修复：空句发送 `FinalText { text: "", used_llm: false }`；引擎只清 preedit、不提交、保持会话 armed。新增 pipeline 测试与 IME 空 final 测试。 |
| QA-3 | 中（隐私/正确性） | `focused_target_allowed` 原先在 AT-SPI 报告多个 `ACTIVE` 应用时，只要任意一个命中白名单就允许启动。应用切换瞬间同时出现终端与白名单应用时可能误开麦。 | 已修复：`environment_apps.len() != 1` 一律拒绝启动；活动会话在身份变为多值/空值时立即 `Cancel`。新增 `ambiguous_foreground_apps_fail_closed` 与 `app_list_becoming_ambiguous_cancels_a_continuous_session`。 |
| QA-4 | 低（文档真实性） | ADR-020 与 `verify.sh` 注释称 AT-SPI 读取“窗口角色”，实际只读取应用名和 `ACTIVE` 位。 | 已改为“应用名与 `ACTIVE` 状态位”；模块注释原本就是 name-only。 |
| QA-5 | 中（治理） | `framework/STATUS.yaml` 没有 W-040，W-038 仍为 `IN_PROGRESS`，B-007 仍引用已删除的 3 s 无声超时。 | 已更新：W-038 `SUPERSEDED`，W-040 `IN_PROGRESS`，B-007 改为白名单/终端/第二次按键语义。 |
| QA-6 | 低（证据） | `README.md` 曾写 `19 PASS、0 FAIL、1 NOT_RUN`，但 `logs/verify-bounded.log` 实际为 `19 PASS、1 FAIL、1 NOT_RUN`。 | 最终门禁后改为实际 `20 PASS、0 FAIL、1 NOT_RUN`，并保留日志。 |
| QA-7 | 低（兼容性，已接受） | `DictationMode::Focus` 被删除、改为 `Continuous`，`PROTOCOL_VERSION` 仍为 1。 | ADR-020 明确“同包发布、协议版本不变”。混用旧引擎/新 daemon 或反之会因未知枚举/版本校验失败关闭，不会录音；发布说明补充升级后重启 IBus/会话。 |
| QA-8 | 残余风险 | AT-SPI 每 250 ms 轮询；应用切换后短时间内可能仍看到旧身份。查询失败/超时发布空身份，按未知处理。 | 已记录在 README 与证据；真实 KVM 验收需覆盖快速切换。 |
| QA-9 | 残余风险 | 终端排除是有限名单；用户若把未列入名单的终端加入白名单，仍可能被允许。默认白名单不含终端。 | 默认路径安全；建议后续用 AT-SPI 角色/进程身份增强，本卡不以“完整终端枚举”冒充绝对保证。 |
| QA-10 | 已知限制 | LibreOffice 在 AT-SPI 只有应用级身份，默认白名单覆盖整个套件，不能只限 Writer。 | README 已明示；要收紧需窗口级身份，非本卡范围。 |
| QA-11 | PASS（2026-12-13） | 真实 GNOME Wayland KVM：`Super+Alt+R` 投递、多句提交、第二次按键收尾、终端/非白名单拒绝、密码框拒绝、应用切换取消。 | 复核当时记为 `NOT_RUN`；后续在独立 KVM guest 完成 10/10 PASS，见 §6 与 `logs/kvm-20261213/results.jsonl`。 |

## 3. 断言复核

以定向命令重新执行，不依赖 README 汇总：

| 断言 | 命令 | 结果 |
|---|---|---|
| 白名单/快捷键解析 | `cargo test -p wrone-foundation apps` | 9 passed |
| IME 引擎状态机 | `cargo test -p wrone-ime --lib` | 61 passed，1 ignored（AT-SPI live） |
| IME D-Bus 合同 | `cargo test -p wrone-ime --test focus_dictation_dbus` | 16 passed |
| 连续 runtime | `cargo test -p wrone-core runtime::tests::continuous` | 5 passed |
| 空句清 preedit | `cargo test -p wrone-core empty_continuous_sentence_clears_preedit_without_committing` | 1 passed |
| VAD 切分尾部 | `cargo test -p wrone-audio --lib chunk_tail_after_endpoint_belongs_to_the_next_detector` | 1 passed |
| 设置往返 | `cargo test -p wrone-ui --lib settings::form` | 12 passed |
| GUI feature 编译 | `cargo check -p wrone-ui --features gui` | PASS |
| 有界门禁 | `bash framework/evidence/W-040/verify.sh` | `PASS=20 FAIL=0 NOT_RUN=1` |
| AT-SPI 实时读取 | 同上门禁内的 ignored 测试 | `focused apps: ["ptyxis"]` |

关键静态检查：

- `crates/` 与 `packaging/` 中不再出现 `DictationMode::Focus`，也不再出现
  `ime.allow_terminal` / `ime.continuous_dictation`。
- `ime.continuous_hotkey` 与 `ime.continuous_apps` 已出现在示例配置、README
  与 CHANGELOG。
- F-11 标题与 `FROZEN-baseline.yaml` 的 ADR-020 修订一致；任务卡链接
  ADR-020。

## 4. 设计判断

- 焦点事件只用于确定提交目标、取消旧会话与隔离 `ContentType`，没有任何
  由 `FocusIn`/`FocusInId` 直接开麦的路径；满足“焦点绝不开始录音”。
- 第二次快捷键发送 `StopDictation`，worker 排空队列、`finish()` 最后一句、
  `end_continuous()` 回 `Idle`；空最后一句不提交。
- 队列溢出设置显式错误并中止，消费者在排空后再次检查标志，避免“刚好排空”
  把溢出误当干净停止。
- AT-SPI 多值身份已改为失败关闭；这是本轮最重要的隐私修复。

## 5. 放行意见

- 自动化/有界范围：**PASS**。
- 真实桌面范围：**NOT_RUN**（复核当时），W-040 继续 `IN_PROGRESS`。
- 建议在 KVM 验收时优先复测：快速应用切换（Text Editor ↔ Ptyxis）、
  LibreOffice/Thunderbird 的 AT-SPI 名称、第二次按键最后一句提交、关闭
  辅助功能总线后的失败关闭。

## 6. 追加：真实 KVM 验收（2026-12-13）

真实 GNOME Wayland KVM guest 的 10 项验收已完成并全部 PASS，原始结果见
`logs/kvm-20261213/results.jsonl` 与 `README.md` §3。覆盖本复核列出的
第二次按键最后一句提交、非白名单/终端拒绝、快速应用切换取消与 a11y 总线
不可用失败关闭。QA-11 由 `NOT_RUN` 更新为 PASS；W-040 转 `DONE`。
