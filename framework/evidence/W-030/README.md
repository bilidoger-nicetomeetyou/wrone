# W-030 制品签名与可复现构建

- owner：QA（UI 协助）
- 状态：DONE（2026-11-12）
- 分支：`feat/w-030-signed-release`
- 源码提交：实现 `664bde05ce4bff63dbcfe151d0f3a173da26854a`；
  最近一次卡片门禁运行于 `12ebbdff6cd68dcda8a7cdcf22b076e3068a833a`
- 卡片门禁：`PASS`（`bash framework/evidence/W-030/verify.sh`）
- 结论：**两次干净构建字节一致；签名、provenance/SBOM、篡改失败关闭全部 PASS。**
  签名密钥是本地预览开发密钥，不是项目/第三方信任锚；GA 密钥仪式/HSM 不在
  本卡范围，见文末残余项。

## 1. 可复现构建

构建命令（卡片门禁实际执行两次，使用独立的空 target 目录）：

```bash
WRONE_VERSION=0.2.0-preview.2-w030-local \
  bash scripts/package-deb.sh --reproducible --clean \
  --target-dir /tmp/opencode/w030-gate/target1 \
  --output /tmp/opencode/w030-gate/build1.deb

WRONE_VERSION=0.2.0-preview.2-w030-local \
  bash scripts/package-deb.sh --reproducible --clean \
  --target-dir /tmp/opencode/w030-gate/target2 \
  --output /tmp/opencode/w030-gate/build2.deb

sha256sum /tmp/opencode/w030-gate/build1.deb /tmp/opencode/w030-gate/build2.deb
cmp /tmp/opencode/w030-gate/build1.deb /tmp/opencode/w030-gate/build2.deb
```

- 产物：`wrone_0.2.0-preview.2-w030-local_amd64.deb`
- 大小：`11 840 772` bytes
- SHA-256（两次相同）：
  `85b35167fcd0822ae13bca6b33ef28d7f01a356f2068b713bb79498c024144d1`
- `SOURCE_DATE_EPOCH=1794460204`（最近一次门禁运行于 `12ebbdf`；
  实现提交为 `664bde0`，`SOURCE_DATE_EPOCH` 取自运行时的源码提交时间）
- Rust 路径重映射：`$ROOT=/wrone`、`$HOME/.cargo=/cargo`、
  `$HOME/.rustup=/rustup`
- 暂存文件 mtime 统一为 epoch；`dpkg-deb --uniform-compression
  --root-owner-group`
- 证据：`build-1.sha256`、`build-2.sha256`

preview.2 制品早于本卡，构建时未固定 `SOURCE_DATE_EPOCH`，因此它的可复现性
**没有**被本卡证明；本卡只对上述提交的两次干净构建负责。

## 2. 签名

- 方案：OpenPGP detached armored signature（`SHA256SUMS.asc` 与
  manifest `.asc`）
- 指纹：`EEFCD0197069FF4C0EEE7A7590AA0E9B53319422`
- UID：`Wrone Release (local preview 20261112) <wrone@example.invalid>`
- 公钥：`framework/evidence/W-030/bundle/wrone-release-key.asc`
  （发布时复制到 `dist/wrone-release-key.asc`）
- 私钥：只在本机 `~/.gnupg`，未写入仓库、日志或证据；门禁会扫描
  `PRIVATE KEY BLOCK` 并失败关闭。

签名命令：

```bash
WRONE_SIGNING_KEY=EEFCD0197069FF4C0EEE7A7590AA0E9B53319422 \
  bash scripts/sign-release.sh \
  --deb /tmp/opencode/w030-gate/bundle/wrone_0.2.0-preview.2-w030-local_amd64.deb \
  --sbom framework/evidence/W-026/audit-latest/sbom.cdx.json \
  --reproducible
```

`sign-release.sh` 生成：

- `SHA256SUMS`（包、manifest、SBOM、provenance，排序）
- `SHA256SUMS.asc`、`<manifest>.asc`
- `wrone-<version>-provenance.json`
- `wrone-release-key.asc`、`wrone-release-key.fingerprint`

## 3. 验证与篡改测试

