# 安全与隐私基线（PROJECT-000）

> 审计卡：W-020；审计日期：2026-11-05。
> 供应链与渗透检查：W-026；审计日期：2026-11-10。
> 证据：`framework/evidence/W-020/`、`framework/evidence/W-026/`。
> 本文件描述**当前实现**的信任边界、控制与残余风险；未执行的检查必须显式标注
> `NOT_RUN`，不得写成 `PASS`。

## 1. 范围与非范围

**范围（W-020）**

- F-02：全离线，无云端/系统 ASR/TTS 静默回落。
- F-03：日志不含音频、转写全文、prompt、API key；IPC 目录/文件权限。
- F-06：LLM 无工具/文件/网络副作用；输出校验失败回退原文。
- F-07：`llama-server` 仅回环、随机端口、API key；子进程参数数组化，无 shell。

**范围（W-026）**

- 依赖 CVE、许可证 allowlist、CycloneDX SBOM 与固定 RustSec 快照。
- 渗透检查清单：F-07、IPC 权限、模型导入路径穿越/符号链接、日志注入、
  超大输入 DoS、恶意 WAV/模型文件。
- 发布门禁与 CI 集成；例外必须落盘。

**非范围**

- 外部渗透测试公司/红队、物理侧信道、制品签名（W-030）。
- 恶意同 UID 进程的完整沙箱隔离；本机安全模型仍以“同一登录用户可信”为边界。
- 模型训练供应链；模型权重不是本仓库的构建产物。

## 2. 资产与数据流

| 资产 | 产生位置 | 默认落盘 | 敏感度 | 主要控制 |
|---|---|---|---|---|
| 麦克风音频 | `pw-record` 子进程 | 否 | 最高 | 仅内存；当前会话结束释放；`max_recording_seconds` |
| 流式/二次转写 | sherpa-onnx | 否 | 高 | 不写日志；历史仅内存且有上限 |
| LLM prompt / 输出 | `wrone-llm` | 否 | 高 | 不写日志；输出校验；失败回退原文 |
| TTS 合成音频 | Kokoro / Qwen3-TTS | 是（缓存可关） | 中 | 缓存目录 0700、文件 0600；`tts.cache_enabled=false` 可禁用 |
| 配置（含 `llm.api_key`） | `wrone config` | 是 | 高 | 文件 0600；CLI 输出 `<redacted>` |
| `llama-server` API key | 启动时生成或配置 | 否 | 高 | 每次启动可随机生成；仅回环；Debug 红化 |
| 模型文件 | 用户导入 / ModelScope | 是（Git 外） | 中 | SHA-256 清单；缺失/不匹配显式失败 |

数据流：

```text
pw-record ──音频──> wrone-core/audio worker ──> sherpa ASR
                                             └─> 二次 ASR（可选）
                                                    │
                                             转写文本（内存）
                                                    │
                                     确定性语音命令解析（先于 LLM）
                                                    │
                                          wrone-llm/llama-server
                                             （127.0.0.1 随机端口）
                                                    │
                                       输出校验；失败回退原文
                                                    │
                                     IBus commit_text（唯一提交路径）
```

## 3. 信任边界

1. **OS 用户边界**：同一 UID 的进程被视为同一信任域。其他用户必须被文件权限
   和 socket 权限挡住。
2. **IBus 边界**：输入法进程通过 IBus 提交文本；不读取剪贴板作为提交路径
   （F-01）。朗读选择使用 IBus surrounding-text，不用于文本注入。
3. **IPC 边界**：`wrone daemon` 的 Unix socket 是本地进程接口；协议版本固定，
   目录 0700、socket 0600。单行报文上限 `MAX_IPC_LINE_BYTES` = 1 MiB，
   读取器在分配整行前拒绝超限输入；该上限同时适用于 daemon 与 IBus 客户端。
4. **本地模型服务边界**：`llama-server`、`llama-tts` 是子进程；只允许回环，
   参数由 `Command` 数组传入，模型文件来自本地。
