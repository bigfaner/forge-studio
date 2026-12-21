# Studio 项目台账页：规格列表、任务列表与 Bug 台账

档位：ui / internal-api（任务档位须为其子集）

台账三页：规格列表（ui-design §4.5）、任务列表（§4.8）、Bug 台账（§4.10）与 Bug 详情弹窗。规格详情（§4.6）与任务详情浮层（§4.9）归 `studio-spec-detail`，路线图与里程碑（§4.7）归 `studio-roadmap-xray`——本页的行点击只发 `NavTarget`，页面间零依赖。

前置：`studio-shell-common`（左树、分页、tooltip、状态流转弹窗、图表包装 `common::chart`）；Bug 读面 `bug_stats / list_bugs / get_bug`（`bug-ledger` 已交付）；规格卡片读模型 `spec_cards`（`studio-read-faces`，落地前过渡为 `list_specs`）。落地手册见 [design/design.md](design/design.md)。

## Goals

1. G1 规格列表页（ui-design §4.5）
   - AC: 两栏 224 / 1fr（左树复用 shell-common）；主区上部状态筛选胶囊行（草稿 / 待评审 / 已批准 / 实现中 / 待验收 / 已完成 / 已废弃，各带计数，「待评审」「待验收」琥珀计数，其余中性）+ 搜索框；下部数据表格：规格名 / 状态 / 目标数与判据达成比 / 所属路线图 · 里程碑 / 最近复核时间；空态「该项目还没有规格——创建第一个规格」（ui）
   - AC: 数据经读模型 `spec_cards`（read-faces api-usage §2.7）一次调用，筛选与分页在读模型内；落地前过渡为 forge-spec `list_specs`（internal-api）
   - AC: 行点击进入规格详情（页面由 studio-spec-detail 承接，本页只发 `NavTarget`，详情页落地前回概览）；右键菜单提供人专边流转（验收完成 / 废弃 / 恢复），经 shell-common 状态流转弹窗（ui）
2. G2 任务列表页（ui-design §4.8）
   - AC: 上部筛选（状态八值胶囊 + 关键词）；下部数据表格：任务标题 / 状态 / 所属容器 / 依赖数 / 结算门结果 / 检查点数 / 最近结算时间；「阻塞」「挂起」「已中断」行首琥珀 / 红点字形，等待回答的任务给琥珀问号；空态「该项目还没有任务」；可带容器筛选进入（ui）
   - AC: 选中行下方展开结算记录区（四道门结果、判据逐项闭环、审计记录尾部若干行）与依赖区（前置 / 后继列表，成环拒绝时展示完整环路径），「记录 / 依赖」标签页切换（ui）
   - AC: 数据经 forge-task 内核读面（`list_tasks` / `query_task`）读取，排序与分页由内核承担，UI 不重排（internal-api）
   - AC: 行点击打开任务详情浮层（由 studio-spec-detail 承接，本页只发 `NavTarget`，浮层落地前不响应并留痕）（ui）
3. G3 Bug 台账页（ui-design §4.10）
   - AC: 按 design/ui-usage.md 区块清单逐行验收（三图 / 筛选条 / 多选 / 全表两页 / 详情弹窗链根与链中）：每行一张 1600 宽走查截图且与原型一致（ui）
   - AC: 两栏 224 / 1fr；三张分布图 `DonutChart` 230px（按状态：待修复 / 已修复 / 无法复现 / 已关闭；复发链：复发 / 首次登记）与纵向柱图（按错误类型，条数 = 容器宽 ÷ 56 上限 20，`TYPE_PALETTE` 相邻不同色，多出显示「另有 n 类未显示」），0 值不画弧但图例淡显（ui）
   - AC: 点击弧段 / 图例 / 柱形筛选：状态与复发筛选再点取消，类型加入多选并与下拉双向同步，任何点击回第 1 页，选中项高亮其余压暗，tooltip 带百分比（ui）
   - AC: 分布图计数经 `bug_stats` 三组计数一次返回，不以 `list_bugs` 全量聚合（internal-api）
   - AC: 卡头「Bug 列表」+「共 N 条」（按当前筛选）；筛选条：状态分段（全部 / 待修复 / 已修复 / 无法复现 / 已关闭）、错误类型多选（面板等宽按钮、首项「全部」、勾选即生效，按钮文案放得下全列、放不下「等 n」）、「仅看复发链 (n)」、搜索框 220px（ui）
   - AC: 全表 DataTable 表头中文：编号 / 摘要 · 首发任务 · 疑似位置 / 错误类型 / 状态 / 前序 Bug / 报告人 / 提交哈希；最大高 460 表头固定，每页 10 拉取，未闭环在前，行点击开 Bug 详情；筛选无命中文案「无匹配 Bug」（ui）
   - AC: 数据经内核 `list_bugs`（status / search / offset / limit），排序由内核承担 UI 不重排（internal-api）
4. G4 Bug 详情弹窗
   - AC: `DetailDialog(wide)` 宽 800 无 footer：头「BUG-xx · 错误类型」+ 状态 pill + ×，标题行 = 摘要；元信息中文（错误类型 / 首发任务 / 疑似位置 / 前序 Bug / 报告人 / 修复人 / 提交哈希 / 分支 / 登记时间 / 更新时间），前序 Bug 可点、同弹窗换目标，链根显示「无 · 链根」，首发任务可点发 `NavTarget`；正文七段（Bug 描述 / 复现步骤 / 预期行为 / 实际行为 / 修复方案 / 未解决原因 / 探针报告）有则显示（ui）
   - AC: 数据经 `get_bug` 含复发链上下文（chronological entries、root bug_id、chain length），只在点开时调用（internal-api）
