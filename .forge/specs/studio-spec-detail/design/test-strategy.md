# 测试策略：Studio 规格详情与任务详情弹窗（studio-spec-detail）

function 档含一条本 spec 专属纯函数（AC 状态聚合）。验证层：function → 单元，internal-api → 集成，ui → e2e 走查（1600×900）。

## 1. 按 AC 档位的验证方式表

| AC（前 20 字） | 档位 | 验证层 | 具体断言 |
|---|---|---|---|
| 按「区块清单」逐行验收… | ui | e2e 走查 | §4 场景对应区块清单 8 行，每行 1600 宽截图 |
| 三栏 224 / 1fr / 310；页头… | ui | e2e 走查 | detail-head：ExpectWidth 224/310 + Snapshot（标题、slug·路线图›里程碑、待验收夹具的打回/验收按钮） |
| KPI 五格作任务筛选… | ui | e2e 走查 | detail-kpi-active：KPI 点击 → ExpectState 筛选 state 变化 + Snapshot（选中态浅灰下划线 ProbePixel） |
| AC 连线：左 Goal AC 右任务… | ui | e2e 走查 | detail-aclink：Snapshot（1.15fr/0.95fr、一条 AC 多线）；detail-aclink-hover：Hover 任务卡 → 兄弟（同 AC 其它任务）同亮 Snapshot |
| DAG：用 common::graph… | ui | e2e 走查 | detail-dag / detail-dag-hover：Snapshot（215 宽节点、端点错开、箭头、前置状态染色）；hover 上下游链染色 |
| 泳道四列… | ui | e2e 走查 | detail-swimlane：Snapshot（四列、简版 NodeCard 无状态 pill——try_find 状态 pill None） |
| 数据经 query_spec 四节与… | internal-api | 集成 | 临时库 → query_spec（goals/acProjection/latestReviews/transitions）断言四节结构；query_impl_checkpoints 断言容器指标 |
| AC 证据：按 Goal 分块… | ui | e2e 走查 | detail-evidence：Snapshot（任务 pill、提交哈希、gate、证据 chip、欠账 pill）；任务 pill 点击 → ExpectState 流转弹窗 |
| AC 状态聚合纯函数… | function | 单元 | 见 §2 |
| 证据 chip → DocSequenceDialog… | ui | e2e 走查 | detail-evidence chip 点击 → Snapshot（弹窗元信息含关联 AC 与关联任务、序列 = 多任务产物并集） |
| 修订记录卡 + Bug 卡… | ui | e2e 走查 | detail-history / detail-bugs：各 Snapshot；Bug 行点击 → ExpectState Bug 弹窗 |
| 右栏 slug + 状态 pill… | ui | e2e 走查 | detail-inspector：Snapshot（TierChip、检查点指标中文五项、文档清单仅规格与设计、无「一键验收」——try_find None） |
| 任务详情弹窗 wide 800… | ui | e2e 走查 | detail-task-dialog：Snapshot + ExpectWidth 800（头部 slug#local_id、无 footer） |
| 元信息两列齐 query_task 四节… | ui + internal-api | 集成 + 走查 | 集成：query_task 含 prerequisites/waiting_on_me/records/sessions 断言；走查：Snapshot 字段齐全、不显示 task_type（try_find） |
| 正文九段有则显示… | ui | e2e 走查 | detail-task-dialog：夹具造齐九段 Snapshot；另造只含三段的任务 → Snapshot 缺段不渲染（结构守卫） |
| 数据经 query_task 与 settlement… | internal-api | 集成 | task_settlements 断言 seq 最大者被取；结算字段进读面输出 |

## 2. function 档：AC 状态聚合纯函数

落点：`crates/forge-ui/src/pages/project/spec_detail.rs` 内 `#[cfg(test)] mod tests`（或 `common/aggregate.rs` 由实现者定）。输入 = 命中任务最新结算列表 + 该条 met 标记 → 输出三态。用例：① 全部 success 且 met → 达标；② 任一 settlement 非 success → 未达标；③ 零命中 → 「无任务数据」；④ 最新结算取最新一条（同任务两条结算，旧 success 新 blocked → 未达标）。

## 3. internal-api 档：集成组装

落点：`crates/forge-ui/tests/spec_detail_kernel.rs`。组装：tempfile 临时库 → create_spec（多 Goal 多 AC）→ batch_add_tasks（含前置边、修复卡）→ transition_human 置状态 → settlement 经 `forge_task::submit`/checkpoints 写径 → 直调读面。用例：① query_spec 四节齐备；② acProjection 三态映射的数据前提；③ query_task 四节 include；④ task_settlements 最新一条选取；⑤ query_impl_checkpoints 容器指标（first-pass-complete 等标记计数）。全真实模块，无替身。

## 4. ui 档：走查场景清单（1600×900）

| 区块清单行 | 场景名 | 期望锚点 / 截图 |
|---|---|---|
| 页头 + KPI 筛选 | detail-head / detail-kpi-active | Snapshot；active 态 ProbePixel 下划线 |
| AC 连线 + 悬浮 | detail-aclink / detail-aclink-hover | Hover → settle → Snapshot |
| AC 证据多任务分组 | detail-evidence | Snapshot + chip→文档弹窗联动 |
| DAG + 悬浮 | detail-dag / detail-dag-hover | Snapshot + ProbePixel 前置状态染色取样 |
| 泳道 | detail-swimlane | Snapshot 四列 |
| Bug 卡 / 修订记录 | detail-bugs / detail-history | Snapshot |
| 右栏 | detail-inspector | Snapshot |
| 任务详情弹窗 | detail-task-dialog | Snapshot + ExpectWidth 800 + 九段齐全 |

## 5. 夹具

复用 shell-common：`fx_multi_roadmap`、`fx_task_chain`、`fx_docs`（证据 chip、含真/损坏/缺失 PNG）、`fx_history`、`fx_transition_states`（任务 pill → 流转弹窗）。本 spec 新增：`fx_spec_multigoal()`——多 Goal 多 AC、AC↔多任务命中关系（含零命中 AC），经 create_spec + add_tasks 写径；`fx_settlements()`——任务结算（success / blocked / 双结算取新）经 `forge_task::submit` 写径；`fx_dag()`——带前置边的 DAG（菱形 + 双入双出节点）经 batch_add_tasks + insert_edge。

## 6. 缺口数据下的可测性

- **Bug 卡**：bug 内核落地前只验「无 Bug 不渲染」；落地后补 detail-bugs 有值截图 + 行点击联动。
- **query_impl_checkpoints**：容器指标在真实容器存在前只能对夹具容器验（构造函数即容器，可测）；不影响。
- **检查点指标中文五项**：数据源为内核读面，读面齐即全可测；无缺口。

## 7. 不测什么

- graph/highlight 正本单测（shell-common）；AC 聚合纯函数只测本页映射规则外的三态判定（已列 §2，不测 DAG 分层本体）；
- 泳道拖拽 / 交互（spec 未声明可拖）；
- 过渡动画、盒阴影、已裁决偏差。
- 预算：function 4 用例 + 集成 5 用例进提交门禁；走查 9 张截图收口轮取证。
