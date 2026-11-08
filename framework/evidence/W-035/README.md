# W-035 selftest 与用户配置隔离

- owner：QA（ARCH/CLI 协助）
- 状态：DONE
- 日期：2026-11-06
- 分支：`fix/w-035-selftest-config`
- 证据门禁：`bash scripts/verify-card.sh W-035` → PASS
- 全量门禁：`bash scripts/verify-all.sh` → PASS=14 FAIL=0 NOT_RUN=0

## 根因

`wrone selftest` 先用 `load_config` 读取用户配置，再注入确定性的
`MockAsr` / `MockRewriter` / `MockTts`。但 `Pipeline` 仍按用户配置里的
`llm.enabled` / `tts.enabled` 决定是否走润色与朗读路径：

- VM 配置为 `llm.enabled = false` 时，`selftest` 期望润色结果
  `"你好，世界。"`，实际得到原始转写 `"你好世界"`，于是报
  `Error: unexpected rewrite: 你好世界`；
- `tts.enabled = false` 时，注入的 `MockTts` 不会被执行，播放生命周期
  断言同样不成立。

这不是模型缺失，也不是 selftest 的测试内容有问题，而是“测试注入的 mock”
与“用户配置的真实引擎开关”混在了一起。

## 修复

`crates/wrone-cli/src/main.rs` 的 `selftest` 在 `load_config` 成功后、
构造 `Pipeline` 之前，只修改**内存副本**：

```rust
let (_, mut config) = load_config(explicit)?;
config.llm.enabled = true;
config.tts.enabled = true;
```

- 不调用 `WroneConfig::save`，不写回用户文件；
- 先 `load_config` 完成 TOML 解析与 `validate()`，因此非法配置仍然显式
  失败，不会静默回退默认值；
- 不改变 `selftest` 覆盖的状态机、rewrite、playback 内容。

## 回归测试

`crates/wrone-cli/tests/selftest.rs`：

1. `selftest_ignores_disabled_llm_and_tts_in_user_config`
   - 临时配置 `llm.enabled=false`、`tts.enabled=false`；
   - 断言退出码 0、输出含 `selftest PASS`；
   - 断言配置文件字节前后完全一致。
2. `selftest_still_rejects_invalid_user_config`
   - 临时配置 `llm.enabled = "not-a-boolean"`；
   - 断言非 0 退出且 stderr 含 `cannot load config`。

`framework/evidence/W-035/verify.sh` 额外覆盖：

- 默认配置（配置文件不存在）：PASS，且不会创建配置文件；
- `llm.enabled=true` / `tts.enabled=true`：PASS，SHA-256 与权限不变；
- 两者均为 `false`：PASS，SHA-256 与权限不变；
- VM 内同一禁用配置复测：PASS，SHA-256 与权限不变。

## 验证结果

| 断言 | 结果 | 证据 |
|---|---|---|
| 1. 禁用 llm/tts 配置仍 PASS | PASS | `logs/local-test-workspace.log`、`logs/verify-manual.log` |
| 2. 默认配置与启用配置同样 PASS | PASS | `logs/verify-manual.log` |
| 3. 配置字节与权限前后不变 | PASS | `logs/verify-manual.log`（SHA-256 + mode 600） |
| 4. VM 内同配置复测 PASS | PASS | `logs/vm-selftest-disabled-llm-tts.log` |
| 5. 非法配置仍显式失败 | PASS | `cargo test -p wrone-cli --test selftest` |
| 6. workspace 测试与 `verify-all.sh` | PASS | `logs/local-test-workspace.log`、`logs/verify-all.log` |

具体数字：

- 本机：`cargo test --workspace` 全部 25 个 test target `test result: ok`，
  退出码 0；
- `bash scripts/verify-all.sh`：`PASS=14 FAIL=0 NOT_RUN=0`；
- VM：`selftest PASS`，`SELFTEST_EXIT=0`；
- VM 配置（禁用 llm/tts）：SHA-256 前后均为
  `3827d73d48bea06da72f59758a1ad4e93c61bd1697d7b63ef9ee39e6c53064d6`，
  权限 600 不变；
- 本机二进制 SHA-256 见 `local-binary.sha256`。

## 已知边界

- 本卡只修复 selftest 与用户配置的隔离，不改变真实 LLM/TTS 模型缺失时的
  显式失败行为。
- VM 复测使用当前 debug 二进制，不替代 W-021/W-023 的发布包与真实
  Wayland 验收。
- 先前一次 `verify.sh` 运行因 Multipass 对 `bash -lc` + `set -e` 的退出码
  映射问题误报 FAIL；脚本已改为非登录 `bash -c`，最终门禁记录为 PASS。
  该历史运行日志未保留，避免与产品结果混淆。
