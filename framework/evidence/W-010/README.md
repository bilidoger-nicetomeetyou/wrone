# W-010 llama-server 生命周期证据

- 结论：PASS
- 日期：2026-11-02
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-010` → `framework/evidence/W-010/verify.sh`
- 真实二进制：`/home/user/llama.cpp/App/llama-server` 0.8.0-dev（build 12020，CUDA）
- 真实模型：`Qwen3-0.6B-Q4_K_M.gguf`（SHA-256 `ac2d97712095…`）

## 断言核对

1. **fake llama-server**：`crates/wrone-llm/src/server.rs` 的测试脚本是一个真实的
   Python HTTP 服务。`starts_on_a_random_port_and_stops_cleanly` 断言：
   - `--port 0` 后内核分配了非零端口；
   - `/health` 返回 `{"status":"ok"}`；
   - 不带 Bearer key 请求 `/v1/models` 得到 401，带 key 得到 200；
   - `drop` 后 `/proc/<pid>` 消失。
   `polls_health_until_ready` 验证首次 503 后会继续轮询到 200。
2. **绑定地址**：`validate_host` 只接受 `127.0.0.1`、`::1`、`localhost`；传递参数时
   固定写死 `--host 127.0.0.1`，忽略任何配置覆盖。`rejects_non_loopback_host` 验证
   `0.0.0.0` 在启动前被拒绝（F-07）。
3. **启动失败可诊断**：
   - 二进制不存在 → `llama-server binary not found at …; set llm.server_binary`；
   - 模型缺失 → `WroneError::ModelMissing`；
   - 启动即崩溃 → 错误包含退出码 3 与 stderr 尾部（`failed to load model: bad magic`）；
   - 启动超时 → `WroneError::Timeout`，700 ms 预算在 3 s 内返回，子进程被 kill + wait。
4. **日志不含 API key**：`LlamaServerConfig` 的 `Debug` 把 key 显示为 `<redacted>`；
   启动日志只记录 pid/端口/模型路径；CLI 只打印 `api_key_len: 32`。
   证据脚本用 `grep -Eq '\b[0-9a-f]{32}\b'` 断言输出中没有 key。
5. **测试全绿**：`cargo test -p wrone-llm --features llama` → 19 passed；
   `cargo clippy -p wrone-llm --all-targets --features llama -- -D warnings` 通过。
6. **真实模型**：

   ```text
   port under test: 43039
   LISTEN 0 512 127.0.0.1:43039 0.0.0.0:*
   health JSON: {"status":"ok"}
   pid:        17886
   port:       43039
   base_url:   http://127.0.0.1:43039
   health:     Ready
   api_key_len: 32
   status:     running
   shutdown:   pid 17886 reaped
   ```

   `ss -ltnH "sport = :43039"` 只有 `127.0.0.1`，没有 `0.0.0.0`/`[::]`。

## 实现要点

- 进程参数全部通过 `Command` 数组传递，不构造 shell 字符串（F-07）。
- `extra_args` 逐项校验：禁止空串、控制字符、`..`，并禁止覆盖
  `--host/--port/--api-key/--model/--mmproj/--no-webui`。
- API key 来自 `/dev/urandom` 的 128 bit，32 个十六进制字符；配置显式给出时沿用，
  便于测试与固定部署。
- 端口从 stderr 的 `listening on http://127.0.0.1:<port>` 行解析；stderr 由独立线程
  持续排空，只保留最后 80 行用于崩溃诊断（F-03）。
- `/health` 由 llama-server 免鉴权，因此探活不携带 key；`/v1/*` 必须带 Bearer key。
- 健康探测使用 `std::net::TcpStream` 手写最小 HTTP GET，避免在 Tokio runtime 创建前
  引入 async 客户端；W-011 的润色请求才使用 reqwest。

## 已知限制

- 启动预算默认 10 s；Qwen3-0.6B 在本机约 1–3 s 就绪，更大模型需要调大
  `LlamaServerConfig::startup_timeout`（尚未暴露到 `[llm]` 配置）。
- `llama-server` 版本升级可能改变日志格式；解析器只依赖 `listening on http://…`，
  证据脚本会用真实二进制回归。
- daemon 与 sidecar 的联动（按需启动、崩溃重启）属于 W-015。
- 模型来源为本地导入；`framework/models.toml` 记录 SHA-256、大小与许可证（F-05）。
