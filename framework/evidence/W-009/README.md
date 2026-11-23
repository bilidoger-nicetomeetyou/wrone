# W-009 ASR 质量证据（真人 CER / RTF / RSS）

- 结论：**PASS**（2026-11-21）
- 被测制品：`dist/wrone_1.0.0_amd64.deb`，`wrone 1.0.0`，
  二进制 SHA-256 `b527b3c182153573dcf1d7e9c6d4808ad8d33011ef12d1027d1b5ac200ee7f3c`
- 语料：ASCEND test+validation 20 条真人录音（10 中文、5 英文、5 中英混合，
  5 位说话人，每人 4 条）
- 证据：`cer-report.json`、`cer-report.md`、`cer-results.jsonl`、
  `corpus-manifest.toml`、`corpus/`
- 门禁：`bash framework/evidence/W-009/verify.sh` → `PASS=6 FAIL=0`

## 结论数字

| 集合 | 条数 | 参考 token | 流式 CER | 二次识别 CER | RTF 均值 | RTF 最大 | 二次识别均值 | 峰值 RSS |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| all | 20 | 344 | 35.76%（123/344） | **7.85%（27/344）** | 0.042 | 0.045 | 151 ms | 635 MiB |
| zh | 10 | 203 | 32.02%（65/203） | 4.93%（10/203） | 0.042 | 0.045 | 148 ms | 632 MiB |
| en | 5 | 49 | 57.14%（28/49） | 22.45%（11/49） | 0.042 | 0.043 | 146 ms | 631 MiB |
| mixed | 5 | 92 | 32.61%（30/92） | 6.52%（6/92） | 0.042 | 0.043 | 163 ms | 635 MiB |

- 二次识别整体 CER 7.85%，不劣于流式 35.76%（卡内断言 4）。
- RTF 均值 0.042，远低于实时；峰值 RSS 635 MiB（含流式 + SenseVoice 两套模型）。
- 这些数字只描述该语料，不是对全部中文/英文说话人的泛化声明。

## 语料来源与许可

- 数据集：ASCEND: A Spontaneous Chinese-English Dataset for Code-switching
  in Multi-turn Conversation（LREC 2022，arXiv:2112.06223）。
- 下载：<https://hf-mirror.com/datasets/CAiRE/ASCEND>，`main/test-*` 与
  `main/validation-*` parquet。
- 固定分片 SHA-256：
  - test：`a4c81d2b5ed6124f052089a695972808c16e0ce0c365ec9773c5d1a8fcf043a7`
  - validation：`3bdec53d2abfd3dd4f0d86a6df4e27e60f20660edc9b66055ae0ef8ec05cf7e2`
- 许可：CC-BY-SA-4.0。音频仅作为可复现评测 fixture，不是 Wrone 产品的一部分，
  不受 Wrone 代码许可覆盖；完整署名与许可文本见 `corpus/LICENSE-ASCEND.md`。
- 音频未做重录、裁剪、降噪或 TTS 合成；`build-corpus.py` 按固定 ID 从 parquet
  取出原始 WAV 字节，并逐一校验时长与 16 kHz 单声道。

## 选取方法

`build-corpus.py` 中固定了 20 个 `(split, id, speaker)`：

- 10 条 `zh`：speaker 3/7/12/17/20 各 2 条；
- 5 条 `en`：speaker 3/7/12/17/20 各 1 条；
- 5 条 `mixed`：speaker 3/7/12/17/20 各 1 条；
- 约束：2.2–6.5 s、无 `[UNK]`、参考文本至少 6 个非空白字符。

这样避免某一位说话人主导整体 CER，同时保留 ASCEND 的自发对话与中英混读特征。

## 指标定义

- CER：单位代价 Levenshtein（插入/删除/替换）。中文按字切分，英文按词切分；
  NFKC、转小写、去标点；连续单字母词按拼写缩写合并（`i s m` → `ism`）。
- 参考 token 数：344（中文 203 字 + 英文/混合 141 个词/字）。
- RTF：`wrone transcribe` 报告的流式解码时间 / 音频时长。
- RSS：`wrone transcribe` 报告的 `peak_rss_kb` 最大值。
- 聚合方式：按参考 token 加权，不是“每条 CER 的算术平均”。

## 与任务卡的差异（显式记录）

W-009 卡片原写 `wrone-cli bench asr --manifest`。该子命令未实现，因为
`wrone-cli` 是 GA 制品的一部分：新增子命令会改变 `.deb`，使已完成的
可复现构建、GA 图形矩阵、W-025 升级矩阵与签名证据全部失效，需要重跑整条
发布链。为避免为了评测工具而重建产品，本卡改用独立证据脚本
`run-cer.py`：它逐条调用**已发布**的 `wrone transcribe`，读取同一组
流式/二次识别/RTF/RSS 字段，并在 `verify.sh` 中检查卡片断言 1–5。

这是范围替换，不是阈值放宽：清单缺失/越界仍报错；Levenshtein 仍有
插入/删除/替换单测；报告仍包含两遍识别、RTF、RSS；20 条语料与
“二次识别不劣于流式”仍由门禁强制。若未来把 `bench asr` 加入产品，
可以直接复用本目录的清单与报告格式。

## 复现

```bash
# 1. 下载两个固定 parquet 分片（需要网络；不在默认构建中）
curl -L -o /tmp/ascend-test.parquet \
  https://hf-mirror.com/datasets/CAiRE/ASCEND/resolve/main/main/test-00000-of-00001.parquet
curl -L -o /tmp/ascend-validation.parquet \
  https://hf-mirror.com/datasets/CAiRE/ASCEND/resolve/main/main/validation-00000-of-00001.parquet

# 2. 重建 20 条语料（需要 pyarrow；仅证据脚本使用）
python3 -m venv /tmp/w009-venv
/tmp/w009-venv/bin/pip install pyarrow
/tmp/w009-venv/bin/python framework/evidence/W-009/build-corpus.py \
  --test-parquet /tmp/ascend-test.parquet \
  --validation-parquet /tmp/ascend-validation.parquet \
  --out-dir framework/evidence/W-009

# 3. 在已解包的 GA 制品上跑门禁
bash framework/evidence/W-009/verify.sh
```

模型路径默认是
`~/.local/share/wrone/models/asr-streaming-zipformer-bilingual-zh-en` 与
`~/.local/share/wrone/models/asr-sensevoice-small-int8`；可用
`WRONE_ASR_TEST_DIR` / `WRONE_ASR_FINAL_DIR` 覆盖。模型缺失时脚本打印
`NOT_RUN`，不会伪造 PASS。

## 限制

- 语料是香港中英双语自发对话：中文带港台口音与口语重复，英文含大量
  filler；不能外推为普通话/英语的通用准确率。
- 英文子集只有 49 个参考词，1 个词错误约移动 2 个百分点；5 条英文只是
  冒烟边界，不是稳定估计。
- 每位说话人只有 4 条，且同一说话人来自同一段对话；结果按 token 加权，
  长句影响更大。
- 20 条全部是安静室内近讲录音，不覆盖远场、噪声、重叠说话。
- 报告是单次运行；RTF/RSS 会随宿主负载小幅波动，复跑以 `cer-report.json`
  为准。
