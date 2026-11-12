# W-027 运行时配置热更新与设置保存闭环

- 状态：`DONE`（2026-11-12）
- 实现提交：`da60995`（`feat(core): apply runtime config updates transactionally`）
- 复核修复提交：`709e4c0`（`fix(core): address W-027 review findings`）、
  `affe49f`（`fix(core): close W-027 playback stop race`）、
  `bf4138f`（`fix(core): isolate cancelled speech by generation`）
- 决策：`framework/docs/adr/ADR-015-runtime-config-hot-apply.md`（Accepted；
  ARCH 决策，QA acting 复核；独立 QA 复阅列入 GA 前建议项）
- 卡片门禁：`bash scripts/verify-card.sh W-027` → `PASS=1 FAIL=0 NOT_RUN=0`
- 最新日志：`framework/evidence/W-027/logs/verify-20261112-160816.log`；
  卡片门禁：`framework/evidence/W-027/verify-20261112-160829.log`

## 1. 字段矩阵

`SetConfig` 携带完整目标配置。daemon 以当前**有效**配置为基准逐字段 diff：

| 字段 | 类别 | 热更新后的行为 |
|---|---|---|
| `asr.endpoint_silence_ms` | hot-apply | 下一次听写开始时使用新的端点静音阈值 |
| `tts.quality` | hot-apply | 空闲时通过 `TtsFactory` 重建策略；失败拒绝整个更新 |
| `tts.voice` | hot-apply | 下一次朗读使用新 voice |
| `tts.speed` | hot-apply | 下一次朗读使用新 speed |
| `privacy.log_transcripts` | hot-apply | 写入有效配置；当前仍无转写内容日志路径（F-03） |
| `privacy.retain_history` | hot-apply | 关闭立即清空内存历史；开启使用当前进程有效的 `history_limit`，提交的新上限下次启动生效 |
| `audio.*` | restart-required | 写盘，进程内保持旧值 |
| `asr.backend` / `profile` / `language` / `num_threads` / `quality` / `model_dir` | restart-required | 写盘，进程内保持旧值 |
| `tts.enabled` / `backend` / `profile` / `model_dir` / `cache_enabled` | restart-required | 写盘，进程内保持旧值 |
| 全部 `llm.*` | restart-required | 写盘，进程内保持旧值 |
| `privacy.history_limit`（单独修改） | restart-required | 写盘，进程内保持旧值 |

新增字段默认 restart-required；必须显式加入
`crates/wrone-core/src/config_apply.rs` 的 `HOT_APPLY_FIELDS` 才会热应用。
`hotkeys.*` 已由 ADR-013/W-036 删除，不在矩阵内。

## 2. 事务语义

一次 `SetConfig` 的顺序：

1. 反序列化 + `WroneConfig::validate`；失败返回 `config`，不读盘、不写盘、
   不改内存。
2. `try_lock` 获取配置更新锁；已有更新进行中时返回 `busy`（不排队）。流水线
   不是 `Idle`/`Error` 时返回 `busy`，全部不变。
3. 计算 diff；若 `tts.quality` 变化且 TTS 启用，先构建新策略。`high`
   预检失败或工厂错误返回 `tts`，旧策略继续服务（F-13）。工厂的
   `ModelMissing`/I/O 错误也映射为 `tts`。
4. 以 0600 原子写盘（临时文件 + fsync + rename）。失败返回 `config`
   （序列化/IO 错误同样映射为 `config`），旧配置继续生效，文件字节不变。
5. 合并 hot 字段、替换 TTS 策略、更新历史策略。提交阶段不做可能失败的 I/O。

听写与朗读开始路径使用同一把锁的 `try_lock`；配置更新进行中时返回
`busy`，避免“检查空闲、提交时已在听写”的竞态。朗读只在状态切换期间持锁，
合成/播放期间不再持有配置更新锁；播放前在播放锁内重新检查状态，取消后不会
再启动音频。

