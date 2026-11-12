# preview.2 制品误覆盖与重切（2026-11-11）

## 结论

- 可分发的 `dist/wrone_0.2.0-preview.2_amd64.deb` 在 2026-11-11 14:44
  被 W-036 的 `verify-card.sh` 触发的 `scripts/package-deb.sh` 覆盖。
  覆盖文件来自合并测试 tip `da214f2`，不是发布提交。
- 原始字节已不可恢复：宿主、`/tmp`、回收站、`dist/vm-results` 与旧 VM
  镜像均无副本。2026-11-11 14:57 从发布提交
  `02d46ac738262fbd9ce2b63d5a7a22621af08193` 在干净 worktree 重切。
- 新制品：12 160 914 bytes，SHA-256
  `cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350`。
- 文件清单与控制字段与原构建一致；仅归档大小差 56 bytes。构建未固定
  `SOURCE_DATE_EPOCH`，因此不能承诺字节级可复现。
- 防护：`package-deb.sh` 默认拒绝覆盖已有制品；W-036/W-018 改用独立的
  本地版本号，不再触碰发布路径。

## 时间线

| 时间 | 事件 |
|---|---|
| 2026-11-05 15:58 | 发布提交 `02d46ac7`（`release: prepare 0.2.0-preview.2 [W-021]`） |
| 2026-11-05 15:59:53 | 原始制品构建：12 160 858 bytes，`f9b6ccc3…62d9b`；写入 `dist/SHA256SUMS`、release manifest 与 `framework/evidence/W-021/` |
| 2026-11-09 | W-036 首次执行 `verify-card` 时也运行了无保护的 `package-deb.sh`；当时从验证 VM 恢复了原始字节并复核 `f9b6ccc3…`（见 `framework/evidence/W-036/logs/artifact-hashes.log`） |
| 2026-11-11 14:42 | 再次执行 `bash scripts/verify-card.sh W-036`；卡片的验证命令仍包含无参数的 `bash scripts/package-deb.sh` |
| 2026-11-11 14:44 | `package-deb.sh` 在规范仓库 HEAD `da214f2` 上重建，版本仍是 `0.2.0-preview.2`，覆盖了发布路径：11 832 732 bytes，`2c35d974a433b952aae970e04594fa379955c95be0b744b640255b4fdb63fc0d` |
| 2026-11-11 14:45 | 检测到 `sha256sum` 与 `dist/SHA256SUMS` 不一致；manifest、W-021 证据均指向 `f9b6ccc3…` |
| 2026-11-11 14:46–14:52 | 按原始大小 12 160 858 bytes 搜索 `/home/user`、`/tmp`、根文件系统与回收站，并检查 `dist/vm-results`；旧 VM 镜像已不存在，未找到副本 |
| 2026-11-11 14:52 | `scripts/package-deb.sh` 增加覆盖保护与 `WRONE_VERSION`；验证默认调用被拒绝 |
| 2026-11-11 14:57:58 | 在 `/home/user/AndroidStudioProjects/wrone-release-preview2`（detached `02d46ac7`）重切成功 |
| 2026-11-11 14:58 | 文件清单/control 与原构建比对通过；更新 `dist/SHA256SUMS`、release manifest、`RELEASE-NOTES.md`、`05-release-readiness.md` 与本记录 |

## 三个制品对照

| 项目 | 原始（2026-11-05） | 误覆盖（2026-11-11 14:44） | 重切（2026-11-11 14:57） |
|---|---|---|---|
| 源码提交 | `02d46ac7` | `da214f2` | `02d46ac7` |
| 版本 | `0.2.0-preview.2` | `0.2.0-preview.2` | `0.2.0-preview.2` |
| 大小 | 12 160 858 | 11 832 732 | 12 160 914 |
| SHA-256 | `f9b6ccc3…62d9b` | `2c35d974…63fc0d` | `cfeea47c…f0350` |
| 文件清单 | 基线 | 不同（无 portal 热键链、含 W-034 修复） | 与基线一致 |
| `Installed-Size` | 52 140 | 51 960 | 52 140 |
| 模型/音频资产 | 无 | 无 | 无 |
| `.desktop` 条目 | 无 | 无 | 无 |

原始哈希的完整值：
`f9b6ccc38c968b5626582694086d29c8d9ddf23cc3b2fbadb057c4ef42162d9b`。
误覆盖哈希的完整值：
`2c35d974a433b952aae970e04594fa379955c95be0b744b640255b4fdb63fc0d`。

`framework/evidence/W-021/` 中的 `SHA256SUMS-0.2.0-preview.2.txt`、
`release-manifest-0.2.0-preview.2.txt` 与 2026-11-05 的 verify 日志是**历史
证据**，保留原始哈希，不随重切改写；当前可分发制品的哈希以
`dist/SHA256SUMS` 与 `dist/wrone-0.2.0-preview.2-release-manifest.txt` 为准。

