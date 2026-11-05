# W-022 真实 VM 安装与使用测试证据

- 结论：**在真实 Ubuntu 26.04 虚拟机中，`0.2.0-preview.1` 包
  `DICTATION_COMMIT=FAIL`（IBus 线格式缺陷）；含 `4e7a1e2` 修复的
  `0.2.0-preview.2` 包原样安装后 `OVERALL=PASS`，真实 ASR、IBus 提交、
  TTS 与设置窗口均通过。真实 GNOME Wayland 人工视觉/交互复核仍为
  `NOT_RUN`。**
- 日期：2026-11-05
- 被测包 1（失败对照）：`dist/wrone_0.2.0_amd64.deb`
  SHA-256 `67da7ae2d4ed405458cce2564b5a4cf48d8aa2d9af2a0ebde547bde5a2898cd7`
- 被测包 2（通过）：`dist/wrone_0.2.0-preview.2_amd64.deb`
  SHA-256 `f9b6ccc38c968b5626582694086d29c8d9ddf23cc3b2fbadb057c4ef42162d9b`
- VM：Multipass `wrone-vm`，Ubuntu 26.04.1 LTS，
  kernel `7.0.0-38-generic`，4 vCPU / 5.8 GiB RAM / 38 GB 磁盘
- 桌面环境：**Xvfb 1440×900 + openbox（X11）**，不是 GNOME Wayland
- IBus 1.5.34-rc2；PipeWire 1.6.2；已安装 `wrone` 0.2.0
  （同一包内提供 `wrone`、`wrone-daemon`、`wrone-ibus`、`wrone-settings`、
  `wrone-tray`）

## 1. 测试方法

目标是走真实安装产物和真实使用路径，而不是只做包结构检查：

1. 在 VM 内用 `apt`/`dpkg` 安装 `.deb`，确认
   `/usr/share/ibus/component/wrone-ibus.component.xml` 的
   `<exec>` 为 `/usr/bin/wrone-ibus --ibus`。
2. 将主机 `/mnt/models` 中的模型通过 `wrone models import` 导入，
   由程序自己完成尺寸/SHA-256 校验：
   - `asr-streaming-zipformer-bilingual-zh-en`（189.1 MiB）
   - `asr-sensevoice-small-int8`（230.4 MiB，二次识别）
   - `tts-kokoro-multi-lang-v1-1-fp32`（369.5 MiB）
   - LLM 未导入，配置中显式 `llm.enabled = false`；本证据不覆盖润色。
3. 用 PipeWire `pw-loopback` 建立虚拟麦克风
   （`wrone_virtual_sink` → `wrone_virtual_mic`），另建
   `support.null-audio-sink` 时钟节点；ASR 输入和 TTS 输出都经过真实
   PipeWire 图，不使用 mock 后端。
4. 启动真实 `wrone-daemon`，加载真实 sherpa-onnx 流式 ASR、SenseVoice
   二次识别与 Kokoro TTS。
5. 聚焦一个 GTK4 `Gtk.Entry`，用 `xdotool` 发送引擎本地绑定
   **`Ctrl+Alt+Space`** 启动听写；随后把模型自带的
   `test_wavs/0.wav` 播放进虚拟麦克风。启动路径不是 IPC 伪造的
   `start` 请求。
6. 观察 IBus 引擎信号、`ibus-daemon` 反序列化日志、GTK4 输入框内容、
   TTS 回环录音和设置窗口截图。

测试配置（见 `harness/config.toml`）关键项：

```toml
[audio]
device = "wrone_virtual_mic"

[asr]
endpoint_silence_ms = 3000   # 0.wav 在 “MONDAY” 后有约 1.55 s 停顿

[llm]
enabled = false

[privacy]
log_transcripts = false
retain_history = false
```

## 2. A/B 结果：发布引擎 vs 修复引擎

| 项目 | 发布的 0.2.0 引擎 | `4e7a1e2` 修复引擎 |
|---|---|---|
| `wrone-ibus` SHA-256 | `ef3c3208…fb0094e` | `25a30be6…20b5e253` |
| 引擎发出的信号 | 13× `UpdatePreeditText` + 1× `CommitText` | 同左 |
| `ibus-daemon` 反序列化 | **14 次失败**，见下 | **0 次失败** |
| GTK4 输入框最终文本 | 空 | `昨天是Mdaytoday is Li.the day after tomorrow是星期3。` |
| `DICTATION_COMMIT` | **FAIL** | **PASS** |
| 完整 harness | `OVERALL=FAIL` | `OVERALL=PASS` |

### preview.2 发布包复验

上面的修复引擎最初是手工替换 `/usr/bin/wrone-ibus` 验证的。为排除
“只有手工替换才通过”，2026-11-05 16:01 又用发布门禁重新构建的
`wrone_0.2.0-preview.2_amd64.deb` 在 VM 内 `dpkg -i` 覆盖安装，
确认落盘引擎为 `e2cf1d45…`、组件 `<exec>` 为
`/usr/bin/wrone-ibus --ibus`，然后用同一套 `run_test.sh` 重跑：

