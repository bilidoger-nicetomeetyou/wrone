# W-025 真实 user systemd、崩溃恢复与升级/回滚

- owner：UI（ARCH 协助）
- 状态：**DONE**（自动矩阵与 2026-11-16 物理登录/开机自启/系统 journal
  证据完成；唯一 `NOT_RUN` 是真实 IBus 焦点提交，属 W-023 范围；GA
  `1.0.0` 制品尚未发布）
- 日期：2026-11-16（物理登录/开机自启/系统 journal 2026-11-16；真实 RC
  矩阵 2026-11-15；会话/崩溃/user journal 2026-11-10）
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

2026-11-16 在同一 VM 上补做了**物理 seat0/tty2 Wayland 会话**验收：注销到
GDM greeter，通过 QMP 键盘输入测试密码后 6 s 建立新 Wayland 会话；
`graphical-session.target` 激活，daemon/tray 在 10 s 内自动启动且各只有一个
实例。另在重启后 0 分钟抓取 `boot-autostart.log`，确认用户服务随图形会话
自动启动。系统 journal 也做了独立审计，4 类秘密均为 0。

仍未关闭的只有**真实 IBus 焦点触发听写提交**：该断言由 W-023 负责，W-025
不声称提交成功。GA `1.0.0` 升级路径需等最终制品发布后由 W-032 复跑。

## 验收断言映射

| # | 断言 | 结果 | 证据 |
|---|---|---|---|
| 1 | 真实登录会话中 enable/start 成功；`is-enabled=enabled`、`is-active=active` | **PASS**：物理 Wayland 会话 + 真实 user manager；两个 unit 均 `enabled`/`active` | `logs/systemd.log`、`physical/systemd.log`、`physical/boot-autostart.log` |
| 2 | 注销/登录与重启后自动恢复；daemon/tray 各一个实例 | **PASS**：注销到 GDM greeter，QMP 登录 6 s 建立新 Wayland 会话；daemon/tray 10 s 内自动启动且 PID 变化、实例各 1；重启后 0 分钟再次确认 | `physical/systemd.log`、`physical/session-before.txt`、`physical/session-after.txt`、`physical/greeter-login.log`、`physical/boot-autostart.log`、`physical/boot-autostart-1280x800.png` |
| 3 | `kill -9` daemon 后 5 s 内恢复；恢复后 `wrone status` 正常、下一次听写可提交 | **PASS（进程/IPC）**：物理复跑 2.09 s 恢复、`wrone status` 5.39 s 可用、tray 3.06 s 恢复；真实 IBus 焦点提交由 W-023 验收，本卡不声称 | `logs/systemd.log`、`physical/systemd.log` |
| 4 | 升级/降级/卸载矩阵全部通过；配置与模型保留；socket 目录 0700、socket 0600 | **PASS**：canonical preview.2 → 真实 `1.0.0~rc1` → preview.2 → 卸载 → 重装全部 PASS；配置、API key 哨兵与 388 个模型文件保留；物理会话权限 0700/0600 | `logs/upgrade-rollback.log`、`logs/rc-package.txt`、`logs/after-*.log`、`physical/systemd.log` |
| 5 | journald 无转写全文/API key；F-03 脱敏保持；错误含恢复提示 | **PASS**：用户 journal 与系统 journal 的 4 类秘密均为 0；缺模型错误含 `wrone models list/import` | `logs/journal-redaction.log`、`physical/journal-redaction.log`、`physical/journal-system.log`、`physical/journal-after-dictation.log`、`physical/journal-bad-model.log` |
| 6 | 证据包含 systemctl、journal、版本、校验和、录屏或截图 | **PASS**：物理 systemctl/journal/会话/权限日志、RC 版本与校验和、开机自启截图齐全 | `logs/`、`physical/`、本文件 |

## 环境与制品

- VM：`wrone-vm`，Ubuntu 26.04.1 LTS，kernel 7.0.0-42-generic。
- systemd：259（259.5-0ubuntu3.4），真实 user manager
  `/run/user/1000`，uid 1000。
- 会话（2026-11-10/15 自动矩阵）：`XDG_SESSION_TYPE=tty`，
  `XDG_CURRENT_DESKTOP` 未设置；`graphical-session.target` 未激活。
- 物理会话（2026-11-16）：`seat0`/`tty2`，`Type=wayland`、`Class=user`、
  `Active=yes`、`graphical-session.target=active`；GDM greeter 由 QMP
  输入桥驱动。物理环境用户为 `<USER>`，配置路径
  `/home/user/.config/wrone/config.toml`（测试期间 SHA-256
  `2ad683bd…`，测试后已恢复基线）。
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

## 2026-11-16 物理登录、开机自启与系统 journal

