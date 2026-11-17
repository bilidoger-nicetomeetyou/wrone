# 发布候选检查表（PROJECT-000）

> 任务卡：W-021。适用产物：`wrone 0.2.0-preview.2` 预览版。
> 自动化门禁：`bash scripts/release-check.sh`。
> 证据目录：`framework/evidence/W-021/`。
>
> 本文件把“可自动证明的事实”和“仍需人工桌面验收的事实”分开记录。
> `NOT_RUN` 不是 PASS；自动化门禁通过不等于 GA 条件满足。

## 1. 发布判定

**当前判定：PREVIEW / RELEASE CANDIDATE，不是 GA。**

本次自动化门禁结果（2026-11-05，源码提交 `02d46ac`）：

- `scripts/release-check.sh`：`PASS=1 FAIL=0 NOT_RUN=0`（104 920 ms）。
- 全量门禁：`PASS=14 FAIL=0 NOT_RUN=0`（W-020 审计自身是 20/20）。
- W-018、W-019（7/7）、W-020（20/20）与 W-022 自动部分均通过。
- 产物：`wrone_0.2.0-preview.2_amd64.deb`，12 160 914 bytes，
  SHA-256 `cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350`。
  该文件于 2026-11-11 从同一源码提交 `02d46ac` 重切：原构建为
  12 160 858 bytes / `f9b6ccc3…62d9b`，文件清单与控制信息一致，字节因
  未固定 `SOURCE_DATE_EPOCH` 而不同。事故与防护见
  `framework/evidence/_gates/preview2-artifact-incident-20261111.md`。
- 真实 VM 安装测试：同一 `.deb` 在 Ubuntu 26.04 VM 中
  `DICTATION_COMMIT=PASS`、`IBUS_SERIALIZATION_CRITICALS=0`、
  `TTS_AUDIO=PASS`、`SETTINGS_GUI=PASS`、`OVERALL=PASS`；
  preview.1 的 FAIL 对照见 `framework/evidence/W-022/vm-usage/`。
- 详细日志与 manifest：`framework/evidence/W-021/`。

理由：

- 自动化门禁覆盖代码质量、打包、默认档性能、安全审计和安装/卸载。
- preview.2 制品本身的人工桌面项未复验（VM 的 X11 路径已通过）。
  > **当前源码**已在真实 Wayland 会话补齐：W-023 聚焦自动听写与焦点安全、
  > W-024 设置/托盘/可访问性/200% 截图、W-025 物理注销/登录/自启/系统
  > journal。上述行为不在 preview.2 制品中，因此不改变本检查表对
  > preview.2 的判定。证据见 `framework/evidence/W-023/`、
  > `framework/evidence/W-024/`、`framework/evidence/W-025/`。
- W-009 的真人中英混合 CER 证据仍缺失（`BLOCKED`）。
- W-013 的 HQ TTS 首包在 CPU-only one-shot 下为 8.4–10.4 s，超过 2 s 预算；
  `high` 保持非默认档。

在这些项目补齐之前，0.2.0-preview.2 只能作为 preview/RC 给开发者或早期用户试用，
不得对外宣称 v1 GA。

## 2. 自动门禁检查表

