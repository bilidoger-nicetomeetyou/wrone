# 需求基线（PROJECT-000）

## 功能需求

| id | 需求 | 验收 |
|---|---|---|
| R-01 | 焦点触发听写 | Wrone 为当前 IBus 输入法时，任意应用的可编辑输入框聚焦即开始；密码/PIN/终端排除 |
| R-02 | 焦点输入框实时 preedit | partial 延迟可感知地低；停止后清空 |
| R-03 | 高质量 final | 流式 + SenseVoice 二次识别；失败回退流式 |
| R-04 | LLM 润色 | 标点/断句/去口水词；超时回退原文 |
| R-05 | 朗读选区/最近听写 | Kokoro 默认；HQ 可选；可停止 |
| R-06 | 模型管理 | 导入/校验/许可证；不复制大文件进 Git |
| R-07 | 设置持久化 | 设备、档位、隐私开关 |
| R-08 | 托盘状态 | 7 个状态可见；菜单可操作 |
| R-09 | 打包安装 | `.deb` + 用户级安装；systemd user unit |

## 非功能需求

| id | 需求 | 预算 |
|---|---|---|
| N-01 | ASR 实时率 | RTF ≤ 0.5（CPU） |
| N-02 | 二次识别 | ≤800ms（balanced）/ ≤1200ms（high） |
| N-03 | LLM 润色 | p95 ≤ 900ms（本地 0.6B；ADR-010 修订，原 500ms） |
| N-04 | TTS 首包 | Kokoro ≤800ms；HQ ≤2s |
| N-05 | 停止朗读 | ≤200ms |
| N-06 | 内存 | 轻量档 RSS <3GB；高质量档 <10GB |
| N-07 | 显存 | 默认 <2GB；HQ 档 <4GB |
| N-08 | 隐私 | 默认不落盘音频/全文/prompt |
| N-09 | 可用性 | LLM/二次 ASR 故障不阻断提交 |

## 约束

- Ubuntu 26.04 / GNOME 50 Wayland / IBus 1.5.34。
- 无 sudo；有 `pkg-config`、GTK4 4.22.4、libadwaita 1.9.1 开发头文件；
  无 dbus/asound 开发头文件（2026-11-10 实测）。
- 音频只用 `pw-record`/`pw-play`；IBus 用纯 Rust `zbus`。
- 模型不入 Git；默认 ModelScope 源。

## 明确不做

- 云端 ASR/TTS、系统 TTS 静默回落。
- 通用语音助手、工具调用、联网检索。
- 声音克隆、移动端、Windows/macOS。
- GNOME Shell 悬浮波形（v1）。
