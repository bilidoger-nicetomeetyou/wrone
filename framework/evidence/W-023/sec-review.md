# W-023 — SEC 限定范围复核（F-11 替代条款）

- 日期：2026-11-12
- 复核角色：SEC（acting，单代理复核；见“独立性说明”）
- 范围：ADR-013 的 F-11 替代条款 + W-023 真实 GNOME Wayland 证据
- 不在范围：完整 GA 安全审计、W-009 人工 CER、W-013 HQ TTS、
  W-024 视觉/可访问性、依赖 CVE 与渗透测试
- 被测候选：`0.2.0-preview.2-w023d`（本地验收构建，非分发件）
  - SHA-256：`f041fa7cc300bc34dbaf96069def5cd8591a62c208b4abc0fb7e8cd6741e2746`
  - 源码提交：`10471fd`（含 `c14c7f5`）
  - 分发件 `dist/wrone_0.2.0-preview.2_amd64.deb` 未被替换：
    `cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350`
- 结论：**SIGN-OFF（限 F-11 替代条款 / W-023 证据范围）**

## 独立性说明

本次复核在单代理环境执行。原计划由独立 SEC 子代理复核，但子代理因模型
用量限制未能启动；因此本文件由同一运行环境以 SEC 角色完成，属于
**acting SEC** 复核，不冒充独立第三方。复核方法保持对抗性：所有 README
数字均从 JSONL 重新计算，任何无法复现的断言都按 BLOCK 处理。GA 前仍建议
由独立人员复阅本文件与 `framework/evidence/W-023/`。

## 证据复算

在仓库根目录用 Python 重新读取 `framework/evidence/W-023/logs/*.jsonl`，
不依赖 README 中的汇总数字：

| 断言 | 复算结果 | 判定 |
|---|---|---|
| 压力矩阵总行数 | 140 | PASS |
| 带切换会话 | 140/140 | PASS |
| 分桶 | `commit` 80、`post` 20、`finalizing` 20、`listening` 20 | PASS |
| `commit` 桶落在 `FinalText` 后 0–240 ms | 66（阈值 ≥60） | PASS |
| `commit` 桶发出 `CommitText` / 落到 A | 77 / 72 | PASS |
| `post` 桶提交 / 落到 A | 19 / 19 | PASS |
| `finalizing` + `listening` 提交 | 0 / 0（共 40 次切换全部取消） | PASS |
| 跨应用插入（`cross_app_insert`） | 0 | 140 次中未观察到 |
| `FocusOut` 后迟到 A 插入（`stale_after_focus_out`） | 0 | PASS |
| 失败行（`result != PASS`） | 0 | PASS |
| 插入目标集合 | `{'A'}` 91 行、空 49 行；无 B/P/T | PASS |
| 对照 | 20/20 提交并插入 A；commit p50 721 ms、p95 750 ms；FinalText p50 719 ms、p95 745 ms | PASS |
| 负向控制 | 20 行：10 无焦点 + 10 `CurrentInputContext` 超时；0 提交、0 插入、0 失败；超时行 FinalText 707–724 ms | PASS |
| 冒烟 | 8/8 PASS（ASCII、Escape 空闲/取消、静默、FocusOut、密码、PIN、终端） | PASS |
| 上下文查询一致性 | 所有带 `context_queries` 的行 `expected_context == actual_context`，无不匹配 | PASS |
| `CommitText` 在 `FocusOutId` 后且发生插入 | 无 | PASS |

`commit` 桶有 2 行没有 `FinalText` 锚点（在 final 前被取消），不计入
0–240 ms 窗口；这不影响 66 ≥ 60 的阈值。

### 5 次“有提交信号但无插入”

iter 19/26/28/39/45 的 `CommitText` 在 `FocusOutId` **之前** 2.2–5.5 ms
发出，客户端在焦点切换中丢弃，`inserted_in` 为空，任何窗口都没有插入。
该情况被文档表述为“次数有界残余的外沿，可能丢失一次结果”，不是跨应用
插入，也没有被写成绝对安全。表述准确。

## F-11 逐条核对

1. **触发源**：只由 `FocusInId`/`FocusIn` 触发；`README`、`RELEASE-NOTES`
   和证据中的 `focus-order.txt` 均无 `SetGlobalEngine`。`verify-wayland-e2e`
   把 trace 中的 2 次 `SetGlobalEngine` 归因为 `ibus engine` CLI 的一次性
   连接（sender 存活 2.3 ms / 24.1 ms、各 2 行），长生命周期 Wrone 进程
   0 次。归因方法见 `scripts/verify-wayland-e2e.sh`。
2. **全局快捷键**：`global-shortcuts applications = @as []`，dconf 无
   `dev.wrone.Wrone`，包内无 `.desktop`，daemon 日志无 GlobalShortcuts。
3. **ContentType 排除**：`content_type_allowed()` 排除 purpose 8/9/10 与
   hints 2048/4096；`set_content_type()` 在已允许后转为排除时撤销启动；
   密码/PIN/终端冒烟均 `Idle` 且 0 插入；重新聚焦同一字段仍 `Idle`。