5. **模型文件边界**：模型是用户显式导入的本地资产；清单记录 SHA-256 与许可证，
   但不提供密码学签名。
6. **LLM 输出边界**：模型输出视为不可信输入；不得执行、不得作为文件路径或网络
   目标，必须通过校验才能替换转写。

## 4. STRIDE 威胁模型

| 威胁 | 场景 | 现有缓解 | 残余风险 |
|---|---|---|---|
| Spoofing | 本机其他用户伪造 IPC 客户端 | socket 0600；runtime 目录 0700；协议版本校验 | 同 UID 进程可连接；见 R-01 |
| Tampering | 模型/配置被替换 | 配置 0600；模型 SHA-256 清单；不匹配显式失败 | 清单无签名；见 R-05 |
| Repudiation | 无法追溯谁触发听写 | 默认不记录内容；只记录状态/错误码 | 无本地审计日志；隐私优先的取舍 |
| Information disclosure | 日志/缓存/进程参数泄露文本或 key | 日志脱敏；缓存 0700/0600；Debug 红化；配置 0600 | key 在子进程 argv；见 R-02、R-03 |
| Denial of service | 超长录音、无限历史、恶意 IPC 调用 | `max_recording_seconds`；历史上限；第二次识别音频上限 300s；IPC 单行 1 MiB 上限 | 同 UID 可反复 start/cancel；见 R-01 |
| Elevation of privilege | 子进程参数拼接 shell、路径穿越 | 无 `sh -c`；`Command` 数组；`extra_args` 拒绝保留参数/`..`/控制字符；模型 profile id 只允许字母数字、`-`、`_`、`.` 且不得以 `.` 开头 | 模型运行时本身解析不可信文件；见 R-05 |
| Information disclosure | LLM 输出被写入日志或终端 | 只记录字符数/耗时/错误码；prompt 不落日志 | 第三方依赖 trace 级别未逐一审计 |
| Tampering | LLM 改写改变原意或注入指令 | 无工具/文件/网络；`sanitize_output` 校验；失败回退原文 | 校验是启发式；见 R-06 |
| Network exposure | `llama-server` 绑定 `0.0.0.0` | 配置校验 + 启动参数固定 `--host 127.0.0.1`；`--no-webui`；端口 0 | 同机回环可访问；需要 API key |
| Supply chain | 依赖或模型许可证 | `Cargo.lock`；固定 RustSec 快照 + `cargo audit`；许可证 allowlist；CycloneDX SBOM；模型清单记录许可证；默认 TTS 为 Apache-2.0 Kokoro | 3 条 unmaintained 警告；见 R-09、R-10 |

## 5. 冻结面映射

| 条款 | 实现 | 验证 |
|---|---|---|
| F-02 | 无云端 ASR/TTS 客户端；模型缺失返回 `ModelMissing`；默认构建要求显式 `--mock` 或真实模型 | 静态扫描无云端点；`security_rejects_non_loopback_*` |
| F-03 | `privacy.log_transcripts=false`；`redact_text` / `summarize_text`；runtime 0700、socket 0600、pid 0600、config 0600；TTS 缓存 0700/0600 | `audit-security.sh` 运行时 `stat`；`security_log_redaction_does_not_leak_content`；`security_cache_files_are_private` |
| F-06 | LLM 无工具/文件/网络副作用；输出经 `sanitize_output`；拒绝时 `RewriteResult::passthrough` | `validate` 9 项测试；`rejected_output_falls_back_to_raw_text` |
| F-07 | 仅回环；默认 `--port 0` 由内核分配；未配置 key 时启动生成 128-bit key；`Command` 数组；`extra_args` 拒绝覆盖安全参数 | `security_rejects_non_loopback_host`、`security_rejects_non_loopback_urls`、`build_args_pins_loopback_and_security_flags`、静态扫描 |

