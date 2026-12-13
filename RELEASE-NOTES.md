# Wrone v1.0.1 发布说明

> **后续版本（Unreleased）**：ADR-020 取消聚焦自动录音，改为
> `Super+Alt+<letter>` 开关的连续会话，并使用应用白名单；终端听写不提供。
> 当前行为以 `README.md`、`CHANGELOG.md` 与 ADR-020 为准。下面的 v1.0.1
> 小节保留已发布 1.0.1 制品（聚焦自动听写 + 包元数据重切）的历史行为，
> 不再代表 `main`-next。
>
> **升级说明**：`DictationMode::Focus` 已删除，daemon 与 IBus 引擎必须来自
> 同一版本。升级后请重启 IBus/GNOME 会话或重新登录；新旧二进制混用时请求
> 会被拒绝并显示错误，不会开麦录音。

<!-- wrone-release-channel: ga -->

> **版本**：`1.0.1`
>
> **平台**：Ubuntu 26.04 LTS / GNOME Shell 50 Wayland / IBus 1.5.34+
>
> **产物**：`dist/wrone_1.0.1_amd64.deb`（真实 `sherpa,llama` 引擎，不含模型）
>
> **上一版**：`1.0.0`（GA 门禁基线）；再上一版 `0.2.0-preview.2`（预览版；
> 全局热键触发，不是 GA）
>
> **发布状态**：v1.0.1 GA。`v1.0.0` 已通过 `framework/evidence/W-032/` 的
> GA 门禁（`PASS=20 FAIL=0 NOT_RUN=0`）。`1.0.1` 是从公开 `main` 重切的
> 包元数据/文档版本：产品二进制与 `1.0.0` 相同（仅版本字符串与一处等价
> clippy 简化），修复了包内 README 的本地路径与 `Maintainer` 占位地址。
> 分发前请用固定指纹验证签名制品。8 h 墙钟长稳按 ADR-017 披露为未直接
> 测量，未写成 8 h PASS。

Wrone 是一个完全离线的中英语音输入法。它通过 IBus 把文本直接提交到焦点
应用，使用 sherpa-onnx 流式识别、可选的 SenseVoice 二次识别、llama.cpp
本地润色，以及 Kokoro 本地朗读。语音、润色和朗读都在本机完成，不调用
云端服务，也不会静默回落到系统 ASR/TTS。

## 触发方式：聚焦自动听写

1.0.1 不注册任何全局快捷键，也不调用 `SetGlobalEngine`。把 Wrone 选为
当前 IBus 输入法后：

- 焦点进入可编辑输入框即自动开麦；停顿后自动转写并经 IBus 提交到同一
  输入框。
- `Esc` 取消当前听写；空闲时交还应用。
- 焦点离开立即取消并清空预编辑；迟到结果由 epoch 与目标上下文校验丢弃。
- 以下上下文默认不自动录音：IBus `ContentType` purpose 为 `PASSWORD` /
  `PIN` / `TERMINAL`，或 hints 含 `PRIVATE` / `HIDDEN_TEXT`。
- 3 秒无语音静默回 `Idle`；VAD 关闭时用能量门限判断，不硬截断有声语音。
- 托盘不提供手动开始/停止听写；`Read latest transcript` 只朗读最近一次
  已提交转写，没有数据时显式提示。

已知边界：排除判定依赖客户端上报 `ContentType`。如果某个应用从不报告
输入用途，引擎无法把它与普通输入框区分。提交前会核对 ibus-daemon 的
`CurrentInputContext`；不一致、无焦点、查询失败或超过 250 ms 未响应即
丢弃。Stock IBus 全局引擎模式下仍有无法原子消除的 TOCTOU 窗口；该残余
按次数有界（每次听写最多一个已生成的 final 文本），时间窗没有硬实时
上界。W-023 在真实 GNOME Wayland 下做了 140 次切换压力测试，未观察到
跨应用插入（不是绝对零），另有 5 次 `CommitText` 在 `FocusOutId` 前
2–6 ms 发出后被客户端丢弃。

## 安装

先校验制品与 manifest，再安装到当前用户（无需 sudo）：

```bash
(cd dist && sha256sum -c SHA256SUMS)
bash scripts/install-user.sh --from-deb dist/wrone_1.0.1_amd64.deb
~/.local/bin/wrone doctor
```

模型不入包。使用 ModelScope 下载或离线 bundle 导入：

```bash
~/.local/bin/wrone models download asr-streaming-zipformer-bilingual-zh-en
~/.local/bin/wrone models download asr-sensevoice-small-int8
~/.local/bin/wrone models download tts-kokoro-multi-lang-v1-1-fp32
~/.local/bin/wrone models list --verify

# 或离线 bundle
~/.local/bin/wrone models bundle create <profile> --output /media/usb/wrone-bundle
~/.local/bin/wrone models bundle verify /media/usb/wrone-bundle
~/.local/bin/wrone models bundle import /media/usb/wrone-bundle
```

启动用户服务：

```bash
systemctl --user start wrone-daemon.service wrone-tray.service
systemctl --user status wrone-daemon.service
```

安装器保留已有的 `~/.config/wrone/config.toml` 与
`~/.config/wrone/daemon.env`。`llama-server`、模型目录和 GPU 层数在
`config.toml` / `daemon.env` 中配置；模型缺失时 daemon 显式失败，不会
回落到 mock 或云端。

## 验证范围

- **W-023**：KVM GNOME Wayland，聚焦自动听写、密码/PIN/终端排除、焦点
  切换压力矩阵；IBus 是唯一提交路径。
- **W-024**：物理 GNOME Wayland RC，明/暗主题、真实 200% 缩放、错误页、
  托盘 D-BusMenu、键盘保存、Orca/AT-SPI。
