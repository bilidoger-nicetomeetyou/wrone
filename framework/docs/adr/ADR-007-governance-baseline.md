# ADR-007：治理基线（冻结面、ADR、任务卡、证据）

- 状态：Accepted
- 日期：2026-10-30
- 决策者：ARCH、QA
- 关联冻结面：F-10

## 背景

多 Agent 并行开发需要共同的质量契约，否则会出现跨模块改动、静默跳过测试、证据缺失。

## 决策

- 采用 naoacrtoc 体例：冻结面 `F-xx`、ADR、任务卡状态机、`STATUS.yaml`、证据目录。
- 任务卡状态：`DRAFT → READY → IN_PROGRESS → REVIEW → DONE`；失败回 `BLOCKED`。
- 每张卡必须有：范围、非范围、触达文件、验收断言、验证命令、证据路径。
- `NOT_RUN` 不得写 `PASS`；证据必须包含命令、退出码、关键输出。
- 每名 Agent 在独立 git worktree 工作，只改自己拥有的模块；合并由 ARCH 执行。
- 质量门禁 G0..G5 见 `framework/freeze/FROZEN-baseline.yaml`。

## 后果

- 任何冻结面变更需要 ADR 与双签。
- 任务卡与 `STATUS.yaml` 由 ARCH 统一维护，Agent 只写自己的证据目录，避免合并冲突。
- CI 与本地使用同一组命令，保证可复现。