## 6. 隐私默认值

```toml
[privacy]
log_transcripts = false
retain_history = true
history_limit = 100

[tts]
cache_enabled = true
```

- 历史仅内存，退出即失；`retain_history=false` 或 `history_limit=0` 可关闭。
- 音频只在内存中保留当前会话，提交/取消后释放；第二次识别音频上限 300s。
- 日志只记录长度、字数、时长、状态和错误码，不记录内容。
- `privacy.log_transcripts` 当前没有对应的内容日志路径；即使设为 `true` 也不会
  记录音频、转写全文或 prompt。
- TTS 缓存可用 `[tts] cache_enabled = false` 关闭；缓存内容是合成音频，不是原始
  麦克风音频。

## 7. 运行时权限（W-020 实测）

隔离 `XDG_*`/`HOME` 后运行 `wrone daemon --mock --no-hotkeys --foreground`
（`--no-hotkeys` 仅为兼容旧脚本的 no-op，已无热键/portal 行为）：

```text
$XDG_RUNTIME_DIR/wrone/                0700
$XDG_RUNTIME_DIR/wrone/daemon.sock     0600
$XDG_RUNTIME_DIR/wrone/daemon.pid      0600
$XDG_CONFIG_HOME/wrone/config.toml     0600
$XDG_CACHE_HOME/wrone/tts/             0700
$XDG_CACHE_HOME/wrone/tts/*.wav        0600
```

证据：`framework/evidence/W-020/audit-latest/`；复现命令：

```bash
bash scripts/audit-security.sh
```

## 8. 日志与脱敏

- `WRONE_LOG` 优先于 `RUST_LOG`；未设置时默认 `wrone=info,warn`（`--debug` 为
  `wrone=debug,warn`，第三方依赖仍为 `warn`）。
- `WRONE_LOG=debug` 会开启全局 debug；W-020 用该级别跑完整 mock 听写并 grep
  转写文本/密钥，结果为零命中。
- `LlamaServerConfig` / `LlamaServer` 的 `Debug` 把 `api_key` 渲染为 `<redacted>`。
- `llama-tts` stderr 尾部通过 `redacted_tail(&stderr, text)` 去掉请求文本。
- `wrone config get|list` 对 `llm.api_key` 输出 `<redacted>`。
- 注意：`WRONE_LOG=trace` 属于诊断用途，可能包含第三方库内部细节；生产排障建议
  使用 `debug` 或更窄的 `wrone=debug` 过滤器。

## 9. LLM 输出校验与回退

1. 语音命令在进入 LLM 前由 core 确定性解析（F-06）。
2. `sanitize_output(input, output, language)` 拒绝：空输出、代码围栏、元话术、
   语言翻转、插入/篡改原词、未请求的翻译/回答、异常膨胀。
3. 校验失败或 LLM 超时/错误时，`rewrite_or_passthrough` 返回原文，并记录原因码；
   `used_llm=false` 会随 `FinalText` 事件传给调用方。
4. `llm.extra_args` 不得覆盖 `--host`、`--port`、`--api-key`、`--webui` 等安全
   参数，也不得包含 `..` 或控制字符。

## 10. 审计步骤（可复现）

```bash
# 静态扫描 + 权限 + 脱敏日志 + 安全测试
bash scripts/audit-security.sh

# 单独跑安全契约测试（LLM 的 sidecar 测试需要 llama feature）
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-foundation -p wrone-core -p wrone-tts security
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-llm --features llama security
```

`audit-security.sh` 的产物：

- `static-scan.txt`：生产 Rust 扫描结果。
- `security-tests.log`、`llm-validation-tests.log`、`llm-fallback-tests.log`。
- `daemon.log`：`WRONE_LOG=debug` 的完整听写日志（无内容）。
- `ipc-client.log`：只记录事件类型，不记录事件文本。
- `tracked-models.txt`、`network-clients.txt`。

## 11. 残余风险

