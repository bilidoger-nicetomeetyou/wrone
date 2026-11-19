# W-032 独立 SEC 复阅 — ARCH 决定

- 决定：**ACCEPTED WITH RESIDUALS**
- 复阅报告：`framework/evidence/W-032/sec-review.md`
- 复阅者：DeepSeek V4.1 Flash Free（OpenCode，非作者）
- 复阅目标：`fafb51ef0d79d607bc20c0d75ffd89acef4fd876`
- 决定日期：2026-11-19
- 决定人：ARCH（acting；项目所有者可在 tag 前否决）
- 适用范围：安全复阅阻断项，不替代 W-032 的其余发布门禁

GA-BLOCKING: none

## 依据

1. 复阅报告对 F-01/F-02/F-03/F-04/F-06/F-07/F-13、IPC 权限与
   ADR-013 焦点排除逐条给出 PASS；未发现会阻断 GA 的**产品代码**漏洞。
2. Medium M-1（GA 签名信任锚从被签名的 `dist/` 包内读取）已修复：
   - `framework/evidence/W-030/verify.sh` 要求签名密钥匹配
     `framework/evidence/W-030/ga-key.fingerprint` 或
     `WRONE_RELEASE_FINGERPRINT`；固定值缺失、不一致或为预览密钥即失败。
   - `framework/evidence/W-032/verify.sh` 用固定指纹回验，并增加“用另一个
     指纹验证必须失败”的负向断言。
   - 一次性 GA 演练钥匙的验证记录见 `m1-pin-test.log`：正确固定值 PASS，
     错误固定值/缺失固定值 FAIL。该钥匙明确标注
     `NOT A TRUST ANCHOR`，未进入正式信任链。
3. Low/Info 项按以下方式接受，不阻断 GA：
   - **L-1** 同 UID IPC 信任边界（W-020 R-01）：socket 0700/0600，无跨用户
     暴露；`SO_PEERCRED` 加固列入 1.0.x。
   - **L-2/L-3** llama 端口/API key 可配置、key 出现在 argv：默认仍是
     随机端口与每次启动生成的 key，且仅绑定 127.0.0.1；已披露。
   - **L-4** TTS 缓存默认开启：缓存文件 0700/0600，可关闭；不是麦克风
     录音，已披露。
   - **L-5** 文档声称存在语音命令解析器：代码中没有该功能，也没有命令
     进入 LLM 的路径；文档修正列入 1.0.x，不构成安全阻断。
   - **L-6** TTS 合成占用 IPC worker：不阻塞 IBus/D-Bus/主线程；`high`
     非默认，HQ 资源证据见 W-031；独立 TTS worker 列入 1.0.x。
   - **L-7** LLM 输出校验允许控制字符：终端输入被 ADR-013 排除，输出仍受
     长度/语言/子序列校验；控制字符过滤列入 1.0.x 并加回归测试。
   - **L-8/L-9** IME 重连退避与未使用的 `privacy.log_transcripts`：可用性/
     界面一致性问题，无当前泄漏；列入 1.0.x。
4. 上述 Low/Info 不改变冻结面 F-01/F-02/F-03/F-04/F-06/F-07/F-13 的
   通过结论；报告中无法独立执行的检查继续记为 `NOT_RUN`，未写成 PASS。

## 条件

- 正式签名前必须提交真实的 GA 公钥指纹
  `framework/evidence/W-030/ga-key.fingerprint`；预览钥匙和一次性演练钥匙
  都不满足该条件（B-009）。
- 本决定只覆盖安全复阅阻断项。W-009 真人 CER、W-028 8 h soak、
  W-025 GA 升级矩阵、W-029 内网镜像和 GA 签名仍是发布门禁的
  `NOT_RUN`，不得因本决定写成 PASS。
- 若在 tag 前修改任何产品代码或签名门禁，必须重新复阅相关部分并重跑
  M-1 负向测试。