| 维度 | 检查 | 状态 | 证据 |
|---|---|---|---|
| 代码质量 | `cargo fmt --check`、`clippy -D warnings`、`cargo test --workspace`、`selftest` | 自动化门禁 | `verify-all.sh`；W-021 日志 |
| 代码质量 | 真实 feature `sherpa,llama` 在 `-D warnings` 下构建 | 已通过 | `framework/evidence/W-020/real-feature-clippy.log` |
| 代码质量 | 发布构建无 mock 回落 | 自动化门禁 | W-018：包内二进制链接 sherpa-onnx，包版本无 `+mock` |
| 安全 | 生产 Rust 无 shell 执行/通配绑定/云端点/非回环 URL | 自动化门禁 | W-020 `static-scan.txt` |
| 安全 | runtime 0700、socket 0600、pid 0600、config 0600、TTS 缓存 0700/0600 | 自动化门禁 | W-020 运行时审计 |
| 安全 | `WRONE_LOG=debug` 听写无转写全文/API key | 自动化门禁 | W-020 `daemon.log`、`ipc-client.log` |
| 安全 | LLM 输出校验失败回退原文 | 自动化门禁 | W-020 `llm-fallback-tests.log` |
| 安全 | 依赖 CVE 全量扫描 | `PASS`（当前源码 W-026；preview.2 构建时未执行） | W-026：0 CVE、151 包许可证、154 组件 SBOM |
| 安全 | 渗透测试/红队 | `PASS`（当前源码 W-026 VM 渗透 23/23；preview.2 未复验） | `framework/evidence/W-026/` |
| 性能 | 默认档 7 项预算（ASR/第二遍/LLM/TTS/停止/RSS/VRAM） | 自动化门禁 | W-019 `bench-real.json`，`--require-all` |
| 性能 | HQ 首包 ≤2 s | `FAIL` / 非默认档 | W-013：8.4–10.4 s；B-004 |
| 性能 | HQ 档 RSS/VRAM 自动 bench | `NOT_RUN` | 当前 bench 只覆盖默认档 |
| 打包 | 真实 `.deb` 元数据、内容、无模型/音频资产 | 自动化门禁 | W-018 |
| 打包 | 包含 `wrone-settings`，运行时依赖 `libgtk-4-1` / `libadwaita-1-0 (>= 1.4.0)` | 自动化门禁 | W-018、W-022 |
| 打包 | 隔离 `HOME` 安装、幂等重装、`doctor`、卸载保留状态 | 自动化门禁 | W-018 |
| 打包 | 真实 user systemd enable/start | `PASS`（当前源码 W-025 物理 Wayland；preview.2 未复验） | 隔离 `HOME` stub、物理登录/自启/权限与崩溃恢复见 `framework/evidence/W-025/` |
| 发布 | 制品签名、provenance/SBOM、篡改失败关闭 | `PASS`（当前源码 W-030） | `framework/evidence/W-030/`；签名密钥为本地预览密钥，GA 密钥仪式仍待确认 |
| 发布 | 可复现 `.deb`（同一源码两次干净构建） | `PASS`（当前源码 W-030；preview.2 未使用） | 两次构建 SHA-256 一致；见 `framework/evidence/W-030/build-1.sha256`、`build-2.sha256` |
| 文档 | README、CHANGELOG、发布说明、任务卡 | 自动化检查 | W-021 检查文件存在且版本一致 |
| 可访问性 | GTK 设置窗口键盘/屏幕阅读器 | `PASS`（当前源码 W-024 物理 RC；preview.2 未复验） | 仅键盘保存、Orca/AT-SPI、明/暗/200% 见 `framework/evidence/W-024/physical/` |
| 可观测性 | daemon 日志、IPC `status`、托盘状态 | 已实现 | 无遥测、无云端上报，符合离线约束 |
| 回滚 | 卸载/降级不破坏配置和模型 | 自动化门禁 | W-018；安装器 manifest 驱动 |
| 人工桌面 | Wrone 输入法下焦点输入框自动开麦 | `NOT_RUN`（preview.2 不含该行为）/ `PASS`（当前源码 W-023） | W-023：KVM GNOME Wayland，虚拟 PipeWire 声源 |
| 人工桌面 | 真实应用光标处提交 | `PASS`（VM X11；当前源码 Wayland W-023）/ `NOT_RUN`（preview.2 Wayland） | W-005、W-023；`framework/evidence/W-022/vm-usage/` |
| 人工桌面 | 托盘顶栏可见、截图 | `PASS`（当前源码 W-024 物理 RC；preview.2 未复验） | 顶栏麦克风图标、D-BusMenu 四项与点击截图见 `framework/evidence/W-024/physical/` |

## 3. 自动化门禁组成

`scripts/release-check.sh` 依次执行：

