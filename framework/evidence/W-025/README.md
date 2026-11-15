# W-025 真实 user systemd、崩溃恢复与升级/回滚

- owner：UI（ARCH 协助）
- 状态：READY（自动证据完成；物理登录/真实 IBus 提交与截图仍 `NOT_RUN`）
- 日期：2026-11-15（会话/崩溃/journald 证据 2026-11-10；真实 RC 矩阵 2026-11-15）
- 分支：`test/w-025-session-lifecycle`（基于 W-024 `227439f`；验收包构建于
  W-025 `ae5e54c`）；RC 制品构建于 `release/w-025-rc1` `736332b`
- 依赖：W-018、W-021
- 设计依据：`framework/docs/PROJECT-001/04-task-cards.md` W-025

## 结论摘要

本卡在 `wrone-vm` 的**真实 user systemd 实例**（systemd 259，uid 1000，
`/run/user/1000`）上验证了安装包自带的 `wrone-daemon.service` 与
`wrone-tray.service`：

- `systemctl --user enable --now` 成功，两个 unit 均为 `enabled` / `active`；
  进程属主 uid 1000，运行目录 `0700`，socket 与 pid 文件 `0600`。
- 重复 `start` 不产生第二个实例；停止后重新启动仍各只有一个进程。
- `kill -9` daemon 后 systemd 在 **2.08 s** 拉起新进程，满足卡片的 5 s；
  `wrone status` 在 **9.11 s** 可用（模型加载时间，单独记录，不冒充 5 s）。
- `kill -9` tray 后 **3.10 s** 恢复。
- 升级/降级/卸载矩阵使用**从源码构建的真实 `1.0.0~rc1` 制品**覆盖 canonical
  preview.2：配置字节、API key 哨兵、388 个模型文件全部保留；卸载后配置与
  模型仍保留，重装后服务恢复。RC 二进制自报 `wrone 1.0.0-rc.1`。
- journald 中不含 partial/final/rewritten mock 转写，也不含测试 API key。
- 发现并修复一个真实缺陷：缺模型时的错误只有
  `model is missing: /path`，没有恢复命令；现在追加
  `run 'wrone models list' then 'wrone models import <profile> <source>'`，
  并用先失败后通过的单元测试锁定。

本 VM 没有物理图形登录（`XDG_SESSION_TYPE=tty`，只有 GDM greeter），因此
“注销/重新登录后自动启动”“真实 IBus 焦点听写提交”“截图/录屏”均明确记为
`NOT_RUN`，未记 PASS。

## 验收断言映射

| # | 断言 | 结果 | 证据 |
|---|---|---|---|
| 1 | 真实登录会话中 enable/start 成功；`is-enabled=enabled`、`is-active=active` | **PASS**（真实 user manager；非图形登录） | `logs/systemd.log` |
| 2 | 注销/登录与重启后自动恢复；daemon/tray 各一个实例 | **PARTIAL**：enable 符号链接、手动 stop/start、单实例 PASS；注销/重启自动启动 `NOT_RUN` | `logs/systemd.log`、`logs/environment.log` |
| 3 | `kill -9` daemon 后 5 s 内恢复；恢复后 `wrone status` 正常、下一次听写可提交 | **PARTIAL**：进程 2.08 s 恢复、status 9.11 s 可用、tray 3.10 s 恢复 PASS；真实 IBus 听写提交 `NOT_RUN`（W-023） | `logs/systemd.log` |
| 4 | 升级/降级/卸载矩阵全部通过；配置与模型保留；socket 目录 0700、socket 0600 | **PASS**：canonical preview.2 → 真实 `1.0.0~rc1` → preview.2 → 卸载 → 重装全部 PASS；配置、API key 哨兵与 388 个模型文件保留 | `logs/upgrade-rollback.log`、`logs/rc-package.txt`、`logs/after-*.log` |
| 5 | journald 无转写全文/API key；F-03 脱敏保持；错误含恢复提示 | **PASS**（用户 journal）：4 类秘密均为 0；缺模型错误含 `wrone models list/import`；系统 journal 未单独检查 | `logs/journal-redaction.log`、`logs/journal-after-dictation.log`、`logs/journal-bad-model.log` |
| 6 | 证据包含 systemctl、journal、版本、校验和、录屏或截图 | **PARTIAL**：systemctl/journal/版本/校验和 PASS；截图/录屏 `NOT_RUN`（无物理会话） | `logs/`、本文件 |