```bash
bash scripts/verify-release.sh <deb> \
  --public-key <dist>/wrone-release-key.asc \
  --fingerprint EEFCD0197069FF4C0EEE7A7590AA0E9B53319422 \
  --require-reproducible
```

校验顺序：两个分离签名（同一签名者）→ `SHA256SUMS`（拒绝路径穿越/格式错误）
→ manifest 字段与包实际大小/SHA-256 → provenance/SBOM → 包元数据、真实引擎
链接、相对 RUNPATH、无模型/音频资产。任一失败退出非 0。

日志：`verify-release.log`（`PASS`）。

篡改测试（`tamper.log`）全部失败关闭：

| 用例 | 结果 |
|---|---|
| 翻转 `.deb` 中间一个字节（大小不变） | PASS（`SHA256SUMS verification failed`） |
| 修改 `SHA256SUMS` | PASS（签名失败） |
| 修改 manifest | PASS（签名失败） |
| 修改 `SHA256SUMS.asc` 的 base64 内容 | PASS（签名失败） |
| 修改 SBOM | PASS（校验和失败） |
| 删除 provenance | PASS（缺文件） |
| 使用错误的期望指纹 | PASS（指纹不匹配） |

## 3.1 GA 模式（2026-11-18 补充）

当工作区版本是裸 `1.0.0`（不含 `preview`/`rc` 限定）时，`verify.sh` 进入
GA 模式：

- 两次干净构建都使用 `1.0.0` 包版本，并要求
  `dist/wrone_1.0.0_amd64.deb` 与构建结果逐字节一致；不一致或缺失即失败，
  避免把手工构建的产物签成“可复现”。
- manifest/provenance 写入 `channel: ga`。
- 拒绝本地预览密钥（UID 含 `local preview` / `wrone@example.invalid`），
  GA 密钥仪式见 B-009。
- **信任锚固定**（独立 SEC 复阅 M-1）：GA 签名必须匹配
  `framework/evidence/W-030/ga-key.fingerprint` 中提交的指纹，或
  `WRONE_RELEASE_FINGERPRINT` 环境变量；指纹不在被签名的 `dist/` 包内读取。
  签名密钥的指纹与固定值不一致、固定值缺失或固定值是预览密钥时失败关闭。
- **可复现 epoch**：GA 入口允许 `WRONE_SOURCE_DATE_EPOCH` 固定构建 epoch。
  这样在制品构建提交之后追加证据（`framework/evidence/**`）不会改变包字节；
  `release-check.sh --ga` 从 manifest 读取 epoch，并拒绝任何会进入包的路径
  在构建后发生变化。
- **GA 项目密钥**（B-009，2026-11-20）：生成新的非预览 OpenPGP 密钥
  `Wrone Release (GA 2026) <release@wrone.invalid>`，指纹
  `7B4E482A8080B7C3D31512BB74B5BC393D9F1B04`。公钥提交在
  `framework/evidence/W-030/ga-key.asc`，指纹提交在
  `ga-key.fingerprint`。签名密钥与预览密钥分离，GA 模式接受它并拒绝预览
  密钥。该密钥是**本机项目信任锚**，不是 HSM/外部 CA/第三方公证。
- GA 路径已在 `474c295b…` 的 `wrone_1.0.0_amd64.deb` 上复跑：签名、
  manifest、provenance、SBOM 与包内容回验 PASS。最终
  `release-check.sh --ga` 在证据提交 B `86d1cf3` 上 PASS，日志见
  `framework/evidence/W-032/release-check-ga.log`；`v1.0.0` tag 由
  W-032 在 ADR-017 加速 soak 通过后创建。

## 4. SBOM 与 provenance

- SBOM：复用 W-026 当前审计的 CycloneDX 1.5
  `framework/evidence/W-026/audit-latest/sbom.cdx.json`，154 个组件；
  随包发布副本的 SHA-256：
  `95710bee12178c9ee1097ec3d76814e72503b81751023354f032f989006d2f0c`
- provenance：`wrone-0.2.0-preview.2-w030-local-provenance.json`，记录源码
  提交、epoch、工具链、路径重映射、材料哈希与签名指纹；SHA-256：
  `99b4a03725728b8239c14183161e2158aff7c2b3944e01703898b3612858ec44`