```text
wrone 0.2.0-preview.2
IBUS_ENGINE=PASS
DAEMON_SOCKET=PASS
entry text: 昨天是Mdaytoday is Li.the day after tomorrow是星期3。
DICTATION_COMMIT=PASS
IBUS_SERIALIZATION_CRITICALS=0
TTS_AUDIO=PASS
SETTINGS_GUI=PASS
transcript matches in daemon log: 0
OVERALL=PASS
```

原始日志与截图在 `preview2/`。这一步证明了**发布制品本身**（不是手工
替换的二进制）在真实 VM 中可用。

发布引擎的 `CommitText` 信号体是裸字符串：

```text
member=CommitText
  variant       string "Z天是MdayTodayday is Li Ba.the day after tomorrow是星期3."
```

`ibus-daemon` 对每条 preedit/commit 信号都报：

```text
IBUS-CRITICAL **: file ibusserializable.c: line 298
  (ibus_serializable_deserialize_object): should not be reached
IBUS-CRITICAL **: bus_engine_proxy_g_signal:
  assertion 'text != NULL' failed
```

因此信号虽然能在 `dbus-monitor` 里看到，却不会进入焦点应用。
完整计数与原始日志见 `released-engine-criticals.txt`、
`released-engine-commit-signal.txt`、`summary-released-artifact.txt`。

### 根因与修复

IBus 的 `CommitText`/`UpdatePreeditText` 不接收裸字符串，而是要求：

- `CommitText` 信号体：`(v)`
- `UpdatePreeditText` 信号体：`(vubu)`
- variant 内是序列化的 `IBusText`：`(s a{sv} s v)`
- 末尾 variant 内是 `IBusAttrList`：`(s a{sv} av)`

修复提交 `4e7a1e2`（分支 `fix/w-005-ibus-text-wire-format`）在
`crates/wrone-ime/src/service.rs` 构造上述对象，并新增单测
`ibus_text_uses_the_serialized_object_wire_format`。`cargo test -p wrone-ime`
23 项通过，fmt/clippy 通过。同一分支的 `4610416` 修正了 W-005 门禁：
此前它复用旧的 `target/debug/wrone-ibus`，且只断言 gdbus 展平后的字符串；
现在每次重建并断言序列化结构。

> **发布影响**：`dist/wrone_0.2.0_amd64.deb` 与 `v0.2.0-preview.1`
> 是缺陷版本，不能分发。`0.2.0-preview.2` 已包含修复，并已用发布包在
> 真实 VM 中复验通过（见上）；只能分发 preview.2 或更新版本。

## 3. 修复后完整运行结果

来自 `summary-patched.txt`（手工替换修复引擎）与 `preview2/summary.txt`
（preview.2 发布包，结果相同）：

| 断言 | 结果 | 实际观察 |
|---|---|---|
| `IBUS_ENGINE` | **PASS** | `ibus list-engine` 出现 `wrone - Wrone 离线语音`，`ibus engine` 为 `wrone` |
| `DAEMON_SOCKET` | **PASS** | `wrone status` 返回 protocol v1、`state: Idle`；socket 目录 0700、socket 0600 |
| `wrone doctor` | **PASS** | `pw-record`、`pw-play`、`IBus global engine: wrone` 均 `[ok]` |
| `DICTATION_COMMIT` | **PASS** | `Ctrl+Alt+Space` → `state: Listening` → 真实流式 ASR + 二次识别 → GTK4 输入框收到文本 |
| `IBUS_SERIALIZATION_CRITICALS` | **0** | 修复引擎不再触发 `ibus-daemon` critical |
| `TTS_AUDIO` | **PASS** | 真实 Kokoro 合成并播放；25 s 回环采集窗口内检测到非静音（peak 9170，normalized RMS 0.01741） |
| `SETTINGS_GUI` | **PASS** | 安装的 `/usr/bin/wrone-settings` 映射 560×760 窗口；`--smoke-test` rc=0 |
| 隐私 | **PASS** | `log_transcripts=false` 下，daemon 日志中最终转写匹配数 = 0 |
| `OVERALL` | **PASS** | 上述断言全部满足 |

识别质量说明：最终文本是真实 SenseVoice 二次识别结果，但该测试
WAV 的识别质量本身较差（例如 `MONDAY` 被压成 `Mday`），本证据只证明
**链路真实、提交成功**，不证明 CER 达标。daemon 日志显示流式 final
47 字符，二次识别 359 ms / 14.92 s 音频，在 800 ms 预算内替换成功。

截图：

- `screenshots/dictation-preedit.png`：输入框 preedit 显示
  `昨天是 MONDAY`，证明 preedit 信号被 GTK4 接受并渲染。
