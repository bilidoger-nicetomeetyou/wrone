# W-032 v1.0.0 GA 发布门禁（PASS，v1.0.0）

- 状态：**PASS / GA**。源码与发布文档冻结在提交 A
  `bdc5e04c849a0abc666e4d19092e962c7363384c`；GA 制品、可复现证据、
  W-025 GA 矩阵、GA 包图形套件、W-009 真人 CER、ADR-017 加速长稳和正式
  GA 签名均 PASS。`v1.0.0` annotated tag 指向本证据提交。未执行项保持
  `NOT_RUN`，不写成 PASS。
- 日期：2026-11-24
- 分支：`release/w-032-ga`，冻结提交 `bdc5e04`（父提交 `fafb51e`），
  签名证据提交 B `86d1cf3`、证据提交 C（本提交）
- 任务卡：`framework/docs/PROJECT-001/04-task-cards.md` W-032

## 候选事实

| 项目 | 事实 | 证据 |
|---|---|---|
| 版本 | `Cargo.toml`、IBus component、CHANGELOG、RELEASE-NOTES 均为 `1.0.0` | `bdc5e04` |
| 制品 | `dist/wrone_1.0.0_amd64.deb`，12 092 096 B，sha256 `474c295b9d5b5f54b9667cff938673cb64dae699a989e3261f05034a33f8279c` | dist（不入 Git） |
| 构建 epoch | `source_date_epoch: 1795086930`（manifest 固定） | `dist/wrone-1.0.0-release-manifest.txt` |
| 可复现 | 在 `bdc5e04` 上两次干净构建逐字节一致，且与 `dist` 制品一致 | `framework/evidence/W-032/repro/` |
| GA 发布门禁 | W-021 GA PASS，`deb-files`/`deb-info`/manifest 均记录 `1.0.0` | `framework/evidence/W-021/` |
| 供应链 | GA 制品 SBOM 154 components / 3 native；CVE 0；许可证 151 包 | `framework/evidence/W-026/audit-latest/` |
| W-025 GA | `preview.2 → 1.0.0 → preview.2 → 1.0.0 → 卸载 → 1.0.0`，配置/哨兵/11 个模型文件保持；重启自启与 journal 脱敏 PASS | `framework/evidence/W-025/ga/run/` |
| 图形 VM | GA 包上 4/4 场景、34 checks、真实 S3 5.27 s；IME sha256 `7e13594f…` | `framework/evidence/W-028/graphical/runs/20261120-142946/` |
| 长稳 soak | ADR-017 加速门禁 PASS：2026-11-24 19:13–21:13，连续 7,200.2 s、43,220 cycles、RSS +0.24%、fd/线程 +0、lifecycle PASS；墙钟连续性 slack -0.2 s | `framework/evidence/W-028/soak-accel/soak-20261124-191302.json`、`provenance.txt` |
| W-009 真人 CER | ASCEND 20 条（10 zh/5 en/5 mixed，5 说话人）；流式 CER 35.76%、二次识别 7.85%、RTF 0.042、峰值 RSS 635 MiB | `framework/evidence/W-009/cer-report.json` |
| GA 密钥 | 项目 GA 密钥 `7B4E482A8080B7C3D31512BB74B5BC393D9F1B04`；公钥与固定指纹已入库；与本地预览密钥分离 | `framework/evidence/W-030/ga-key.{asc,fingerprint}` |
| GA 签名 | `release-check.sh --ga` PASS：可复现重建、签名、provenance、SBOM、篡改/错误指纹失败关闭 | `framework/evidence/W-032/release-check-ga.log` |

### 卡片门禁预检

`bash framework/evidence/W-032/verify.sh` 是 W-032 的完成度检查（不替代
`scripts/release-check.sh --ga`）。2026-11-24 在证据提交 C 上的结果：

```text
summary: PASS=20 FAIL=0 NOT_RUN=0
```

可复现证据、W-025 GA 矩阵、GA 包图形复跑、W-009 真人 CER、ADR-017 加速
soak 和 GA 签名全部 PASS，没有未处置的 `NOT_RUN`。W-009 报告直接校验 20
条语料的语言配比、二次识别不劣于流式、RTF/RSS，以及报告中的二进制
SHA-256 与 GA 制品一致；W-028 加速 soak 校验 7,200 s、≥24,770 cycles、
RSS/fd/线程/lifecycle 与墙钟连续性。脚本在任一 `FAIL` 或未处置的
`NOT_RUN` 时退出非 0。

### 独立 SEC 复阅

`framework/evidence/W-032/sec-review.md` 是非作者对 `fafb51e` 的只读
复阅：F-01/F-02/F-03/F-04/F-06/F-07/F-13 与 IPC/焦点安全未发现
GA 阻断的**产品代码**漏洞。1 个 Medium（M-1）与若干 Low/Info 已记录在
报告第 5 节；M-1 不是已发布代码漏洞，而是签名门禁的信任锚缺陷。