0. 若 `dist/` 已有 manifest 且其 `sha256` 与当前 `.deb` 相同、`commit` 不是
   HEAD，拒绝继续，防止用当前 HEAD 给旧制品重写 provenance；重新构建制品后
   再跑。`--allow-historical-artifact` 只用于检查已发布预览，`--ga` 禁止。
1. 检查发布源码路径没有未提交改动（`framework/evidence/` 与 `dist/` 除外）。
2. 检查 `Cargo.toml` 版本与 `CHANGELOG.md` / `RELEASE-NOTES.md` 一致。
3. `bash scripts/verify-all.sh`：治理文件、fmt、clippy、测试、selftest、安全审计、
   证据完整性、F-05 模型资产检查。
4. `framework/evidence/W-018/verify.sh`：真实 `.deb`、隔离安装/重装/卸载。
5. `framework/evidence/W-019/verify.sh`：默认档真实性能基线，要求 7/7 且无
   `NOT_RUN`。
6. `framework/evidence/W-020/verify.sh`：隐私与安全审计，要求 20/20。
7. 生成 `dist/SHA256SUMS` 与 `dist/wrone-0.2.0-preview.2-release-manifest.txt`，复制到
   W-021 证据目录。
8. W-026 供应链门禁检查当前 `.deb` 的 CVE、许可证、SBOM 与原生库。
9. 设置 `WRONE_SIGNING_KEY` 时，W-030 生成 provenance、签名 `SHA256SUMS` 与
   manifest，并用 `verify-release.sh` 回验；`--ga` 额外跑两次干净构建的
   可复现性门禁并强制需要签名。

任何一步失败，门禁退出非 0。人工桌面项不在自动化门禁中，必须单独补证。

## 4. 发布与回滚步骤

**发布前**

```bash
git status --short
bash scripts/release-check.sh
(cd dist && sha256sum -c SHA256SUMS)
cat dist/wrone-0.2.0-preview.2-release-manifest.txt
```

**安装验证**

```bash
bash scripts/install-user.sh --from-deb dist/wrone_0.2.0-preview.2_amd64.deb --no-systemd
~/.local/bin/wrone doctor
~/.local/bin/wrone models list
bash scripts/uninstall-user.sh --no-systemd
```

**回滚**

- 停止服务：`systemctl --user disable --now wrone-tray.service wrone-daemon.service`。
- 卸载：`bash scripts/uninstall-user.sh`，保留 `~/.config/wrone/` 与
  `~/.local/share/wrone/models/`。
- 降级：直接安装旧版 `.deb`；安装器幂等，无数据库迁移或不可逆状态。

## 5. 当前证据

- 代码/性能/安全：`framework/evidence/W-019/`、`framework/evidence/W-020/`。
- 打包/安装：`framework/evidence/W-018/`。
- GTK 设置窗口：`framework/evidence/W-022/`（自动部分 PASS；真实桌面复核 `NOT_RUN`）。
- 发布门禁：`framework/evidence/W-021/`（校验和、manifest、完整日志）。
- 发布说明：`RELEASE-NOTES.md`；变更记录：`CHANGELOG.md`。

## 6. 签核

| 角色 | 需要确认 | 状态 |
|---|---|---|
| QA | 自动门禁、证据完整性、残余风险 | 2026-11-05 PASS（0.2.0-preview.2 preview，非 GA） |
| ARCH | 版本/范围/是否允许 preview 发布 | 待确认 |
| UI | 打包、安装/卸载、设置窗口与托盘说明 | W-018/W-021/W-022 自动部分已覆盖；真实桌面视觉复核 `NOT_RUN` |
| IME/VOICE | 聚焦自动听写与真实应用提交 | 当前源码聚焦自动听写 `PASS`（W-023）；preview.2 不含该行为；真实应用提交 VM X11 `PASS`，当前源码 Wayland `PASS`（W-023） |
| LLM/TTS | 默认档预算与 HQ 限制 | 默认档 PASS；HQ 限制已记录 |