4. **焦点失效**：`FocusOut`/`Disable`/`Reset` 取消并丢弃；epoch + 目标引擎
   双重校验；`HidePreedit` 的受控例外在 ADR 中单独披露。
5. **提交前上下文检查**：`current_input_context()` 使用未缓存的
   `Properties.Get`，250 ms 超时；无焦点、不匹配、查询错误、超时均丢弃，
   查询返回后再次校验 epoch。负向控制 10/10 超时行有 FinalText、无
   CommitText，证明失败关闭路径真实执行。
6. **残余边界**：ADR、README、RELEASE-NOTES 一致表述为“次数有界、时间窗
   无硬实时上界、250 ms 只限制查询、不宣称绝对零跨应用提交”。未发现
   过度承诺。
7. **隐私边界**：`daemon.log` 不含转写全文（仅 `chars=22`）；音频不落盘；
   虚拟 PipeWire 声源只用于 F-11，不替代 W-009 人工 CER，文档已明示。
8. **冻结面范围**：拟修改 F-11 标题/条文并从 `contracts.config.keys_frozen`
   删除 `hotkeys.toggle_dictation`；未发现需要变更其他冻结键。该变更与
   ADR-013“配置契约变更”一节一致。

## 发现

| id | 严重度 | 发现 | 处置 |
|---|---|---|---|
| S1 | 低 | `UpdatePreedit` 与 `CommitText` 一样不携带上下文 id；ADR 已披露 preedit 同类窗口，提交前检查只保护 `CommitText`。 | 接受；发布说明继续披露，不在本卡扩大承诺。 |
| S2 | 低 | 客户端从不上报 `ContentType` 时，密码框可能短暂开麦；3 s 无声超时与迟到排除值取消只能缩短影响。 | 接受；README/RELEASE-NOTES 已列为已知边界。 |
| S3 | 低 | `CurrentInputContext` 查询与 `CommitText` 发送之间无法原子化；本次 140 次中未观察到跨应用插入，但 5 次信号在 `FocusOutId` 前 2–6 ms 发出后被丢弃。 | 接受；按次数有界残余披露，禁止写成绝对零。 |
| S4 | 信息 | 采集器用 sender 存活时间区分一次性 `ibus engine` CLI 与长生命周期 Wrone 进程；理论上极短命的 Wrone 进程可能被误分类。Wrone 的 daemon/tray/engine 均为长生命周期，且代码中已删除 `SetGlobalEngine` 写路径。 | 接受；归因逻辑与 trace 一并入库，可审计。 |
| S5 | 信息 | `logs/engine-switch.txt` 因脚本同时 `tee -a` 与 Python 写文件而重复一遍内容。 | 仅影响可读性，不影响结论，不阻塞签署。 |
| S6 | 信息 | `artifact.txt` 的 `commit` 为 `unknown`，未在包内嵌入源码提交；README 依据构建记录写为 `10471fd`。 | 建议后续候选设置 `WRONE_COMMIT` 并写入包元数据；不阻塞本次 F-11 签署。 |
| S7 | 信息 | `IBUS_SERIALIZATION_CRITICALS=0` 排除了 52 条 GNOME `translate_purpose` critical；这是 PIN/TERMINAL 探测的预期噪声，不是 IBus 序列化失败。 | 接受；区分依据写入 `logs/ibus-criticals.txt`。 |

未发现需要 BLOCK 的问题：所有矩阵阈值可复现，所有失败关闭路径有日志，
没有把 `NOT_RUN` 写成 `PASS`，没有跨应用插入被掩盖。

## 必须保留的残余风险

- Stock IBus 1.5.34 全局引擎模式下，`CommitText` 无上下文 id，提交前检查
  只能缩小、不能消除竞态；残余按次数有界（每次听写最多一个已生成的 final
  文本），时间窗无硬实时上界。
- 不上报 `ContentType` 的客户端无法被可靠排除；可能短暂录音，迟到排除值
  会取消并丢弃。
- W-023 使用虚拟 PipeWire 声源；物理麦克风、真实噪声环境和 W-009 人工
  双语 CER 仍为 `NOT_RUN`。
- 本次是 acting SEC 的限定范围复核；GA 前建议独立复阅。

## 签署条件

本次签署仅覆盖 F-11 替代条款与 W-023 证据，满足以下条件后方可修改冻结面：

1. W-023 证据与文档已提交（`882b86f` 及后续文档提交）。
2. 发布说明持续披露上述残余风险，不得改写为绝对零跨应用提交。
3. `FROZEN-baseline.yaml` 只改 F-11 标题/条文并删除
   `hotkeys.toggle_dictation`，不夹带其他冻结面变更。
4. W-009、W-013、W-024 等未完成项继续保持 `NOT_RUN`/`BLOCKED`/`FAIL`，
   不得因本次签署被标记为 PASS。

## 签字

| 角色 | 结论 | 日期 | 备注 |
|---|---|---|---|
| SEC（acting） | 已签（限定 F-11） | 2026-11-12 | 证据复算通过；残余边界已披露；GA 前建议独立复阅 |