## 3. 有效配置与落盘配置

- 文件保存完整目标配置，包括 restart-required 字段，供下次启动使用。
- 进程内有效配置只合并 hot 字段；`GetConfig` 返回实际在用的值，不会把
  “等待重启”的值报告为已生效。
- 设置窗口以 daemon 响应为唯一事实来源：`applied` 显示“已生效”，
  `restart_required` 显示“需重启”，两者都不伪装成对方。

## 4. IPC 契约

新增响应（`crates/wrone-foundation/src/ipc.rs`）：

```json
{
  "type": "config_applied",
  "applied": ["tts.speed"],
  "restart_required": ["audio.sample_rate"],
  "notices": ["tts quality auto downgraded to balanced: ..."]
}
```

拒绝复用 `Response::Error`：

| code | 含义 |
|---|---|
| `config` | 非法配置、序列化或写盘失败；旧配置继续生效 |
| `busy` | 听写/朗读/另一个配置更新进行中 |
| `tts` | TTS 重建失败（预检不通过、模型缺失、加载 I/O 错误） |
| `unsupported` | 无 TTS 工厂或无配置路径，不能安全应用 |

daemon 不返回这四个码之外的配置更新拒绝码。协议版本不变；新增响应变体是
附加值，旧客户端不会把它误认为 `Ok`。

## 5. 设置窗口

- 保存前先 `to_config()` 校验；非法值不发送 IPC。
- daemon socket 存在时调用 `SetConfig`，按 `SaveOutcome` 显示：
  - `Applied now: ...`
  - `Saved for the next start: ... Restart Wrone to apply.`
  - `Note: ...`（例如 `auto` 降档）
  - daemon 错误原样显示为 `Cannot save: ...`，不写文件。
- 只有 socket 不存在时才直接 0600 原子写盘，并明确提示：
  `The Wrone daemon is not running, so changes take effect the next time it starts.`
- socket 存在但连接/超时失败：显示错误，不直接写文件，避免假成功与写盘竞态。
- `SetConfig` 使用 30 s 的**总**超时（不是逐行重置的 3 s）：TTS 重建与 fsync
  可能超过 3 s，避免 daemon 已提交后设置窗口误报失败。
- IPC 在后台线程执行，GTK 主循环按 50 ms 轮询结果；保存期间 Save 按钮禁用，
  窗口不会因 TTS 重建或 fsync 冻结。
- 自定义 `--config` 不自动连接默认 socket（否则可能让默认 daemon 写另一个
  文件）。默认按离线模式写该文件；传 `--socket PATH` 时才走对应 daemon。
- 保存成功后窗口以 daemon 持久化的目标配置刷新基准，隐藏字段（模型路径、
  API key、extra args）不会丢失。

## 6. 验收断言映射

| # | 断言 | 证据 |
|---|---|---|
| 1 | hot-apply 立即生效；restart-required 明确返回且不部分应用 | `config_apply::tests::every_hot_field_is_classified_as_applied`、`pipeline::tests::apply_config_merges_hot_fields_and_persists_the_full_document`、`apply_config_persists_restart_required_fields_without_using_them` |
| 2 | 非法配置被拒绝，旧配置继续生效，文件字节不变 | `pipeline::tests::apply_config_invalid_document_is_rejected_before_persisting`、`daemon::tests::set_config_rejects_invalid_values_without_touching_the_file` |
| 3 | 听写/朗读中返回 `busy`，结束后可应用 | `pipeline::tests::apply_config_is_busy_while_listening`、`apply_config_is_busy_while_speaking`、`daemon::tests::set_config_is_busy_during_dictation` |
| 4 | hot 字段立即生效；restart 字段不半生效；无 `hotkeys.*` | 上述 matrix/diff 测试；`legacy_hotkeys_table_is_ignored_and_unknown_to_dotted_paths`；配置契约无 `hotkeys` 字段 |
| 5 | 设置窗口提示与 daemon 响应一致，无假成功 | `settings::form::tests::save_with_daemon_reports_applied_and_restart_required_fields`、`save_with_daemon_refuses_to_write_when_a_live_daemon_rejects`、`save_with_daemon_writes_directly_only_when_the_socket_is_absent` |
| 6 | 保存 → 行为变化 → 重开窗口 → 值持久化 | daemon 测试读取 `GetConfig` 有效值 + 落盘文件；settings 测试重新 `SettingsDraft::load` 得到新值 |

