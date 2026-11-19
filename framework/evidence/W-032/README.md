# W-032 v1.0.0 GA 发布门禁（候选已构建，门禁未通过）

- 状态：**DRAFT / GA CANDIDATE**。GA 候选源码、GA 模式发布文档和图形
  VM 复跑已就绪；独立 SEC 复阅已完成，其 M-1 签名信任锚问题已在门禁中
  修复。8 h soak 正在运行，B-009 GA 密钥与 W-009 真人 CER 仍未关闭。
  未创建 `v1.0.0` tag，也未签署 GA 制品。未执行项保持 `NOT_RUN`，不写成
  PASS。
- 日期：2026-11-19
- 分支：`release/w-032-ga`，候选提交 `fafb51e`
- 任务卡：`framework/docs/PROJECT-001/04-task-cards.md` W-032

## 候选事实

| 项目 | 事实 | 证据 |
|---|---|---|
| 版本 | `Cargo.toml`、IBus component、CHANGELOG、RELEASE-NOTES 均为 `1.0.0` | `fafb51e` |
| 制品 | `dist/wrone_1.0.0_amd64.deb`，12 092 026 B，sha256 `da00c21339481febfcdf1e53bc4513910b587731b4d692535c886dd7191fe680`（`fafb51e` 预冻结候选；最终 docs/证据提交后会重建并复跑图形/W-025） | dist（不入 Git） |
| 可复现 | 两次干净构建逐字节一致，且与 `dist` 制品一致（同一提交） | `/tmp/opencode/w032-repro/{build1,build2}.deb` |
| GA 发布门禁 | W-021 GA PASS，`deb-files`/`deb-info`/manifest 均记录 `1.0.0` | `framework/evidence/W-021/` |
| 供应链 | GA 制品 SBOM 154 components / 3 native；CVE 0；许可证 151 包 | `framework/evidence/W-026/audit-latest/` |
| 图形 VM | v1.0.0 包上 4/4 场景、34 checks、真实 S3 5.16 s；IME sha256 `7e13594f…` | `framework/evidence/W-028/graphical/runs/20261119-184120/` |
| 8 h soak | 2026-11-19 18:43:56 启动，冻结源码 `fafb51e`，mock 模式 | `framework/evidence/W-028/soak-8h/`（运行中） |

### 卡片门禁预检

`bash framework/evidence/W-032/verify.sh` 是 W-032 的完成度检查（不替代
`scripts/release-check.sh --ga`）。2026-11-19 预检：

```text
summary: PASS=14 FAIL=0 NOT_RUN=5
```

5 个 `NOT_RUN` 分别是：当前制品的两次构建哈希尚未随证据提交固定、
8 h soak 未完成、W-025 GA 升级/降级矩阵未复跑、W-009 真人 CER、GA
签名。独立 SEC 复阅与 ARCH 决定已落盘，M-1 负向测试见
`m1-pin-test.log`。脚本在任一 `FAIL` 或 `NOT_RUN` 时退出非 0，不会把
`NOT_RUN` 写成 PASS。

### 独立 SEC 复阅

`framework/evidence/W-032/sec-review.md` 是非作者对 `fafb51e` 的只读
复阅：F-01/F-02/F-03/F-04/F-06/F-07/F-13 与 IPC/焦点安全未发现
GA 阻断的**产品代码**漏洞。1 个 Medium（M-1）与若干 Low/Info 已记录在
报告第 5 节；M-1 不是已发布代码漏洞，而是签名门禁的信任锚缺陷。

M-1 的处置：GA 签名验证不再从被签名的 `dist/` 包读取期望指纹，而是要求
`framework/evidence/W-030/ga-key.fingerprint`（或
`WRONE_RELEASE_FINGERPRINT`）与签名密钥一致；固定值缺失、不一致或为
预览密钥时失败关闭。W-032 还增加“用另一个指纹验证必须失败”的负向断言。
ARCH 的 `sec-review-decision.md` 在 M-1 修复验证后单独落盘；当前仍未
声明 `GA-BLOCKING: none`。

### 签名工具演练（不是 GA 签名）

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
信任链。正式 GA 签名仍必须使用 B-009 定义的非预览密钥；W-030 GA 模式
对本地预览密钥的拒绝已实测：

```
FAIL: GA signing requires a non-preview key (B-009); refusing: Wrone Release (local preview 20261112) <wrone@example.invalid>
```

M-1 的信任锚固定同样用一次性钥匙验证：正确固定指纹 PASS；错误固定指纹
与缺失固定指纹均失败关闭（`m1-pin-test.log`）。正式 GA 仍要求在
`framework/evidence/W-030/ga-key.fingerprint` 提交真实 GA 指纹。

## 依赖矩阵