## 环境与制品

- VM：`wrone-vm`，Ubuntu 26.04.1 LTS，kernel 7.0.0-42-generic。
- systemd：259（259.5-0ubuntu3.4），真实 user manager
  `/run/user/1000`，uid 1000。
- 会话：`XDG_SESSION_TYPE=tty`，`XDG_CURRENT_DESKTOP` 未设置；没有物理
  Wayland 登录，`graphical-session.target` 未激活。
- 会话/崩溃/journald 证据安装包：
  `dist/wrone_0.2.0-preview.2-w025-local_amd64.deb`
  - SHA-256：`64e18eee811e8ef5a1d17b1b1c0204b0383bf88be0b65138dc7901bdca5e665f`
  - 版本：`0.2.0-preview.2`
  - `/usr/bin/wrone` SHA-256：
    `b71479612d975daf85cb2b7659167e5e054b25e422bce3db79660318d8c96567`
  - 该包在 W-024 包基础上只增加了缺模型错误提示与单元测试。
- 升级矩阵基准（canonical 分发件）：`dist/wrone_0.2.0-preview.2_amd64.deb`
  - SHA-256：`cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350`
  - 版本：`0.2.0-preview.2`；2026-11-11 重切，未被本卡替换。
- 真实 RC 制品：`dist/wrone_1.0.0~rc1_amd64.deb`
  - SHA-256：`fcad84b3254011ce4ae55788ff897309022a930be75baa179db58235270b9289`
  - Debian 版本 `1.0.0~rc1`（`dpkg --compare-versions`：preview.2 < rc1 < 1.0.0）
  - Cargo 源码版本 `1.0.0-rc.1`；`/usr/bin/wrone --version` 输出
    `wrone 1.0.0-rc.1`
  - 源码：`release/w-025-rc1` `736332b`，仅把 workspace/IBus component 版本
    从 preview.2 提升到 RC；代码内容与 `main` `18b2d01` 相同。
- 用户配置保持原样：`/home/ubuntu/.config/wrone/config.toml`，
  SHA-256 `06d861957956fbf751b0618b604a463144be468af1111db4901ab16351eeb450`，
  mode `0664`；测试哨兵只写入临时副本，矩阵结束后恢复原文件。

## 服务契约

`logs/systemd.log`：

```text
PASS enable --now returned success
PASS wrone-daemon.service is-enabled / is-active
PASS wrone-tray.service is-enabled / is-active
PASS daemon runs as uid 1000
PASS tray runs as uid 1000
PASS runtime dir is 0700
PASS socket is 0600
PASS pid file is 0600
PASS one daemon instance / one tray instance
PASS repeated start kept the same MainPIDs
daemon_exit_seconds=0.21
PASS no daemon process after stop
PASS one daemon after start / one tray after start
process_restart_seconds=2.08
ipc_ready_seconds=9.11
PASS daemon process restarted within 5 s
PASS wrone status answered after restart
PASS runtime dir still 0700 / socket still 0600
PASS tray restarted within 5 s (3.10 s)
RESULT PASS=26 FAIL=0 NOT_RUN=2
```

`systemctl --user enable --now` 在真实 user manager 上创建
`~/.config/systemd/user/graphical-session.target.wants/` 符号链接；本 VM 没有
图形登录，`graphical-session.target` 不会自然到达，且该 target 配置为
`RefuseManualStart=yes`，因此不能用 `systemctl start` 伪造登录。实际注销/登录
自动启动必须在具备物理登录的机器上补做。

