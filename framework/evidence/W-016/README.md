# W-016 设置与模型管理证据

- 结论：**CLI 设置/模型管理 PASS；GTK 设置窗口 NOT_RUN（本机无开发头文件）**
- 日期：2026-11-04
- 工具链：`RUSTUP_TOOLCHAIN=stable`（rustc 1.99.0），`CARGO_NET_OFFLINE=true`
- 命令入口：`bash scripts/verify-card.sh W-016` → `framework/evidence/W-016/verify.sh`
- 最新卡片日志：`framework/evidence/W-016/verify-20261104-145939.log`
  （`summary: PASS=1 FAIL=0 NOT_RUN=1`，NOT_RUN 行来自 GTK 设置窗口）
- 全量门禁：`framework/evidence/_gates/verify-all-20261104-145952.log`
  （`PASS=12 FAIL=0 NOT_RUN=0`）

## 落点

| 能力 | 位置 | 说明 |
|---|---|---|
| 点号配置读写 | `crates/wrone-foundation/src/config.rs` | `get_value` / `set_value` / `unset_value` / `entries`，基于 `serde_json::Value` |
| 类型推断 | 同上 | 布尔、整数/浮点、字符串、JSON 数组；未知 key 报错；非法值在内存中回滚 |
| 原子写 | 同上 | 同目录 `0600` 临时文件 + `fsync` + `rename` + 目录 `fsync`（best effort）；失败清理临时文件 |
| `config` 子命令 | `crates/wrone-cli/src/config_cmd.rs` | `get/set/unset/list`；`llm.api_key` 输出脱敏 |
| 模型清单 | `wrone-foundation::models` + `framework/models.toml` | profile、kind、license、runtime、文件 SHA-256/size |
| `models` 子命令 | `crates/wrone-cli/src/models_cmd.rs` | `list [--verify]`、`import`（符号链接）、`verify` |
| GUI 预留 | `crates/wrone-ui/build.rs`、`Cargo.toml`、`src/lib.rs` | 默认构建不链接 GTK；`--features gui` 缺头文件时构建期报错 |

清单搜索顺序：`--manifest` → `WRONE_MODELS_MANIFEST` →
`$XDG_DATA_HOME/wrone/models.toml` → 安装前缀 `../share/wrone/models.toml` →
仓库 `framework/models.toml`。模型根目录默认 `$XDG_DATA_HOME/wrone/models`，
可用 `WRONE_MODELS_DIR` 覆盖。

## 验收断言核对

1. **配置持久化与非法值拒绝**
   - `wrone config set llm.timeout_ms 900` 写盘后 `get` 返回 `900`，TOML 中含
     `timeout_ms = 900`。
   - `llm.timeout_ms=20`、`llm.host=0.0.0.0`、`asr.quality=ultra`、未知 key
     全部非零退出；每次都比较写入前后的 SHA-256，文件字节完全不变。
   - `unset llm.timeout_ms` 被拒绝（必填项），`unset audio.device` 成功并返回 `null`。
2. **原子写**
   - `save` 先写同目录 `0600` 临时文件、`sync_all`，再 `rename`；任何失败删除临时文件。
   - 单测 `failed_replacement_preserves_the_previous_complete_file` 把目录设为不可写，
     模拟替换失败：旧文件字节不变，目录中没有 `.tmp-*` 残留。
   - 单测 `concurrent_readers_never_observe_a_partial_file` 在 200 次连续保存期间
     至少读取 50 次，每次都得到完整且可解析的 TOML（`timeout_ms` 只能为 900/901）。
   - 脚本再次断言配置目录不存在 `.tmp-*`。
3. **模型导入不复制、先校验**
   - 合成 profile：错误 SHA-256 → 导入失败且目标路径不存在（连符号链接都没有）。
   - 正确 SHA-256 → 在 `$XDG_DATA_HOME/wrone/models/asr-test` 创建符号链接；
     `readlink -f` 证明 `data.txt` 仍指向源文件，没有复制。
   - 同一源重复导入是幂等的，输出 `already linked`；目标为真实目录时拒绝覆盖。
4. **`models list` 信息完整**
   - 输出 profile id、kind、license、runtime、文件数与总大小、目标路径、链接源、
     本地状态；`--verify` 额外显示 `sha256: verified`。
   - 真实 manifest 的 6 个 profile 均能列出；未导入时显示
     ``missing (run `wrone models import`)``。