TTS 策略重建的失败/通知路径：

- `apply_config_rebuilds_tts_and_surfaces_policy_notices`
- `apply_config_rejected_tts_rebuild_keeps_the_old_engine`
- `apply_config_quality_change_without_factory_is_unsupported`

历史开关路径：

- `apply_config_disabling_retention_clears_history_and_stops_recording`
- `apply_config_reenabling_retention_uses_the_current_limit_until_restart`

复核补充的回归测试（`709e4c0`）：

- 全部六个热字段进入有效配置，且下一次 `TtsRequest` 使用新 voice/speed：
  `pipeline::tests::hot_apply_values_reach_the_next_dictation_and_tts_request`
- 并发更新返回 `busy`，第一个更新完成后成功：
  `concurrent_config_updates_are_busy_instead_of_blocking`
- 听写取消后同一更新成功：`config_update_succeeds_after_cancelling_dictation`
- 合成中取消不启动播放且不阻塞听写：
  `cancelling_during_synthesis_prevents_playback_and_unblocks_dictation`
- `stop_speaking` 阻塞在 `sink.stop()` 时，已返回的合成仍不能启动播放：
  `stop_speaking_cannot_race_a_finishing_synthesis_into_playback`
- 已取消的合成不能覆盖随后开始的新朗读（代际号隔离）：
  `cancelled_synthesis_cannot_play_over_a_newer_speech`
- TTS 工厂 `ModelMissing` 映射为 `tts`：
  `apply_config_maps_a_missing_tts_model_to_tts`
- 热更新的端点静音值进入下一次 `vad_options`：
  `runtime::tests::vad_options_follow_the_hot_endpoint_silence_value`
- daemon：无配置路径 → `unsupported`；写盘失败 → `config`；TTS 重建失败 → `tts`
- settings：stale socket 不写文件；自定义配置离线写入正确文件
- IPC：总超时在事件流中仍生效；`SetConfig` 等待 3.2 s 后成功
- `wrone-settings`：自定义 `--config` 不自动用默认 socket，显式 `--socket` 优先

## 7. 门禁命令与结果

```bash
RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-core config_apply
# 4 passed

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-core apply_config
# 12 passed

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-core daemon::tests::set_config
# 6 passed

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-ui settings
# 16 passed (settings tests; GTK-free default build)

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-ui --features gui --bin wrone-settings
# 5 passed (custom config/socket resolution)

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-ui tray::ipc::tests
# 6 passed (includes total deadline and 3.2 s SetConfig)

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo check -p wrone-ui --features gui --tests
# PASS (GTK4 4.22.4 / libadwaita 1.9.1 headers present)

bash framework/evidence/W-027/verify.sh
# PASS: W-027 runtime configuration hot-update (headless)
```

`verify.sh` 还静态检查：ADR-015 存在且 Accepted；`ConfigApplied` 含
`restart_required`；六字段 allowlist；配置契约无 `hotkeys` 字段；daemon 使用
`with_config_path`、`apply_config`、`spawn_blocking`；CLI 把 `--config` 传入
`DaemonOptions.config_path`；设置窗口有 `--socket`、使用后台保存线程且不含
旧的“重启 daemon 或重新登录”假提示；`CONFIG_REQUEST_TIMEOUT` 存在。

## 8. 证据边界与已知限制

