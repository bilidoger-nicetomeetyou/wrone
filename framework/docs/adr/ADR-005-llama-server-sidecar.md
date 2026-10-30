# ADR-005：llama-server 边车与回环隔离

- 状态：Accepted
- 日期：2026-10-30
- 决策者：ARCH、LLM、QA
- 关联冻结面：F-06、F-07

## 背景

llama.cpp 通过 `llama-server` 提供 HTTP 推理。将推理放入主进程会放大崩溃与内存故障影响；直接拼接 shell 命令存在注入风险。

## 决策

- daemon 以子进程方式启动 `llama-server`，参数使用 `Command` 数组，禁止 shell。
- 仅绑定 `127.0.0.1`，端口使用 `0` 让内核分配，启动后从日志解析实际端口。
- 每次启动生成随机 API key，通过 `--api-key` 传入；客户端请求携带 Bearer token。
- 健康检查 `/health` 通过后才允许听写润色；启动失败时 LLM 降级为 passthrough（原文提交）。
- 模型只做文本润色；prompt 固定，无工具、无文件、无网络访问。
- 进程退出、daemon 退出、配置变更时确保子进程被回收。

## 后果

- 需要解析 llama-server 启动日志以获得端口，需兼容不同版本输出。
- 端口与 key 只存在于内存与受限日志中，不写入磁盘明文。
- LLM 故障不影响听写主链路（F-06）。