5. **默认构建不链接 GTK，`gui` 缺头文件时错误清晰**
   - `cargo tree -p wrone-ui -e normal` 不含 `gtk4`/`libadwaita`；
     `ldd target/debug/wrone` 无 GTK。
   - 本机执行 `cargo build -p wrone-ui --features gui` 退出码 `101`，`build.rs`
     输出：需要 GTK4/libadwaita development headers，并给出
     `sudo apt install pkg-config libgtk-4-dev libadwaita-1-dev`。
6. **测试全绿**
   - `wrone-foundation`：28 passed（配置点号/类型/原子写/并发读）。
   - `wrone-ui`：2 passed。
   - `wrone-cli`：13 passed（真实二进制 + 隔离 XDG 的配置与模型集成测试）。
   - `cargo test -p wrone-ui -p wrone-cli` 通过。

## 关键输出

```text
$ wrone config set llm.timeout_ms 900
llm.timeout_ms = 900
wrote /tmp/opencode/w016-verify/cfg/wrone/config.toml

$ stat -c '%a' .../config.toml
600

$ wrone config set llm.timeout_ms 20
Error: configuration error: llm.timeout_ms must be between 100 and 10000

$ wrone config set llm.api_key super-secret
llm.api_key = <redacted>
wrote .../config.toml

$ wrone models import asr-streaming-zipformer-bilingual-zh-en <source>
imported asr-streaming-zipformer-bilingual-zh-en
  source:  /home/user/AndroidStudioProjects/naoacrtoc/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20
  target:  /tmp/opencode/w016-verify/data/wrone/models/asr-streaming-zipformer-bilingual-zh-en
  license: Apache-2.0
  files:   4 verified, 189.1 MiB
  config:  wrone config set asr.model_dir /tmp/opencode/w016-verify/data/wrone/models/asr-streaming-zipformer-bilingual-zh-en

$ wrone models verify asr-streaming-zipformer-bilingual-zh-en
PASS asr-streaming-zipformer-bilingual-zh-en (4 files, 189.1 MiB)

$ cargo build -p wrone-ui --features gui
... wrone-ui --features gui requires the GTK4/libadwaita development headers.
... Ubuntu: sudo apt install pkg-config libgtk-4-dev libadwaita-1-dev
gui_feature_build_exit=101
NOT_RUN: GTK settings window (no libgtk-4-dev/libadwaita-1-dev on this host)
```

真实 ASR 导入实测：4 个文件、189.1 MiB，SHA-256 全量校验约 2.9 s（本机 ext4，
纯 Rust `sha2`）。导入后 `models list --verify` 显示
`state: imported, sha256 verified`。

## 权限与隐私

- 配置文件固定 `0600`；已有文件在下次保存时也会被收紧到 `0600`。
- `llm.api_key` 在 `get`/`list`/`set` 输出中显示为 `<redacted>`，但会写入
  0600 配置文件供 llama-server 使用。
- 模型清单只含身份、许可证、SHA-256 与大小，不包含模型文件（F-05）。
- 证据脚本在隔离的 `/tmp/opencode/w016-verify` 中运行，不修改用户配置。

## NOT_RUN 与限制

- **GTK4/Adwaita 设置窗口未构建**：本机没有 `pkg-config`/`libgtk-4-dev`/
  `libadwaita-1-dev`。`gui` feature 已预留且构建错误可操作；实际窗口交互
  记为 NOT_RUN。CLI 已覆盖同一配置面。
- **没有真实 GUI 截图/可访问性验收**：同上。
- `models import` 只接受本地已存在的目录；下载器不在 W-016 范围。
- 校验大模型（如 3.0 GB Gemma 4）会按磁盘顺序完整读取；脚本只对 189 MiB 的
  ASR 目录做真实导入，合成目录覆盖失败/篡改路径。

## 复现

```bash
bash scripts/verify-card.sh W-016
# 或直接：
bash framework/evidence/W-016/verify.sh
```

脚本自行创建隔离 XDG 目录，依次执行构建、fmt/clippy、foundation/UI/CLI 测试、
配置正反向断言、合成模型导入/校验、真实 ASR 导入（若存在）以及 GTK 预留检查。
缺少真实 ASR 目录时该段打印 `NOT_RUN:`，其余断言仍会执行。