- **W-025**：物理注销/GDM 登录、daemon/tray 自启、单实例、0700/0600、
  重启自启、system journal 脱敏；真实 `1.0.0~rc1` 升级/降级矩阵。GA
  `1.0.0` 包上复跑 preview.2 → 1.0.0 → preview.2 → 1.0.0 → 卸载 →
  1.0.0，并重启检查自启/权限，矩阵与重启检查均 `FAIL=0`。
- **W-028**：2 h mock soak、25/25 故障注入（含 4 个图形 VM 场景：真实
  S3、音频热插拔、实时 IBus 焦点、听写中 kill daemon）；GA 包上图形套件
  复跑 4/4、34 checks、S3 5.27 s。ADR-017 加速 soak PASS：7,200.2 s、
  43,220 cycles、RSS +0.24%、fd/线程 +0、lifecycle PASS；8 h 墙钟未直接
  测量，按 ADR-017 披露。
- **W-030**：两次干净构建 SHA-256 一致、SBOM、provenance、分离签名与
  篡改失败关闭（预览密钥）；GA 信任锚固定已实现。按 B-009 生成项目 GA
  密钥 `7B4E482A…`，`release-check.sh --ga` 在最终制品上 PASS（可复现
  重建仍为 `474c295b…`，错误/缺失指纹失败关闭）。该密钥是本机项目信任
  锚，不是 HSM/外部 CA/第三方公证。
- **W-031**：HQ TTS 资源/停止/10 句无孤儿；HQ 首包未达标，按下述限制
  披露。

## 已知限制

- **W-009 真人 CER 已执行，但范围有限**：ASCEND 20 条真人录音
  （10 中文 / 5 英文 / 5 中英混合，5 位说话人）在 GA 二进制上测得
  二次识别 CER **7.85%**、流式 CER 35.76%、RTF 0.042、峰值 RSS 635 MiB。
  语料是香港中英双语自发对话，英文子集只有 49 个参考词，且全部为安静
  近讲录音；这些数字不构成对普通话/英语通用准确率的承诺。报告与许可见
  `framework/evidence/W-009/`。
- **8 h 墙钟长稳未直接测量**：ADR-017 以 2 h 连续、43,220 cycles（8 h
  等效循环量）替代；资源、lifecycle 与墙钟连续性 PASS，但纯时间型退化
  （定时器、缓存过期、长时间时钟漂移）和真实 GPU 长时间 VRAM 增长未被
  这次 mock soak 直接覆盖，VRAM 增长仍为 `NOT_RUN`。
- **v1.0.0 冻结制品已由 1.0.1 取代**：v1.0.0 的包内 README 含本地路径、
  `Maintainer` 占位地址与过期“W-032 待通过”表述；1.0.1 重切已修复。
  v1.0.0 不作为分发资产，GA 门禁证据仍作为 1.0.1 的基线。
- **HQ TTS 首包未达 2 s**：Qwen3-TTS HQ one-shot 实测 14.7–15.1 s；
  `high` 保持非默认档，`auto` 只在预检通过时选择 HQ，降档会输出可见
  事件。默认的 Kokoro `balanced` 档满足首包预算。
- **真实内网 ModelScope 镜像未实测**：公开 ModelScope 传输、离线 bundle
  与 SHA-256 校验已通过；内网镜像仍为 `NOT_RUN`。
- **GA 签名密钥仪式**：GA 制品由 B-009 定义的项目 GA 密钥
  `7B4E482A…` 签名；公钥与固定指纹已入库，预览密钥被拒绝。该密钥是本机
  生成的项目信任锚，不是 HSM、外部 CA 或第三方公证，不能证明独立第三方
  信任。
- **朗读不读取任意选区**：托盘只提供 `Read latest transcript`，不提供
  读取任意选区的菜单项；后者未实现，也不使用剪贴板。

## 升级与回滚

- 从 `0.2.0-preview.2` 升级：直接安装 `wrone_1.0.1_amd64.deb`。配置与
  模型保留；`[hotkeys]` 表会被忽略，不再有全局快捷键。
- 从 `1.0.0` 或 `1.0.0~rc1` 升级：同一路径；W-025 已验证真实 RC
  升级/降级矩阵，W-032 已在正式 `1.0.0` 包上复跑。`1.0.1` 只改包
  元数据/文档，配置与模型保留。
- 回滚：停止并禁用 `wrone-tray.service` / `wrone-daemon.service`，安装
  上一版 `.deb`，或运行 `scripts/uninstall-user.sh` 后重装。卸载保留
  `~/.config/wrone/` 与 `~/.local/share/wrone/models/`。

## 隐私

- 默认不记录音频、转写全文或 prompt；日志只记录长度、耗时、状态和
  错误码。
- IPC runtime 目录 0700，socket/pid 0600；配置 0600；TTS 缓存目录 0700、
  文件 0600。
- `llama-server` 只绑定 `127.0.0.1`，使用随机端口和每次启动的 API key。
- `privacy.retain_history=false` 不保留历史；`Read latest transcript`
  使用最近一次提交文本，仅内存、不落盘、不写日志，重启即失。
- 模型资产不入 Git；缺失或 SHA-256 不匹配时显式失败，不回落到云端。

## 证据

- GA 门禁与残余：`framework/evidence/W-032/`
- 聚焦听写：`framework/evidence/W-023/`、`W-034/`
- 设置/托盘/可访问性：`framework/evidence/W-024/`
- 登录/自启/升级/journal：`framework/evidence/W-025/`
- 长稳/故障注入：`framework/evidence/W-028/`
- 模型获取：`framework/evidence/W-029/`
- 签名/可复现：`framework/evidence/W-030/`
- HQ TTS 预算：`framework/evidence/W-031/`
- 供应链：`framework/evidence/W-026/`
