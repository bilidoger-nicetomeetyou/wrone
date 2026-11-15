# W-029 模型获取、离线 bundle 与首次安装闭环

- 状态：`DONE`（2026-11-12；真实 ModelScope 传输 2026-11-15 补证）
- 实现提交：`7842da1`（`feat(models): add controlled downloads and offline bundles`）
- 决策：`framework/docs/adr/ADR-014-model-provisioning-transport.md`
- 卡片门禁：`bash scripts/verify-card.sh W-029` → `PASS=1 FAIL=0 NOT_RUN=0`
- 最新日志：`framework/evidence/W-029/verify-20261115-*.log`
- 真实传输证据：`logs/real-modelscope-download.log`、`logs/real-modelscope-download.json`

## 1. 交付内容

### 1.1 `wrone models download <profile>`

- 受控 `curl` 子进程（ADR-014）：`-q` 必须是第一个参数以忽略 `~/.curlrc`；
  固定 argv，无 shell、无字符串拼接。
- 仅 HTTPS。唯一例外是回环 HTTP（`127.0.0.1` / `[::1]`），只用于默认测试
  fixture；非回环 HTTP 在启动 curl 前由 Rust 侧拒绝。
- URL 来源优先级：`--base-url` → manifest `download_base_url` → ModelScope
  `source_url` 派生的 `/resolve/master`；未知来源显式失败，不猜测 GitHub
  资产名。
- 断点续传：稳定暂存目录
  `$WRONE_MODELS_DIR/.downloads/<profile>/<path>` + curl `--continue-at -`。
- 校验：传输完成后核对 manifest `size` 与 `sha256`；不符时删除该 profile
  的暂存目录并失败。网络中断则保留暂存以便下次续跑。
- 原子发布：全部文件通过后写入 `download.json`（profile、许可证、源、
  时间、每文件 SHA-256），再把暂存目录 `rename` 到
  `$WRONE_MODELS_DIR/<profile>`；目标已存在时拒绝覆盖，绝不出现半成品目录。
- 符号链接/路径逃逸：manifest 路径校验拒绝绝对路径、`..`、反斜杠、空白与
  控制字符；暂存目录与每个父目录都做 canonicalize 范围校验。

### 1.2 `wrone models bundle create|verify|import`

bundle 是自包含目录：

```text
<bundle>/
  bundle.toml     # schema=wrone.model-bundle.v1、profile、许可证、时间
  LICENSE.txt     # 许可证标识/来源；可用 --license-file 提供全文
  SHA256SUMS      # bundle.toml、LICENSE.txt、files/** 的排序校验和
  files/<path>
```

- `create`：先校验源目录，逐个复制并再次校验 SHA-256；在 sibling 临时目录
  组装，完整 `verify` 通过后才 `rename` 到目标；目标已存在则拒绝。
- `verify`：校验 schema、profile 合法性、许可证非空、路径安全、普通文件
  （拒绝符号链接）、尺寸、SHA-256，以及 `SHA256SUMS` 与实际内容完全一致。
- `import`：先完整 verify，再按 `models import` 语义创建指向
  `<bundle>/files` 的符号链接；不复制数 GB 权重。
- 边界：bundle 的 SHA-256 只证明内容完整性，不证明来源真实性；bundle 没有
  发布签名。README 明确要求从可信渠道获取第三方模型，并提示导入后保留
  bundle 目录。

### 1.3 `doctor` 与安装文档

- `doctor` 检查 `curl`；缺失时提示离线 bundle/import 路径。
- ASR/TTS/LLM 缺失时输出 `wrone models list` +
  `wrone models download <profile>` / bundle/import 的下一步命令。
- `models list` 的缺失状态同步提示 download/import/bundle。
- README 覆盖四条路径：ModelScope 下载、HTTPS 内网镜像、离线 bundle、
  手动 import；`.deb` 增加 `curl` 依赖，`install-user.sh` 在缺少 curl 时
  警告而不阻止离线安装。

## 2. 验收断言映射

