# W-001 基线验证

- 结论：PASS
- 日期：2026-10-30
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0）
- 环境：无 sudo；依赖以 `CARGO_NET_OFFLINE=true` 复用本地缓存

## 结果

```text
PASS=11 FAIL=0 NOT_RUN=0
G0 fmt / G0 clippy / G1 tests / G2 selftest 全绿
freeze clauses: 13
adrs: 8
task cards: 20
```

## 证据

- `verify-all.log`：`bash scripts/verify-all.sh` 的完整输出。
- 命令：`CARGO_NET_OFFLINE=true bash scripts/verify-all.sh`
- 关键输出：`selftest PASS: state machine + rewrite + playback lifecycle`

## 备注

- 真实模型（sherpa/llama）尚未接入，属 W-007/W-008/W-010/W-012/W-013。
- GTK 前端未构建，属 W-016 的 `gui` feature。
