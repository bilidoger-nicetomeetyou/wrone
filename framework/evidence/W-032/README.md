# W-032 v1.0.0 GA 发布门禁（预检中）

- 状态：**DRAFT / 预检**。完整 GA 门禁尚未执行，未创建 `v1.0.0` tag，
  `dist/` 中还没有 `wrone_1.0.0_amd64.deb`。本文件只记录已核实的事实和
  仍未关闭的阻断项；任何未执行项都保持 `NOT_RUN`，不写成 PASS。
- 日期：2026-11-18
- 分支：`main`（`release/w-032-ga` 尚未创建）
- 任务卡：`framework/docs/PROJECT-001/04-task-cards.md` W-032

## 依赖矩阵

| 依赖 | STATUS | GA 要求 | 当前事实 |
|---|---|---|---|
| W-009 真人 CER | BLOCKED | DONE | 缺 20 条真人中英混合录音与参考文本；无证据目录 |
| W-023 真实 Wayland 听写 | DONE | DONE | KVM GNOME Wayland 140 次切换；跨应用插入未观察到（非绝对零） |
| W-024 设置/托盘/可访问性 | DONE | DONE | 物理 RC 1.0.0~rc1；明/暗/200%/Orca/D-BusMenu PASS |
| W-025 登录/自启/升级 | DONE | GA 制品复跑 | 物理注销/登录、自启、journal PASS；GA 1.0.0 升级路径待 W-032 |
| W-026 CVE/SBOM/渗透 | DONE | PASS | 0 high/critical；151 包许可证；23/23 渗透；需在 GA 构建上重跑 |
| W-027 配置热更新 | DONE | DONE | 真实模型 TTS 热重建/跨进程端到端仍由 W-031/W-032 覆盖 |
| W-028 长稳/故障注入 | IN_PROGRESS | 8 h soak | 2 h mock soak 与 25/25 故障用例 PASS；8 h、GA 包图形复跑、真实 GPU 长稳 VRAM 未运行 |
| W-029 模型获取 | DONE | DONE | 真实 ModelScope 传输与 bundle PASS；真实内网镜像 `NOT_RUN` |
| W-030 签名/可复现 | DONE | GA 构建复跑 | 预览密钥两次干净构建一致；GA 密钥仪式 B-009 未完成 |
| W-031 HQ TTS | DONE | 达标或明确非默认 | 首包 15.1 s 未达 2 s，按 `NOT_RUN`；`high` 非默认、`auto` 降档可见 |
| W-034/W-035/W-036 | DONE | DONE | 焦点安全、selftest、热键/托盘残留清理 PASS |

## 已完成的 GA 工具修复

- `13936c4`：W-021 发布门禁按版本区分 preview/GA；裸 `1.0.0` 要求
  `RELEASE-NOTES.md` 含 `<!-- wrone-release-channel: ga -->`，manifest 写
  `channel: ga`，不再要求“不是 GA 发布”。
- 同一提交让 W-030 在 GA 模式下用 `1.0.0` 做两次干净构建，并要求
  `dist/wrone_1.0.0_amd64.deb` 与实际构建逐字节一致；拒绝把手工构建的
  `.deb` 签成“可复现”。GA 模式同时拒绝本地预览密钥（B-009）。
- `scripts/verify-supply-chain.sh` 删除了硬编码的 preview.2 回退路径，
  只检查由当前工作区版本派生的制品。

## 未关闭阻断

1. **W-009 语料**：缺 20 条真人中英混合录音；没有这些录音不能宣称 CER
   达标，也不能把 W-009 标 DONE。
2. **B-009 GA 密钥仪式**：当前唯一可用密钥是本地预览密钥
   `EEFCD019…`（UID 含 `local preview`）。GA 门禁会拒绝它。
3. **W-028 8 h soak**：必须在冻结的 GA 候选源码上运行满 28 800 s，并在
   GA 包上复跑 4 个图形场景。
4. **W-025 GA 升级路径**：真实 `1.0.0~rc1` 已完成；`1.0.0` 正式包尚未
   生成，无法测量 GA 升级/降级。
5. **W-030 GA 复现性**：需要 `dist/wrone_1.0.0_amd64.deb` 和 GA 签名密钥；
   当前都不存在。
6. **W-029 内网镜像**：真实内网镜像仍 `NOT_RUN`，不影响离线 bundle 的
   PASS，但发布说明必须继续披露。
7. **独立 SEC 复阅**：ADR-013 由 acting SEC 签署；GA 前建议由非作者复阅
   F-02/F-03/F-06/F-07 与 IPC/焦点安全。复阅结论落盘后本项才能关闭。

## 进入 GA 的前置顺序

1. 关闭或经 ADR 明确批准 W-009 的 GA 范围（当前不能静默降级为 PASS）。
2. 完成 B-009，提供非预览签名密钥。
3. 冻结源码，版本升到 `1.0.0`，更新 `Cargo.toml`、IBus component、
   `CHANGELOG.md`、`RELEASE-NOTES.md`、README、release-readiness 文档。
4. 用 `scripts/package-deb.sh --reproducible --force` 生成
   `dist/wrone_1.0.0_amd64.deb`。
5. 在 GA 源码上运行 8 h soak 和图形 VM 套件。
6. 运行 `WRONE_SIGNING_KEY=<GA key> bash scripts/release-check.sh --ga`。
7. W-032 证据全部落盘、非作者复核、创建 annotated tag `v1.0.0`。

## 声明

- 本文件不是 GA 通过声明。
- 未执行项只记为 `NOT_RUN`；不使用 `PASS` 代替。
- 在 W-032 卡片状态改为 DONE 前，不得对外宣称 v1.0.0 GA。