## 崩溃恢复

- daemon：`kill -9` 后 systemd `Restart=on-failure` 在 2.08 s 拉起新主进程；
  `NRestarts` 增加。新进程加载 ASR/SenseVoice/Kokoro 模型，`wrone status`
  在 9.11 s 可用；运行目录仍 `0700`、socket 仍 `0600`。
- tray：`kill -9` 后 3.10 s 拉起（`RestartSec=3`）。
- 停止时 daemon 在 0.21 s 内退出，`KillMode=mixed`/`TimeoutStopSec=5` 未触发
  强杀。

边界：卡片原文的“下一次 `Ctrl+Alt+Space` 听写可提交”已随 ADR-013 失效；
真实焦点触发与 IBus 提交属于 W-023，本卡只证明 IPC `wrone status` 恢复。

## 升级 / 降级 / 卸载

`logs/upgrade-rollback.log` 使用真实 RC 制品，不是改写版本号的 preview.2 载荷。
矩阵从 canonical preview.2 开始：

| 阶段 | 版本 | 配置 SHA-256 | API key 哨兵 | 模型文件 |
|---|---|---|---|---|
| 升级前 | `0.2.0-preview.2` | `06d86195…` | 0 | 388 |
| 升级到真实 RC | `1.0.0~rc1` | `156daea3…` | 1 | 388 |
| 降级 | `0.2.0-preview.2` | `156daea3…` | 1 | 388 |
| 卸载 | 无包 | `156daea3…` | 1 | 388 |
| 重装 | `0.2.0-preview.2` | `156daea3…` | 1 | 388 |
| 恢复原配置 | `0.2.0-preview.2` | `06d86195…` | 0（原始配置无 key） | 388 |

RC 制品由 `release/w-025-rc1` 源码构建：`Cargo.toml` 的 workspace 版本为
`1.0.0-rc.1`（Cargo 语义），IBus component 与 Debian 包版本为 `1.0.0~rc1`
（Debian 排序低于最终 `1.0.0`）。日志记录了两个制品的 SHA-256、`dpkg-deb`
元数据，以及 RC 二进制的 `wrone --version`。`logs/package-under-test.txt` 与
`logs/rc-package.txt` 可复核；旧的合成 `rc-build.log` 已删除。

- 卸载后 `/usr/bin/wrone` 被移除，配置与模型保留；
  `systemctl --user is-enabled wrone-daemon.service` 在 unit 文件缺失时返回
  `not-found`。
- 观察：`dpkg -r` 不会删除用户自己创建的 enable 符号链接；重装后该链接继续
  有效。`is-enabled` 不会把悬空链接误报为 `enabled`，因此不构成功能缺陷，
  但卸载文档应提示用户可执行 `systemctl --user disable` 清理。
- `dpkg -i` 从 RC 降级到 preview.2 需要 `--force-downgrade`；这是预期行为，
  日志保留了 dpkg 的 downgrade 警告。

## journald 脱敏

`logs/journal-redaction.log`：通过 systemd drop-in 以
`/usr/bin/wrone daemon --foreground --mock --config <test-config>` 启动，
`WRONE_LOG=debug`，执行一次 mock 听写（`final_text` 到达），随后读取
`journalctl --user -u wrone-daemon.service`。

```text
final_text_present=yes used_llm=False
journal_count[你好]=0
journal_count[你好世界]=0
journal_count[你好，世界。]=0
journal_count[w025-journal-sentinel]=0
```

测试配置只包含 `api_key = "w025-journal-sentinel"` 哨兵；真实 API key 未进入
VM，也未写入证据。测试结束后移除 drop-in，恢复真实 daemon 并确认
`active`。系统 journal 未单独检查（服务运行在用户 manager 下），记为
`NOT_RUN`。

### 缺模型错误（缺陷与修复）

修复前：

```text
Error: model is missing: /nonexistent/asr-model
```

没有恢复命令。修复后：

