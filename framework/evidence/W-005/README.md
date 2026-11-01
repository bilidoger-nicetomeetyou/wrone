# W-005 zbus IBus 引擎证据

- 结论：PASS（引擎侧合同 + 真实切换）；1 项 NOT_RUN（真实应用焦点内文字落盘，见文末）
- 日期：2026-11-01
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 环境：Ubuntu 26.04，GNOME Shell 50.1 Wayland，IBus 1.5.34-rc2
- 命令入口：`bash scripts/verify-card.sh W-005` → `framework/evidence/W-005/verify.sh`
- 原始日志：`verify-20261101-203448.log`
- 真实切换日志：`live-switch-20261101-203317.log`

## 断言核对

1. **单测覆盖**：`cargo test -p wrone-ime` 共 22 项（lib 15 + bin 7），覆盖：
   - `map_key`：三个 chord、Escape、release 掩码、普通按键放行；
   - preedit 状态机：partial 更新、final 提交并清空、取消后迟到 partial/final 不提交；
   - Escape 仅在 dictation/preedit 活跃时消费；
   - `Ctrl+Alt+R` 优先朗读选区，无选区回退 `LastTranscript`；
   - daemon `Error`/断线转为通知并清理 preedit。
2. **真实 IBus 私有总线**：`verify.sh` 启动 `wrone-ibus --no-ipc` 后：
   - `org.freedesktop.IBus.wrone` 获得总线名；
   - `CreateEngine("wrone")` 返回 `/org/freedesktop/IBus/Engine/wrone`；
   - `gdbus introspect` 可见 `ProcessKeyEvent/FocusIn/FocusOut/Reset/Enable/Disable/SetSurroundingText`；
   - `ProcessKeyEvent(space,65,CONTROL|MOD1)` 返回 `(true,)`，无修饰 space 返回 `(false,)`。
3. **preedit / commit 信号链**：用 fake daemon 注入 `StateChanged(Listening)` →
   `PartialText("你好")` → `FinalText("你好，世界。")`，`gdbus monitor` 实测：
   ```text
   UpdatePreeditText (<'你好'>, uint32 2, true, uint32 0)
   CommitText (<'你好，世界。'>,)
   HidePreeditText ()
   ```
   fake daemon 同时收到 `{"type":"start_dictation","mode":"toggle"}`。
4. **无阻塞回调（F-04）**：`ProcessKeyEvent` 只做一次短 `Mutex` 加锁 +
   `UnboundedSender::send`；没有 `block_on`、文件 I/O、模型加载或 socket 写入。
   IPC 读写、信号发射、重连全部在独立 tokio task。
5. **lint**：`cargo clippy -p wrone-ime --all-targets -- -D warnings` PASS。
6. **真实切换**：`live-switch.sh` 在真实 GNOME/IBus 会话执行
   `ibus engine wrone` → `ibus engine` 返回 `wrone`，IBus 自动拉起 `wrone-ibus --ibus`，
   私有总线上引擎对象可 introspect；退出 trap 恢复原输入法 `libpinyin` 并结束引擎进程。

## 关键输出

```text
test result: ok. 15 passed; 0 failed (wrone-ime lib)
test result: ok. 7 passed; 0 failed (wrone-ibus bin)
introspect + CreateEngine + ProcessKeyEvent: PASS
UpdatePreeditText (<'你好'>, uint32 2, true, uint32 0)
CommitText (<'你好，世界。'>,)
HidePreeditText ()
W-005 PASS
```

## NOT_RUN

- **GNOME 文本编辑器焦点内插入**：本机没有 `xdotool`/`ydotool`/`wtype`，无法在不引入
  注入工具（F-01 禁止作为产品路径）的前提下自动模拟物理按键并读取输入框。
  `CommitText` 是引擎交给面板的标准信号，fake daemon + `gdbus monitor` 已证明信号内容与时序；
  面板到应用的最后一跳需要在 W-019/人工验收中，用真实按键在 Text Editor 中完成并截图。
  在此之前不把“应用内文字落盘”写成 PASS（F-10）。

## 已知限制

- 工厂当前对所有 `CreateEngine` 返回同一个 `/org/freedesktop/IBus/Engine/wrone` 对象。
  单输入上下文（正常桌面场景）可用；多窗口并发输入上下文需要按 context 派生对象路径，
  留给 W-016/W-019 细化。
- 引擎进程在切换走后可能由 IBus 保留复用；`live-switch.sh` 会显式结束它以免占用总线名。
