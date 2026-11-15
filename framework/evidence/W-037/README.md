# W-037 托盘朗读入口闭环

- 结论：**DONE（有界断言）**。始终失败的 `Read selection aloud` 已移除，替换为
  在有已提交转写时可用的 `Read latest transcript`；失败路径通过桌面通知可见。
  物理托盘点击、真实通知气泡与可听播放仍为 `NOT_RUN`。
- 日期：2026-11-15
- 测试包：`dist/wrone_0.2.0-preview.2-w024-local3_amd64.deb`
  （`0.2.0-preview.2-w024-local3`，sha256
  `71ffd8741c2029563b92a7acdfb03de706813acbc78d3e424b6833dbfd9c2fb4`）
- 环境：`wrone-vm`（Ubuntu 26.04，无图形登录；`notify-send` 未安装，用记录型
  stub 代替通知守护进程）
- 卡片门禁：`bash scripts/verify-card.sh W-037`

## 缺陷复现

打包版本 `0.2.0-preview.2` 的托盘菜单包含 `Read selection aloud`，点击后发送：

```text
Request::Speak { text: None, source: Selection }
```

daemon 固定拒绝：

```text
IPC error: speak requires explicit text until selection capture lands (W-017)
```

托盘只写 `WARN tray action rejected`，用户看不到任何反馈。与此同时
`source=last_transcript` 的读取依赖 `privacy.history_limit`；当
`privacy.retain_history = false`（VM 安装配置即如此）时，刚提交的转写也不会被
记住，`Read latest transcript` 同样返回 `no committed transcript`。中间构建
`w024-local2` 的实机测试复现了这一点：转写提交前后两次点击都被拒绝，
`notify_before=1 notify_after=2`。

## 选定方案

**产品决定**：GNOME 50 Wayland 没有可靠、离线、无需授权的选中文本捕获路径。
按卡片范围中的备选条款，删除 `Read selection aloud`，不保留“可点击但必然失败”
的入口；菜单项改为 `Read latest transcript`（`MenuAction::SpeakLastTranscript`，
`SpeakSource::LastTranscript`）。

- 托盘双击图标（SNI `SecondaryActivate`）也发送 `SpeakLastTranscript`。
- daemon 对第三方 `source=Selection` 仍显式返回 `unsupported`，不伪装支持；
  `source=Explicit` 且无文本返回 `ipc` 错误。
- 托盘在 daemon 拒绝、响应异常或 socket 不可达时调用 `notify-send`，显示
  与内容无关的固定提示；daemon 返回的 message 不写日志、不透传（F-03）。
- `Stop speaking` 保持可用，成功时不产生失败通知。

## 隐私边界

`Pipeline` 新增进程内字段 `last_transcript: Mutex<Option<String>>`：

- 每次提交转写都会更新，**与 `privacy.retain_history` 无关**；历史列表仍按配置
  保留或清空。
- 只为用户显式触发的 `Read latest transcript` 服务；不写日志、不落盘、不进入
  IPC 事件，daemon 重启即丢失。
- 日志只记录 `chars` 与 `used_llm`（如 `final text is ready for commit chars=4`），
  不记录文本。
- 该边界不改变 F-03 的默认行为：默认不保留历史，托盘只能读取最近一条，
  且必须由用户显式点击。

## 证据

| 文件 | 内容 |
|---|---|
| `logs/00-artifact.log` | 安装版本与 `/usr/bin/wrone`、`wrone-tray`、`wrone-settings` 哈希 |
| `logs/01-fake-daemon-failure.log` | 假 daemon 固定拒绝 `speak`：托盘拒绝 + 1 条通知；`Stop speaking` 成功且无额外通知 |
| `logs/02-live-mock-accept.log` | 真实 mock daemon：提交前拒绝并通知（`notify_before=1`），提交后接受（`notify_after=1`），`Stop speaking` 接受 |
| `harness/fake-tray-daemon.py` | 模拟 `ipc` 拒绝与成功响应 |
| `harness/tray-actions.py` | 通过 DBusMenu `Event` 触发菜单项 |
| `harness/tray-failure-test.sh` | 假 daemon 失败路径，可重复执行 |
| `harness/tray-live-test.sh` | mock daemon 端到端路径，可重复执行 |

关键日志：

```text
WARN tray action rejected action="Read latest transcript" code="ipc"
INFO tray action accepted action="Read latest transcript"
INFO tray action accepted action="Stop speaking"
INFO tray quit requested
```

```text
Wrone No committed transcript is available yet. Finish a dictation, then try again.
```

## 复现

在主机把 harness 与 IPC 客户端送进 VM：

```bash
mkdir -p /tmp/w037-harness
cp framework/evidence/W-037/harness/* /tmp/w037-harness/
cp scripts/wrone_ipc.py /tmp/w037-harness/
tar -C /tmp/w037-harness -czf /tmp/w037-harness.tar.gz .
multipass transfer /tmp/w037-harness.tar.gz wrone-vm:/home/ubuntu/w037-harness.tar.gz
multipass exec wrone-vm -- bash -c \
  'rm -rf /tmp/w037/harness && mkdir -p /tmp/w037/harness && \
   tar -C /tmp/w037/harness -xzf /home/ubuntu/w037-harness.tar.gz && \
   chmod +x /tmp/w037/harness/*.sh /tmp/w037/harness/*.py'
```

VM 内需要安装 `wrone` 包与 `python3`；`notify-send` 由脚本生成的 stub 代替。

```bash
# 假 daemon：固定拒绝 speak，验证通知与 Stop 成功
/tmp/w037/harness/tray-failure-test.sh

# 真实 mock daemon：提交前拒绝、提交后接受
/tmp/w037/harness/tray-live-test.sh
```

`tray-live-test.sh` 会启动 `wrone daemon --mock --foreground`，不触碰模型或
真实音频，也不会写 `/home/ubuntu/.config/wrone/config.toml`。

## 门禁

```bash
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-ui -p wrone-core
bash scripts/verify-all.sh
bash scripts/verify-card.sh W-037
```

`verify.sh` 重新校验包哈希/版本、托盘与 daemon 源码契约、两份 VM 日志标记、
“失败只通知一次”以及相关单测；物理边界以行首 `NOT_RUN:` 输出。

## 未运行边界

- 真实桌面通知气泡的渲染与点击（VM 无 `notify-send`/通知守护进程，使用 stub）。
- 物理托盘图标点击与菜单展开（通过 DBusMenu `Event` 注入，非真实鼠标）。
- 可听 TTS 播放（VM 无音频输出设备）。
- 断言 1 的原始表述“朗读选中文本”：选中文本捕获已按产品决定移除，不记为 PASS。