- `screenshots/entry-after-commit.png`：最终文本已提交进输入框。
- `screenshots/settings-window.png`：设置窗口在 VM 中真实渲染，
  麦克风字段为 `wrone_virtual_mic`，延迟 3000 ms。

## 4. 已验证 / 未验证边界

**本证据实际验证：**

- `.deb` 在干净 Ubuntu 26.04 VM 中可安装，组件注册、可执行文件和
  模型清单落盘正确。
- 真实模型导入、真实 PipeWire 采集/播放、真实 sherpa-onnx ASR、
  SenseVoice 二次识别、Kokoro TTS。
- 引擎本地热键 `Ctrl+Alt+Space` 触发听写，preedit 与 commit 均被
  `ibus-daemon` 和 GTK4 正确处理。
- 设置窗口作为安装后的真实二进制可启动、映射、渲染并通过 smoke；
  TTS 播放有可测量的非静音音频输出（25 s 采集窗口，而非 TTS 语音时长），
  daemon 日志同时记录 Kokoro 合成和 `speaking/synthesizing/playing` 状态。

**NOT_RUN（不得计为 PASS）：**

- **真实 GNOME Wayland 会话**：未运行 GNOME Shell，未验证 Wayland 下
  GTK4/IBus 焦点、portal `GlobalShortcuts` 物理热键、托盘、
  HiDPI、暗色主题、动画与屏幕阅读器。
- **LLM 润色**：VM 中显式关闭，未导入 LLM，未验证 prompt/回退。
- **物理麦克风/扬声器**：使用 PipeWire 虚拟回环，不是实体设备。
- **设置窗口交互**：只验证启动、映射、渲染和 `--smoke-test`；
  未逐项点击、修改并保存，未验证保存后的 daemon 行为。
- **systemd 用户服务**：daemon 以前台进程运行，未在真实登录会话中
  `systemctl --user enable/start`。
- **模型下载**：模型由挂载资产导入，未走 ModelScope 下载路径。
- **升级/卸载/重启**：本次只做一次安装；升级、卸载、重启后恢复
  由 W-018/W-021 的独立证据覆盖，不在本文件重复声明。
- **主观音质/真人 CER**：只证明 TTS 有真实音频输出，不做听感或
  识别准确率结论。

## 5. 复现

测试脚本在 `harness/`：

| 文件 | 用途 |
|---|---|
| `run_test.sh` | 外层：`dbus-run-session` + Xvfb/openbox + PipeWire + 结果打包 |
| `inner_test.sh` | 完整断言：安装检查、引擎、daemon、听写、TTS、设置、隐私 |
| `debug_commit.sh` | 聚焦 A/B：`Ctrl+Alt+Space` → ASR → IBus 信号/输入框 |
| `entry_app.py` | 最小 GTK4 输入框，用于观察真实 commit |
| `ipc_client.py` | protocol-v1 IPC 客户端（仅用于状态/TTS，不用于伪造听写启动） |
| `config.toml` | VM 测试配置 |

VM 内复现步骤（需要 disposable VM，脚本会清理进程和运行时目录）：

```bash
# 1. 安装包并导入模型（略，见 summary-patched.txt 的环境段）
# 2. 完整测试
bash /home/ubuntu/wrone-vm-test/run_test.sh

# 3. 聚焦 A/B（发布引擎）
sudo install -m 0755 /home/ubuntu/wrone-ibus.0.2.0.orig /usr/bin/wrone-ibus
WRONE_DICTATION_MODE=key dbus-run-session -- bash /home/ubuntu/wrone-vm-test/debug_commit.sh

# 4. 恢复修复引擎
sudo install -m 0755 /home/ubuntu/wrone-ibus-fixed /usr/bin/wrone-ibus
```

注意：`run_test.sh` 会启动/终止 Xvfb、IBus、PipeWire、WirePlumber 和
`wrone-daemon`，只应在专用测试 VM 中运行。脚本假设模型挂载在
`/mnt/models`，测试文件位于 `/home/ubuntu/wrone-vm-test`。

## 6. 文件索引

- `summary-patched.txt`：修复引擎完整运行日志（`OVERALL=PASS`）
- `summary-released-artifact.txt`：发布 0.2.0 引擎完整运行日志
  （`DICTATION_COMMIT=FAIL`、`OVERALL=FAIL`）
- `released-engine-criticals.txt`：发布引擎的 IBus critical 原文与计数
- `released-engine-commit-signal.txt`：发布引擎 `CommitText` 裸字符串信号
- `ibus-daemon-patched.log`：修复引擎运行时的 daemon 日志（无 critical）
- `daemon-patched.log`、`doctor.log`、`entry.txt`、`tts-analysis.txt`、
  `settings-smoke.log`：修复运行的关键输出
- `screenshots/`：preedit、commit 后输入框、设置窗口
- `preview2/`：`0.2.0-preview.2` 发布包原样安装后的同一套完整日志与截图
- `hashes.txt`：包、两个引擎、截图与 TTS 录音的 SHA-256
- `harness/`：可复现脚本与测试配置
