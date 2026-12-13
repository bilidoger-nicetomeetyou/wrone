# W-040 证据 — 快捷键连续听写与应用白名单

状态：**DONE**（2026-12-13）。自动化门禁与真实 GNOME Wayland KVM 验收
均通过；KVM 结果为 10/10 PASS，见 §3。

- 分支：`feat/w-040-continuous-shortcut`（基于 `9756583`）
- 状态源：`framework/STATUS.yaml` W-040 `DONE`（W-038 已 `SUPERSEDED`）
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
- W-040 有界断言：20 PASS、0 FAIL、1 NOT_RUN（宿主机未安装/未运行
  wrone daemon 与 IBus 引擎；真实桌面场景由 §3 的 KVM guest 验收覆盖）。
- `cargo fmt`、`cargo clippy -D warnings`、`cargo check -p wrone-ui
  --features gui`：PASS。
- 真实 GNOME Wayland KVM 验收：10/10 PASS（2026-12-13，见 §3）。

结果日志：

- `logs/verify-bounded.log`：完整有界断言输出。
- `logs/atspi-live.log`：宿主 GNOME Wayland 上 AT-SPI 前台应用实时读取；
  结果 `focused apps: ["ptyxis"]`（只读取应用名与 ACTIVE 位，不读取文本）。

## 3. 真实桌面验收（PASS，10/10）

环境（2026-12-13）：

- 独立 QEMU/KVM guest：Ubuntu 26.04.1，4 vCPU / 6 GiB，GNOME Shell
  50.1 Wayland，自动登录。验收只在 guest 内进行，未触碰宿主机
  IBus、输入法或音频设备。
- 被测制品：`wrone_1.0.1-w040local_amd64.deb`（SHA-256
  `359b2b90776dee79ca90fbd5639dc8ce7043cf3ca9b40ececb47a716d7f64508`）。
  guest 内为真实 deb 安装：`wrone-daemon`、`wrone-ibus`、
  `wrone-settings` 与两个本地导入的 ASR 模型。
- 输入与音频：QMP 键盘桥发送真实 `Super+Alt+R`；PipeWire 虚拟源/汇
  `wrone-vm-mic`/`wrone-vm-sink` 播放 5.1 s 中文语音（
  `wrone-assets/media/speech.wav`）。截图 1280x800，来自同一次干净的
  全量运行；PNG 按公开仓媒体排除规则不提交，哈希见 `kvm/SHA256SUMS`，
  复现步骤见 `kvm/README.md`。
- 驱动：`kvm/harness/accept.py`（10 项验收；主机侧编排
  `run-acceptance.sh`）。原始结果 `logs/kvm-20261213/results.jsonl`，
  驱动日志 `logs/kvm-20261213/driver.log`。

| # | 场景 | 结果 | 关键观测 |
|---|---|---|---|
| 1 | 热键开始连续听写 | PASS | `Listening`，采集 `pw-record` pid `36505`，引擎 `wrone`，前台 `gnome-text-editor` |
| 2 | 两次停顿各提交一句且采集不中断 | PASS | 提交 1→2→3，句间/句后均 `Listening`，采集 pid 不变，落盘 44 字符 |
| 3 | 第二次热键停止并排空 | PASS | 语音中途停止后 `Idle`，采集进程退出，提交 3→4，落盘 54 字符 |
| 4 | 非白名单应用拒绝热键 | PASS | `gnome-calculator` 前台时 `Idle`，无采集进程 |
| 5 | 终端即使加入白名单也被拒绝 | PASS | 配置校验返回 1（terminal app 永久排除）；终端前台时 `Idle`、无采集 |
| 6 | PASSWORD/PIN 输入拒绝 | PASS | 密码框与 PIN 框均为 `Idle`，无采集，`password/pin_inserts=0` |
| 7 | 应用切换取消并丢弃迟到文本 | PASS | 切换后会话取消；提交数 4→4；迟到文本 0 字符 |
| 8 | 设置窗口显示听写字段 | PASS | `wrone-settings` 前台；快捷键/白名单/音频字段可见（`w040-s8-settings.png`，不随公开仓发布） |
| 9 | 长会话无整段超时 | PASS | 约 3 分 16 秒、20 次提交；45 s 静音期间保持 `Listening`；采集 pid 始终 `37133` |
| 10 | AT-SPI 不可用时失败关闭 | PASS | 真正阻断 a11y 总线激活后 `GetAddress` 失败，热键被拒绝（`Idle`、无采集）；恢复后新会话可正常启动 |

逐项证据：

- [x] `Super+Alt+R` 第一次按键后开始连续听写，麦克风指示出现。
- [x] 两次以上停顿各提交一句，提交期间采集不中断，会话保持 armed。
- [x] 第二次按键停止采集、提交最后一句、麦克风关闭、回到 Idle。
- [x] 非白名单应用（计算器）按键透传，不开始听写。
- [x] 终端即使加入白名单也被拒绝。
- [x] 密码/PIN 输入框拒绝快捷键；PRIVATE/HIDDEN_TEXT 由 §2 的单元/
      集成测试覆盖。
- [x] 切换到另一个应用时会话取消，迟到文本不提交。
- [x] 设置窗口渲染快捷键/白名单字段；文本框往返保存由 §2 的表单测试
      覆盖。
- [x] 长会议（> 数分钟、多句）无整段超时；队列不溢出。
- [x] 关闭辅助功能总线或应用不暴露 AT-SPI 时失败关闭。

检查 10 的不可用窗口不是只杀进程：驱动先 `systemctl --user mask
at-spi-dbus-bus.service`、隐藏 `org.a11y.Bus` 的 D-Bus 激活文件，再结束
`at-spi-bus-launcher`/`at-spi2-registryd`，并以 `org.a11y.Bus.GetAddress`
失败确认总线确实不可达；随后恢复单元、服务文件与
`toolkit-accessibility`，再验证新会话可启动。早期一次失败是测试只杀了
进程、D-Bus 立即自动拉起总线，并非产品 fail-open。

终端截图中的提示符与标题栏身份已做遮盖；产品行为、窗口状态与时间戳均
未改动。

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
  真实 KVM 验收已由 §3 补齐（10/10 PASS），W-040 转 DONE。复核中修复了
  空句残留 preedit、AT-SPI 多 `ACTIVE` 应用 fail-open、文档误称读取窗口
  角色、STATUS.yaml 缺卡等项。
- `sec-review.md`：非作者安全复核（acting）。结论：默认配置下未发现终端
  听写或聚焦自动开麦路径，SIGN-OFF（限有界自动范围）；AT-SPI 名称可伪造、
  250 ms 陈旧窗口与终端名单不完整作为已披露残余。§3 的 KVM 验收已覆盖
  终端拒绝、快速应用切换与 a11y 总线不可用失败关闭。

## 6. 文件索引

| 路径 | 内容 |
|---|---|
| `verify.sh` | 有界自动断言入口 |
| `logs/verify-bounded.log` | 门禁与定向测试输出 |
| `logs/atspi-live.log` | 宿主 AT-SPI 实时读取 |
| `logs/kvm-20261213/results.jsonl` | KVM 10 项验收逐项结果（10/10 PASS） |
| `logs/kvm-20261213/driver.log` | KVM 验收驱动完整日志 |
| `kvm/README.md` | KVM 环境、复现步骤与截图说明 |
| `kvm/SHA256SUMS` | 同一次运行的 8 张截图哈希（PNG 不随公开仓发布） |
| `kvm/harness/` | 验收驱动、guest setup、VM/键盘桥脚本 |
| `qa-review.md` | QA 复核结论 |
| `sec-review.md` | 安全复核结论 |
