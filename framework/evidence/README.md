# 证据目录规范

每张任务卡一个目录：`framework/evidence/<W-xxx>/`。

## 必需内容

- `README.md`：卡片、结论（PASS/FAIL/NOT_RUN）、环境、日期、命令入口。
- `verify-<timestamp>.log`：`scripts/verify-card.sh` 生成的原始日志。
- 关键输出：`*.json`、`*.txt`、`*.png`（截图）、`*.wav` 元信息（不要提交大 WAV）。
- 可选 `verify.sh`：卡片专属验证逻辑，优先于任务卡中的通用命令。

## 结论规则

| 标记 | 含义 |
|---|---|
| `PASS` | 命令退出码 0，且断言逐条核对 |
| `FAIL` | 命令非 0，或断言不成立 |
| `NOT_RUN` | 环境不具备（无显示、无麦克风、无模型）；必须写原因与后续动作 |

禁止：

- 把 `NOT_RUN` 写成 `PASS`。
- 删除失败日志后重跑冒充首次通过。
- 提交模型权重、大体积音频、API key、转写全文。

## 命名

```text
framework/evidence/W-005/
├── README.md
├── verify-20261030-221500.log
├── introspect.txt
└── gnome-commit.txt
```