M-1 的处置：GA 签名验证不再从被签名的 `dist/` 包读取期望指纹，而是要求
`framework/evidence/W-030/ga-key.fingerprint`（或
`WRONE_RELEASE_FINGERPRINT`）与签名密钥一致；固定值缺失、不一致或为
预览密钥时失败关闭。W-032 还增加“用另一个指纹验证必须失败”的负向断言。
ARCH 的 `sec-review-decision.md` 已签署 `GA-BLOCKING: none`。

冻结提交 A 相对复阅目标 `fafb51e` 只有 `README.md`、`RELEASE-NOTES.md`、
`framework/**`、`scripts/**` 的发布/证据变更；`crates/**`、`Cargo.toml`、
`Cargo.lock`、`packaging/**` 无产品代码变化。`scripts/**` 的改动是
release-check/sign/verify 的门禁加固，不进入 .deb；逐文件差异见
`product-delta-fafb51e-bdc5e04.txt`。

## 签名工具演练与 GA 密钥

在隔离 `GNUPGHOME` 中用一次性测试密钥（fingerprint
`2088446BFB744BDE9FC6FD4D6CEEED662302DC11`，UID 明确标注
`NOT A TRUST ANCHOR`）签署候选包并回验：

```bash
bash scripts/sign-release.sh --deb <copy>/wrone_1.0.0_amd64.deb \
  --sbom <copy>/wrone-1.0.0-sbom.cdx.json --channel ga --reproducible
bash scripts/verify-release.sh <copy>/wrone_1.0.0_amd64.deb \
  --public-key <copy>/wrone-release-key.asc \
  --fingerprint 2088446BFB744BDE9FC6FD4D6CEEED662302DC11 \
  --require-reproducible
```

结果：签名、`SHA256SUMS`、manifest、SBOM/provenance 与包内容全部 PASS。
该钥匙只存在于 `/tmp/opencode/ga-dryrun/gnupg`，未入库、未加入任何证据
信任链。W-030 GA 模式对本地预览密钥的拒绝已实测：

```
FAIL: GA signing requires a non-preview key (B-009); refusing: Wrone Release (local preview 20261112) <wrone@example.invalid>
```

M-1 的信任锚固定同样用一次性钥匙验证：正确固定指纹 PASS；错误固定指纹
与缺失固定指纹均失败关闭（`m1-pin-test.log`）。

按项目所有者 2026-11-20 的决定（B-009），已生成新的非预览项目密钥
`Wrone Release (GA 2026) <release@wrone.invalid>`，指纹
`7B4E482A8080B7C3D31512BB74B5BC393D9F1B04`，公钥提交为
`framework/evidence/W-030/ga-key.asc`，固定指纹提交为
`ga-key.fingerprint`。该密钥是本机项目信任锚，不是 HSM、外部 CA 或
第三方公证；私钥由发布负责人保管。正式 `release-check.sh --ga` 已用该
密钥执行并 PASS（`release-check-ga.log`）；可复现重建仍得到
`474c295b…`，签名/篡改/错误指纹负向测试全部通过。

## 依赖矩阵

| 依赖 | STATUS | GA 要求 | 当前事实 |
|---|---|---|---|
| W-009 真人 CER | DONE | DONE | ASCEND 20 条真人录音；二次识别 CER 7.85% vs 流式 35.76%，RTF 0.042，RSS 635 MiB；报告绑定 GA 二进制 SHA-256；未新增 bench asr，偏差已记录 |
| W-021 发布打包 | DONE | GA PASS | GA 模式 PASS；manifest `channel: ga` |
| W-023 真实 Wayland 听写 | DONE | DONE | KVM GNOME Wayland 140 次切换；跨应用插入未观察到（非绝对零） |
| W-024 设置/托盘/可访问性 | DONE | DONE | 明/暗/200%/Orca/D-BusMenu PASS |
| W-025 登录/自启/升级 | DONE | GA 制品复跑 | GA `1.0.0` 升降级/卸载/重装矩阵 `PASS=34 FAIL=0`；重启自启 `PASS=14 FAIL=0`；journal 脱敏 `PASS=10 FAIL=0 NOT_RUN=1`（系统 journal 范围） |
| W-026 CVE/SBOM/渗透 | DONE | GA PASS | GA 制品：`PASS=12 FAIL=0 NOT_RUN=0`；0 high/critical |
| W-027 配置热更新 | DONE | DONE | 真实模型 TTS 热重建/跨进程端到端由 W-031/W-032 覆盖 |
| W-028 长稳/故障注入 | DONE | 8 h 或 ADR-017 | 2 h mock soak、25/25 故障用例、GA 包图形复跑 4/4 PASS；ADR-017 2 h 加速 soak PASS（7,200.2 s / 43,220 cycles / RSS +0.24%）；真实 GPU 长稳 VRAM `NOT_RUN` |
| W-029 模型获取 | DONE | DONE | 真实 ModelScope 传输与 bundle PASS；真实内网镜像 `NOT_RUN` |
| W-030 签名/可复现 | DONE | GA 构建复跑 | 最终制品两次干净构建一致；信任锚固定已实现；GA 项目密钥签名 `release-check.sh --ga` PASS |
| W-031 HQ TTS | DONE | 达标或明确非默认 | 首包 15.1 s 未达 2 s，按 `NOT_RUN`；`high` 非默认、`auto` 降档可见 |
| W-034/W-035/W-036 | DONE | DONE | 焦点安全、selftest、热键/托盘残留清理 PASS |