## 内容等价性验证

重切后在规范仓库执行：

```bash
NEW=/home/user/AndroidStudioProjects/wrone-release-preview2/dist/wrone_0.2.0-preview.2_amd64.deb
dpkg-deb -I "$NEW" > /tmp/opencode/recut-info.txt
diff -u framework/evidence/W-021/deb-info-0.2.0-preview.2.txt /tmp/opencode/recut-info.txt
dpkg-deb --fsys-tarfile "$NEW" | tar -tf - > /tmp/opencode/recut-files.txt
diff -u framework/evidence/W-021/deb-files-0.2.0-preview.2.txt /tmp/opencode/recut-files.txt
```

结果：

- 文件清单 `diff` 为空。
- `dpkg-deb -I` 只有两行不同：`size 12160858` → `12160914`，
  `control archive=648` → `650`；`Package`、`Version`、`Architecture`、
  `Depends`、`Installed-Size` 均相同。
- `dpkg-deb --fsys-tarfile … | tar -tf - | grep -Ei '\.(onnx|gguf|safetensors|pt|wav)$'`
  无输出。
- `dpkg-deb -f` 为 `Package: wrone`、`Version: 0.2.0-preview.2`、
  `Architecture: amd64`。

因此差异可归因于归档元数据/压缩与未固定的构建时间，而不是源码或文件
清单变化。

## 根因

1. **无覆盖保护**：`scripts/package-deb.sh` 直接写
   `dist/wrone_<version>_amd64.deb`。发布版本号与仓库当前版本号相同
   （均为 `0.2.0-preview.2`），任何一次卡片验证都会命中发布路径。
2. **卡片把发布构建当常规验证**：W-036 的验证命令包含无参数
   `bash scripts/package-deb.sh`，且该卡片会被重复执行。
3. **验证脚本的假 PASS 掩盖了症状**：
   `dpkg-deb --contents dist/wrone_*_amd64.deb` 在存在多个 `.deb` 时
   直接报 `--contents takes exactly one argument`，但命令以
   `&& exit 1 || true` 结尾，错误被吞掉并记为 PASS。
4. **不可复现构建**：未设置 `SOURCE_DATE_EPOCH`、未归一化 staging
   mtime，`dpkg-deb` 归档包含构建时间，原始字节无法重建。

## 防复发措施

- `scripts/package-deb.sh`：
  - 目标 `dist/wrone_<version>_amd64.deb` 已存在时默认失败；
  - `--force` 仅用于显式的发布重建；
  - `WRONE_VERSION` 供卡片本地构建使用，生成独立文件名与包内版本。
- W-036 卡片：
  - 改为 `WRONE_VERSION=0.2.0-preview.2-w036-local bash scripts/package-deb.sh --force`；
  - `dpkg-deb --contents` 改为精确的本地制品路径；
  - 多行 `grep` 合并为单行，避免 `verify-card.sh` 逐行执行时拆断；
  - 移除已不存在的 `multipass` 步骤，VM 安装证据指向
    `framework/evidence/W-036/logs/vm-install.log`。
- W-018 `verify.sh`：使用 `WRONE_VERSION="${VERSION}-w018-local"` 与
  `--force`，不再覆盖发布制品。
- 文档披露：`RELEASE-NOTES.md`、`framework/docs/PROJECT-000/05-release-readiness.md`
  与 `dist/wrone-0.2.0-preview.2-release-manifest.txt` 均记录重切与新哈希。

覆盖保护的实际输出：

```text
package-deb: refusing to overwrite /home/user/AndroidStudioProjects/wrone-project/wrone/dist/wrone_0.2.0-preview.2_amd64.deb; pass --force for an intentional release rebuild, or set WRONE_VERSION for a card-local build
```

## 当前校验

```bash
(cd dist && sha256sum -c SHA256SUMS)
# wrone_0.2.0-preview.2_amd64.deb: OK

stat -c '%s' dist/wrone_0.2.0-preview.2_amd64.deb
# 12160914

sha256sum dist/wrone_0.2.0-preview.2_amd64.deb
# cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350
```

## 后续

- GA 前由 W-021/W-026 增加确定性打包：固定 `SOURCE_DATE_EPOCH`、统一
  staging mtime，并用两次独立构建比较哈希。
- 发布门禁不得在版本号未提升时对已发布路径做隐式重建；任何重建必须
  显式 `--force` 并更新 `SHA256SUMS`/manifest。
- 下游若已记录 `f9b6ccc3…62d9b`，必须切换到 `cfeea47c…f0350`；两者文件
  清单一致，但字节不同。
