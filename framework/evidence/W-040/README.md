# W-040 证据 — 快捷键连续听写与应用白名单

状态：**IN_PROGRESS**。自动化门禁已实现并通过；真实 GNOME Wayland KVM
验收 **NOT_RUN**，因此本卡不得标记 DONE。

- 分支：`feat/w-040-continuous-shortcut`（基于 `9756583`）
- 状态源：`framework/STATUS.yaml` W-040 `IN_PROGRESS`（W-038 已 `SUPERSEDED`）
- 决策：`framework/docs/adr/ADR-020-continuous-shortcut-and-app-allowlist.md`
- 任务卡：`framework/docs/PROJECT-001/04-task-cards.md` § W-040
- 冻结面：`framework/freeze/FROZEN-baseline.yaml` F-11

## 1. 范围

- 删除聚焦自动开麦（`DictationMode::Focus`）、3 s 无语音预算与
  `ime.continuous_dictation`；聚焦只注册为提交目标，不再触发录音。
- `ime.continuous_hotkey`（默认 `Super+Alt+R`）在 IBus
  `ProcessKeyEvent` 内做按下/松开开关：第一次 `StartDictation
  { mode: Continuous }`，第二次 `StopDictation`。自动重复直到松开不再触发。
- `ime.continuous_apps` 精确、忽略大小写匹配；空列表拒绝所有应用；配置
  校验拒绝终端条目；终端即使出现在白名单中也在运行时永久排除。
- 连续会话只有一个采集流：强制 VAD，按 `asr.endpoint_silence_ms` 逐句
  提交，每句后回到 `Listening`；无整段会话硬上限；第二次按键排空队列、
  提交最后一句并回到 `Idle`。
- 采集与提交通过有界队列解耦；队列溢出显式失败，绝不静默丢音频。
- GNOME Wayland 下用 AT-SPI 前台应用名替代 `gnome-shell` 客户端名；应用
  切换取消会话并丢弃未提交文本；无法确认身份时失败关闭。
- PASSWORD/PIN/PRIVATE/HIDDEN_TEXT 上下文永久拒绝；迟到 ContentType 变化
  取消会话。

非范围：单手鼠标/侧键/宏输入模式、XDG GlobalShortcuts portal、终端听写、
X11 之外的新提交路径。

## 2. 自动化验证

入口：

```bash
bash scripts/verify-card.sh W-040
# 等价的有界断言（不递归调用 verify-card）：
bash framework/evidence/W-040/verify.sh
```

`verify.sh` 依次执行：

1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace`
4. `cargo check -p wrone-ui --features gui`
5. `bash scripts/verify-all.sh`
6. 定向测试：foundation 白名单/快捷键、IME 引擎、IME D-Bus 合同、
   continuous runtime、有界队列溢出、VAD 切分尾部、设置往返。
7. 静态契约：无 `DictationMode::Focus` 残留、旧配置键已删除、新键已
   文档化、F-11 已更新、ADR-020 已链接。
8. 若当前会话有 GNOME Wayland + 辅助功能总线，运行 AT-SPI 实时测试。
9. 无桌面 guest 时把真实快捷键/多句/收尾/拒绝场景记为 `NOT_RUN`。

自动结果（2026-12-13）：

- 工作区测试：370 passed，0 failed，1 ignored（AT-SPI 实时测试默认忽略）。
- `verify-all.sh`：PASS。
- W-040 有界断言：20 PASS、0 FAIL、1 NOT_RUN（真实桌面场景）。
- `cargo fmt`、`cargo clippy -D warnings`、`cargo check -p wrone-ui
  --features gui`：PASS。

结果日志：

- `logs/verify-bounded.log`：完整有界断言输出。
- `logs/atspi-live.log`：宿主 GNOME Wayland 上 AT-SPI 前台应用实时读取；
  结果 `focused apps: ["ptyxis"]`（只读取应用名与 ACTIVE 位，不读取文本）。

## 3. 真实桌面验收（NOT_RUN）

以下场景需要在安装了 wrone IBus 引擎、daemon 与托盘的 GNOME Wayland
KVM guest 上人工执行。本机没有 wrone 引擎注册，`wrone-daemon.service`
未运行，因此全部记为 `NOT_RUN`：

- [ ] `Super+Alt+R` 第一次按键后开始连续听写，麦克风指示出现。
- [ ] 两次以上停顿各提交一句，提交期间采集不中断，会话保持 armed。
- [ ] 第二次按键停止采集、提交最后一句、麦克风关闭、回到 Idle。
- [ ] 非白名单应用（如终端、浏览器）按键透传，不开始听写。
- [ ] 终端即使加入白名单也被拒绝。
- [ ] 密码/PIN/PRIVATE/HIDDEN_TEXT 输入框拒绝快捷键。
- [ ] 切换到另一个应用时会话取消，迟到文本不提交。
- [ ] 设置窗口的快捷键/白名单文本框往返保存（表单层测试已 PASS，GTK
      窗口人工冒烟未运行）。
- [ ] 长会议（> 数分钟、多句）无整段超时；队列不溢出。
- [ ] 关闭辅助功能总线或应用不暴露 AT-SPI 时失败关闭。

在这些项目全部 PASS 之前，W-040 保持 `IN_PROGRESS`。

## 4. 已知限制与残余风险

- LibreOffice 在 AT-SPI 中只暴露 `soffice`/`soffice.bin` 一个应用名，
  无法区分 Writer/Calc/Impress。默认白名单因此覆盖整个 LibreOffice
  套件，而不是仅 Writer；要收紧到 Writer 需要窗口级身份，本卡未实现。
- AT-SPI 轮询间隔 250 ms：应用切换后最多约 250 ms 内仍可能按旧身份
  接受提交；FocusOut/Disable 等 IBus 事件会更快取消。
- GNOME Wayland 的客户端名是 `gnome-shell`，应用身份完全依赖 AT-SPI；
  辅助功能被禁用时连续模式失败关闭，只保留可命名的 X11/GTK 客户端路径。
- 快捷键仅在 Wrone 为当前 IBus 引擎时可见；组合键与桌面/应用快捷键
  冲突时由用户改配置解决，不注册全局抓键。

## 5. 复核

- `qa-review.md`：非作者 QA 复核（acting）。结论：有界自动范围 PASS；
  W-040 保持 `IN_PROGRESS`。复核中修复了空句残留 preedit、AT-SPI 多
  `ACTIVE` 应用 fail-open、文档误称读取窗口角色、STATUS.yaml 缺卡等项。
- `sec-review.md`：非作者安全复核（acting）。结论：默认配置下未发现终端
  听写或聚焦自动开麦路径，SIGN-OFF（限有界自动范围）；AT-SPI 名称可伪造、
  250 ms 陈旧窗口与终端名单不完整作为已披露残余，真实 KVM 验收必须覆盖
  快速切换与失败关闭。

## 6. 文件索引

| 路径 | 内容 |
|---|---|
| `verify.sh` | 有界自动断言入口 |
| `logs/verify-bounded.log` | 门禁与定向测试输出 |
| `logs/atspi-live.log` | 宿主 AT-SPI 实时读取 |
| `qa-review.md` | QA 复核结论 |
| `sec-review.md` | 安全复核结论 |