### 会话与注销/登录

`physical/systemd.log` 在 seat0/tty2 的真实图形会话中采集：

```text
session_id=11
Id=11
Seat=seat0
TTY=tty2
Type=wayland
Class=user
Active=yes
State=active
PASS session type is wayland
PASS session is active
PASS session class is user
XDG_SESSION_TYPE=wayland gnome_shell_pid=11302
PASS collector sees XDG_SESSION_TYPE=wayland
PASS live gnome-shell and Wayland socket are present
```

随后 `gnome-session-quit --logout --no-prompt` 注销到 GDM greeter；测试脚本
通过 W-023 的 QMP 输入桥（`10.0.2.2:8877`）发送 `Esc`、`Ret`、测试密码和
`Ret`，建立新会话：

```text
greeter_session=c2 input_bridge=10.0.2.2:8877
PASS GDM greeter is active after logout
PASS QMP keyboard typed the greeter password
after login: session=15 login_seconds=6
PASS GDM autologin created a new graphical session (6 s)
PASS new session type is wayland
after login: daemon=14319 tray=14326 autostart_seconds=10
graphical-session.target=active
PASS new daemon PID differs from the pre-logout PID
PASS new tray PID differs from the pre-logout PID
PASS exactly one daemon after login
PASS exactly one tray after login
PASS runtime dir is 0700 after login
PASS socket is 0600 after login
RESULT PASS=44 FAIL=0 NOT_RUN=1
```

唯一 `NOT_RUN` 是真实 IBus 焦点听写提交（W-023），不是服务自启动失败。

### 重启后的开机自启

`physical/boot-autostart.log` 在重启后 0 分钟、新 `boot_id` 下采集：

```text
boot_id: 5b2cc2ec-fa99-436d-94cd-c7e700eaf3b3
uptime: up 0 minutes
Type=wayland
Active=yes
wrone-daemon.service is-enabled=enabled is-active=active MainPID=6791
wrone-tray.service is-enabled=enabled is-active=active MainPID=6792
700 /run/user/1000/wrone
600 /run/user/1000/wrone/daemon.sock
600 /run/user/1000/wrone/daemon.pid
state: Idle
```

桌面截图 `physical/boot-autostart-1280x800.png`（1280×800，QEMU 当前模式）
显示登录后的 GNOME 桌面与顶栏麦克风托盘图标。

### 系统 journal 审计

`physical/journal-redaction.log` 在 `--physical` 模式下额外读取
`journalctl --since` 的系统 journal（不再是只读 `--user`）：

```text
PASS system journal readable for the test window
system_journal_count[你好]=0
system_journal_count[你好世界]=0
system_journal_count[你好，世界。]=0
system_journal_count[w025-journal-sentinel]=0
PASS system journal does not contain 你好
...
RESULT PASS=15 FAIL=0 NOT_RUN=0
```

系统 journal 原始窗口保存在 `physical/journal-system.log`；里面只有 SSH/
systemd 会话日志与 wrone mock 日志，没有测试密码、API key 或转写全文。

### 证据清单

- 会话/登录：`physical/systemd.log`、`session-before.txt`、
  `session-after.txt`、`greeter-login.log`。
- 开机自启：`physical/boot-autostart.log`、
  `boot-autostart-1280x800.png`。
- 系统 journal：`physical/journal-redaction.log`、`journal-system.log`、
  `journal-after-dictation.log`、`journal-bad-model.log`、`dictation-ipc.log`。
- 测试配置：`physical/config-test.toml`、`config-bad.toml`。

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

- daemon：`kill -9` 后 systemd `Restart=on-failure` 在 2.08 s 拉起新主进程
  （物理会话复跑 2.09 s）；`NRestarts` 增加。新进程加载
  ASR/SenseVoice/Kokoro 模型，`wrone status` 在 9.11 s 可用（物理会话
  5.39 s）；运行目录仍 `0700`、socket 仍 `0600`。
- tray：`kill -9` 后 3.10 s 拉起（物理会话 3.06 s；`RestartSec=3`）。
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
`active`。2026-11-16 的 `--physical` 复跑额外审计了系统 journal：
`physical/journal-redaction.log` 为 `RESULT PASS=15 FAIL=0 NOT_RUN=0`，
`journal-system.log` 中 4 类秘密均为 0。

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

- **真实 IBus 焦点听写提交**：属于 W-023；本卡只证明进程恢复、
  `wrone status` 与权限，不声称 IBus 提交成功。
- **GA 1.0.0 升级路径**：本卡验证的是真实 `1.0.0~rc1`；最终 GA 制品尚未
  发布，需由 W-032 在 GA 制品上复跑。