| # | 断言 | 证据 |
|---|---|---|
| 1 | 新鲜 `HOME` 下载 fixture 成功；SHA-256/尺寸正确；中断后续传；只有一个完整目录 | `models_download_verifies_and_installs_a_complete_directory`、`models_download_resumes_a_partial_file_with_an_http_range`（Range `bytes=3-`） |
| 2 | 错误哈希/尺寸失败并清理临时文件；路径穿越/符号链接被拒绝 | `models_download_rejects_a_bad_hash_and_cleans_staging`、`models::tests::rejects_unsafe_paths_and_bad_hashes`、`bundle_rejects_symlinked_files`、`models_download_rejects_a_plaintext_remote_base_before_running_curl` |
| 3 | bundle create → verify → import 断网成功；篡改后失败 | `models_bundle_create_verify_and_import_roundtrip`、`models_bundle_verify_rejects_tampering_and_symlinks`、`bundle::tests::bundle_roundtrip_and_tamper_detection` |
| 4 | 许可证展示并写入 manifest/报告；F-05 满足 | `download.json`、`bundle.toml`、`LICENSE.txt` 断言；下载/verify 输出 `license:` |
| 5 | 缺失模型时 `doctor`/daemon 明确报错并给出命令；无云端/mock 回落 | `doctor_reports_model_guidance_and_the_download_helper`；daemon 缺失模型错误沿用 W-008/W-035 的显式失败 |
| 6 | 默认测试用本地 HTTP fixture，不访问外网 | 所有下载测试绑定 `127.0.0.1:0`；门禁导出 `CARGO_NET_OFFLINE=true` |

## 3. 门禁命令与结果

```bash
RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-cli --test config_models models_
# 14 passed

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-cli --test config_models doctor_
# 1 passed

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true cargo test -p wrone-foundation bundle
# 3 passed

bash framework/evidence/W-029/verify.sh --offline
# PASS: W-029 model provisioning (offline fixture)
```

最新卡片门禁日志（`verify-20261112-135424.log`）包含上述全部步骤，结果
`PASS=1 FAIL=0 NOT_RUN=0`。门禁还静态检查：

- ADR-014 存在；
- `models_cmd.rs` 含 `-q`、`--proto`、`--proto-redir`、`--continue-at`、
  `--output`、`--globoff`、`--fail`、`Command::new(curl)`；
- 不含 `sh -c`；
- README 三条安装路径、`package-deb.sh`/`install-user.sh`/`doctor` 的 curl
  依赖；
- CLI `models download` 与 `models bundle create|verify|import` 已接线。

另在加入 `curl` 依赖后重跑 `framework/evidence/W-018/verify.sh`：真实 `.deb`
构建、`Depends` 含 `curl`、隔离安装/重装/卸载/doctor/selftest 全部 PASS，
日志见 `package-dependency.log`。

## 4. 真实 ModelScope 传输（2026-11-15）

`logs/real-modelscope-download.log` 记录了一次真实源传输：

```text
downloading asr-streaming-zipformer-bilingual-zh-en
  source:  https://modelscope.cn/models/pkufool/sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20/resolve/master
  license: Apache-2.0
PASS asr-streaming-zipformer-bilingual-zh-en (4 files, 189.1 MiB)
```

- 4 个文件全部 HTTP 200，落盘尺寸与 `framework/models.toml` 一致：
  encoder 181 895 032 B、decoder 13 091 040 B、joiner 3 228 404 B、
  tokens 56 317 B。
- 每个文件的 SHA-256 与 manifest、`download.json` 一致；
  `download.json` 的 schema 为 `wrone.model-download.v1`，许可证为
  Apache-2.0。
- 观察：ModelScope 返回 chunked body，HEAD 无 `Content-Length`；校验依赖
  manifest 尺寸与下载后 SHA-256，不依赖响应头。
- 该次传输通过 `WRONE_MODELS_DIR=<tmp>` 写入临时目录，未进入 Git，也未
  替换现有模型资产。`verify.sh --offline` 只复核记录与哈希，不访问网络。

## 5. 残余与 NOT_RUN

- **内网镜像：`NOT_RUN`。** `--base-url` 路径由 loopback fixture 覆盖；没有
  真实企业镜像可用。
- bundle 无发布签名；完整性校验不能防恶意重写。GA 发布签名只覆盖 Wrone
  制品（W-030），不覆盖第三方模型。
- 改动触及 `scripts/package-deb.sh` 与 Rust 源码，W-030 的两次干净构建
  证据仍对应 `12ebbdf`；v1.0.0 GA 构建必须重新执行 W-030 可复现性门禁。
- 真实传输只覆盖一个 ASR profile（189.1 MiB），不是 9 GB 全量模型；其他
  profile 的源可用性仍由各自 manifest 记录，不在本卡重复下载。