- manifest：`wrone-0.2.0-preview.2-w030-local-release-manifest.txt`；
  SHA-256：
  `921e778fd958a7180f00a94e9e34026b3467125974eb884d490e5e26856c74e5`

`bundle/` 保存可审计的签名、manifest、provenance 与 SBOM；`.deb` 本身不
入库（11.8 MB），以 `build-1.sha256` / `build-2.sha256` 的哈希指代。

## 5. preview.2 补签名

已发布 preview.2 的包字节未改变，仍为
`cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350`。
本卡为它补了签名、provenance 与 SBOM：

- `preview2-verify.log`：`PASS`（`reproducible=False`，因为 preview.2
  未使用可复现构建）
- `framework/evidence/W-030/preview2/`：该制品的 `SHA256SUMS`、签名、
  manifest、provenance、SBOM 与公钥副本

## 6. 发布门禁接入

`scripts/release-check.sh` 在 W-021/W-026 之后执行 W-030：

- 设置 `WRONE_SIGNING_KEY`：签名并调用 `verify-release.sh` 回验。
- `--require-signature`：缺少签名密钥直接失败。
- `--ga`：先跑两次干净构建的可复现性门禁，再要求签名；GA 制品应由该次
  可复现构建产生，并使用 `--reproducible` 记录 provenance。

签名必须发生在 W-021/W-026 之后，因为这两个门禁会重写 `SHA256SUMS` 与
manifest。

`release-check.sh` 在运行 W-021 前检查 `dist/` 中现有 manifest：若 manifest
的 `sha256` 与当前 `.deb` 相同、但 `commit` 是 HEAD 的祖先，只有在该提交之后
没有任何会进入包的路径发生变化时才继续；证据、发布说明和 `STATUS.yaml` 可以
在构建后提交，`README.md`（会装进包）等输入变化则必须重建。manifest 的
`source_date_epoch` 被固定下来，W-030 用同一 epoch 重建并逐字节比较，避免
W-021 在旧制品上用当前 HEAD 重写 manifest 产生错误 provenance。
（`--allow-historical-artifact` 仅供检查已发布预览，`--ga` 禁止。）

### 6.1 对 preview.2 的集成尝试（历史制品边界）

`release-check.sh --require-signature` 对 preview.2 的结果是**预期失败**，
不是 W-030 回归：

- 加守卫前：W-021 通过，W-026 拒绝 preview.2，因为该制品构建于 W-026 之前，
  缺少 `usr/share/doc/wrone/LICENSE-SHERPA-ONNX` 与
  `LICENSE-ONNXRUNTIME`（`03-security.md` R-10 已记录）。日志：
  `release-check-preview2-w026.log`（`RESULT PASS=10 FAIL=2`）。
- 加守卫后：release-check 在 W-021 之前拒绝，因为 preview.2 的 manifest
  `commit` 是 `02d46ac7`，不是 HEAD。日志：
  `release-check-preview2-guard.log`。
- 当前源码的 W-018 包通过同一 W-026 门禁（12/12），证明缺失文本是历史制品
  边界而非当前打包缺陷。日志：`release-check-current-w026.log`。

因此完整的 `release-check.sh`（含 W-030 签名阶段）必须在 v1.0.0 全新构建上
执行；preview.2 保持已发布字节与补签名不变。该执行留给 W-032。

## 7. 残余项（不在本卡范围）

- **GA 密钥仪式/HSM/第三方公证**：GA 密钥是本机生成的项目信任锚，不是
  HSM、外部 CA 或第三方公证；私钥在 `~/.gnupg`（目录 0700，无 passphrase），
  由发布负责人保管并负责轮换/吊销。预览密钥仍只用于历史 preview.2，不再
  用于任何 GA 制品。
- 卡片验收文本使用 `wrone_1.0.0_amd64.deb`；当前 workspace 版本仍是
  `0.2.0-preview.2`，因此本卡用 `WRONE_VERSION=...-w030-local` 做卡片本地
  构建，不覆盖唯一可分发的 preview.2。
- 未接入 PPA/apt 仓库、外部公证或密钥托管。