| ID | 残余风险 | 影响 | 当前缓解 | 后续 |
|---|---|---|---|---|
| R-01 | 同 UID 进程可连接 IPC socket，发起听写/朗读或读取配置 | 同用户恶意进程可干扰输入法；配置 owner 本来可读 | socket 0600、目录 0700；协议版本；不信任同 UID 之外的进程 | 可增加 `SO_PEERCRED` 校验与显式客户端白名单（另开卡） |
| R-02 | API key 作为 `llama-server` 命令行参数，同 UID 可从 `/proc/<pid>/cmdline` 读取 | 本机同用户可调用回环 sidecar | 未配置时每次启动随机生成；仅回环；`--no-webui`；配置 0600 | 评估 `--api-key-file` 或受保护环境变量；需要 llama.cpp 支持 |
| R-03 | TTS 缓存保存合成音频；文件名是文本哈希，但音频可播放 | 同 UID 可还原被朗读内容 | 缓存目录 0700、文件 0600；`tts.cache_enabled=false` 可关闭 | 可增加缓存过期/清理策略 |
| R-04 | 历史与最近转写保存在内存 | 崩溃转储、swap 或同 UID 调试器可能读取 | 仅内存、默认上限 100；可关闭 | 评估 `mlock`/崩溃转储策略；非默认 |
| R-05 | 模型完整性依赖仓库内 SHA-256 清单，无签名 | 清单或下载源被篡改时可接受恶意模型 | 模型不入 Git；缺失/不匹配显式失败；用户显式导入 | 评估签名清单与导入时二次确认 |
| R-06 | LLM 输出校验是启发式，可能放过细微语义变化 | 转写被轻微改写 | 无工具/文件/网络；多类校验；失败回退原文；IBus preedit 可见 | 持续补充对抗样例与回归测试 |
| R-07 | 同 UID 可读 `config.toml`（owner 0600） | 可拿到用户配置的 API key | OS 用户边界；不把密钥发给非本用户进程 | 若需要多用户隔离，使用独立系统用户/沙箱 |
| R-08 | 第三方依赖在 `trace` 级别的内部日志未逐项审计 | 诊断模式下可能输出内部细节 | 默认/`--debug` 只开 `wrone`；W-020 审计 `WRONE_LOG=debug` | 生产禁用 `trace`；后续可加过滤器白名单 |
| R-09 | 第三方依赖 CVE 依赖固定快照，快照之外的零日无法发现 | 新披露漏洞可能滞后 | 固定 RustSec 快照 SHA-256；发布门禁 `--require`；CI 每次运行 | 定期更新快照并重跑 `scripts/verify-supply-chain.sh`；W-026 已关闭自动扫描缺口 |
| R-10 | 已发布的 `preview.2` 制品早于 W-026，未包含 native 许可证文本 | 该预览制品不能作为 GA 制品；许可证再分发信息不完整 | 保留预览字节不变；GA 必须重新构建并通过门禁；W-026 本地包已包含两份文本 | `release-check.sh` 在 v1.0.0 构建上强制该检查 |

## 12. W-026 供应链与渗透检查（2026-11-10）

### 12.1 工具与固定输入

- 选用 `cargo-audit 0.22.2`（未引入运行时依赖）。
- RustSec advisory DB 以 tarball 固定在
  `framework/evidence/W-026/advisory-db-rustsec-2026-11-10.tar.gz`，
  1410 个 `RUSTSEC-*.md`，SHA-256
  `7075116dc3d5ffe7d91c1cb3e999d9680c6a613253cf9c3d0c11f143df8f6a2b`。
- `cargo audit --db <snapshot> --no-fetch` 离线运行；数据库缺失或校验和不符时
  门禁输出 `NOT_RUN`，`--require` 下以退出码 2 阻止发布。
- Fixture 自检向快照副本注入 `RUSTSEC-2026-9999`（serde），门禁必须报告
  1 个漏洞并失败；真实快照不被修改。

