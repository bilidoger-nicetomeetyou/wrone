# 安全与隐私基线（PROJECT-000）

> 本文件是起点；W-020 负责补全威胁模型、扫描脚本与审计证据。

## 资产

- 麦克风音频（最敏感，默认不落盘）。
- 转写全文与 LLM prompt（默认不落日志）。
- 用户配置与历史（可关闭）。
- llama-server API key 与端口。
- 模型文件完整性。

## 威胁模型（STRIDE 简版）

| 威胁 | 场景 | 缓解 |
|---|---|---|
| 信息泄露 | 日志写入听写全文 | 默认 `log_transcripts=false`；`redact_text`；审计 grep |
| 本地窃听 | 同机其他用户读 socket | runtime 目录 0700、socket 0600、UID 校验 |
| 注入 | 子进程参数拼接 shell | `Command` 数组；禁止 `sh -c`；审计脚本 |
| 网络暴露 | llama-server 绑定 0.0.0.0 | 配置校验仅回环；启动参数固定 127.0.0.1 |
| 未授权调用 | 其他进程调用 daemon | socket 权限 + 协议版本；后续可加 peer UID 校验 |
| 模型替换 | 模型文件被篡改 | SHA-256 清单；缺失/不匹配显式失败 |
| 供应链 | 依赖/模型许可证 | 锁定 Cargo.lock；模型清单记录许可证 |

## 隐私默认值

```toml
[privacy]
log_transcripts = false
retain_history = true
history_limit = 100
```

- 历史仅内存，退出即失；开启持久化需显式配置并提示。
- 音频只在内存中保留当前会话，提交后释放。
- 日志只记录长度/时长/错误码，不记录内容。

## 运行时权限

```text
$XDG_RUNTIME_DIR/wrone/            0700
$XDG_RUNTIME_DIR/wrone/daemon.sock 0600
```

## 审计清单（W-020）

- [ ] 生产代码无 `sh -c` / `bash -c` / `Command::new("sh")`。
- [ ] `llama-server` 仅 `127.0.0.1`，端口随机，API key 每次启动生成。
- [ ] 日志无全文、无 prompt、无 key。
- [ ] socket 目录/文件权限正确。
- [ ] 非回环 host 配置被拒绝。
- [ ] LLM 输出校验失败回退原文。
- [ ] 模型文件不进入 Git。
