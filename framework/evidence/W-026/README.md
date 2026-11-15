# W-026 依赖 CVE、SBOM 与供应链门禁

- owner：QA（ARCH 协助工具选择）
- 状态：READY（自动门禁、fixture 自检、真实 F-07 与 VM 渗透检查完成）
- 日期：2026-11-10
- 分支：`feat/w-026-supply-chain`
- 依赖：W-020、W-021
- 设计依据：`framework/docs/PROJECT-001/04-task-cards.md` W-026

## 结论摘要

- 选择 `cargo-audit 0.22.2`，不新增运行时依赖；advisory DB 以 tarball
  固定在 `framework/evidence/W-026/advisory-db-rustsec-2026-11-10.tar.gz`
  （1410 个 advisory，SHA-256 `7075116d…f6a2b`），门禁用 `--no-fetch`
  离线读取。
- `Cargo.lock` 的 151 个包全部通过许可证 allowlist；0 个 high/critical CVE；
  3 条 unmaintained 警告（`zbus_names`、`zvariant`、`zvariant_derive`），
  不是漏洞，已作为残余风险记录。
- CycloneDX 1.5 SBOM 覆盖 151 个 Rust 包 + 3 个 native 组件
  （sherpa-onnx、onnxruntime、外部 llama.cpp）。
- 固定 fixture 注入 `RUSTSEC-2026-9999` 后门禁失败（1 个 finding）；
  移除后通过。缺失数据库时 `NOT_RUN`，`--require` 退出 2。
- 真实 `llama-server` F-07 实测：127.0.0.1 随机端口，无 key 401、有 key 200，
  退出后端口关闭（9/9 PASS）。
- VM 渗透检查 23/23 PASS：IPC 0700/0600、1 MiB+ 超长行不杀 daemon、
  `../escape` 被拒绝、篡改模型不建链接、合法导入链接到已验证源、
  无 `--force` 拒绝替换 symlink、IPC 字符串与 mock 转写不进入 journal。
- 发现并修复两个真实缺陷：
  1. `BufReader::lines()` 无界读取可被同 UID 客户端用超长行耗尽内存；
     现在 daemon 与 IBus 客户端都使用 `MAX_IPC_LINE_BYTES` = 1 MiB 的
     可取消安全读取器，超限即断开。
  2. 模型 manifest 的 profile id 可含 `../` 或 `/`，`import` 会把 symlink
     建到 models 根之外；现在 id 只允许字母数字、`-`、`_`、`.`，且不得以
     `.` 开头。
- 打包修复：`packaging/licenses/LICENSE-sherpa-onnx`、
  `LICENSE-onnxruntime` 随包安装，`packaging/copyright` 增加两段声明。
  `framework/models.toml` 的 Gemma 许可证从错误的 `Apache-2.0` 改为
  `Gemma Terms of Use`。

## 验收断言映射

| # | 断言 | 结果 | 证据 |
|---|---|---|---|
| 1 | 0 个 high/critical CVE；0 个非 allowlist 许可证；SBOM 覆盖 Rust + native | **PASS** | `logs/supply-chain-gate.log`、`audit-latest/` |
| 2 | 固定 fixture 注入 advisory 后门禁失败，恢复后通过 | **PASS** | `logs/supply-chain-gate.log` |
| 3 | 离线固定快照；数据库缺失 `NOT_RUN` 并阻止发布 | **PASS** | `logs/missing-db.log` |
| 4 | 渗透清单全部 PASS；F-07 回环/API key 实测 | **PASS** | `pentest-checklist.md`、`logs/f07-loopback.log`、`logs/pentest-vm.log` |
| 5 | 发布门禁与 CI 调用脚本；报告与 SBOM SHA-256 落盘 | **PASS** | `logs/supply-chain-gate.log`、本文件 |

## 环境与制品

- 主机：Ubuntu 26.04.1，Rust 1.99.0，Python 3.14.7，
  `cargo-audit 0.22.2`。
- VM：`wrone-vm`，Ubuntu 26.04.1，真实 user systemd，uid 1000。
- 真实 sidecar：`llama-server` 0.8.0-dev build 12020（commit `0ec4027a2`），
  LFM2-350M-Q8_0 测试模型。
- W-026 本地包：
  - `dist/wrone_0.2.0-preview.2-w026-local_amd64.deb`
  - SHA-256 `f7e5df328a6eaf1a4fc855dbf7f764d91cbf106467a0457ffbbbf324221b63d1`
  - 版本 `0.2.0-preview.2`
  - `/usr/bin/wrone` SHA-256 `4dd856290a086aa90fc97a4ad7eaa9053756e938e3f31d4db302de44ed063d19`
  - native：sherpa-onnx `e50ae8bc…23d4`，onnxruntime `4b3607ae…e566e`
- 发布预览未被本卡替换：`dist/wrone_0.2.0-preview.2_amd64.deb` 当前为
  `cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350`
  （2026-11-11 重切；W-026 日志中的 `f9b6ccc3…` 是重切前历史值）。
  该制品早于 W-026，**不含** native 许可证文本；保留它是为了遵守
  “preview.2 是唯一可分发预览”的约束，GA 必须重新构建（见 R-10）。
- `llama.cpp` 是用户提供的外部 sidecar，不随 `.deb` 分发；SBOM 将其标记为
  `wrone:external-runtime`。

## 工具选择与不变量