### 12.2 结果

| 检查 | 结果 | 证据 |
|---|---|---|
| CVE | 0 个漏洞；3 条 unmaintained 警告（`zbus_names`、`zvariant`、`zvariant_derive`） | `audit-latest/cve-report.json` |
| 许可证 | 151 个包，0 个拒绝 | `audit-latest/licenses.txt` |
| SBOM | 154 个组件（151 Rust + 3 native） | `audit-latest/sbom.cdx.json` |
| Fixture advisory | 检测到 1 个漏洞，门禁失败 | `logs/supply-chain-gate.log` |
| 缺失数据库 | `NOT_RUN`，`--require` 退出 2 | `logs/missing-db.log` |
| F-07 真实 sidecar | 127.0.0.1 随机端口；无 key 401、有 key 200；退出后端口关闭 | `logs/f07-loopback.log` |
| IPC 权限/超长行 | 目录 0700、socket 0600；1 MiB+ 行后 daemon 仍可用 | `logs/pentest-vm.log` |
| 模型路径/篡改 | `../escape` 被拒绝；哈希不符不创建链接；合法导入指向已验证源 | `logs/pentest-vm.log` |
| 日志注入 | IPC client 字符串与 mock 转写均未进入用户 journal | `logs/pentest-vm.log` |
| 恶意 WAV | 截断 RIFF 载荷被拒绝 | `logs/host-security-tests.log` |

### 12.3 许可证例外

- 允许 permissive 许可证：MIT、Apache-2.0、BSD、ISC、0BSD、BSL-1.0、
  CC0-1.0、Unicode-3.0、Unlicense、Zlib、MPL-2.0。
- `MPL-2.0` 是**记录在案的例外**：`option-ext 0.2.0`（经 `dirs-sys` →
  `directories`）为文件级 copyleft；依赖未修改，源码可从 crates.io 获取。
  这不改变 Wrone 自身的 MIT/Apache-2.0 双许可。
- `Apache-2.0 WITH LLVM-exception` 允许；其他 exception 拒绝。
- 打包的 `sherpa-onnx 1.13.8`（Apache-2.0）与 `onnxruntime 1.28.2`（MIT）
  的完整文本随包安装为 `LICENSE-SHERPA-ONNX`、`LICENSE-ONNXRUNTIME`，
  并写入 Debian `copyright`。`llama.cpp` 是用户提供的外部 sidecar，不随包
  分发，SBOM 中标记为 external runtime。
- `framework/models.toml` 中的 Gemma 模型许可证已从错误的 `Apache-2.0` 修正为
  `Gemma Terms of Use`；模型权重不入包、不入 Git，因此不进入依赖 allowlist。

### 12.4 残余边界

- 3 条 unmaintained 警告不是漏洞；`zbus` 5.x 的维护状态需在升级到 6.x 时复核。
- 同 UID 仍可连接 IPC 并发起听写/朗读（R-01）；1 MiB 行上限只消除无界内存
  DoS，不构成同 UID 沙箱。
- `preview.2` 保持原字节（R-10）；GA 必须重新构建，门禁会拒绝缺少 native
  许可证文本的制品。

## 13. W-020 结论

- 静态扫描：生产 Rust 58 个文件，0 个 shell 执行/云端点/非回环 URL 命中。
- 安全测试：8/8 命名断言通过；`validate` 9 项通过；原文回退测试通过。
- 运行时：runtime 0700、socket 0600、pid 0600、config 0600。
- 日志：`WRONE_LOG=debug` 完整 mock 听写无“你好世界”“你好，世界。”“你好”及
  测试 API key；存在 `DEBUG daemon starting`。
- 未执行：真实 `llama-server` 抓包（静态 + 单元测试覆盖参数与回环）；第三方 CVE
  扫描与渗透测试（非范围）。

**结论：PASS**（证据见 `framework/evidence/W-020/`）。
