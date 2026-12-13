# W-038 连续听写与终端显式开关

- 状态：IN_PROGRESS（连续听写已在宿主验证；终端宿主验证与 QA/SEC 复核
  未运行）
- ADR：`framework/docs/adr/ADR-019-continuous-dictation-and-terminal-opt-in.md`
  （修订 ADR-013 第 2/4/5 节与 F-11）
- 分支：`feat/w-038-continuous-terminal`

## 设计

### 连续听写（`ime.continuous_dictation`，默认 `true`）

非空 `FinalText` 提交后，daemon 广播 `StateChanged(Idle)`。IBus 引擎在满足
以下全部条件时发送新的 `StartDictation { mode: Focus }`：

- 策略允许连续听写；
- 当前焦点仍是同一输入上下文（`active_mode == Some(DictationMode::Focus)`）；
- 上一个会话确实提交了非空文本；
- 未发生 `FocusOut` / `Disable` / `Reset`，用户没有手动 Toggle。

空文本、错误、焦点丢失、手动 Toggle、`continuous_dictation=false` 时不重启。
停顿超过既有 3 s 无语音预算时链路结束，需要重新聚焦；该限制已写入
`CHANGELOG.md` / `RELEASE-NOTES.md`。

### 终端听写（`ime.allow_terminal`，默认 `false`）

只有显式开启后，`IBUS_INPUT_PURPOSE_TERMINAL` 才允许启动听写。
`PASSWORD` / `PIN` / `PRIVATE` / `HIDDEN_TEXT` 永久排除，与开关无关。
设置窗口在开关旁显示命令执行风险说明。

### 热加载

`wrone-ibus` 启动时读取 `~/.config/wrone/config.toml`，每 2 s 检查
mtime/size；变化后重新解析并应用。读取失败回退默认策略并记录脱敏告警。

## 修复的两个运行时缺陷

1. `crates/wrone-core/src/pipeline.rs`：提交后 `active` 未在 `Idle` 广播前
   清除，导致下一次 `start` 认为仍在会话中。现在先清 `active` 再
   `transition(Idle)`；回归测试
   `commit_releases_the_guard_for_continuous_restart`。
2. `crates/wrone-core/src/runtime.rs`：daemon 把已结束的 worker 槽位保留为
   “busy”，第二次 `StartDictation` 被拒。现在当 `control.is_some()` 且
   pipeline 为 `Idle` 时回收槽位；回归测试
   `a_finished_worker_slot_is_reclaimed_for_continuous_restart`。

## 断言与结果

| # | 断言 | 结果 |
|---|---|---|
| 1 | 非空提交 + `Idle` 后再次 `StartDictation`，第二会话可再提交 | PASS（`cargo test -p wrone-ime`、`cargo test -p wrone-core --lib`） |
| 2 | 关闭连续听写 / 空文本 / `FocusOut` / 手动 Toggle / 非 `Idle` 不重启 | PASS（同上） |
| 3 | `allow_terminal=false` 不启动；`true` 启动；密码/PIN/隐藏文本永久排除 | PASS（单元测试） |
| 4 | 配置变化 2–4 s 内生效；读取失败不崩溃并告警 | PASS（`spawn_policy_watch` 单元测试 + 代码审查） |
| 5 | 设置窗口往返保存两个键，“Dictation”分组可见 | PASS（`cargo test -p wrone-ui settings::form`） |
| 6a | 真实 GNOME Wayland：GNOME Text Editor 连续两句提交 | PASS（`logs/host-continuous.log`，见下） |
| 6b | 真实 Ptyxis：默认不开麦，显式开启后开麦并提交 | **NOT_RUN**（宿主已按用户要求彻底卸载 1.0.1，未重新安装；脚本 `host-terminal.sh` 已就绪但未执行） |
| 6c | 真实应用密码框不开麦 | **NOT_RUN**（无稳定的可脚本化密码框） |
| 7 | fmt / clippy / test / verify-all / verify-card | 见 `verify-*.log`（提交前重跑） |
| 8 | `1.0.1` `.deb` 构建、版本正确、`1.0.0` 制品不变 | PASS（`.deb` 已构建；GA SHA 由 `verify.sh` 校验） |

### 宿主连续听写证据

`logs/host-continuous.log`（2026-11-29，真实 GNOME Wayland，GNOME Text Editor）：

- `continuous_commit_1=yes`、`continuous_commit_2=yes`
- `no_refocus_between_commits=yes`、`focus_in_between_commits=0`
- `continuous_rearm_events=2`、`continuous_rearm_count=3`
- daemon `final_text_ready` 3 次（`chars=31/32/31`，隐私安全计数）

harness 通过 IBus 私有总线
（`DBUS_SESSION_BUS_ADDRESS="$(ibus address)" dbus-monitor`）统计
`CommitText`/`FocusIn`；会话总线看不到 IBus 信号。

### 终端 harness 说明

`host-terminal.sh` 通过 XDG OpenURI portal 打开真实 Ptyxis 窗口（运行
`sleep 900`，避免执行识别结果），先验证默认配置不开麦，再写入
`ime.allow_terminal=true` 验证开麦与提交，结束后恢复原配置。脚本通过
`ibus address` 在 IBus 私有总线上监听 `FocusIn`；尚未在 1.0.1 安装上重跑。

## 未运行项（NOT_RUN）

- Ptyxis 终端默认关闭 / 显式开启的宿主验证（机器已卸载）。
- 真实密码框负向验证。
- `qa-review.md`、`sec-review.md` 非作者复核：子代理会话因额度限制失败，
  ADR-019 与 F-11 修订仍待 QA/SEC 签名。

因此 W-038 保持 IN_PROGRESS，1.0.1 不宣布为最终发布。
