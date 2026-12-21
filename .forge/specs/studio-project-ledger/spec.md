# Studio Bug 台账页与 Bug 详情弹窗

档位：ui / internal-api（任务档位须为其子集）

Bug 台账页（ui-design §4.10，布局以 studio-v4 契约裁决 9 / 21 为准）与 Bug 详情弹窗。ui-design §4.5 规格列表页、§4.8 任务列表页不在本 spec：原型已重构为概览「规格进度」块与进行中 / 过程记录（契约裁决 25）。Bug 详情弹窗是跨页复用的唯一实现，概览与规格详情的 Bug 卡只引用。

前置：`studio-shell-common`（左树、分页、tooltip、状态流转弹窗、图表包装 `common::chart`）；Bug 读面 `bug_stats` / `list_bugs` / `get_bug`（`bug-ledger` 已交付）。落地手册见 [design/design.md](design/design.md)。

## Goals

1. G1 Bug 台账页
   - AC: 按 design/ui-usage.md 区块清单逐行验收（三图 / 筛选条 / 多选 / 全表两页 / 详情弹窗链根与链中）：每行一张 1600 宽走查截图且与原型一致（ui）
   - AC: 两栏 224 / 1fr；三张分布图 `DonutChart` 230px（按状态：待修复 / 已修复 / 无法复现 / 已关闭；复发链：复发 / 首次登记）与纵向柱图（按错误类型，条数 = 容器宽 ÷ 56 上限 20，`TYPE_PALETTE` 相邻不同色，多出显示「另有 n 类未显示」），0 值不画弧但图例淡显（ui）
   - AC: 点击弧段 / 图例 / 柱形筛选：状态与复发筛选再点取消，类型加入多选并与下拉双向同步，任何点击回第 1 页，选中项高亮其余压暗，tooltip 带百分比（ui）
   - AC: 分布图计数经 `bug_stats` 三组计数一次返回，不以 `list_bugs` 全量聚合（internal-api）
   - AC: 卡头「Bug 列表」+「共 N 条」（按当前筛选）；筛选条：状态分段（全部 / 待修复 / 已修复 / 无法复现 / 已关闭）、错误类型多选（面板等宽按钮、首项「全部」、勾选即生效，按钮文案放得下全列、放不下「等 n」）、「仅看复发链 (n)」、搜索框 220px（ui）
   - AC: 全表 DataTable 表头中文：编号 / 摘要 · 首发任务 · 疑似位置 / 错误类型 / 状态 / 前序 Bug / 报告人 / 提交哈希；最大高 460 表头固定，每页 10 拉取，未闭环在前，行点击开 Bug 详情；筛选无命中文案「无匹配 Bug」，整页空态「没有登记过缺陷——登记第一笔」（ui）
   - AC: 数据经内核 `list_bugs`（status / search / offset / limit），排序由内核承担 UI 不重排（internal-api）
2. G2 Bug 详情弹窗
   - AC: `DetailDialog(wide)` 宽 800 无 footer：头「BUG-xx · 错误类型」+ 状态 pill + ×，标题行 = 摘要；元信息中文（错误类型 / 首发任务 / 疑似位置 / 前序 Bug / 报告人 / 修复人 / 提交哈希 / 分支 / 登记时间 / 更新时间），前序 Bug 可点、同弹窗换目标，链根显示「无 · 链根」，首发任务可点 → 任务详情弹窗（由 studio-spec-detail 承接，弹窗落地前不响应）；正文七段（Bug 描述 / 复现步骤 / 预期行为 / 实际行为 / 修复方案 / 未解决原因 / 探针报告）有则显示（ui）
   - AC: 数据经 `get_bug` 含复发链上下文（chronological entries、root bug_id、chain length），只在点开时调用（internal-api）