- 不新增运行时依赖；`cargo-audit` 只是构建/发布工具。
- 数据库 tarball 与校验和入库；`cargo audit` 永远 `--no-fetch`。
- `scripts/supply_chain.py` 只用 Python 标准库：SPDX 表达式求值、
  CycloneDX SBOM、cargo-audit JSON 摘要。
- `scripts/test_supply_chain.py` 的 9 个策略测试覆盖 OR/AND/WITH、
  已弃用 `MIT/Apache-2.0` 写法、GPL/AGPL/未知许可证拒绝、畸形表达式，
  以及 `LicenseRef-*`/`DocumentRef-*` 与 license_file-only 的拒绝。
- `--require` 只把 `NOT_RUN` 升级为退出 2；`FAIL` 始终退出 1。
  `release-check.sh` 使用 `--require`；CI 不使用，因为 CI 可能没有
  Web 上不可复现的 native 库哈希。
- 发布门禁顺序：先跑 W-021（它通过 W-018 重新构建
  `dist/wrone_${VERSION}_amd64.deb`），再把 `WRONE_SUPPLY_DEB` 显式指向该
  刚构建的制品运行本门禁。这样检查的是 GA 候选包，而不是旧的 preview.2。

## 复现

```bash
# 1. 供应链门禁（本地包）
WRONE_SUPPLY_DEB=dist/wrone_0.2.0-preview.2-w026-local_amd64.deb \
  bash scripts/verify-supply-chain.sh

# 2. 缺失数据库必须 NOT_RUN 并阻止发布
WRONE_ADVISORY_DB_ARCHIVE=/nonexistent/advisory.tar.gz \
WRONE_SUPPLY_DEB=dist/wrone_0.2.0-preview.2-w026-local_amd64.deb \
  bash scripts/verify-supply-chain.sh --require   # 期望退出 2

# 3. 策略单元测试
python3 -m unittest -v scripts/test_supply_chain.py

# 4. 真实 F-07
bash framework/evidence/W-026/harness/f07-loopback.sh

# 5. VM 渗透检查（先在主机传输包与脚本）
multipass transfer dist/wrone_0.2.0-preview.2-w026-local_amd64.deb \
  wrone-vm:/home/ubuntu/wrone-w026.deb
multipass transfer framework/evidence/W-026/harness/vm-pentest.sh \
  wrone-vm:/home/ubuntu/vm-pentest.sh
multipass exec wrone-vm -- bash /home/ubuntu/vm-pentest.sh
```

## 证据文件

- `advisory-db-rustsec-2026-11-10.tar.gz`、`advisory-db.sha256`
- `native-libs.toml`
- `audit-latest/cve-report.json`、`licenses.txt`、`sbom.cdx.json`、
  `cargo-audit.json`、`db-snapshot.txt`、`environment.txt`、
  `supply-chain-report.json`、`license-policy-tests.log`
- `logs/supply-chain-gate.log`、`logs/missing-db.log`、
  `logs/f07-loopback.log`、`logs/pentest-vm.log`、
  `logs/host-security-tests.log`、`logs/package-inspection.log`
- `pentest-checklist.md`
- `verify.sh`

## 最终门禁（2026-11-10）

- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`：PASS。
- `cargo test --workspace`：234 passed，0 failed。
- `bash scripts/verify-all.sh`：PASS=14 FAIL=0 NOT_RUN=0
  （`framework/evidence/_gates/verify-all-20261110-173405.log`）。
- `bash scripts/verify-card.sh W-026`：PASS=1 FAIL=0 NOT_RUN=0
  （`verify-20261110-173735.log`）。
- 供应链门禁：PASS=12 FAIL=0 NOT_RUN=0（commit `9302dbf`）。
- 制品：W-026 本地包 `f7e5df32…b63d1`；preview.2 于 2026-11-11 重切为
  `cfeea47c…f0350`，本卡未改动重切后的字节。

## 复核

- 2026-11-10，ARCH（总指挥）复核 diff：IPC 读取器取消安全、1 MiB 上限、
  模型 profile id 白名单、许可证 allowlist、发布门禁顺序、native 许可证
  打包与 Gemma 许可证修正。
- 复核发现 `license_file`-only 包可被已弃用 `MIT/Apache-2.0` 斜杠规则
  误判为可接受；新增 2 个策略测试（`LicenseRef-*` 拒绝、license_file-only
  报告 FAIL），先失败后通过，并重新跑门禁。
- 独立非作者 Agent 评审因免费额度限制未执行；按 `AGENTS.md` 由总指挥
  复核。合并后 W-026 状态置 `DONE`。

## 边界

- 3 条 unmaintained 警告已记录，不冒充 0 警告；升级 `zbus` 6.x 时复核。
- 同 UID 恶意进程的完整隔离不在范围（R-01）；1 MiB 上限只消除无界内存
  DoS，不改变信任边界。
- 未执行外部红队、制品签名（W-030）与模型权重供应链审计。
- `preview.2` 保持原字节，因此不能作为 W-026 之后的 GA 制品（R-10）。
- 本卡没有在 preview.2 源码树上执行 `scripts/release-check.sh`：它会重建
  `dist/wrone_0.2.0-preview.2_amd64.deb`，用同版本的不同字节覆盖受保护的
  预览制品。门禁集成通过 `bash -n` 与脚本中的调用点检查验证；GA 出包时
  由 `release-check.sh` 先构建 v1.0.0、再对刚构建的制品运行本门禁。
