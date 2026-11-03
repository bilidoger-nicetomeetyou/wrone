# W-013 Qwen3-TTS HQ 档证据

- 结论：功能 PASS；性能断言 `HQ 首包 < 2000 ms` 为 **NOT_RUN**（未达标）
- 日期：2026-11-03
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-013` → `framework/evidence/W-013/verify.sh`
- 证据日志：`verify-20261103-094332.log`（`PASS=1 FAIL=0 NOT_RUN=1`）
- 决策记录：`framework/docs/adr/ADR-012-hq-tts-llama-tts-subprocess.md`
- 策略来源：`framework/docs/adr/ADR-004-tts-quality-tiers.md`

## 实现范围

| 能力 | 实现 |
|---|---|
| 档位配置 | `tts.quality = fast\|balanced\|high\|auto`，默认 `balanced`；未知值拒绝加载 |
| 策略层 | `wrone-tts/src/quality.rs`：`decide()` + 泛型 `QualityTts<B, H>`，未选中的后端工厂从不调用 |
| `high` 失败 | 预检失败返回 `WroneError::Tts`，不构造 Kokoro、不产生 WAV |
| `auto` 降档 | 预检失败选 `balanced`，`QualityDecision::notice()` 同时进 tracing WARN 与 CLI 输出 |
| HQ 后端 | `wrone-tts/src/llama.rs`：`LlamaTtsEngine` 每句一个 `llama-tts` 子进程 |
| 设备放置 | 固定 `-ngl 0 -mmdev none`（CPU-only）；GPU 档需另开 ADR |
| 文本隐私 | 文本写入 0700 临时目录内 0600 `prompt.txt`，`-f` 传入；不进 argv |
| 超时 | 默认 60 s；超时 `kill + wait`；`ChildGuard` 保证任何错误路径无孤儿 |
| stderr | 持续排空，保留末尾 64 KiB；进入日志/错误前把原文替换为 `<text>`，最多 400 字符 |
| 预检 | 二进制可执行、talker GGUF、mmproj GGUF、`MemAvailable ≥ 6800 MiB`；`/proc/meminfo` 读取失败按 0 处理 |
| 缓存 | 独立命名空间 `qwen3-tts`；HQ 键不含 voice/speed；命中时不启动子进程 |
| CLI | `wrone speak --quality --hq-binary --hq-model --hq-mmproj --hq-lang --hq-timeout-secs` |

## 断言核对

1. **策略矩阵单测**（`test quality::tests::*`，8 项）：`fast`/`balanced` 忽略 HQ
   预检；`high` 在预检失败时返回 `WroneError::Tts`；`high` 仅在预检通过时选中
   HQ；`auto` 预检通过选中 HQ、失败降级 `balanced` 且保留原因；缓存命名空间
   `kokoro` 与 `qwen3-tts` 分离。
2. **`high` 缺模型不触碰 Kokoro**：真实 CLI 运行
   `--quality high --hq-model <missing> --hq-mmproj <missing> --model-dir <missing>`
   输出 `high-quality TTS is unavailable: model: missing …; mmproj: missing …`，
   退出码 1，不生成 WAV，输出中不出现 `kokoro` / `load:`。
3. **`auto` 降档可见**：同一缺失路径下输出
   `quality: tts quality auto downgraded to balanced: model: missing …; mmproj: missing …`，
   tracing WARN 同步记录；随后加载 Kokoro（`load: 1329 ms`、`warmup: 515 ms`）并
   生成 24 kHz WAV。
4. **子进程安全单测**（`test llama::tests::*`，9 项）：超时脚本在 150 ms 预算内被
   `kill + wait`，`/proc/<pid>` 消失；失败诊断保留 `exit status: 3` 与 `model load boom`
   但把 `TOP_SECRET_TEXT` 替换为 `<text>`；prompt 文件权限 0600 且内容正确；
   脚本若在 argv 中发现原文即以 9 退出；无效 WAV 显式报错；`auto` 语言对混排文本
   选 `zh`、纯英文选 `en`；内存预检 fail-closed。
5. **真实 Qwen3-TTS（CPU-only，cache miss）**：
   - 命令：`wrone speak --quality high --hq-binary … --hq-model … --hq-mmproj … "你好，世界。"`
   - `hq_total_ms: 8414`、`first_packet_ms: 8414`、`peak_rss_kb: 6690956`
   - WAV：24 kHz mono s16、1440 ms，`pw-play --volume 0` 可解码
   - 多轮实测范围：总耗时 **8.4–10.4 s**，峰值 RSS **6,690,372–6,690,956 KB（约 6.38 GiB）**
6. **缓存命中不启动子进程**：第二次同文本运行打印 `cache: hit`，无 `hq_total_ms`，
   `peak_rss_kb: 17624`（未加载模型、未启动 `llama-tts`），缓存文件位于
   `$XDG_CACHE_HOME/wrone/tts/qwen3-tts/`。
7. **F-03 日志脱敏**：真实合成输出只含字符数与音频时长，不含 `你好，世界。`；
   门禁脚本显式 `grep` 失败即报错。
8. **模型指纹**：`framework/models.toml` 的 `tts-qwen3-tts-0-6b-q4-k-m` 与本地文件
   逐项 SHA-256/大小匹配：

   ```text
   Qwen3TTS-0.6B-Q4_K_M.gguf   1f2ed2fd9a2412e919ce2f5431952859af2abc0cb97d8d147838c0b8b86e93c9  361022368
   mmproj-0.6B-f16.gguf        928f08695e11075febff3d08aada8b11af748be5217b4e6c554db0dea5a57a6d  620838720
   ```

   许可：Apache-2.0；模型不入 Git。

## 未达标项（NOT_RUN，不写 PASS）

- `HQ first packet < 2000 ms`：实测 **8414 ms**。`llama-tts` 是 one-shot 后端，
  仅在整句解码完成后写出 WAV，`first_packet_ms == hq_total_ms`，无法把总耗时
  当作首包指标。F-08 的默认档预算不约束 `high`；`high` 非默认档，`auto` 在
  选择 HQ 时应在 W-015 的托盘提示中展示当前档位。
- 若要达成 <2 s，需要流式 TTS 或常驻 HQ 进程，另开 ADR，不在 W-013 范围。

## 复现

```bash
export SHERPA_ONNX_LIB_DIR=$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib
RUSTUP_TOOLCHAIN=stable bash scripts/verify-card.sh W-013
```

真实 HQ 资源缺失时脚本把相关断言记为 `NOT_RUN` 并仍执行离线断言，
不会伪造 PASS。