| 依赖 | STATUS | GA 要求 | 当前事实 |
|---|---|---|---|
| W-009 真人 CER | BLOCKED | DONE | 缺 20 条真人中英混合录音与参考文本；无证据目录 |
| W-021 发布打包 | DONE | GA PASS | GA 模式 PASS；manifest `channel: ga`、commit `fafb51e` |
| W-023 真实 Wayland 听写 | DONE | DONE | KVM GNOME Wayland 140 次切换；跨应用插入未观察到（非绝对零） |
| W-024 设置/托盘/可访问性 | DONE | DONE | 明/暗/200%/Orca/D-BusMenu PASS |
| W-025 登录/自启/升级 | DONE | GA 制品复跑 | 物理注销/登录、自启、journal PASS；GA `1.0.0` 覆盖安装 `1.0.0~rc1` 已在测试 VM 完成，降级/重启矩阵待复跑 |
| W-026 CVE/SBOM/渗透 | DONE | GA PASS | GA 制品：`PASS=12 FAIL=0 NOT_RUN=0`；0 high/critical |
| W-027 配置热更新 | DONE | DONE | 真实模型 TTS 热重建/跨进程端到端仍由 W-031/W-032 覆盖 |
| W-028 长稳/故障注入 | IN_PROGRESS | 8 h soak | 2 h mock soak 与 25/25 故障用例 PASS；GA 包图形复跑 PASS；8 h 运行中；真实 GPU 长稳 VRAM `NOT_RUN` |
| W-029 模型获取 | DONE | DONE | 真实 ModelScope 传输与 bundle PASS；真实内网镜像 `NOT_RUN` |
| W-030 签名/可复现 | DONE | GA 构建复跑 | GA 制品两次干净构建一致；签名工具演练 PASS；信任锚固定（M-1）已实现；GA 密钥 B-009 未完成 |
| W-031 HQ TTS | DONE | 达标或明确非默认 | 首包 15.1 s 未达 2 s，按 `NOT_RUN`；`high` 非默认、`auto` 降档可见 |
| W-034/W-035/W-036 | DONE | DONE | 焦点安全、selftest、热键/托盘残留清理 PASS |

## 已完成的 GA 工作

- `13936c4`：W-021 按版本区分 preview/GA；裸 `1.0.0` 要求
  `RELEASE-NOTES.md` 含 `<!-- wrone-release-channel: ga -->`，manifest 写
  `channel: ga`。W-030 GA 模式要求两次干净构建与 `dist` 制品逐字节一致，
  并拒绝本地预览密钥。供应链脚本删除硬编码 preview.2 回退。
- `fafb51e`：版本升到 `1.0.0`，重写 CHANGELOG、RELEASE-NOTES、README 和
  release-readiness；不创建 tag。
- 在 GA 源码上生成 `dist/wrone_1.0.0_amd64.deb`，两次干净构建复现一致。
- W-021 GA 门禁 PASS；W-026 供应链门禁在 GA 制品上 PASS。
- 测试 VM 用 GA `.deb` 覆盖 `1.0.0~rc1`，图形套件 4/4 PASS；VM 已停止，
  `ubuntu-lock-on-suspend` 已恢复 `true`。
- 8 h mock soak 在 `fafb51e` 上启动（默认 features，`wrone 1.0.0`）。

## 未关闭阻断

1. **W-009 语料**：缺 20 条真人中英混合录音；没有这些录音不能宣称 CER
   达标，也不能把 W-009 标 DONE。
2. **B-009 GA 密钥仪式**：当前唯一可用密钥是本地预览密钥
   `EEFCD019…`（UID 含 `local preview`）。GA 门禁会拒绝它；一次性演练
   密钥不是信任锚。
3. **W-028 8 h soak**：正在 `fafb51e` 上运行；完成并通过
   `framework/evidence/W-028/verify.sh` 后才能关闭。真实 GPU 长期 VRAM
   增长仍为 `NOT_RUN`。
4. **W-025 GA 升级矩阵**：`1.0.0` 覆盖安装 `1.0.0~rc1` 已完成，但 GA
   卡片要求的降级、重启自启与 journal 复跑尚未在 GA 包上完整重放。
5. **W-029 内网镜像**：真实内网镜像仍 `NOT_RUN`，不影响离线 bundle 的
   PASS，但发布说明必须继续披露。
6. **独立 SEC 复阅决定**：复阅报告已落盘并处置 M-1；ARCH 的
   `sec-review-decision.md` 尚未签署。报告中的 Low/Info 项保持
   `NOT_RUN` 或有界披露，不阻断 GA。

## 进入 GA 的前置顺序

1. 等待 8 h soak 完成并校验；补齐 W-025 GA 升级/降级/重启矩阵。
2. 关闭或经 ADR 明确批准 W-009 的 GA 范围（当前不能静默降级为 PASS）。
3. 完成 B-009，提供非预览签名密钥。
4. 冻结最终源码/发布文档提交 A，重新生成
   `dist/wrone_1.0.0_amd64.deb`（`scripts/package-deb.sh --reproducible
   --force`，epoch 取 A），并在该制品上复跑图形 VM 套件与 W-025 GA
   矩阵。
5. 把图形/W-025/8 h soak 证据提交为 B。B 只改
   `framework/evidence/**`、`framework/docs/**`、`tasks/**`、
   `CHANGELOG.md`、`RELEASE-NOTES.md`、`STATUS.yaml` 等不进入包的路径；
   `README.md` 会装进包，构建后不得再改。`capture-repro.sh` 从 manifest
   读取 A 的 epoch，在 B 上两次干净重建并逐字节比对 `dist` 制品。
6. 运行 `WRONE_SIGNING_KEY=<GA key> WRONE_RELEASE_FINGERPRINT=<GA fpr>
   bash scripts/release-check.sh --ga`。W-021 用 B 作为 source commit、
   A 的 epoch 写 manifest；W-030 用同一 epoch 重建并确认与 `dist` 一致，
   然后按固定指纹签名。
7. 运行 `bash framework/evidence/W-032/verify.sh`，保存日志并提交证据 C；
   创建 annotated tag `v1.0.0` 指向包含全部证据的提交。

## 声明

- 本文件不是 GA 通过声明。
- 未执行项只记为 `NOT_RUN`；不使用 `PASS` 代替。
- 在 W-032 卡片状态改为 DONE 前，不得对外宣称 v1.0.0 GA。