以下项目**不在本卡门禁内**，由各自卡片负责，门禁以 `OUT_OF_SCOPE:` 标注：

- **真实 GTK 窗口点击保存/可访问性截图**：`OUT_OF_SCOPE`，由 W-024 负责；
  本卡覆盖保存语义、GTK feature 编译与 `wrone-settings` 参数测试。
- **真实模型 TTS 档位热重建**：`OUT_OF_SCOPE`，由 W-031/W-032 的 GA 复验
  负责；本卡用 mock 工厂覆盖事务/错误路径，工厂实现复用启动时的
  `QualityTts::select`。
- **真实 daemon + 设置窗口跨进程端到端录屏**：`OUT_OF_SCOPE`，属于 W-032
  GA 门禁；本卡分别用真实 Unix socket + mock 流水线与真实 JSON-Lines fixture
  覆盖两端，共享同一 `ConfigApplied` 契约。

已知限制：

- `privacy.log_transcripts` 仍无内容日志路径；即使设为 `true` 也不会记录
  音频、转写全文或 prompt（F-03）。本卡不新增该路径。
- 听写/朗读期间保存返回 `busy` 是设计边界，不是缺陷；用户结束后重试即可。
- `wrone config set/unset` 仍是直接文件编辑器，daemon 运行时使用它会与内存
  有效配置产生偏差；ADR-015 已记录该边界，后续可改为 daemon IPC。
- ADR-015 为 ARCH 决策、QA acting 复核；GA 前建议独立 QA 复阅签名。

## 9. 非作者复核结论与修复映射

复核结论为 **Request changes**；`709e4c0`、`affe49f`、`bf4138f` 修复如下：

| 项 | 结论 | 修复 |
|---|---|---|
| C1 | `--config` 未贯通到写盘与设置窗口 | `DaemonOptions.config_path` 贯通 daemon；`wrone-settings` 增加 `--socket`，自定义配置默认离线，CLI 测试覆盖 |
| C2 | `SetConfig` 3 s 逐行超时可能误报失败 | `CONFIG_REQUEST_TIMEOUT=30 s` 总截止时间；事件流与 3.2 s 延迟服务器测试 |
| C3 | README 的 NOT_RUN 与门禁 `NOT_RUN=0` 不一致 | 残余改为显式 `OUT_OF_SCOPE:` 并注明 W-024/W-031/W-032；README 同步 |
| R1 | GTK 保存阻塞主循环 | 后台线程 + GTK 定时轮询；保存期间禁用按钮 |
| R2 | `apply_config` 阻塞等锁 | 改为 `try_lock`，并发更新返回 `busy`，并有并发测试 |
| R3 | 朗读全程持有配置更新锁 | 仅状态切换持锁；合成/播放不再持锁 |
| R4 | 取消后仍可能启动音频；且“停止 A → 开始 B → A 合成返回”时旧音频可覆盖新朗读 | `stop_speaking` 在播放锁内推进代际并完成句柄/`sink.stop()`/状态转换；`speak_text` 捕获代际，合成返回后在播放锁内同时校验状态与代际，不匹配返回 `Cancelled`。两个确定性测试分别断言 `sink.stop()` 阻塞期间 0 次播放，以及旧合成不覆盖新朗读 |
| R5 | 重新开启历史使用提交的上限 | 使用当前有效上限；新上限 restart-required |
| R6 | 写盘 I/O 错误泄漏为 `io` | daemon 映射为 `config`；不可写路径测试 |
| R7 | 工厂 `ModelMissing` 泄漏 | 统一映射为 `tts`；pipeline/daemon 测试 |
| R8 | README 仍写“保存后必须重启” | 更新为已生效/需重启/离线三种模式 |
| R9 | 热字段与错误路径测试不足 | 新增六字段、TtsRequest、vad_options、并发、取消、stale socket、TTS 拒绝、缺配置路径、写失败、自定义配置测试 |
