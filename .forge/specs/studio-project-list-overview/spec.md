# Studio 概览页与右栏项目配置

档位：ui / internal-api（任务档位须为其子集）

概览页（ui-design §4.2，布局以 studio-v4 契约为准）与右栏项目配置。ui-design §4.1 项目列表页不在本 spec：已登记项目清单归路线图节点 11「项目与 worktree」，届时在项目切换弹层与概览承载（契约裁决 24）。

前置：`studio-shell-common`（壳、项目切换、面包屑、公共弹窗、左树）；读模型 `overview_summary` / `pending_decisions` / `spec_cards` / `worker_detail`（`studio-read-faces`，落地前过渡为 forge-spec / forge-task 内核读面）；Bug 读面 `list_bugs`（`bug-ledger` 已交付）。落地手册见 [design/ui-usage.md](design/ui-usage.md)。

## Goals

1. G1 概览页中画布
   - AC: 三栏 224 / 1fr / 310，左树复用 shell-common；中画布区块顺序与显示条件：KPI、待裁决（有待裁决才显示）、进行中、规格进度、待修复 Bug；主区宽 < 1120 时右栏隐藏、左树收至 200、KPI 变三列（ui）
   - AC: KPI 五格：待裁决 / 待验收规格 / AC 达标（met/total）/ 未闭环 Bug / 正在执行的任务（运行中/槽位）；五格都是跳转入口——滚动到待裁决区、清里程碑筛选回概览、打开第一条 Roadmap 透视、跳 Bug 台账、滚动到进行中区——悬停显示去向 tooltip；非健康项数字染琥珀或红、否则绿；筛选态数字下浅灰下划线，不加黑边（ui）
   - AC: 待裁决卡：卡头琥珀「● 待裁决 (N)」；每行 阶段 pill + 标题 + 描述 + 参考文件 chip + 动作（核对 AC → 进该 Spec 的 AC 证据视图；验收通过 / 打回 / 批准派生修复卡 / 转中断 → 调对应内核边，成功后 toast）；参考文件 chip → 文档序列弹窗，序列 = 该裁决项全部参考文件（ui）
   - AC: 进行中卡四分段「工人 (n/槽位) / 尝试 (n) / 时间线 / 审计」，默认工人；四类行字段按 design/ui-usage §1.2 ③；工人与尝试行点击 → 右栏切到该工人详情；工人分段空态「空闲」，时间线 / 审计读面未落地前「暂无数据」；列表分页每页 10（ui）
   - AC: 规格进度卡：可按里程碑筛选（卡头带里程碑名与「N 份」），未完成在前、分页；行 = slug + 标题 / 路线图 › 里程碑 或 独立 Spec · 完成/总 任务 · 欠账 N / 迷你进度条 + met/total AC + 状态 pill（可点 → 流转弹窗）；行点击进 Spec 详情（ui）
   - AC: 待修复 Bug 卡：open Bug 前 3 条，行 = BUG-xx + 摘要 / 首发任务 · 报告人 · 前序 / 错误类型 pill + 状态 pill；行点击开 Bug 详情弹窗（复用 studio-project-ledger 的弹窗，本页不另实现）；「全部 (N) ›」跳 Bug 台账；无则「无待修复 Bug」（ui）
   - AC: 数据经读模型一次调用：KPI 与待裁决经 `overview_summary` / `pending_decisions`，规格进度经 `spec_cards`，工人与尝试经 `active_workers` / `list_attempts`；落地前过渡为 forge-spec / forge-task 内核读面（internal-api）
2. G2 右栏
   - AC: 右栏 310 两种态；默认态项目配置（只读）五张卡：产物目录 / 项目专家 / 项目技能 / MCP 服务 / Hook（置最下，只列类型 + 名称）；条目行 名称 + 描述单行省略、tooltip 全文；空列表文案「暂无项目专家 / 暂无项目技能 / 未配置 MCP / 未托管 Hook」，无宿主产物时四卡显示「未识别到支持的宿主应用」；产物目录经 `forge_dirs` 注册表，落点表以 host-descriptions 为单源，只支持三宿主（ui）
   - AC: 点击任一条目 → 宿主条目详情弹窗（`wide` 800 两列元信息：名称 / 类型 / 文件完整路径；头部 `名称 + pill「宿主 · 类别」+ ×`；正文「说明」markdown；无 footer）（ui）
   - AC: 工人态：选中工人后右栏切为「dispatch_events · 专家」+「× 关闭」；键值 状态 / 任务 / 会话号 / 开始时间；「事件流」列表（工具名 + 时间 / stream / 详情块）；数据经 `worker_detail` 读模型，落地前过渡为 dispatch 事件流内核读面（internal-api）
3. G3 走查
   - AC: 按 design/ui-usage.md 区块清单逐行验收（KPI / 待裁决 / 进行中四分段 / 规格进度 / 待修复 Bug / 右栏两态 / 宿主条目弹窗 / 窄屏）：每行一张 1600 宽走查截图且与原型一致；待裁决有数据态与进行中「时间线 / 审计」有数据态在读面落地后补验（ui）
