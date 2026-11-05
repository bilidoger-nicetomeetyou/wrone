# Wrone 0.2.0-preview.2 发布说明（预览版）

> **状态：preview / release candidate。不是 GA 发布。**
>
> 版本：`0.2.0-preview.2`
>
> 平台：Ubuntu 26.04 LTS / GNOME Shell 50 Wayland / IBus 1.5.34+
>
> 产物：`dist/wrone_0.2.0-preview.2_amd64.deb`（真实 `sherpa,llama`
> 引擎，不含模型）
>
> 上一版：`0.2.0-preview.1`。该制品的 `wrone-ibus` 发送裸字符串
> `CommitText`/`UpdatePreeditText`，真实 `ibus-daemon` 会拒绝并丢弃信号，
> 因此 preview.1 不能用于语音输入。本版用 `4e7a1e2` 修复了线格式。
>
> **本版修复（W-005）**：`CommitText` 体改为 `(v)`、preedit 体改为
> `(vubu)`，variant 内是序列化的 `IBusText`（`(sa{sv}sv)`）及其
> `IBusAttrList`（`(sa{sv}av)`）。真实 VM 中 `Ctrl+Alt+Space` → 真实
> ASR → GTK4 输入框提交通过，`IBUS_SERIALIZATION_CRITICALS=0`；preview.1
> 的 A/B 失败证据仍在 `framework/evidence/W-022/vm-usage/`。

Wrone 是一个完全离线的中英语音输入法：按热键说话，文本通过 IBus 直接进入
焦点应用；可选本地 llama.cpp 润色，Kokoro/Qwen3-TTS 朗读。语音、润色和朗读
都在本机完成，不调用云端服务。

## 安装（无 sudo）

先构建真实引擎包并校验校验和。推荐直接跑发布门禁，它会构建包并生成
`dist/SHA256SUMS`：

```bash
bash scripts/release-check.sh
(cd dist && sha256sum -c SHA256SUMS)
```

只做开发构建时可运行 `bash scripts/package-deb.sh`；该命令不生成发布校验和
（manifest 是 W-021 发布门禁的产物）。

然后安装到当前用户：

```bash
bash scripts/install-user.sh --from-deb dist/wrone_0.2.0-preview.2_amd64.deb
~/.local/bin/wrone doctor
```

导入模型（模型不入包，路径按本机实际位置替换）：

```bash
~/.local/bin/wrone models import asr-streaming-zipformer-bilingual-zh-en \
  /path/to/streaming-zipformer
~/.local/bin/wrone models import asr-sensevoice-small-int8 /path/to/sensevoice
~/.local/bin/wrone models import tts-kokoro-multi-lang-v1-1-fp32 /path/to/kokoro
~/.local/bin/wrone models list --verify
```

启动用户服务：

```bash
systemctl --user start wrone-daemon.service wrone-tray.service
systemctl --user status wrone-daemon.service
```

安装器会保留已有的 `~/.config/wrone/config.toml` 和 `~/.config/wrone/daemon.env`。
`llama-server`、模型目录和 GPU 层数在 `config.toml` / `daemon.env` 中配置；
模型缺失时 daemon 显式失败，不会回落到 mock 或云端。

## 已验证内容

- 全离线 daemon、IPC 协议 v1、mock 与真实引擎装配。
- IBus 引擎的 zbus 合同测试；真实 IBus 提交已在 `0.2.0-preview.2`
  发布包上通过：真实 Ubuntu 26.04 VM 中 `Ctrl+Alt+Space` → 真实 ASR →
  GTK4 输入框提交，`IBUS_SERIALIZATION_CRITICALS=0`。preview.1 的
  `DICTATION_COMMIT=FAIL` 对照见 `framework/evidence/W-022/vm-usage/`。
- 固定 WAV 的真实引擎端到端流水线（daemon 内部 ASR/TTS）；IBus 焦点
  应用落盘由上述 VM 测试覆盖。
- 默认性能档 7/7 预算通过（2026-11-05 0.2.0-preview.2 发布门禁复跑，
  RTX 3060 Laptop）：ASR RTF 0.053、二次识别 369 ms、LLM p95 154 ms、
  Kokoro 首包 688 ms、停止 0.80 ms、峰值 RSS 644.6 MB、峰值显存 993 MB。