## 已完成的 GA 工作

- `13936c4`：W-021 按版本区分 preview/GA；裸 `1.0.0` 要求
  `RELEASE-NOTES.md` 含 `<!-- wrone-release-channel: ga -->`，manifest 写
  `channel: ga`。W-030 GA 模式要求两次干净构建与 `dist` 制品逐字节一致，
  并拒绝本地预览密钥。供应链脚本删除硬编码 preview.2 回退。
- `fafb51e`：版本升到 `1.0.0`，重写 CHANGELOG、RELEASE-NOTES、README 和
  release-readiness；不创建 tag。
- `bdc5e04`（提交 A）：冻结最终 `README.md`、GA 文档与预冻结证据；在该
  提交上重建 `dist/wrone_1.0.0_amd64.deb`，固定 epoch `1795086930`。
- 在 A 之后提交的证据不进入包；`capture-repro.sh` 用 manifest epoch 两次
  干净重建，均得到 `474c295b…`。
- W-021 GA 门禁 PASS；W-026 供应链门禁在 GA 制品上 PASS。
- W-025 GA 矩阵在测试 VM 上完整重放（升降级/卸载/重装/重启/journal），
  配置哨兵与 11 个模型文件保持。
- GA 包图形套件 4/4 PASS（真实 S3 5.27 s），IME 哈希与包内一致。
- W-009 从 ASCEND 选取 20 条 CC-BY-SA-4.0 真人录音，在 GA 二进制上完成
  CER/RTF/RSS；二次识别 CER 7.85%，流式 35.76%，报告与二进制哈希绑定。
- ADR-017 记录 8 h 墙钟被宿主/会话中断后的加速长稳决定：2 h 连续、
  ≥24,770 cycles（8 h 等效循环量），并强制披露墙钟维度未直接测量。
  2026-11-24 的运行完成 7,200.2 s / 43,220 cycles，RSS +0.24%、
  fd/线程 +0、lifecycle PASS、墙钟无中断。
- B-009 项目 GA 密钥生成并固定指纹；预览密钥仍被 GA 门禁拒绝。

## 残余披露（不阻断 GA）

1. **8 h 墙钟未直接测量**：按 ADR-017 以 2 h 连续、43,220 cycles
   （8 h 等效循环量）替代；纯时间型退化（定时器、缓存过期、长时间时钟
   漂移）没有由这次 soak 直接覆盖，后续 1.0.x 可补 8 h 墙钟。
2. **真实 GPU 长稳 VRAM 增长**：mock soak 不采样；绝对 HQ VRAM 见
   W-031，长时间增长仍为 `NOT_RUN`。
3. **W-029 内网镜像**：真实内网镜像仍 `NOT_RUN`，不影响离线 bundle 的
   PASS，但发布说明继续披露。
4. **W-031 HQ 首包**：15.1 s 未达 2 s，`high` 保持非默认；发布说明作为
   已知限制披露。
5. **包内 README 快照**：`/usr/share/doc/wrone/README.md` 取自冻结提交 A，
   仍写“GA 候选、待长稳/CER”；GA 状态以本文件与 `RELEASE-NOTES.md` 为准。

## GA 收口记录

1. ADR-017 加速 soak 完成并通过 `framework/evidence/W-028/verify.sh`：
   7,200.2 s、43,220 cycles、RSS +0.24%、fd/线程 +0、lifecycle PASS、
   墙钟连续性 PASS。
2. `release-check.sh --ga` 已在 B `86d1cf3` 上执行并 PASS，日志见
   `release-check-ga.log`。W-021 用 B 作为 source commit、A 的 epoch 写
   manifest；W-030 用同一 epoch 重建得到 `474c295b…`，再按固定指纹签名。
3. `bash framework/evidence/W-032/verify.sh` 在证据提交 C 上
   `PASS=20 FAIL=0 NOT_RUN=0`。
4. 创建 annotated tag `v1.0.0` 指向证据提交 C；tag 说明记录冻结提交 A、
   证据提交 C、制品 SHA-256 与 ADR-017 披露。

## 声明

- 本文件是 v1.0.0 GA 门禁通过记录；分发前仍须用固定指纹验证签名制品。
- 未执行项只记为 `NOT_RUN`；不使用 `PASS` 代替。
- 8 h 墙钟维度未直接测量，按 ADR-017 披露，不写成 “8 h soak PASS”。
