# W-005 zbus IBus 引擎证据

- 结论：PASS（引擎侧合同 + 真实切换；2026-11-05 修复线格式后复验通过）。
  发布版 0.2.0 包内引擎的真实应用提交为 FAIL，详见顶部勘误；
  真实 GNOME Wayland 应用内提交仍为 1 项 NOT_RUN（见文末）。
- 日期：2026-11-01
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 环境：Ubuntu 26.04，GNOME Shell 50.1 Wayland，IBus 1.5.34-rc2
- 命令入口：`bash scripts/verify-card.sh W-005` → `framework/evidence/W-005/verify.sh`
- 原始日志：`verify-20261101-203448.log`
- 真实切换日志：`live-switch-20261101-203317.log`

> **2026-11-05 勘误（QA，真实 VM 复验）**
>
> 本文件下方第 3 条记录的 `gdbus monitor` 输出是**缺陷版本**的实际信号：
> 引擎发送的是裸字符串，`gdbus monitor` 会把 variant 展平，所以看起来“正确”；
> 真实 `ibus-daemon` 反序列化时对每条 preedit/commit 都报
> `ibus_serializable_deserialize_object: should not be reached` 和
> `text != NULL` 断言失败，信号被丢弃，焦点应用收不到文字。
>
> 修复提交 `4e7a1e2` 改为发送序列化的 `IBusText`（`CommitText` 体 `(v)`，
> preedit 体 `(vubu)`）。修复后真实 Ubuntu 26.04 VM 中 GTK4 输入框成功
> 收到提交文本，`IBUS_SERIALIZATION_CRITICALS=0`；A/B 证据见
> `framework/evidence/W-022/vm-usage/`。发布版 `0.2.0` 包内仍是缺陷引擎，
> 不能据此判 PASS。
>
> 同时修正 `verify.sh`：此前只在二进制不存在时才构建，实际跑的是 11 月 1 日
> 的旧 `target/debug/wrone-ibus`；现在每次强制构建，并断言序列化结构
> （`<<('IBusText', …)>>`），不再接受裸字符串。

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
   `PartialText("你好")` → `FinalText("你好，世界。")`。
   **2026-11-01 缺陷版本**的 `gdbus monitor` 输出（保留作对照）：
   ```text
   UpdatePreeditText (<'你好'>, uint32 2, true, uint32 0)
   CommitText (<'你好，世界。'>,)
   HidePreeditText ()
   ```
   这实际是裸字符串信号，会被 `ibus-daemon` 丢弃。修复后的正确线格式为：
   ```text
   UpdatePreeditText (<<('IBusText', @a{sv} {}, '你好', <('IBusAttrList', @a{sv} {}, @av [])>)>>, uint32 2, true, uint32 0)
   CommitText (<<('IBusText', @a{sv} {}, '你好，世界。', <('IBusAttrList', @a{sv} {}, @av [])>)>>,)
   HidePreeditText ()
   ```
   `verify.sh` 现在断言后者；fake daemon 同时收到
   `{"type":"start_dictation","mode":"toggle"}`。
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
test result: ok. 8 passed; 0 failed (wrone-ibus bin)
introspect + CreateEngine + ProcessKeyEvent: PASS
UpdatePreeditText (<<('IBusText', @a{sv} {}, '你好', <('IBusAttrList', @a{sv} {}, @av [])>)>>, uint32 2, true, uint32 0)
CommitText (<<('IBusText', @a{sv} {}, '你好，世界。', <('IBusAttrList', @a{sv} {}, @av [])>)>>,)
HidePreeditText ()
W-005 PASS
```

`22 项单测` 的旧记录对应修复前版本；`4e7a1e2` 新增线格式单测后为
`15 + 8 = 23` 项。

## NOT_RUN

- **真实 GNOME Wayland 文本编辑器焦点内插入**：仍未验证。2026-11-05 在
  Ubuntu 26.04 VM 的 Xvfb/X11 会话中，用引擎本地 `Ctrl+Alt+Space`
  触发真实 ASR，修复后的引擎已能把文本提交进 GTK4 输入框
  （见 `framework/evidence/W-022/vm-usage/`）；但这是 X11/Xvfb 路径，
  不是 GNOME Wayland，也不是物理按键。发布版 0.2.0 引擎在该 VM 中
  `DICTATION_COMMIT=FAIL`。因此本卡的真实 Wayland 应用落盘仍为
  `NOT_RUN`，不得写 PASS（F-10）。

## 已知限制

- 工厂当前对所有 `CreateEngine` 返回同一个 `/org/freedesktop/IBus/Engine/wrone` 对象。
  单输入上下文（正常桌面场景）可用；多窗口并发输入上下文需要按 context 派生对象路径，
  留给 W-016/W-019 细化。
- 引擎进程在切换走后可能由 IBus 保留复用；`live-switch.sh` 会显式结束它以免占用总线名。
