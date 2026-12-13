# W-040 KVM 验收复现 — 2026-12-13

本目录保存真实 GNOME Wayland 验收的驱动与结果索引。公开仓只保留文本；
PNG 截图按公开仓媒体排除规则不提交，哈希见 `SHA256SUMS`。

## 1. 环境

- 宿主：Linux，Docker 容器 `wrone-vm-w040` 内运行 QEMU/KVM。
- guest：Ubuntu 26.04.1 cloud image，4 vCPU / 6 GiB，GNOME Shell 50.1
  Wayland，自动登录，SSH 转发 `127.0.0.1:2222`。
- 被测制品：`wrone_1.0.1-w040local_amd64.deb`，SHA-256
  `359b2b90776dee79ca90fbd5639dc8ce7043cf3ca9b40ececb47a716d7f64508`。
- ASR 模型：`streaming-zipformer-bilingual-zh-en-2023-02-20` 与
  `sensevoice`，从宿主机本地目录导入 guest；模型本身不进入公开仓。
- 音频：PipeWire 虚拟源/汇 `wrone-vm-mic`/`wrone-vm-sink`，播放
  `wrone-assets/media/speech.wav`（5.1 s 中文语音）。
- 输入：QMP 键盘桥 `input-bridge-w040.py` 发送真实 `Super+Alt+R`；
  截图通过 QEMU `screendump` 取得，1280x800。

## 2. 目录

| 路径 | 内容 |
|---|---|
| `harness/run-vm-w040.sh` | 启动/停止/SSH/截图（容器 + QEMU + QMP） |
| `harness/input-bridge-w040.py` | 容器内键盘/截图 TCP 桥（默认 8877） |
| `harness/guest-setup.sh` | guest 内安装 deb、导入模型、配置 IBus/音频/daemon |
| `harness/accept.py` | 10 项验收驱动，输出 `results.jsonl` 与 `driver.log` |
| `harness/app.py` | PASSWORD/PIN 等 GTK 测试窗口（复用 W-023 harness） |
| `harness/run-acceptance.sh` | 宿主侧 setup/run/evidence 编排 |
| `harness/collect-evidence.sh` | 回收文本结果；截图写到仓库外并生成哈希 |
| `../logs/kvm-20261213/` | 本次运行的逐项结果与完整驱动日志 |

## 3. 复现步骤

```bash
# 1) 准备 VM 资产：Ubuntu cloud image、seed ISO、可选 overlay
#    默认目录由 run-vm-w040.sh 的 ASSETS 决定。
export WRONE_VM_ASSETS=$HOME/wrone-vm-assets
export WRONE_VM_KEY=/tmp/opencode/wrone-vm-key
export WRONE_VM_GUEST=user@127.0.0.1

# 2) 启动 guest 并安装候选 deb/模型
./harness/run-vm-w040.sh start
./harness/run-acceptance.sh setup

# 3) 跑 10 项（全部或 --only 1,2,...）
./harness/run-acceptance.sh run

# 4) 回收文本结果；PNG 留在仓库外
./harness/collect-evidence.sh \
  "$PWD/../logs/kvm-$(date +%Y%m%d)" \
  "$HOME/wrone-evidence-shots/w040"
```

`accept.py` 支持 `--only`、`WRONE_EVIDENCE`、`WRONE_CLIP`、`WRONE_SINK`、
`WRONE_BRIDGE` 等环境变量；默认值按 guest 的 `$HOME` 解析。运行时需要
guest 内已安装 `wrone`、`pw-record`、`gdbus`、`gsettings`、`ibus`，以及
可用的 AT-SPI 会话总线。公开脚本默认 guest 用户为 `user`；本次运行的
guest 账户是本地测试账户，复现时用 `WRONE_VM_GUEST` 指向实际账户即可
（guest 路径会按 `/home/<user>` 推导）。

## 4. 本次结果

`../logs/kvm-20261213/results.jsonl` 共 10 行，全部 `PASS`；
`driver.log` 记录同一次干净全量运行（14:28:11–14:36:11），
`failures=0`。

关键观测：

- 连续会话 20 次提交，45 s 静音期间保持 `Listening`，采集 PID 不变。
- 终端配置校验拒绝 + 运行时拒绝；密码/PIN 零插入；应用切换后迟到文本 0。
- AT-SPI 不可用通过 mask user unit + 隐藏 D-Bus 激活文件真正阻断，
  `GetAddress` 失败后热键被拒绝；恢复后会话可重新启动。

## 5. 截图

8 张 PNG 未提交到公开仓，文件名为：

`w040-s1-listening.png`、`w040-s3-idle.png`、
`w040-s4-calculator.png`、`w040-s5-terminal.png`、
`w040-s6-password.png`、`w040-s8-settings.png`、
`w040-s9-mid.png`、`w040-s10-no-a11y.png`。

SHA-256 见 `SHA256SUMS`。其中 `w040-s5-terminal.png` 的终端提示符与
标题栏身份已在本地副本中遮盖；其余截图未改动。