- 真实 `.deb` 构建、隔离 `HOME` 安装、幂等重装、`wrone doctor`、卸载保留
  配置/模型、无模型/音频资产入包；包内包含 `wrone-settings`，运行时依赖
  `libgtk-4-1` 与 `libadwaita-1-0 (>= 1.4.0)`。
- GTK4/libadwaita 设置窗口（W-022）：音频/识别/TTS/润色/热键/隐私字段可编辑，
  保存复用 `WroneConfig::validate` 与 0600 原子写，未暴露字段原样保留；损坏的
  配置显示错误页而不是被默认值覆盖。Xvfb 下窗口映射冒烟通过；真实 GNOME 桌面
  视觉复核仍为 `NOT_RUN`。
- 发布包 RUNPATH 仅含 `$ORIGIN/../lib/wrone`，不含构建机绝对路径；本地开发构建
  仍保留绝对库路径，便于直接运行 `target/release/wrone`。
- 安全审计：58 个生产 Rust 文件静态扫描 0 违规；runtime 0700、socket 0600、
  pid 0600、config 0600；`WRONE_LOG=debug` 听写日志无转写文本/API key。
- 发布候选门禁：`bash scripts/release-check.sh`。

## 已知限制（GA 阻塞项）

| 项 | 状态 | 影响 |
|---|---|---|
| W-003 物理全局热键 | `NOT_RUN` | 自动化覆盖 portal 注册与 `SetGlobalEngine("wrone")`，但未在真实桌面按键上回放 |
| W-005 真实应用提交 | `PASS`（VM X11）/ `NOT_RUN`（Wayland） | `0.2.0-preview.2` 在真实 VM 中把 ASR 结果提交进 GTK4 输入框，0 个 IBus critical；真实 GNOME Wayland 尚未复验。preview.1 的 FAIL 对照见 `framework/evidence/W-022/vm-usage/` |
| W-009 ASR 质量证据 | `BLOCKED` | 缺 20 条真人中英混合录音，CER 未测 |
| W-013 HQ TTS 首包 | `FAIL`（非默认档） | Qwen3-TTS one-shot CPU-only 实测 8.4–10.4 s，超过 2 s 预算；`high` 不是默认档 |
| W-016 / W-022 GTK 设置窗口 | 自动化 PASS；视觉复核 `NOT_RUN` | W-016 的 CLI 配置/模型管理已完成；W-022 的真实窗口已构建、打包并通过 Xvfb 映射冒烟，但真实 GNOME Wayland 下的布局、HiDPI、主题和输入焦点未人工验收 |
| W-017 托盘截图 | `NOT_RUN` | GNOME 拒绝自动截图；托盘功能有自动化 IPC 测试 |
| W-018 真实 user systemd 启用 | 部分 | 隔离 `HOME` 中用 stub 验证 `systemctl --user enable` 参数；未在真实会话执行 |
| W-020 依赖 CVE / 渗透测试 | `NOT_RUN` | 非 W-020 范围；另有残余风险 R-01..R-09 |

安全残余风险（同 UID IPC、API key 出现在 `llama-server` argv、TTS 缓存、
模型清单无签名等）见
[`framework/docs/PROJECT-000/03-security.md`](framework/docs/PROJECT-000/03-security.md)。

## 回滚与卸载

卸载只删除安装清单中的文件，保留配置和模型：

```bash
systemctl --user disable --now wrone-tray.service wrone-daemon.service
bash scripts/uninstall-user.sh
```

降级时直接安装旧版本 `.deb` 即可；安装器是幂等的，配置和模型不会被覆盖。
本项目没有数据库迁移或不可逆状态。

## 验证发布产物

```bash
bash scripts/release-check.sh
cat dist/SHA256SUMS
cat dist/wrone-0.2.0-preview.2-release-manifest.txt
(cd dist && sha256sum -c SHA256SUMS)
```

发布门禁会重跑全量门禁、W-018 打包/安装/卸载、W-019 真实性能基线和 W-020
安全审计，并把校验和与 manifest 写入 `framework/evidence/W-021/`。
重新构建 `.deb` 可能因构建时间产生不同校验和；分发时必须使用同一次门禁产出的
包与 manifest。自动化门禁通过**不代表**上表中的手工桌面项已完成；本版已修复
preview.1 的 IBus 提交缺陷并在真实 VM 中复验，但真实 GNOME Wayland、
物理热键、托盘等人工项仍是 GA 阻塞项，preview.2 仍不是 GA。
