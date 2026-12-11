# W-032 / 1.0.1 重切记录（2026-12-11）

> 状态：**重切候选，待签名与上传。**
> 本文只记录 1.0.1 与 1.0.0 的差异；GA 门禁本体仍以
> `framework/evidence/W-032/README.md` 与 `v1.0.0` 证据为准。

## 1. 为什么重切

`v1.0.0` 的 GA 制品 `wrone_1.0.0_amd64.deb`
（12,092,096 B，SHA-256 `474c295b…`）由冻结提交 `bdc5e04` 构建。
2026-12-11 复核发现该冻结快照的包内 `/usr/share/doc/wrone/README.md`
含有构建机的本地 home 绝对路径，并保留了“W-032 待通过”的过期表述；
包控制字段的 `Homepage` 指向已 404 的旧组织，`Maintainer` 为
`wrone@example.invalid`。该制品因此不作为公开 GA 资产上传。

`1.0.1` 从公开 `main`（`c1ef236` 之后）重切：

- 只改包元数据、README/RELEASE-NOTES/CHANGELOG 与版本字符串；
- 产品行为不变；唯一代码差异是 `main` 上已合并的
  `crates/wrone-llm/src/validate.rs` clippy 等价简化；
- 不再内嵌本地路径或 `example.invalid` 维护者地址。

## 2. 变更清单

| 文件 | 变更 |
|---|---|
| `Cargo.toml` | 工作区版本 `0.2.0-preview.2` → `1.0.1` |
| `scripts/package-deb.sh` | `Maintainer` 改为 GitHub noreply 地址；`Installed-Size` 改为按文件表观大小确定性计算 |
| `README.md` | GA 状态、1.0.1 下载/安装、GA 密钥校验、移除“未发布” |
| `RELEASE-NOTES.md` | 从 `v1.0.0` GA 说明重切为 1.0.1，保留已知限制 |
| `CHANGELOG.md` | 增加 1.0.1 与 1.0.0 条目 |
| `framework/evidence/W-032/` | 导入 `v1.0.0` GA 证据；本文件记录重切 |

`framework/STATUS.yaml` 按仓库约定由 ARCH 维护，本次未由代理直接编辑；
需要 ARCH 将 `releases.current` 更新为 `1.0.1`、把 W-032 标为 DONE，并加入
1.0.1 制品条目。建议值由发布负责人另行保存，不在本仓库。

## 3. 构建与复现

| 项目 | 值 |
|---|---|
| 源码提交 | 本文件所在提交（tag `v1.0.1`）；打包输入与 `82d1a0b` 相同 |
| 构建 epoch | `1796981312`（显式固定，不随提交时间变化） |
| 构建 1 SHA-256 | `384d75fb2f00a4aea79109f4c62beeb81510b3e2275fab2936f2d22005d2ab9c` |
| 构建 2 SHA-256 | 同上（独立 `--clean` target 目录，同一 epoch） |
| 制品大小 | `12,086,294` B |
| 二进制差异 | 文件清单与 1.0.0 完全一致；仅 `usr/bin/{wrone,wrone-ibus,wrone-settings,wrone-tray}`（版本字符串）、`copyright`、`README.md`、`wrone-ibus.component.xml{,.in}`（URL）不同；`wrone-daemon`、运行库、systemd unit 与模型清单逐字节相同。控制字段仅 `Version`、`Maintainer`、`Homepage`、`Installed-Size` 变化 |

第一次增量构建（复用旧 `target`）因 epoch 与随后提交不同而弃用。随后发现
`Installed-Size` 由 `du -sk` 计算，会随构建目录/文件系统分配变化，导致相同
输入产生不同 `.deb`；`scripts/package-deb.sh` 已改为按文件表观大小求和。
`framework/evidence/W-030/verify.sh` 也改为尊重 `WRONE_SOURCE_DATE_EPOCH`，
避免 GA 门禁用提交时间覆盖固定 epoch。最终哈希来自修复后的独立 `--clean`
构建，均使用 `WRONE_SOURCE_DATE_EPOCH=1796981312`。

复现命令：

```bash
WRONE_VERSION=1.0.1 WRONE_SOURCE_DATE_EPOCH=1796981312 \
  bash scripts/package-deb.sh --reproducible --clean \
  --target-dir <独立构建目录> --output <输出路径>
```

## 4. 发布检查

- [x] 两次干净构建 SHA-256 一致（`384d75fb…`）。
- [x] 包内无构建机真实 home 路径、`example.invalid` 维护者地址或
      `wrone-input` URL；README 模型导入示例保留通用的 `/home/user/...` 占位。
- [x] `dpkg-deb -f`：`Version=1.0.1`、`Maintainer` 为 GitHub noreply、
      `Homepage` 为当前仓库。
- [x] `usr/bin/wrone --version` 输出 `wrone 1.0.1`。
- [x] 与 1.0.0 解包对比：文件清单一致，仅版本字符串、README、copyright 与
      component URL 不同。
- [ ] GA 私钥签名，`verify-release.sh --require-reproducible` PASS（用户 TTY）。
- [ ] 用户创建 `v1.0.1` tag、Release 并由 TTY 上传。
