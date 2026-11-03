# ADR-012：HQ TTS 采用 llama-tts 一次性子进程，CPU-only

- 状态：Accepted
- 日期：2026-11-03
- 决策者：ARCH、TTS、QA
- 关联冻结面：F-02（全离线）、F-03（日志不含全文）、F-05（模型不入 Git/F-08（性能预算）、F-13（禁止静默降档）
- 关联任务卡：W-013、W-015

## 背景

ADR-004 将 `high` 档定义为 Qwen3-TTS 0.6B，但没有规定进程模型与设备放置。
W-013 在真机上验证了 `/home/user/llama.cpp/App/llama-tts`（0.8.0-dev build
12020）与 0.6B Q4_K_M + f16 mmproj 组合：

| 配置 | 生成 + vocoder 时间 | 总 wall | 峰值 RSS | 卡顿音频长度 |
|---|---|---|---|---|
| CPU-only（`-ngl 0 -mmdev none`） | 2.36 s + 2.93 s = 5.36 s | 9.88 s | 6.52 GB | 1.68 s（正常） |
| 部分 GPU（`-ngl 8`） | 2.92 s + 2.95 s = 5.95 s | 8.52 s | 5.77 GB | 2.08 s |
| 全量 GPU（`-ngl 99`） | 14.11 s + 2.99 s = 17.14 s | 19.03 s | 2.83 GB | 6.72 s（明显拖长、退化） |

不显式限制设备时，首次运行在 6 GB Laptop GPU 上直接
`cudaMalloc failed: out of memory`。全量 GPU 不仅更慢，输出的语音时长也与输入
文本严重不符，不能作为默认路径。

llama-tts 不是常驻服务：它一次加载模型、合成整句、退出。它不监听端口，
因此 ADR-004 的“端口可绑定”预检项对该后端不适用。

## 决策

- `high` 档使用 **`llama-tts` 一次性子进程**，每句启动一次；不做常驻进程。
- 固定传 `-ngl 0 -mmdev none`，只用 CPU。GPU 档需要单独的 ADR 与质量证据。
- 文本写入临时目录内的 **0600 prompt 文件**，用 `-f` 传入；不放 argv，避免
  进程列表泄露待朗读全文。临时目录由 `tempfile` 以 0700 创建并自动清理。
- 所有参数通过 `Command` 参数数组传递，禁止 shell 字符串拼接。
- 预检项改为：`llama-tts` 存在且可执行、talker GGUF 存在、mmproj GGUF 存在、
  `MemAvailable` ≥ 阈值（默认 6800 MiB）。端口检查不适用于 one-shot 后端。
- 默认超时 **60 s**；超时执行 `kill + wait`，`ChildGuard` 保证任何错误路径都不留
  孤儿。stderr 持续排空，只保留末尾 64 KiB。
- stderr 在进入日志或错误信息前，将原文替换为 `<text>`，最多保留 400 字符
  （F-03）。成功路径只记录字符数与音频时长。
- `high` 预检失败返回 `WroneError::Tts`，绝不构造 Kokoro；`auto` 预检失败降级
  `balanced`，降级原因写入日志并返回给调用方（F-13）。
- HQ 缓存独立命名空间 `qwen3-tts`；HQ 不使用 Kokoro 的 voice/speed 键。
- `MemAvailable` 读取失败按 0 处理（fail closed），不允许盲目启动 6.5 GB 子进程。

## 性能结论

- 5 字中文“你好，世界。”：CLI 端到端 **10.4 s**，峰值 RSS
  **6,690,372 KB（约 6.38 GiB）**，WAV 24 kHz mono s16、1.92 s。
- llama-tts 只在整句完成后写出 WAV，没有可用的增量包；因此“首包 < 2 s”
  在 W-013 中记为 **NOT_RUN / 未达标**，而不是把总耗时伪装成首包。
- `high` 不是默认档；默认仍为 `balanced`（Kokoro）。F-08 的默认档预算只约束
  Kokoro。`auto` 的资源预检不包含时延预测，用户选择 `auto` 时应预期 HQ
  单句约 10 s；W-015 的托盘提示需要展示当前档位。

## 后果

- 每句 HQ 合成都支付模型加载成本；后续若要低延迟 HQ，需要流式 TTS 后端或
  常驻进程，另开 ADR。
- W-015 不应在启动时加载 HQ 模型；只在选中 `high` 且请求到来时启动子进程。
- 内存预检与 Kokoro（约 0.55 GB）同时常驻时仍需保留余量；`auto` 在低内存
  机器上会降级到 `balanced`。
- 模型指纹记录于 `framework/models.toml` 的
  `tts-qwen3-tts-0-6b-q4-k-m`，模型文件不入 Git。
