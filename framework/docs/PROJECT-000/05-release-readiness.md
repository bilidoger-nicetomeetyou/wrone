# v1.0.0 GA 发布检查表（PROJECT-000）

> 任务卡：W-032（GA 门禁）；发布打包：W-021。
> 适用候选：`wrone 1.0.0`。
> 自动化门禁：`WRONE_SIGNING_KEY=<GA key> bash scripts/release-check.sh --ga`。
> 证据目录：`framework/evidence/W-032/`、`framework/evidence/W-021/`。
>
> 本文件把“可自动证明的事实”和“仍需人工/外部输入的事实”分开记录。
> `NOT_RUN` 不是 PASS；自动化门禁通过不等于 GA 条件满足。

## 1. 发布判定

**当前判定：GA CANDIDATE，尚未发布。**

- 版本：`1.0.0`（`Cargo.toml`、IBus component、CHANGELOG、本文件一致）。
- 制品：`dist/wrone_1.0.0_amd64.deb`（真实 `sherpa,llama` 引擎，不含模型），
  12 092 096 B，sha256
  `474c295b9d5b5f54b9667cff938673cb64dae699a989e3261f05034a33f8279c`。
  该哈希属于冻结提交 `bdc5e04`（含最终 `README.md`）；后续只允许提交不进入
  包的证据/文档。manifest 的 `source_date_epoch` 为 `1795086930`。
- 上一版：`0.2.0-preview.2`（预览版；全局热键触发）。
- `v1.0.0` annotated tag **尚未创建**。

GA 放行必须同时满足：

1. W-032 验收断言全部有 PASS 证据，或未关闭项有 ADR 批准且不在 GA 声明范围。
2. 8 h soak 在冻结的 GA 源码上完成，并在 GA 包上复跑图形 VM 套件。
3. 真实 VM 安装、`1.0.0~rc1`/`0.2.0-preview.2` 升级、降级、卸载、重启恢复。
4. GA 密钥完成 B-009；W-030 拒绝本地预览密钥。项目所有者已接受本机
   生成的 GA 密钥（非 HSM/外部 CA），正式签名已执行并 PASS。
5. 发布文档、manifest、SBOM、provenance、SHA-256 与制品一致。
6. 至少一名非作者 Agent/总指挥复核 diff 与证据。

## 2. 当前证据

