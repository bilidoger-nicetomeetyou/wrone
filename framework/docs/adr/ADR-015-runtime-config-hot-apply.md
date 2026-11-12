# ADR-015：运行时配置事务化热更新

- 状态：Accepted（ARCH 决策；QA acting 复核 2026-11-12；独立 QA 复阅列入
  GA 前建议项）
- 日期：2026-11-12
- 决策者：ARCH、UI、QA（acting）
- 关联冻结面：F-02、F-03、F-04、F-10、F-13
- 关联任务卡：W-027

## 背景

W-016 定义了 `SetConfig` 请求，但 daemon 只做校验并返回
`Unsupported("runtime config updates are not wired yet")`。W-022 的设置窗口
直接以 0600 原子写配置文件，然后提示“重启 daemon 或重新登录”。这有两个
问题：

1. 用户保存后看不到哪些字段已生效、哪些必须重启，容易把“已写盘”误认为
   “已生效”；
2. 听写或朗读进行中保存配置会直接改文件，进程内行为与文件内容不一致。

W-027 要求：字段矩阵、事务化应用、明确的 `applied` / `restart_required` /
`rejected` 语义，并让设置窗口如实显示。全局快捷键已由 ADR-013/W-036 移除，
`hotkeys.*` 不再是配置契约的一部分。

## 决策

### 1. 字段矩阵

`SetConfig` 携带**完整**目标配置，而不是补丁。daemon 以当前有效配置为基准
做逐字段 diff；只有下列字段允许热更新（立即影响运行中的 daemon）：

| 字段 | 热更新后的行为 |
|---|---|
| `asr.endpoint_silence_ms` | 下一次听写开始时使用新的端点静音阈值 |
| `tts.quality` | 空闲时重建 TTS 策略（Kokoro / Qwen3-TTS），失败则拒绝整个更新 |
| `tts.voice` | 下一次朗读请求使用新的 voice |
| `tts.speed` | 下一次朗读请求使用新的 speed |
| `privacy.log_transcripts` | 写入有效配置；当前版本仍不记录转写内容（F-03） |
| `privacy.retain_history` | 关闭时立即清空内存历史；开启时按提交的 `history_limit` 生效 |

其余字段一律为 **restart-required**：模型路径、`audio.*`、`asr.backend` /
`profile` / `language` / `num_threads` / `quality`、`tts.enabled` /
`tts.backend` / `tts.profile` / `tts.model_dir` / `tts.cache_enabled`、
全部 `llm.*`、`privacy.history_limit`。未来新增字段若未加入热更新白名单，
默认就是 restart-required，避免新字段被静默热应用。

`hotkeys.*` 不在矩阵内；未知键仍由配置反序列化与 `validate` 拒绝（或按
`#[serde(default)]` 丢弃，与 W-036 的契约一致）。

### 2. 事务语义

一次 `SetConfig` 按以下顺序执行，全程持有配置更新锁：

1. 反序列化与 `WroneConfig::validate`；失败 → `rejected`，不读盘、不写盘、
   不改内存。
2. 流水线状态必须为 `Idle` 或 `Error`；听写、收尾、朗读中 → `busy`，全部
   不变。
3. 计算 diff；若 `tts.quality` 变化且 TTS 启用，先构建新的 TTS 策略。
   构建或 HQ 预检失败 → `rejected`，旧策略继续服务。
4. 以 0600 原子写盘（临时文件 + fsync + rename）。写盘失败 → `rejected`，
   旧配置继续生效，文件字节保持不变。
5. 把热更新字段合并进内存中的有效配置并提交：替换 TTS 策略、更新历史策略。
   提交步骤不执行可能失败的 I/O，因此不会出现“文件已改但内存只应用一半”。

听写/朗读开始路径会尝试获取同一把锁；配置更新进行中时返回 `busy`，避免
“检查时空闲、提交时已在听写”的竞态。

### 3. 有效配置与落盘配置

- 落盘文件保存**完整目标配置**，包括 restart-required 字段，供下次启动使用。
- 进程内的有效配置只合并热更新字段；restart-required 字段保持旧值。
  `GetConfig` 因此不会把“尚未生效”的值报告为当前值。
- 设置窗口保存成功但存在 restart-required 字段时，必须显示“需重启”；
  daemon 的响应是唯一事实来源。

### 4. IPC 响应

新增响应：

```json
{
  "type": "config_applied",
  "applied": ["tts.speed"],
  "restart_required": ["audio.sample_rate"],
  "notices": ["tts quality auto downgraded to balanced: ..."]
}
```

- `applied`：值确实变化且已立即生效的字段（排序后的点号路径）。
- `restart_required`：值确实变化、已写盘、但需重启才生效的字段。
- `notices`：可见的降档/策略说明（F-13），没有则为空。
- 拒绝使用现有 `Response::Error`：`code = "config"`（非法/写盘失败）、
  `"busy"`（听写/朗读/配置更新中）、`"tts"` 或 `"unsupported"`（TTS 重建
  不可用）。

协议版本不变：新增响应变体是附加值，旧客户端只会把它归入“意外响应”，
不会误解为 `Ok`。

### 5. TTS 重建

`Pipeline` 持有当前 `Arc<dyn TtsEngine>` 与一个可选的
`TtsFactory: Fn(&WroneConfig) -> Result<TtsBuild>`。真实 daemon 的工厂复用
`QualityTts::select`（ADR-004）：`high` 预检失败必须拒绝，`auto` 降档必须
写入 `notices` 并记录 warn。mock/selftest 使用 mock 工厂，使测试不加载
数 GB 权重。没有工厂时修改 `tts.quality` 返回 `unsupported`，不会静默忽略。

### 6. 设置窗口

- 保存时先校验草稿；非法值不发送请求。
- daemon socket 存在时，保存走 `SetConfig`，按响应显示“已生效 / 需重启 /
  被拒绝”。只有 daemon 未启动（socket 不存在）时，设置窗口才直接原子写文件
  并明确提示“daemon 未运行，将在下次启动生效”。
- socket 存在但请求失败或超时：显示错误，不直接改文件，避免竞态与假成功。

## 后果

- `wrone-core` 的 `Pipeline` 从“启动时固定配置”改为“有效配置 + 热更新
  白名单”；配置结构本身仍是 `wrone-foundation` 契约。
- `SetConfig` 可能短暂阻塞以重建 TTS；daemon 在阻塞线程池执行该请求。
- 听写/朗读期间保存会得到 `busy`，用户需要结束后重试；这是有意的安全边界。
- 配置文件的最终写入者是 daemon（运行中）或设置窗口（daemon 未启动）。
  两者都使用 0600 原子写。
- `privacy.log_transcripts` 仍是“允许但当前无内容日志路径”的字段；本 ADR
  不新增转写内容日志（F-03）。

## 备选方案

- **只写文件、重启生效**：实现简单，但 W-027 要求热更新且设置窗口不得把
  “需重启”写成“已生效”，不满足卡片。
- **逐字段 `SetConfig` 补丁**：IPC 更小，但设置窗口持有完整草稿，补丁需要
  额外的版本/合并语义；完整配置 + diff 更直接。
- **把 restart-required 字段也写入内存**：会让 `GetConfig` 与真实行为
  不一致，违背“无假成功”。
- **热更新 `tts.quality` 只换标志不重建引擎**：会让档位显示与实际引擎不符，
  违反 F-13；因此必须重建或拒绝。
