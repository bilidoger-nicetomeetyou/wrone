# W-020 隐私与安全审计

- 日期：2026-11-05
- 分支：`feat/w-020-qa`
- 结论：**PASS**（卡片门禁 `PASS=1 FAIL=0 NOT_RUN=0`）
- 最终门禁：`verify-20261105-113022.log`（1 070 ms；内部审计 `PASS=20 FAIL=0 NOT_RUN=0`）
- 全量门禁：`framework/evidence/_gates/verify-all-20261105-113050.log`
  （`PASS=14 FAIL=0 NOT_RUN=0`，已把安全审计纳入 `verify-all.sh` 与 CI）
- 审计脚本：`bash scripts/audit-security.sh`
- 产物：`framework/evidence/W-020/audit-latest/`

## 验收断言对照

| # | 断言 | 命令 | 结果 / 证据 |
|---|---|---|---|
| 1 | 生产代码无 `sh -c`、`Command::new("sh")`、`Command::new("bash")` | `bash scripts/audit-security.sh` | `static-scan.txt`：`scanned_files=58`、`violations=0`；测试模块中的 `#!/bin/sh` fixture 被 `#[cfg(test)]` 白名单排除 |
| 2 | socket 目录 0700、socket 0600（F-03） | 同上（隔离 XDG 启动 mock daemon 后 `stat`） | 日志：runtime dir `mode=700`、socket `mode=600`、pid `mode=600`；config `mode=600` |
| 3 | `WRONE_LOG=debug` 听写日志无测试文本/密钥 | 同上（IPC 客户端完成 start/stop dictation） | `daemon.log` 存在 `DEBUG daemon starting`；grep `你好世界`、`你好，世界。`、`你好`、审计 key 均零命中；`ipc-client.log` 只记录事件类型 |
| 4 | 非回环 host 被拒绝的测试存在且通过 | `cargo test -p wrone-foundation -p wrone-core -p wrone-tts security` 与 `cargo test -p wrone-llm --features llama security` | `security-tests.log`：8/8 命名断言 `... ok`，包括 `security_rejects_non_loopback_llama_server`、`security_rejects_non_loopback_host`、`security_rejects_non_loopback_urls` |
| 5 | 报告列出残余风险与缓解措施 | 文档检查（`verify.sh`） | `framework/docs/PROJECT-000/03-security.md` 第 11 节 R-01..R-09；第 12 节结论 |
| 6 | 所有断言有命令与输出，`NOT_RUN` 单独标注 | `bash scripts/verify-card.sh W-020` | 本次审计 `NOT_RUN=0`；`verify.sh` 输出逐项 PASS 与产物检查 |

## 审计产物

`audit-latest/`（每次运行重新生成，目录/文件受 `umask 077` 保护）：

- `static-scan.txt`：58 个生产 Rust 文件，0 违规。
- `network-clients.txt`：HTTP 客户端仅在 `wrone-llm`。
- `tracked-models.txt`：Git 中无模型资产。
- `security-tests.log`：安全契约测试（8 个命名断言）。
- `llm-validation-tests.log`：`sanitize_output` 9 项。
- `llm-fallback-tests.log`：`rejected_output_falls_back_to_raw_text`。
- `daemon.log`：`WRONE_LOG=debug` 的 mock daemon 日志（无内容）。
- `ipc-client.log`：IPC 事件类型（无事件文本）。
- `config-set.log`：`llm.api_key = <redacted>`。
- `real-feature-clippy.log`：`--features sherpa,llama` 的 clippy `-D warnings`
  （需要本机 `SHERPA_ONNX_LIB_DIR`，不纳入无头 CI 默认门禁）。

## 本轮修复与加固

1. `WRONE_LOG` 之前未生效（只读 `RUST_LOG`）。`logging::init` 改为
   `EnvFilter::try_from_env("WRONE_LOG")` 优先、`RUST_LOG` 回退，默认仍是
   `wrone=info,warn`。
2. TTS 缓存目录改为 0700、缓存文件改为 0600，并新增
   `security_cache_files_are_private`。
3. daemon socket 权限测试、API key Debug 红化测试、日志红化测试、非回环配置/
   URL/host 测试统一改为 `security_*` 前缀，卡片的安全测试过滤器现在能真正
   选中它们。
4. `run_daemon` 增加内容无关的 `DEBUG daemon starting` 日志，作为
   `WRONE_LOG=debug` 的运行时 canary。
5. 新增 `scripts/audit-security.sh`：静态扫描、测试聚合、隔离 XDG 运行时权限、
   IPC 听写与日志脱敏检查。
6. `03-security.md` 补全信任边界、STRIDE、F-02/F-03/F-06/F-07 映射和 R-01..R-09
   残余风险。
7. 真实 feature 组合 `sherpa,llama` 的 clippy 去掉 `assemble()` 中的多余 `return`，
   使发布档也能通过 `-D warnings`（`SHERPA_ONNX_LIB_DIR=... cargo clippy ...`）。
8. `verify-all.sh` 增加 `W-020 security audit`；CI 增加同名步骤，防止安全门禁只在
   本地卡片里运行。

## 残余风险摘要

| ID | 风险 | 缓解 / 后续 |
|---|---|---|
| R-01 | 同 UID 进程可连接 IPC socket | socket 0600、目录 0700；后续可加 `SO_PEERCRED` |
| R-02 | API key 在 `llama-server` argv，同 UID 可读 `/proc/<pid>/cmdline` | 每次启动随机生成、仅回环；评估 `--api-key-file` |
| R-03 | TTS 缓存保存合成音频 | 0700/0600；`tts.cache_enabled=false` 可关闭 |
| R-04 | 历史/最近转写在内存 | 仅内存、上限 100；可关闭 |
| R-05 | 模型清单依赖 SHA-256，无签名 | 模型不入 Git、不匹配显式失败；评估签名 |
| R-06 | LLM 输出校验是启发式 | 无工具/网络、多类校验、失败回退原文 |
| R-07 | 同 UID 可读 0600 配置 | OS 用户边界；需要更强隔离时用独立用户/沙箱 |
| R-08 | 第三方依赖 `trace` 日志未逐项审计 | 默认/`--debug` 只开 `wrone`；生产不建议 `trace` |
| R-09 | 无自动依赖 CVE 扫描 | 锁定 `Cargo.lock`；另开卡接入 `cargo audit` |

## 复现

```bash
bash scripts/verify-card.sh W-020
```

单独运行审计：

```bash
bash scripts/audit-security.sh
```

## 未测 / 非范围

- 未启动真实 `llama-server` 做网络抓包；回环参数由
  `build_args_pins_loopback_and_security_flags`、`security_rejects_non_loopback_*`
  与 W-019 真实 bench 覆盖。
- 未做渗透测试、第三方依赖 CVE 全量扫描、物理侧信道评估（W-020 非范围）。
- 同 UID 恶意进程的完整沙箱隔离仍是残余风险（R-01/R-07）。