| 维度 | 检查 | 状态 | 证据 |
|---|---|---|---|
| 代码质量 | `fmt`、`clippy -D warnings`、`cargo test --workspace`、`selftest` | PASS（当前 main） | `scripts/verify-all.sh` |
| 安全 | F-02/F-03/F-06/F-07 审计、静态扫描、运行时权限、日志脱敏 | PASS（W-020） | `framework/evidence/W-020/` |
| 安全 | 依赖 CVE、许可证、SBOM、F-07、VM 渗透 | PASS（W-026，GA 制品复跑 `PASS=12 FAIL=0 NOT_RUN=0`） | `framework/evidence/W-026/` |
| 性能 | 默认档 7/7 预算 | PASS（W-019） | `framework/evidence/W-019/bench-real.json` |
| 性能 | HQ TTS 首包 ≤2 s | **NOT_RUN**（15.1 s） | `framework/evidence/W-031/`；`high` 非默认 |
| 打包 | 真实 `.deb`、隔离安装/重装/卸载、`doctor` | PASS（W-018） | `framework/evidence/W-018/` |
| 打包 | 无模型/音频资产、相对 RUNPATH、GTK 设置窗口 | PASS（W-018/W-022） | `framework/evidence/W-018/` |
| Wayland | 聚焦自动听写、密码/PIN/终端排除、焦点压力 | PASS（W-023） | `framework/evidence/W-023/` |
| 桌面 | 明/暗/真实 200%、托盘、键盘保存、Orca/AT-SPI | PASS（W-024） | `framework/evidence/W-024/` |
| systemd | 物理登录/自启、单实例、0700/0600、journal 脱敏 | PASS（W-025） | `framework/evidence/W-025/` |
| 升级 | 真实 `1.0.0~rc1` 升级/降级 | PASS（W-025） | `framework/evidence/W-025/` |
| 升级 | GA `1.0.0` 升级/降级/卸载/重启矩阵 | PASS（2026-11-20，34+14+10 checks） | `framework/evidence/W-025/ga/run/` |
| 长稳 | 2 h soak、25/25 故障用例、4/4 图形 VM（RC1） | PASS（W-028） | `framework/evidence/W-028/` |
| 长稳 | GA 包图形 VM 复跑（4/4、34 checks、S3 5.27 s） | PASS（2026-11-20） | `framework/evidence/W-028/graphical/runs/20261120-142946/` |
| 长稳 | 8 h GA soak | **运行中**（2026-11-20 14:17 重启；上次运行被宿主关机中断） | `framework/evidence/W-028/soak-8h/` |
| 长稳 | 真实 GPU 长稳 VRAM 增长 | **NOT_RUN** | mock soak 不采样；绝对 HQ VRAM 见 W-031 |
| 模型 | ModelScope 下载、离线 bundle、SHA-256、导入 | PASS（W-029） | `framework/evidence/W-029/` |
| 模型 | 真实内网镜像 | **NOT_RUN** | W-029 |
| 发布 | 两次干净构建、签名、provenance、SBOM、篡改失败关闭 | PASS（W-030 预览；GA 签名路径用一次性测试钥匙演练 PASS，非信任锚） | `framework/evidence/W-030/`、`framework/evidence/W-032/README.md` |
| 发布 | GA `1.0.0` 可复现构建 | PASS：两次干净重建与 `474c295b…` 一致 | `framework/evidence/W-032/repro/` |
| 发布 | GA 非预览密钥签名 | PASS；`release-check.sh --ga`，指纹 `7B4E482A…` | `framework/evidence/W-032/release-check-ga.log` |
| 质量 | 真人中英混合 CER | **NOT_RUN / ADR-016 范围例外**；GA 不声称 CER 数值 | `framework/docs/adr/ADR-016-ga-without-human-cer.md` |
| 复核 | 非作者安全复阅 | 报告 PASS（无 GA 阻断产品漏洞）；M-1 已修复 | `framework/evidence/W-032/sec-review.md` |
| 复核 | ARCH 复阅决定 | PASS：`GA-BLOCKING: none`，M-1 已处置 | `framework/evidence/W-032/sec-review-decision.md` |

## 3. 自动化门禁组成

`scripts/release-check.sh --ga` 依次执行：

1. 检查 `dist/wrone_1.0.0_amd64.deb` 与 manifest；manifest 的 commit 可以
   是 HEAD 的祖先，但该提交之后不得有会进入包的路径变化（证据、发布说明、
   `STATUS.yaml` 除外）。manifest 的 `source_date_epoch` 固定构建 epoch，
   W-030 用同一 epoch 重建，避免用当前 HEAD 给旧制品重写 provenance。
2. `framework/evidence/W-021/verify.sh`：源码路径干净、版本/CHANGELOG/
   RELEASE-NOTES 一致（GA 模式要求 GA 标记与 `channel: ga`）、
   `verify-all.sh`、W-018 打包/安装/卸载、W-019 7/7、W-020 审计。
3. W-026 供应链门禁：CVE、许可证、SBOM、原生库。
4. W-030 GA 复现性：用 manifest 的 epoch 两次干净构建 `1.0.0`，要求
   `dist/wrone_1.0.0_amd64.deb` 与构建逐字节一致；拒绝本地预览密钥。
5. W-030 签名：用 GA 密钥签 `SHA256SUMS`、manifest、provenance、SBOM；
   签名密钥指纹必须匹配 `framework/evidence/W-030/ga-key.fingerprint`
   （或 `WRONE_RELEASE_FINGERPRINT`），再由
   `verify-release.sh --require-reproducible` 回验。

任何一步失败，门禁退出非 0。人工桌面项不在自动化门禁中，必须单独补证。

## 4. 发布与回滚步骤

**发布前**

