# W-011 润色客户端、超时与校验证据

- 结论：PASS
- 日期：2026-11-02
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-011` → `framework/evidence/W-011/verify.sh`
- 决策记录：`framework/docs/adr/ADR-010-llm-quality-model.md`

## 实现范围

| 能力 | 实现 |
|---|---|
| HTTP 客户端 | `LlamaRewriter`，`POST /v1/chat/completions`，`Authorization: Bearer`，`no_proxy()` |
| 固定提示词 | `prompt::SYSTEM_PROMPT`，不允许工具/文件/网络；只返回清理后的文本 |
| 关闭思维链 | 请求固定携带 `chat_template_kwargs: {"enable_thinking": false}` |
| 响应解析 | `choices[0].message.content`；同时识别 `reasoning_content`，只产生推理时给出明确错误 |
| 思考块兜底 | 客户端剥离 `<think>…</think>`（含未闭合块，视为空并回退） |
| 超时 | `llm.timeout_ms`（默认 1500 ms，ADR-010）；reqwest 超时分类为 `WroneError::Timeout` |
| 错误分类 | 连接失败、非 2xx、坏 JSON、空 content、仅 reasoning 分别有明确错误 |
| 输出校验 | 复用 `sanitize_output`，新增**内容字符子序列**规则：只允许删口水词、加标点、改大小写 |
| 回退 | 任何校验失败返回 `RewriteResult::passthrough`，core 提交原始转写 |
| 隐私 | 不记录转写/prompt；Debug 脱敏；`api_key` 只出现在 Authorization header |
| CLI | `wrone rewrite --binary --model --text ... --repeat --language auto\|zh\|en\|mixed` |

## 断言核对

1. **假 HTTP 服务**（`crates/wrone-llm/src/rewriter.rs` 单测）：
   - 请求行是 `POST /v1/chat/completions`；
   - header 含 `authorization: bearer test-key`；
   - body 的 `temperature=0`、`stream=false`、`chat_template_kwargs.enable_thinking=false`；
   - system prompt 与 user prompt 均存在；header 中不含转写文本。
2. **超时**：服务端延迟 3 s，客户端预算 200 ms，`rewrite` 在 1 s 内返回
   `WroneError::Timeout`。
3. **错误分类**：HTTP 500 带响应体、坏 JSON、空白 content 分别返回包含
   `500`、`invalid chat-completion`、`empty completion` 的错误；仅 reasoning 的响应
   提示 `enable_thinking`。
4. **校验回退**：
   - 助手口吻（`I cannot answer…`）→ 原文；
   - 中文输入 + 英文回答 → 原文；
   - 插入/改词（`这个功能` → `我们功能`）→ 原文；
   - 英文输入 + 中文翻译 → 原文；
   - 允许：加标点、大小写、删 `嗯/那个/um`、合并重复字（`我我我` → `我`）。
5. **测试全绿**：
   - `cargo test -p wrone-llm` → 10 passed；
   - `cargo test -p wrone-llm --features llama` → 32 passed；
   - 两种 feature 组合的 `clippy -D warnings` 均通过。
6. **真实模型**（Gemma 4 E2B It Q4_0，SHA-256
   `31d3a3c630d4e71a7416498c42660dd3805066948acaec76a47e1ffac7010132`，
   3,041,378,400 bytes，Apache-2.0）：

   ```text
   warmup: 1788 ms（不计入 p95）
   Chinese/mixed: runs=15 used_llm=15 p50=652 p95=850 max=850 ms
   English:       runs=10 used_llm=10 p50=545 p95=675 max=675 ms
   ```

   输出样例：

   ```text
   嗯那个我们明天下午三点开会
     → 我们明天下午三点开会。
   这个功能已经做完了但是还需要测试一下
     → 这个功能已经做完了，但是还需要测试一下。
   今天天气不错我们去公园散步吧
     → 今天天气不错，我们去公园散步吧。
   so um I think we should ship it tomorrow
     → So I think we should ship it tomorrow.
   please send me the report by friday
     → Please send me the report by Friday.
   ```

   5 条 × 5 次全部 `used_llm=true`，无改词/翻译；中文 p95 850 ms ≤ 900 ms 目标，
   英文 p95 675 ms。CLI 在 1500 ms 预算内完成，server `shutdown: pid … reaped`。

## 设计说明

### 为什么关闭 thinking

Qwen3 的 chat template 默认开启 thinking。实测请求在 `max_tokens=128` 时把 token
全部花在 `reasoning_content`，`content=""` 且 `finish_reason="length"`。
llama-server 支持把 `chat_template_kwargs` 传给 Jinja 模板：
`{"enable_thinking": false}` 后同一请求 83 ms 返回
`我们明天下午三点开会。`。该参数对不使用它的模板是无害的，因此所有请求统一携带。

### 为什么增加子序列校验

0.6B 模型曾把 few-shot 示例中的“我们”复制进结果，说明仅靠提示词不能保证保真。
`sanitize_output` 现在把输入/输出都归一化为“字母/数字/CJK、小写”的内容序列，
要求输出是输入的子序列：

- 删除口水词/重复字 → 允许（子序列跳过字符）；
- 加标点、改大小写、加空格 → 允许（归一化时丢弃）；
- 插入、改词、翻译、扩写 → 拒绝并回退原文。

这样即使换模型或模型升级，最坏结果也只是“没有润色”，不会把错误内容写进焦点应用
（F-06）。

### 首请求预热

模型 `/health` 就绪后，第一次推理仍要付 CUDA kernel 与 prompt cache 成本，实测
1.7–1.8 s。CLI 用独立的 30 s 预算先做一次 warmup，再按 `timeout_ms` 统计 p50/p95；
生产 daemon 在 W-015 装配时也必须先 warmup 再开放热键。

## 已知限制

- 真实质量证据仍是固定 5 条文本；W-009 的 20 条真人中英混合录音仍是独立阻塞项。
- 长度/语言/子序列校验是保守规则：模型修正同音字（如 `LIBR` → `library`）会被拒绝，
  此时回退原文。优先保证不写错，后续可用 CER 证据评估是否放宽。
- Gemma 4 E2B 约 3 GB 显存；与 Qwen3-TTS HQ 同时常驻需要 W-015 的预检/错峰。
- 模型缺失时 `verify.sh` 打印 `NOT_RUN` 并只跑假服务断言；证据目录中的 PASS 记录
  对应本机真实模型运行。
