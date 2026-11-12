# ADR-014：模型下载传输与离线 bundle

- 状态：Accepted（ARCH 决策；QA acting 复核 2026-11-12；独立 QA 复阅列入
  GA 前建议项）
- 日期：2026-11-12
- 决策者：ARCH、UI、QA（acting）
- 关联冻结面：F-02、F-05、F-10
- 关联任务卡：W-029

## 背景

W-016 已提供 `wrone models list/import/verify`，但模型只能由用户手工准备。
W-029 要求新增 `wrone models download <profile>` 与离线 bundle，并明确要
覆盖 ModelScope 主源、断点续传、SHA-256/尺寸校验、许可证记录、失败清理与
原子落盘。

默认 CLI 没有 HTTP 客户端；`reqwest` 只在 `wrone-llm` 的 `llama` feature
下用于本机 sidecar。直接为下载引入 rustls/reqwest 会扩大默认二进制与
供应链面，并引入 async 运行时依赖。另一方面，Ubuntu 26.04 自带
`curl 8.18`，其断点续传、HTTPS 重定向与超时行为成熟稳定。

模型下载是**安装期 CLI 操作**，不在 daemon、IBus 或听写热路径中；运行时
仍完全离线（F-02）。因此允许受控子进程，但必须满足 F-05/F-07 的
“无 shell 拼接、固定参数、只信任校验和”的要求。

## 决策

### 1. 传输：受控 `curl` 子进程

- 只由 `wrone models download` 调用 PATH 中的 `curl`；daemon 运行期不调用。
- 参数使用 `Command` 数组，禁止 shell、`sh -c`、字符串拼接或用户提供的
  额外参数。
- 固定参数顺序与内容：
  - `-q`（**必须是第一个参数**，忽略 `~/.curlrc`，防止用户配置注入输出
    路径或协议降级）；
  - `--fail --show-error --silent`；
  - `--location --max-redirs 5`；
  - `--proto =https --proto-redir =https`；
  - `--tlsv1.2`；
  - `--connect-timeout 30 --speed-limit 1024 --speed-time 60`；
  - `--retry 3 --retry-delay 2 --retry-connrefused`；
  - `--globoff`（模型路径按字面量处理，禁止 curl 的 `{}`/`[]` 展开）；
  - `--user-agent wrone/<version>`；
  - `--continue-at - --output <staging-file> <url>`。
- 仅允许 `https://`。唯一例外是**回环地址的 HTTP**（`127.0.0.1`、
  `[::1]`），只用于默认测试的本地 fixture；非回环 HTTP 在启动 curl 前由
  Rust 侧直接拒绝，不依赖 curl 参数兜底。
- URL 由 Rust 侧构造并校验：拒绝空白/控制字符、用户信息（`@`）、非
  https/回环 http、路径中的 `..`。模型相对路径按 URL 段做百分号编码。
- `curl` 缺失、退出非 0、超时、TLS 错误都显式失败；错误信息包含 profile、
  文件与“可重跑续传”的提示。禁止回落到 wget、系统包管理器或云端 API。
- 代理环境变量仍由 curl 自身处理；Wrone 不读取或记录代理凭据。

### 2. 下载布局与原子性

- 每个 profile 使用稳定暂存目录
  `$WRONE_MODELS_DIR/.downloads/<profile-id>/<manifest-path>`。
- 每个文件先写 `.part` 语义的暂存文件；curl `--continue-at -` 使中断后的
  再次执行从已有字节继续。
- 单文件完成后校验 manifest 的 `size` 与 `sha256`。任一不符：删除该
  profile 的暂存目录并失败，不保留“可续传但已损坏”的状态。
- 全部文件通过后写入 `download.json`（profile、源 URL、许可证、完成时间、
  每个文件的 SHA-256），再把暂存目录 `rename` 到
  `$WRONE_MODELS_DIR/<profile-id>`。同一文件系统内 rename 原子；目标已存在
  时拒绝覆盖，先让用户显式处理旧目录。
- 失败清理边界：网络中断保留 `.part` 以便续传；校验失败清理暂存；目标
  目录永不出现半成品。

### 3. URL 解析

- `ModelProfile` 增加可选 `download_base_url`。文件 URL 为
  `<base>/<percent-encoded-relative-path>`。
- 未显式配置时，若 `source_url` 是 ModelScope 仓库页
  （`https://modelscope.cn/models/<owner>/<name>`），派生
  `<source_url>/resolve/master`；其他来源必须显式配置
  `download_base_url` 或由用户传 `--base-url`，否则显式失败并提示改用
  import/离线 bundle。不得猜测 GitHub release 资产名。
- `source_url` 继续作为人类可读来源与许可证记录，不改变 F-05 清单语义。

### 4. 离线 bundle

- `wrone models bundle create <profile> --output <dir>` 生成自包含目录：

  ```text
  <bundle>/
    bundle.toml          # schema、profile、文件 SHA-256/尺寸、许可证、创建时间
    LICENSE.txt          # 许可证标识、来源；可用 --license-file 提供全文
    SHA256SUMS           # bundle.toml、LICENSE.txt、files/** 的排序校验和
    files/<relative-path>
  ```

- `bundle verify` 必须校验 schema、profile 合法性、路径安全、每个文件的
  类型/尺寸/SHA-256、`LICENSE.txt` 非空，以及 `SHA256SUMS` 与实际内容完全
  一致。符号链接、绝对路径、`..` 一律拒绝。
- `bundle import` 先执行完整 `verify`，再按现有 `models import` 语义创建
  指向 `<bundle>/files` 的符号链接；不复制数 GB 权重。bundle 被移动/删除
  后链接会失效，文档必须提示保留 bundle 或改用 `models import`。
- bundle 的 SHA-256 只证明**内容完整性**，不证明来源真实性；bundle 没有
  发布签名。真实性由用户可信渠道 + 上层发布签名（W-030）承担，文档不得
  宣称 bundle 可防恶意重写。
- bundle 只包含 manifest 列出的模型文件与许可证记录，不包含音频、转写或
  用户配置。

### 5. 依赖与文档

- `.deb` 增加 `curl` 运行依赖；`install-user.sh` 与 `doctor` 在缺少 curl
  时给出明确安装提示。没有 curl 不影响 daemon 运行，只影响下载命令。
- 默认测试使用回环 HTTP fixture，不访问外网；发布门禁不依赖网络。
- README 覆盖三条安装路径：ModelScope 下载、内网镜像/离线 bundle、手动
  import。运行时缺失模型仍显式失败，不回落 mock/云端（F-02）。

## 后果

- 不新增 Rust HTTP/TLS 依赖，默认二进制与 SBOM 不增加 rustls/reqwest。
- 新增外部命令依赖 `curl`；缺失时安装期功能显式失败。
- 断点续传与原子落盘由暂存目录 + `--continue-at -` 实现；测试需要本地
  支持 Range 的 HTTP fixture。
- 模型 URL 的准确性仍由 `framework/models.toml` 与上游仓库负责；Wrone
  只按清单校验字节，不信任传输层内容。

## 备选方案

- **reqwest + tokio**：类型安全、无外部命令，但给默认 CLI 增加 async/TLS
  栈与二进制体积；当前收益不足以抵消供应链面，保留为未来可选实现。
- **系统包管理器/apt 下载模型**：需要 sudo 或发行版打包模型，违反 F-05
  与“模型不入 Git/包”的边界。
- **wget**：续传与重定向语义可用，但 curl 已在本机与 Ubuntu 基础镜像中，
  且固定参数更容易审计；不同时支持两个下载器。
