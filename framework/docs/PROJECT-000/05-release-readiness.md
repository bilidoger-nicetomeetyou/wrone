# 发布候选检查表（PROJECT-000）

> 任务卡：W-021。适用产物：`wrone 0.1.0` 预览版。
> 自动化门禁：`bash scripts/release-check.sh`。
> 证据目录：`framework/evidence/W-021/`。
>
> 本文件把“可自动证明的事实”和“仍需人工桌面验收的事实”分开记录。
> `NOT_RUN` 不是 PASS；自动化门禁通过不等于 GA 条件满足。

## 1. 发布判定

**当前判定：PREVIEW / RELEASE CANDIDATE，不是 GA。**

本次自动化门禁结果（2026-11-05，源码提交 `cb023f0`）：

- `scripts/release-check.sh`：`PASS=1 FAIL=0 NOT_RUN=0`（74 210 ms）。
- 全量门禁：`PASS=14 FAIL=0 NOT_RUN=0`（W-020 审计自身是 20/20）。
- W-018、W-019（7/7）、W-020（20/20）均通过。
- 产物：`wrone_0.1.0_amd64.deb`，11 862 368 bytes，
  SHA-256 `6218edc32a7559826185d73734ccfb6b6646a3aeec55c3dee3fd22a19f696b97`。
- 详细日志与 manifest：`framework/evidence/W-021/`。

理由：

- 自动化门禁覆盖代码质量、打包、默认档性能、安全审计和安装/卸载。
- 物理全局热键、真实应用内 IBus 提交、GTK 设置窗口、托盘截图等人工桌面
  项目仍为 `NOT_RUN`。
- W-009 的真人中英混合 CER 证据仍缺失（`BLOCKED`）。
- W-013 的 HQ TTS 首包在 CPU-only one-shot 下为 8.4–10.4 s，超过 2 s 预算；
  `high` 保持非默认档。

在这些项目补齐之前，0.1.0 只能作为 preview/RC 给开发者或早期用户试用，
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
| 安全 | 依赖 CVE 全量扫描 | `NOT_RUN` | 非 W-020 范围；建议另开卡接入 `cargo audit`/SBOM |
| 安全 | 渗透测试/红队 | `NOT_RUN` | 非当前范围 |
| 性能 | 默认档 7 项预算（ASR/第二遍/LLM/TTS/停止/RSS/VRAM） | 自动化门禁 | W-019 `bench-real.json`，`--require-all` |
| 性能 | HQ 首包 ≤2 s | `FAIL` / 非默认档 | W-013：8.4–10.4 s；B-004 |
| 性能 | HQ 档 RSS/VRAM 自动 bench | `NOT_RUN` | 当前 bench 只覆盖默认档 |
| 打包 | 真实 `.deb` 元数据、内容、无模型/音频资产 | 自动化门禁 | W-018 |
| 打包 | 隔离 `HOME` 安装、幂等重装、`doctor`、卸载保留状态 | 自动化门禁 | W-018 |
| 打包 | 真实 user systemd enable/start | 部分 | 隔离 `HOME` 用 stub 验证参数；未在真实会话执行 |
| 文档 | README、CHANGELOG、发布说明、任务卡 | 自动化检查 | W-021 检查文件存在且版本一致 |
| 可访问性 | GTK 设置窗口键盘/屏幕阅读器 | `NOT_RUN` | W-016 GUI 未构建 |
| 可观测性 | daemon 日志、IPC `status`、托盘状态 | 已实现 | 无遥测、无云端上报，符合离线约束 |
| 回滚 | 卸载/降级不破坏配置和模型 | 自动化门禁 | W-018；安装器 manifest 驱动 |
| 人工桌面 | 物理热键 → 引擎切换 → 录音 | `NOT_RUN` | W-003 |
| 人工桌面 | 真实应用光标处提交 | `NOT_RUN` | W-005 |
| 人工桌面 | 托盘顶栏可见、截图 | `NOT_RUN` | W-017；GNOME 拒绝自动截图 |

## 3. 自动化门禁组成

`scripts/release-check.sh` 依次执行：

1. 检查发布源码路径没有未提交改动（`framework/evidence/` 与 `dist/` 除外）。
2. 检查 `Cargo.toml` 版本与 `CHANGELOG.md` / `RELEASE-NOTES.md` 一致。
3. `bash scripts/verify-all.sh`：治理文件、fmt、clippy、测试、selftest、安全审计、
   证据完整性、F-05 模型资产检查。
4. `framework/evidence/W-018/verify.sh`：真实 `.deb`、隔离安装/重装/卸载。
5. `framework/evidence/W-019/verify.sh`：默认档真实性能基线，要求 7/7 且无
   `NOT_RUN`。
6. `framework/evidence/W-020/verify.sh`：隐私与安全审计，要求 20/20。
7. 生成 `dist/SHA256SUMS` 与 `dist/wrone-0.1.0-release-manifest.txt`，复制到
   W-021 证据目录。

任何一步失败，门禁退出非 0。人工桌面项不在自动化门禁中，必须单独补证。

## 4. 发布与回滚步骤

**发布前**

```bash
git status --short
bash scripts/release-check.sh
(cd dist && sha256sum -c SHA256SUMS)
cat dist/wrone-0.1.0-release-manifest.txt
```

**安装验证**

```bash
bash scripts/install-user.sh --from-deb dist/wrone_0.1.0_amd64.deb --no-systemd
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
- 发布门禁：`framework/evidence/W-021/`（校验和、manifest、完整日志）。
- 发布说明：`RELEASE-NOTES.md`；变更记录：`CHANGELOG.md`。

## 6. 签核

| 角色 | 需要确认 | 状态 |
|---|---|---|
| QA | 自动门禁、证据完整性、残余风险 | 2026-11-05 PASS（preview，非 GA） |
| ARCH | 版本/范围/是否允许 preview 发布 | 待确认 |
| UI | 打包、安装/卸载、托盘说明 | W-018/W-021 证据已覆盖自动部分 |
| IME/VOICE | 物理热键与真实应用提交 | `NOT_RUN`，GA 前必须补 |
| LLM/TTS | 默认档预算与 HQ 限制 | 默认档 PASS；HQ 限制已记录 |
