# W-021 发布候选打包与验收

- 日期：2026-11-05
- 分支：`feat/w-021-release`
- 源码提交：`cb023f044f25e4cd7ac86aec477d63e10d681f86`
- 结论：**自动化门禁 PASS；发布通道 preview / release candidate，不是 GA**
- 卡片门禁：`PASS=1 FAIL=0 NOT_RUN=0`（74 210 ms）
- 最新日志：`framework/evidence/W-021/verify-20261105-115502.log`
- 全量门禁：`framework/evidence/_gates/verify-all-20261105-115502.log`
  （release gate）、`framework/evidence/_gates/verify-all-20261105-115607.log`
  （W-019 性能门禁内的复跑）
- 复现：`bash scripts/release-check.sh`

产物：

| 项 | 值 |
|---|---|
| 包 | `dist/wrone_0.1.0_amd64.deb` |
| 大小 | `11 862 368` bytes（约 11.3 MiB） |
| SHA-256 | `6218edc32a7559826185d73734ccfb6b6646a3aeec55c3dee3fd22a19f696b97` |
| 引擎 | 真实 `sherpa,llama`（非 `+mock`） |
| 模型 | 无；安装后由用户导入 |
| Manifest | `release-manifest-0.1.0.txt` |

## 验收断言对照

| # | 断言 | 命令 / 证据 | 结果 |
|---|---|---|---|
| 1 | 发布源码路径无未提交改动；版本与发布文档一致 | `git status --porcelain` 过滤 `framework/evidence/`、`dist/`；`Cargo.toml` / `CHANGELOG.md` / `RELEASE-NOTES.md` | PASS：源码提交 `cb023f0`，版本 `0.1.0` |
| 2 | 全量门禁通过且 `NOT_RUN=0` | `bash scripts/verify-all.sh` | PASS：`PASS=14 FAIL=0 NOT_RUN=0` |
| 3 | 真实 `.deb`、隔离安装、幂等重装、`doctor`、卸载 | `framework/evidence/W-018/verify.sh` | PASS：包内容/依赖/真实引擎/隔离 HOME/重装保留配置/卸载保留状态 |
| 4 | 默认档 7/7 性能预算通过 | `framework/evidence/W-019/verify.sh` + `bench-real.json` | PASS：`overall.status=pass`、`not_run=0`、`failed=0`、`measured=7` |
| 5 | 隐私与安全审计 20/20 | `framework/evidence/W-020/verify.sh` | PASS：`PASS=20 FAIL=0 NOT_RUN=0` |
| 6 | 包内真实引擎、无模型/音频；RUNPATH 仅相对路径；校验和/manifest 可验证 | `dpkg-deb`、`readelf`、`sha256sum -c`、release manifest | PASS：`libsherpa-onnx-c-api` + `$ORIGIN/../lib/wrone`（无绝对路径）；无 `.onnx/.gguf/.wav`；SHA-256 匹配 |
| 7 | 发布说明标注 preview/非 GA 并列出 GA 阻塞项 | `grep` 检查 `RELEASE-NOTES.md` | PASS：W-003/W-005/W-009/W-013/W-016/W-017/W-020 均已列出 |
| 8 | 人工桌面项以 `GA_BLOCKER` 记录，不混入自动门禁 | 本日志末尾 `GA_BLOCKER` 段 | PASS：未把人工项写成自动 PASS |

## 本次性能（2026-11-05 重跑）

来源：`framework/evidence/W-019/bench-real.json`，默认档、`--require-all`。

| 指标 | 实测 | 预算 | 结果 |
|---|---|---|---|
| ASR RTF | 0.047 | ≤ 0.5 | PASS |
| 二次识别 | 384 ms | ≤ 800 ms | PASS |
| LLM p95 | 151 ms | ≤ 900 ms | PASS |
| Kokoro 首包 | 572 ms | ≤ 800 ms | PASS |
| 停止朗读 | 0.73 ms | ≤ 200 ms | PASS |
| 峰值 RSS | 647 MB | < 3 072 MB | PASS |
| 峰值显存 | 993 MB | < 2 048 MB | PASS |

## 产物校验

```bash
cat framework/evidence/W-021/SHA256SUMS-0.1.0.txt
cat framework/evidence/W-021/release-manifest-0.1.0.txt
(cd dist && sha256sum -c SHA256SUMS)
```

`deb-info-0.1.0.txt` 记录包元数据；`deb-files-0.1.0.txt` 记录包内文件清单。

## GA 阻塞项（不在 W-021 自动门禁内）

| ID | 内容 | 当前状态 |
|---|---|---|
| W-003 | 物理 portal 热键未在真实桌面按键上回放 | `NOT_RUN` |
| W-005 | 真实 GNOME 应用内 IBus 提交未手工确认 | `NOT_RUN` |
| W-009 | 真人中英混合 CER 语料缺失 | `BLOCKED` |
| W-013 | HQ TTS 首包 8.4–10.4 s，超过 2 s 预算 | `FAIL`（`high` 非默认档） |
| W-016 | GTK4/Adw 设置窗口未构建 | `NOT_RUN` |
| W-017 | 托盘顶栏截图受 GNOME 限制 | `NOT_RUN` |
| W-020 | 依赖 CVE 全量扫描、渗透测试 | `NOT_RUN`（非审计范围） |

完整发布检查表见
`framework/docs/PROJECT-000/05-release-readiness.md`，用户安装/回滚说明见
`RELEASE-NOTES.md`。

## 说明

- 自动化门禁通过只证明“自动可验证部分”成立；不证明物理桌面体验。
- 本产物是 `0.1.0` preview/RC。是否打 tag、发布到何处、何时宣布 GA，需要
  ARCH 根据上表阻塞项另行签核。
