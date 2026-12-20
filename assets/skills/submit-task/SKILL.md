---
name: submit-task
description: submit_task 结算的字段填写判断：summary、key_decisions、ac_results、证据两形与欠账、blocked 三步。何时用：准备调用 submit_task、拿不准字段怎么填时。
---

# submit-task（结算字段指南）

本技能只讲字段填写判断；调用格式以工具为准——**先 `submit_task(preflight: true)` 取本卡骨架与校验结果，再按本技能填判断性字段**。回合收尾义务由工作纪律承载，此处不重复。

## 调用次序

1. `submit_task(preflight: true, …)`：工具按本卡定义返回含 AC 条数与档位的最小合法骨架、逐字段校验结果，不落账。
2. 按下面各节填 `summary` / `key_decisions` / `ac_results[].evidence` / 证据，其余字段照骨架。
3. 正式提交；被拒时按回显的修法改，不凭猜测试第二轮。

## summary

一句话结果：做了什么、结果如何。files 声明了 created/modified 时必须先完成 git 提交并在结算里附 commit_hash。

## key_decisions

从 summary 拆出的关键决策：取舍、假设、降级。每条独立可读，只写结论，不写过程叙事。

## ac_results

与任务定义的验收条件同数同序（骨架已按条数生成），逐条给判断：

- `met=false` 会被拒收；任何裁剪都不得省略条目。
- evidence 一行证据（测试/命令 + 结果）；长输出先落盘，只给文件路径。

## 证据：两形与欠账

- `evidence`（当场交付）：`face` 取 ui 或 public-api；`artifacts` 列真实存在的产物路径（截图/trace/日志/测试文件）；`tiers` 按任务档位——function 给 unit 路径、internal-api 给 integration 路径、ui/public-api 由 artifacts 承载 e2e 证据；tiers 里的每个路径必须出现在 artifacts。各档最小形态：
  - internal-api：`{ artifacts: ["tests/xxx.rs"], tiers: { integration: ["tests/xxx.rs"] } }`（同一路径两处都列，不要只写 tiers）
  - function：`{ artifacts: ["src/xxx.rs"], tiers: { unit: ["src/xxx.rs"] } }`
  - ui：`{ face: "ui", artifacts: ["<截图或报告路径>"] }`；public-api 同理换 face
  - chore / docs：不传 evidence
- `evidence_debt`（欠账）：只对界面（ui）与对外接口（public-api）两档任务开放，其余档位必须当场附 evidence。欠账当场结算并自动派生依赖的补测任务，不阻塞本次结算。

## blocked 三步

受阻时按固定次序：

1. 先把过质量门的完成部分 git commit（消息带任务键，不含过程文件）。
2. 把「已完成（含 commit hash）／进行中／待办」覆盖写入任务目录的 resume.md，只保留最新状态。
3. 以 `result=blocked` 结算，附 commit hash 与剩余范围描述；`blocked.reason` 非空并写明根因分类。
