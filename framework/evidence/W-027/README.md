# W-027 运行时配置热更新与设置保存闭环

- 状态：`DONE`（2026-11-12）
- 实现提交：`da60995`（`feat(core): apply runtime config updates transactionally`）
- 决策：`framework/docs/adr/ADR-015-runtime-config-hot-apply.md`（Accepted；
  ARCH 决策，QA acting 复核；独立 QA 复阅列入 GA 前建议项）
- 卡片门禁：`bash scripts/verify-card.sh W-027` → `PASS=1 FAIL=0 NOT_RUN=0`
- 最新日志：`framework/evidence/W-027/logs/verify-20261112-142947.log`；
  卡片门禁：`framework/evidence/W-027/verify-20261112-143255.log`

## 1. 字段矩阵

`SetConfig` 携带完整目标配置。daemon 以当前**有效**配置为基准逐字段 diff：

| 字段 | 类别 | 热更新后的行为 |
|---|---|---|
| `asr.endpoint_silence_ms` | hot-apply | 下一次听写开始时使用新的端点静音阈值 |
| `tts.quality` | hot-apply | 空闲时通过 `TtsFactory` 重建策略；失败拒绝整个更新 |
| `tts.voice` | hot-apply | 下一次朗读使用新 voice |
| `tts.speed` | hot-apply | 下一次朗读使用新 speed |
| `privacy.log_transcripts` | hot-apply | 写入有效配置；当前仍无转写内容日志路径（F-03） |
| `privacy.retain_history` | hot-apply | 关闭立即清空内存历史；开启按提交的 `history_limit` 生效 |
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
2. 获取配置更新锁；流水线不是 `Idle`/`Error` 时返回 `busy`，全部不变。
3. 计算 diff；若 `tts.quality` 变化且 TTS 启用，先构建新策略。`high`
   预检失败或工厂错误返回 `tts`/`config`，旧策略继续服务（F-13）。
4. 以 0600 原子写盘（临时文件 + fsync + rename）。失败返回 `config`，
   旧配置继续生效，文件字节不变。
5. 合并 hot 字段、替换 TTS 策略、更新历史策略。提交阶段不做可能失败的 I/O。

听写与朗读开始路径使用同一把锁的 `try_lock`；配置更新进行中时返回
`busy`，避免“检查空闲、提交时已在听写”的竞态。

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
| `config` | 非法配置或写盘失败；旧配置继续生效 |
| `busy` | 听写/朗读/另一个配置更新进行中 |
| `tts` | TTS 重建失败（例如 `high` 预检不通过） |
| `unsupported` | 无 TTS 工厂或无配置路径，不能安全应用 |

协议版本不变；新增响应变体是附加值，旧客户端不会把它误认为 `Ok`。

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
- `apply_config_reenabling_retention_uses_the_submitted_limit`

## 7. 门禁命令与结果

```bash
RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-core config_apply
# 4 passed

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-core apply_config
# 11 passed

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-core daemon::tests::set_config
# 3 passed

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo test -p wrone-ui settings
# 14 passed (settings tests; GTK-free default build)

RUSTUP_TOOLCHAIN=stable CARGO_NET_OFFLINE=true \
  cargo check -p wrone-ui --features gui --tests
# PASS (GTK4 4.22.4 / libadwaita 1.9.1 headers present)

bash framework/evidence/W-027/verify.sh
# PASS: W-027 runtime configuration hot-update (headless)
```

`verify.sh` 还静态检查：ADR-015 存在且 Accepted；`ConfigApplied` 含
`restart_required`；六字段 allowlist；配置契约无 `hotkeys` 字段；daemon 使用
`with_config_path`、`apply_config`、`spawn_blocking`；设置窗口使用
`save_with_daemon` 且不含旧的“重启 daemon 或重新登录”假提示。

## 8. 残余与 NOT_RUN

- **真实 GTK 窗口点击保存：`NOT_RUN`。** 本卡用无头测试覆盖保存语义与
  GTK feature 编译；真实窗口/可访问性截图属于 W-024（当前仍 `READY`，
  部分 `NOT_RUN`）。
- **真实模型 TTS 档位热重建：`NOT_RUN`。** 工厂路径复用启动时的
  `QualityTts::select`，测试使用 mock 工厂；加载数 GB Kokoro/Qwen 权重与
  GPU 预检需要真实模型环境，列入 W-031/W-032 的 GA 复验。
- **真实 daemon + 设置窗口跨进程端到端：`NOT_RUN`。** UI 测试使用真实
  JSON-Lines socket fixture；daemon 测试使用真实 Unix socket 与 mock 流水线。
  两者组合语义由同一 `ConfigApplied` 契约保证，但未在同一证据中截图/录屏。
- `privacy.log_transcripts` 仍无内容日志路径；即使设为 `true` 也不会记录
  音频、转写全文或 prompt（F-03）。本卡不新增该路径。
- 听写/朗读期间保存返回 `busy` 是设计边界，不是缺陷；用户结束后重试即可。
- ADR-015 为 ARCH 决策、QA acting 复核；GA 前建议独立 QA 复阅签名。