- **崩溃恢复录屏**：有物理会话截图（开机自启桌面）与 systemd 日志，但没有
  单独的 `kill -9` 恢复录屏；断言 6 的“录屏或截图”由现有截图满足。
- **真实模型加载时间**：9.11 s（物理 5.39 s）是当前 VM 的实测，不构成 GA
  性能承诺；W-031/W-019 负责预算。

## GA 1.0.0 复跑（W-032）

`framework/evidence/W-025/run-ga.sh` 是最终 GA 制品的复跑入口，只在测试
VM 中运行。它从 canonical preview.2 开始，执行
`preview.2 → 1.0.0 → preview.2 → 1.0.0 → 卸载 → 1.0.0`，校验包版本、
`wrone --version`、配置字节与哨兵、模型文件数；随后重启 VM 检查
`enabled/active`、单实例、`0700/0600` 与 `wrone status`，最后用
`journal-redaction.sh` 复核 GA 包上的 journald 脱敏。

```bash
bash framework/evidence/W-025/run-ga.sh
# 证据：framework/evidence/W-025/ga/run/{upgrade-matrix,reboot-autostart,journal-redaction}.log
# 制品：framework/evidence/W-025/ga/{package.txt,package.sha256,package-version.txt}
```

脚本默认在结束时停止 VM；设置 `WRONE_W025_KEEP_VM=1` 可保留给图形套件。
`WRONE_W025_GA_PACKAGE` 可指向待测 GA 制品。任一 `RESULT` 含 `FAIL` 或缺少
`after-upgrade`/`after-downgrade` 标记时退出非 0。该路径不得用 RC1 结果
代替。

**GA 复跑结果（2026-11-20）**：在 `474c295b…` 的 `wrone_1.0.0_amd64.deb`
上 PASS。

| 日志 | 结果 |
|---|---|
| `ga/run/upgrade-matrix.log` | `PASS=34 FAIL=0 NOT_RUN=0`；preview.2 → 1.0.0 → preview.2 → 1.0.0 → 卸载 → 1.0.0；配置/哨兵/11 个模型文件保持 |
| `ga/run/reboot-autostart.log` | `PASS=14 FAIL=0 NOT_RUN=0`；单实例、0700/0600、`wrone status` 恢复 |
| `ga/run/journal-redaction.log` | `PASS=10 FAIL=0 NOT_RUN=1`；用户 journal 无转写/哨兵泄漏；系统 journal 仍按 W-025 物理证据范围 `NOT_RUN` |

首次复跑暴露了两个 harness 缺陷，不是产品缺陷：guest 的 `/tmp` 在矩阵重启
时被清空，导致重启后的检查找不到脚本；tray 检查匹配了错误进程名
（`wrone tray` 而非服务实际启动的 `/usr/bin/wrone-tray`）；journal 的
`since` 取在 daemon 重启之后，排除了启动时的 `DEBUG daemon starting`。
`run-ga.sh` 改用 `/home/user/w025-ga`，tray 检查匹配 `wrone-tray`，`since`
移到重启之前。修正后上述三条均 PASS。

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

### 物理登录 / 系统 journal 复现（2026-11-16）

物理脚本在 SSH 会话中运行，但显式指向 seat0/tty2 的 Wayland 环境；注销会
结束图形会话，SSH 会话保留，登录后继续观察新会话。测试密码只从环境变量
读取，不写入任何日志：

```bash
export XDG_RUNTIME_DIR=/run/user/1000
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
export WAYLAND_DISPLAY=wayland-0 XDG_SESSION_TYPE=wayland
export WRONE_INPUT_BRIDGE=10.0.2.2:8877   # W-023 QMP input bridge
read -rsp 'test-VM password: ' WRONE_VM_PASSWORD; echo
export WRONE_VM_PASSWORD
export W025_OUT=/tmp/w025-physical/run

bash /tmp/w025-harness/systemd.sh --physical
bash /tmp/w025-harness/journal-redaction.sh --physical
unset WRONE_VM_PASSWORD
```

`systemd.sh --physical` 会注销、等待 GDM greeter、通过输入桥登录，再断言新
Wayland 会话、`graphical-session.target`、新 daemon/tray PID、单实例与
0700/0600 权限。重启后的 `boot-autostart.log` 用以下命令采集：

```bash
loginctl show-session "$(loginctl list-sessions --no-legend | awk '$3=="<USER>" && $4=="seat0" {print $1; exit}')" --no-pager
systemctl --user is-enabled wrone-daemon.service wrone-tray.service
systemctl --user is-active wrone-daemon.service wrone-tray.service
stat -c '%a %n' /run/user/1000/wrone /run/user/1000/wrone/daemon.sock /run/user/1000/wrone/daemon.pid
wrone status
```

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
