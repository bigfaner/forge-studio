# Studio 规格详情与任务详情弹窗

档位：ui / internal-api / function（任务档位须为其子集）

落地手册：[design/ui-usage.md](design/ui-usage.md)；公共层见 [studio-shell-common/design/ui-usage.md](../studio-shell-common/design/ui-usage.md) §0（翻译层）、§3（公共弹窗、修订记录卡、节点弹窗两型）、§4（左树）、§5（连线画布 / 悬浮高亮 / DAG 几何，悬浮规则正本）；里程碑视图的悬浮应用见 [studio-roadmap-xray/design/ui-usage.md §1](../studio-roadmap-xray/design/ui-usage.md)；契约：[../forge-studio/design/project-management.md](../forge-studio/design/project-management.md)。

## Goals

1. G1 规格详情四视图
   - AC: 按下方「区块清单」逐行验收：每行有一张 1600 宽走查截图且与原型一致（ui）
   - AC: 三栏 224 / 1fr / 310（左树复用 shell-common）；页头标题 + `slug · 路线图 › 里程碑` + 待验收时「打回」/「✓ 验收通过」；KPI 五格作任务筛选（选中态浅灰下划线不加黑边）；卡头标题随视图切换 + `Segmented`（ui）
   - AC: AC 连线：左 Goal AC 右任务 `1.15fr / 0.95fr`，一条 AC 多条线；`WireCanvas` + shell-common `highlight`（兄弟 = 同 AC 其它任务）（ui）
   - AC: DAG：用 shell-common `common::graph`（DAG 分层：依赖最长路径，同层按前置顺序）；节点 215 宽；边端点错开 26px、终点抬高 7px、带箭头、按前置状态染色；悬浮上下游链染色（ui）
   - AC: 泳道四列（待开始 / 进行中 / 阻塞 / 已完成），卡片用简版 `NodeCard`（无状态 pill、无专家 / 提交行）（ui）
   - AC: 四视图切换与 KPI 筛选按 (view, kpi_filter) 记忆已算结果，不重算 DAG 分层与泳道投影；DAG 与泳道列默认渲染前 20 个节点，超出「展开更多」逐批放量（ui）
   - AC: 数据经读模型 spec_detail_card（read-faces api-usage §5.1）一次调用（含 AC 证据、任务集、Bug 卡、修订记录、检查点）；落地前过渡为 query_spec（goals / acProjection / latestReviews / transitions）与 query_impl_checkpoints（internal-api）
2. G2 AC 证据
   - AC: 按 Goal 分块，每条 AC 行下按任务分组：任务 pill（可点 → 流转弹窗）+ 提交哈希 + gate + 该任务的证据 chip + 欠账 pill；AC 状态点 = 全部命中任务最新结算的聚合；不显示「检视」（ui）
   - AC: AC 状态聚合纯函数：给定命中任务的最新结算列表，全部 success 且该条 met → 达标，任一未达 → 未达标，零命中 → 无任务数据（function）
   - AC: 证据 chip → shell-common `DocSequenceDialog`，序列 = 该 AC 全部任务的产物并集，元信息含关联 AC 与关联任务（ui）
3. G3 修订记录、Bug 卡与右栏
   - AC: 修订记录卡用 shell-common `HistoryCard`；四视图卡与修订记录卡之间有「Bug」卡（该 Spec 有 Bug 时，行点击开 Bug 详情弹窗（复用 studio-project-ledger 的弹窗，本页不另实现））（ui）
   - AC: 右栏：slug + 状态 pill；标题 / 里程碑 / 档位 `TierChip` / AC 达标比；检查点指标（中文：检查点 / 任务数 / 提交数 / 修复数 / 证据欠账）；文档清单只含规格与设计，点击开文档序列弹窗；不设「一键验收」（ui）
4. G4 任务详情弹窗
   - AC: shell-common `DetailDialog(wide)` 宽 800：头部任务 slug#local_id + 状态 pill + ×，下一行标题；无 footer（ui）
   - AC: 元信息两列，字段中文并齐 forge-task 内核 `query_task`（`QueryInclude` 四节：prerequisites / waiting_on_me / records / sessions）：任务标识、所属 Spec、专家、交付档位、优先级、复杂度、修复来源、挂接会话数、实际耗时、创建 / 更新时间；不显示 task_type（ui/internal-api）
   - AC: 正文九段有则显示：任务简报、验收标准（回查 Goal AC）、范围（新建 / 修改 / 删除）、上下文、依赖关系（前置任务 / 后继任务，可点）、最近结算、运行证据、挂接会话、最下方「修订记录」（ui）
   - AC: 数据经内核 `query_task` 与最近一条 settlement（task_settlements seq 最大）取得（internal-api）
5. G5 走查
   - AC: release 构建 1600 宽截图覆盖区块清单全部行；夹具经生产写径构造（shell-common G8），页面经真实读面装配；偏差项记录并修复后复验（ui）

## 区块清单（验收逐行打勾，每行一张截图）

| 区块 | 手册节 | 截图场景 |
|---|---|---|
| 页头 + KPI 筛选（默认 / 选中） | §3 | detail-head / detail-kpi-active |
| AC 连线 + 悬浮态 | §3.1 | detail-aclink / detail-aclink-hover |
| AC 证据（多任务分组） | §3.2 | detail-evidence |
| DAG + 悬浮态 | §3.3 | detail-dag / detail-dag-hover |
| 泳道 | §3.4 | detail-swimlane |
| Bug 卡 / 修订记录卡 | §3.5–3.6 | detail-bugs / detail-history |
| 右栏 | §3.7 | detail-inspector |
| 任务详情弹窗 | §4 | detail-task-dialog |
