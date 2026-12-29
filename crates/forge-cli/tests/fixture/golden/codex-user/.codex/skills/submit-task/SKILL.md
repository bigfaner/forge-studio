---
name: submit-task
description: submit_task 结算的字段填写判断：summary、key_decisions、ac_results、证据两形与欠账、blocked 三步。何时用：准备调用 submit_task、拿不准字段怎么填时。
---

# submit-task（结算字段指南）

本技能只讲字段填写判断；调用格式以工具为准——**先 `mcp__forge__submit_task(preflight: true, result: …)` 取本卡该结果形态的骨架与校验结果，再按本技能填判断性字段**。回合收尾义务由工作纪律承载，此处不重复。

## 调用次序

1. `mcp__forge__submit_task(preflight: true, result: "<success|blocked>", …)`：工具按本卡定义与本卡档位返回该形态的最小合法骨架（字段、条数、证据形态）和逐字段校验结果，不落账。
2. 按下面各节填 `summary` / `key_decisions` / `ac_results[].evidence` 等判断性内容；骨架给的字段形态照抄，不自创。
3. 正式提交；被拒时按回显的修法改，不凭猜测试第二轮。

## summary

一句话结果：做了什么、结果如何。files 声明了 created/modified 时必须先完成 git 提交并在结算里附 commit_hash。

## key_decisions

从 summary 拆出的关键决策：取舍、假设、降级。每条独立可读，只写结论，不写过程叙事。

## ac_results

与任务定义的验收条件同数同序（骨架已按条数生成），逐条给判断：

- `met=false` 会被拒收；任何裁剪都不得省略条目。
- evidence 一行证据（测试/命令 + 结果）；长输出先落盘，只给文件路径。
- 每条 AC 的判定必须真实对应实测，不为凑绿标 met。

## 证据：两形与欠账

- `evidence`（当场交付）：路径必须是真实存在的产物（截图/trace/日志/测试文件）；本卡档位对应的形态以 preflight 骨架为准，不自拼。
- `evidence_debt`（欠账）：只对界面（ui）与对外接口（public-api）两档任务开放，其余档位必须当场附 evidence。欠账当场结算并自动派生依赖的补测任务，不阻塞本次结算。
- 判断要点：证据要能独立证明对应 AC——测试路径须覆盖被测面，截图须来自真实运行；不确定是否够格时按「评审只凭这条证据能否判定」自问。

## blocked 三步

受阻时按固定次序：

1. 先把过质量门的完成部分 git commit（消息带任务键，不含过程文件）。
2. 把「已完成（含 commit hash）／进行中／待办」覆盖写入任务目录的 resume.md，只保留最新状态。
3. 以 `result=blocked` 结算（骨架取 `preflight: true, result: "blocked"`），附 commit hash 与剩余范围描述；`blocked.reason` 非空并写明根因分类。