```bash
# 1. 冻结源码/发布文档提交 A，构建制品并记录 epoch
git status --short
bash scripts/package-deb.sh --reproducible --force
sha256sum dist/wrone_1.0.0_amd64.deb
# 2. 在同一制品上复跑图形 VM 与 W-025 GA 矩阵，提交证据 B
WRONE_VM_REBOOT=1 bash framework/evidence/W-028/graphical/run-graphical.sh
# 8 h soak 必须在同一产品源码上完成；可在 A 之前启动
bash scripts/soak.sh --duration 8h --ga --interval 30 --warmup 5m --cycle-gap 1 \
  --out-dir framework/evidence/W-028/soak-8h
# 3. 在 B 上固定 A 的 epoch，重建两次并比对 dist
bash framework/evidence/W-032/capture-repro.sh
# 4. 最后运行发布门禁并签名；W-021 会重写 manifest/SHA256SUMS
WRONE_SIGNING_KEY=<GA key> \
WRONE_RELEASE_FINGERPRINT=<GA fingerprint> \
  bash scripts/release-check.sh --ga
(cd dist && sha256sum -c SHA256SUMS)
cat dist/wrone-1.0.0-release-manifest.txt
# 5. W-032 门禁、证据提交 C、annotated tag
bash framework/evidence/W-032/verify.sh
git tag -a v1.0.0 -m "Wrone 1.0.0"
```

A 之后只允许提交不进入包的路径（`framework/evidence/**`、
`framework/docs/**`、`tasks/**`、`CHANGELOG.md`、`RELEASE-NOTES.md`、
`STATUS.yaml` 等）。`README.md` 会装进 `/usr/share/doc/wrone`，A 之后修改
必须重新构建并复跑图形/W-025。`release-check.sh --ga` 会拒绝任何进入包的
路径变化，并用 manifest 的 `source_date_epoch` 重建比对。

**真实 VM**

```bash
# 安装 GA 包后
~/.local/bin/wrone doctor
~/.local/bin/wrone selftest
systemctl --user restart wrone-daemon.service wrone-tray.service
```

**回滚**

- 停止服务：`systemctl --user disable --now wrone-tray.service wrone-daemon.service`。
- 卸载：`bash scripts/uninstall-user.sh`，保留 `~/.config/wrone/` 与
  `~/.local/share/wrone/models/`。
- 降级：直接安装上一版 `.deb`；安装器幂等，无数据库迁移。

## 5. 残余与披露

- W-009 真人 CER：缺语料，不宣称 CER 达标；ADR-016 接受为有界范围
  例外，W-009 与 CER 保持 `NOT_RUN / BLOCKED`。
- W-028 8 h GA soak：运行中；完成并通过门禁前不得写成 PASS。真实 GPU
  长稳 VRAM 增长仍为 `NOT_RUN`；绝对 HQ VRAM 见 W-031。
- W-031 HQ 首包：15.1 s，`high` 非默认、`auto` 降档可见；发布说明不得
  宣称 HQ 默认满足 2 s。
- W-029 内网镜像：`NOT_RUN`；离线 bundle 与公开 ModelScope 已验证。
- W-030 GA 密钥：项目所有者已接受本机生成的非预览项目密钥
  `7B4E482A8080B7C3D31512BB74B5BC393D9F1B04`；公钥与固定指纹已入库。
  该密钥不是 HSM/外部 CA/第三方公证，私钥由发布负责人保管。
  `release-check.sh --ga` 已用该密钥签名并 PASS，签名匹配
  `framework/evidence/W-030/ga-key.fingerprint`；错误指纹与篡改均失败
  关闭。
- 独立 SEC 复阅：报告已完成，未发现 GA 阻断的产品代码漏洞；M-1
  （签名信任锚）已在门禁中修复，ARCH 决定为 `GA-BLOCKING: none`。
  不得把 acting SEC 签署描述为第三方复核。

## 6. 证据索引

- GA 预检与残余：`framework/evidence/W-032/README.md`
- 发布门禁日志：`framework/evidence/W-021/`、`framework/evidence/W-032/`
- 长稳/故障注入：`framework/evidence/W-028/`
- 签名/可复现：`framework/evidence/W-030/`
- 供应链：`framework/evidence/W-026/`
