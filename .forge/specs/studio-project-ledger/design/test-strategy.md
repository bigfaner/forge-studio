# 测试策略：Studio Bug 台账页与 Bug 详情弹窗（studio-project-ledger）

无本 spec 专属新增纯函数（graph 正本在 shell-common；柱图窗口/调色板单测归正本）。验证层：internal-api → 集成，ui → e2e 走查（1600×900）。**本 spec 最大风险：bug 内核读面/写径未落地**——策略按「读面落地前 / 落地后」两段给出（§6）。

## 1. 按 AC 档位的验证方式表

| AC（前 20 字） | 档位 | 验证层 | 具体断言 |
|---|---|---|---|
| 按「区块清单」逐行验收… | ui | e2e 走查 | §4 场景对应区块清单 6 行，每行 1600 宽截图 |
| 两栏 224 / 1fr；三张图 DonutChart 230px… | ui | e2e 走查 | ledger-charts：ExpectWidth 224 + 两环 230 + Snapshot（72px 环、中心总数、图例列全、0 值淡显） |
| 柱图窗口与调色板纯函数… | function | 单元（shell-common 正本） | graph.rs 单测：宽÷56 上限 20、溢出计数、TYPE_PALETTE 相邻不同色——本页只验接线：集成断言容器宽喂入正确 |
| 点击弧段 / 图例 / 柱形筛选… | ui | e2e 走查 | ledger-chart-filtered：Act（点弧段/柱形）→ ExpectState 筛选 state = 目标值 → Snapshot（状态分段与 MultiSelect 双向同步可见、列表回第 1 页） |
| 分布图计数经 bug_stats 三组一次返回… | internal-api | 集成 | 见 §3 用例 ①② |
| 卡头「Bug 列表」+ 共 N 条… | ui | e2e 走查 | ledger-filterbar：Snapshot（分段顺序、MultiSelect 按钮、搜索框 220px ExpectWidth） |
| 多选下拉首项「全部」… | ui | e2e 走查 | ledger-multiselect：点击展开 → Snapshot（面板等宽、首项全部 + 分隔线 + 动态项计数；超 26 字文案折叠规则） |
| 全表 DataTable 表头中文… | ui + internal-api | 集成 + 走查 | 集成：list_bugs(status/search/offset/limit) 断言窗口与未闭环在前排序；走查：ledger-table-p1/p2 Snapshot（表头七列中文、460 高表头固定、行点击 → ExpectState 弹窗） |
| 数据经内核 list_bugs… | internal-api | 集成 | §3 用例 ③④⑤ |
| Bug 详情弹窗 wide 800 七段… | ui | e2e 走查 | ledger-dialog-root / ledger-dialog-chain：Snapshot（元信息中文字段、链根「无 · 链根」、非链根前序可点；七段有则显示） |
| 数据经 get_bug 含复发链… | internal-api | 集成 | §3 用例 ⑥ |
| release 1600 宽覆盖… | ui | e2e 走查 | 收口轮 --release |

## 2. function 档

无新增正本。shell-common `graph.rs` 的窗口 / 调色板用例已列其策略 §2；本 spec 的 function 面仅为「柱图数据条数 = 容器宽 ÷ 56」的喂入接线，归集成验证。

## 3. internal-api 档：集成组装

落点：`crates/forge-ui/tests/ledger_kernel.rs`。组装：tempfile 临时库 + bug 夹具（经宿主 record_bug 写径，或 bug 内核落地后经内核写径）→ 直调 list_bugs / get_bug。用例：

1. **状态聚合**：夹具四状态各若干 → 全量聚合计数与三图数据一致；
2. **类型聚合**：20+ 错误类型 → 按排序序号聚合并与 TYPE_PALETTE 序号对应；
3. **list_bugs 窗口**：status / search / offset=10 limit=10 组合断言；
4. **排序**：未闭环在前（同 shell-common sort 秩约定），断言返回序；
5. **筛选联动数据前提**：状态分段 + 类型多选 + 复发链开关组合 → 结果集断言；
6. **get_bug 复发链上下文**：链根（recurrence_of 空）与链中（chain 长度 ≥2、root_bug_id 正确）。

## 4. ui 档：走查场景清单（1600×900）

| 区块清单行 | 场景名 | 期望锚点 / 截图 |
|---|---|---|
| 三张分布图默认 | ledger-charts | Snapshot + ExpectWidth |
| 点弧段 / 柱形筛选态 | ledger-chart-filtered | Act 点击 → ExpectState → Snapshot（双向同步） |
| 柱图超 20 类 | ledger-chart-overflow | Snapshot（「另有 n 类未显示」） |
| 筛选条 / 多选展开 | ledger-filterbar / ledger-multiselect | Snapshot |
| 全表 p1 / p2 | ledger-table-p1 / ledger-table-p2 | Snapshot + 分页条状态 |
| Bug 弹窗链根 / 非链根 | ledger-dialog-root / ledger-dialog-chain | Snapshot + ExpectWidth 800 |

## 5. 夹具

复用 shell-common G8：`fx_bug_types_20`（20+ 错误类型，超窗口阈值）、`fx_recurrence_chain`（≥2 条链 + 链根）。构造写径：bug 内核落地前经**宿主 record_bug（含 recurrence_of）**——此为宿主侧写径，非本仓库 crate；bug 内核落地后改走内核写径并在夹具函数内切换（一处封装，走查与集成共用）。本 spec 新增：`fx_bug_filters()`——四状态 × 多类型 × 复发链开关的组合分布，保证每张图每段非零。

## 6. 缺口数据下的可测性（本 spec 主战场）

- **bug 内核读面未落地前**：区块清单全部行**只能验空态**（三图 0 值淡显、全表空态、计数 0）——空态场景照常走查留痕，但不作为验收通过依据；AC「分布图计数经 list_bugs 全量聚合」与「数据经 get_bug」标记为**阻塞于读面**，落地后立即补增强场景与集成用例。
- **夹具只能到宿主 ledger 层**：record_bug 构造的行若读面不消费，走查图表仍空——夹具先行无意义，**夹具构造排期跟读面落地对齐**，避免无效夹具维护。
- 柱图窗口 / 调色板 / 聚合纯逻辑可先行（graph 单测 + 若聚合逻辑先落为纯函数则单测先行，不依赖读面）。

## 7. 不测什么

- graph.rs 窗口 / 调色板本体（正本单测）；
- PieChart / BarChart / DataTable 组件内部（gpui-kit 归属）；
- 宿主 record_bug 工具自身行为（宿主侧职责）；
- 过渡动画、盒阴影、已裁决偏差。
- 预算：集成 6 用例 + graph 接线断言进提交门禁（读面落地后启用）；走查 6 行截图收口轮取证；读面未落地期间本 spec 只允许空态场景跑 --profile walkthrough，不进取证轮。