```text
Error: model is missing: /nonexistent/asr-model; run 'wrone models list' then 'wrone models import <profile> <source>'
```

修复位置 `crates/wrone-foundation/src/error.rs`；先写失败测试
`missing_model_error_names_the_recovery_commands`，确认 RED，再修改错误文本，
测试 GREEN。`logs/journal-bad-model.log` 来自 systemd 临时 unit
`w025-bad.service`，证明 journald 中可见恢复命令。

## 未完成 / `NOT_RUN` 边界

- **物理注销/登录与重启自动启动**：VM 只有 GDM greeter；真实 user manager
  可用，但没有图形登录会话触发 `graphical-session.target`。
- **真实 IBus 焦点听写提交**：属于 W-023；本卡没有声称提交成功。
- **GA 1.0.0 升级路径**：本卡验证的是真实 `1.0.0~rc1`，最终 GA 制品尚未发布。
- **截图/录屏**：没有物理会话，未生成托盘/设置或崩溃恢复录屏。
- **系统 journal**：只检查 `journalctl --user`；系统级 journal 未单独审计。
- **真实模型加载时间**：9.11 s 是当前 VM 的实测，不构成 GA 性能承诺；
  W-031/W-019 负责预算。

## 复现实验

在主机仓库根目录：

```bash
tar -C framework/evidence/W-025 -czf /tmp/w025-harness.tar.gz harness
multipass exec wrone-vm -- bash -c \
  'rm -rf /tmp/w025-harness && mkdir -p /tmp/w025-harness' 
tar -C framework/evidence/W-025 -czf - harness | \
  multipass exec wrone-vm -- bash -c \
  'tar -C /tmp/w025-harness --strip-components=1 -xzf -; chmod +x /tmp/w025-harness/*.sh'
multipass transfer dist/wrone_1.0.0~rc1_amd64.deb \
  wrone-vm:/home/ubuntu/wrone-1.0.0-rc1.deb
```

RC 制品在独立 worktree 中构建（不改变 `main` 的版本）：

```bash
git worktree add /tmp/wrone-rc1 -b release/w-025-rc1 main
cd /tmp/wrone-rc1
# Cargo.toml: workspace version = 1.0.0-rc.1
# packaging/wrone-ibus.component.xml: <version>1.0.0~rc1</version>
cargo metadata --offline --format-version 1 >/dev/null
SHERPA_ONNX_LIB_DIR="$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib" \
  WRONE_VERSION='1.0.0~rc1' \
  bash scripts/package-deb.sh --output /tmp/opencode/wrone_1.0.0~rc1_amd64.deb
```

在 VM 内：

```bash
sudo dpkg -i /tmp/wrone-w025.deb
export W025_OUT=/tmp/w025/run
bash /tmp/w025-harness/environment.sh
bash /tmp/w025-harness/systemd.sh
bash /tmp/w025-harness/journal-redaction.sh
# 先把 VM 降级到 canonical preview.2，再跑真实 RC 矩阵
sudo dpkg -i --force-downgrade /home/ubuntu/wrone-preview2.deb
bash /tmp/w025-harness/upgrade-rollback.sh \
  /home/ubuntu/wrone-preview2.deb /home/ubuntu/wrone-1.0.0-rc1.deb
```

脚本以 `ubuntu`（uid 1000）运行，需要 passwordless sudo 以便 `dpkg`；不会
修改 `/home/ubuntu/.config/wrone/config.toml` 的最终内容。`upgrade-rollback.sh`
会临时注入哨兵并在退出 trap 中恢复原文件与重装包。

证据自检在主机执行：

```bash
bash framework/evidence/W-025/verify.sh
```

## 自动门禁

主机（2026-11-15）：

- `cargo test -p wrone-foundation error::tests::missing_model_error_names_the_recovery_commands`
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- `bash scripts/verify-all.sh`
- `bash scripts/verify-card.sh W-025`

具体 PASS/FAIL 数字以 `verify-*.log` 与主机门禁日志为准；本文件不预填未运行
的结果。
