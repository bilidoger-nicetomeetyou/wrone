# W-006 采集、VAD、设备与最长时长证据

- 结论：PASS
- 日期：2026-11-01
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 环境：Ubuntu 26.04，GNOME Shell 50.1 Wayland，PipeWire 1.6.2
- 命令入口：`bash scripts/verify-card.sh W-006` → `framework/evidence/W-006/verify.sh`

## 断言核对

1. **VAD 端点**：`crates/wrone-audio/src/vad.rs` 的 `SpeechDetector` 以 20 ms 帧、RMS 能量
   判定语音。单测覆盖：
   - 纯静音 2 s 不触发；
   - 200 ms 正弦波在 120 ms 内触发 `started`，随后 600 ms 静音在精确的第 29 帧触发 `ended`；
   - 语音起始前 200 ms 的 pre-roll 被保留（首 300 ms RMS > 0.05）；
   - 无语音时 `record_until_endpoint` 返回 `audio error: no speech detected within 60000 ms`。
   端到端用例 `tests/vad_pipeline.rs` 用真实 WAV（500 ms 静音 + 800 ms 语音 + 1500 ms 静音）
   验证裁剪后时长 1120 ms ± 120 ms。
2. **最长录音**：`VadOptions::max_seconds` 到点返回 `EndReason::MaxDuration`，录音被截断；
   `PwRecordSource::stop()` 与 `Drop` 都执行 `kill + wait`。单测 `stop_reaps_the_capture_process`
   用假 `pw-record`（无限输出）验证停止后 `/proc/<pid>` 消失。`record` 命令在 1 s 采集后
   `pgrep -f 'pw-record --rate 16000'` 为空。
3. **WAV 规格**：真实采集 1 s 产出 `channels=1 bits=16 rate=16000 frames=16000`，
   时长误差 0 ms（断言 <50 ms）。`wrone record` 自带同样断言，漂移超限直接失败。
4. **设备诊断**：IBus 1.5.34 环境下的 PipeWire 会静默忽略不存在的 `--target` 并改用默认设备，
   因此新增 `pw-dump` 预检（`crates/wrone-audio/src/devices.rs`）。实测：
   ```text
   Error: audio error: audio device `definitely-not-a-device` not found;
   available sources: alsa_input.pci-0000_00_1f.3.analog-stereo, dummy_source
   ```
   真实设备名 `alsa_input.pci-0000_00_1f.3.analog-stereo` 可正常采集。
   假 `pw-record` 退出码 7 的错误包含设备名、`code 7` 和 stderr 摘要。
5. **无锁回调**：采集读取在调用线程阻塞；VAD 只做定长帧 RMS，不持有任何跨线程锁。
   `stderr` 由独立线程持续排空并只保留 8 KiB 尾部，避免管道写满导致采集停顿。
6. **门禁**：`cargo test -p wrone-audio` 25 项（lib 22 + integration 3）全绿；
   `cargo clippy -p wrone-audio --all-targets -- -D warnings` 通过。

## 关键输出

```text
test result: ok. 22 passed; 0 failed (wrone-audio lib)
test result: ok. 3 passed; 0 failed (vad_pipeline)
recorded 1000 ms (requested 1000 ms, drift 0 ms) to .../live.wav
wav: 16 kHz mono s16 frames=16000 duration_ms=1000.0
W-006 PASS
```

## 环境说明

- 真实采集在带麦克风的桌面会话执行（`alsa_input.pci-0000_00_1f.3.analog-stereo`），
  日志只保留时长/峰值/RMS，WAV 在门禁退出时删除（F-03）。
- `pw-dump` 缺失时设备预检降级为告警而不是拒绝录音；`pw-dump` 存在但设备不存在时硬失败。
- `capture_command` 配置项尚未接入 `PwRecordSource`（当前固定 `pw-record`）；W-015 装配
  daemon 时统一处理。
