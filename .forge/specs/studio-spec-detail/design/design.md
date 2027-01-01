# 设计：Studio 规格详情与任务详情弹窗

```yaml
spec: studio-spec-detail
status: 已成文（architect / test-master / ui-designer 三方产出汇总）
ui: design/ui-usage.md（布局、数据、交互）+ studio-shell-common/design/components.md（组件分层）
```

> 本文是汇总入口，不含新设计：架构细节看 architecture.md，测试细节看 test-strategy.md，界面细节看 ui-usage.md；实现者按「ui-usage 定长什么样 → components 定用什么组件 → architecture 定怎么接数据 → test-strategy 定怎么验」顺序读。

## 1. 范围

来自 spec.md 的 Goals 与区块清单；公共层（壳、项目切换、左树、连线画布、公共弹窗、主题、分页 / 排序）正本在 studio-shell-common，本文只引用。

## 2. 设计文档地图

| 文档 | 作者 | 回答 |
|---|---|---|
| design/architecture.md | architect | 模块落位、读面签名（file:line）、状态模型、组合树、lint、风险 |
| design/test-strategy.md | test-master | 逐 AC 档位 → 验证层 → 断言；纯函数用例；集成组装；走查场景与夹具 |
| design/ui-usage.md | ui 手册 | 每个区块的原型锚点、尺寸样式、数据来源、交互 |
| studio-shell-common/design/components.md | 组件体系 | L0–L5 分层、复用 / 自研归属、ElementId 命名约定 |
| design/ui-review.md | ui-designer | 复核补遗（已处置，见 §6） |

## 3. 架构要点

pages/project/spec_detail.rs（+ ac_aggregate 纯函数）；读面 SpecService::get_spec + query_task（QueryInclude 四节，query.rs:318-374）+ task_settlements 最近一条（list.rs:448）+ query_impl_checkpoints（门面签名待核销）；AC 聚合纯函数（全部 success 且 met → 达标）；四视图共用 WireCanvas / NodeCard，DAG 用 common::graph 分层；任务弹窗 DetailDialog(wide) 800 九段正文；页头打回 / 验收按钮打开 TransitionDialog 预选边。细节与建议签名见 architecture.md §1–§5。

## 4. 测试策略要点

- 分层：纯函数走单元（function 档），读面走进程内集成（真实临时库 + 生产写径造数，internal-api 档），界面走 release 走查 1600 宽逐场景截图（ui 档）；文案类断言在 harness 补 ExpectText 前用结构守卫 + 截图目检。
- 走查基建：Scenario.size 已支持逐场景尺寸，Step::Hover / Keystrokes / ClickUntil / ProbePixel 覆盖悬浮、翻页、取色；需补 ExpectText、hover_settle（等 tooltip 出现）。
- 夹具：统一经 shell-common G8 夹具库以生产写径构造，不手工种行。
- 各节：1. 按 AC 档位的验证方式表；2. function 档：AC 状态聚合纯函数；3. internal-api 档：集成组装；4. ui 档：走查场景清单（1600×900）；5. 夹具；6. 缺口数据下的可测性；7. 不测什么。

## 5. Goal ↔ AC 落点（按 AC 组归并；逐 AC 落点见 test-strategy.md §1 验证表）


| Goal | AC | 落点 |
|---|---|---|
| G1 | 区块清单 / 三栏页头 / KPI 筛选 | §4 组合树、§3 kpi_filter |
| G1 | AC 连线 / DAG / 泳道 / 读面 | §2 AC 连线与 DAG、§4 四视图 |
| G2 | AC 证据分组 / 聚合纯函数 / 证据 chip | §2 AC 证据、§1 ac_aggregate.rs |
| G3 | Bug 卡 / 修订记录 / 右栏 | §4 BugCard/HistoryCard/SpecInspector、§6 风险 1-3 |
| G4 | 任务弹窗头部 / 元信息 / 九段 / 读面 | §4 task_dialog、§2 query_task 四节 |
| G5 | 走查 | §1 文件清单 + shell-common G8 夹具 |

## 6. 复核处置与未决事项

- ui-review 补遗已全部回写手册 / spec（展开更多 = 点一次全展开、四态阴影不实现、空态文案、KPI 染色、疑似位置列、.dsh 口径、Bug 染色以原型为准——契约裁决 21–23）。
- 未决与风险：get_spec 是否含 AC 投影 / 最近复核 / 流转明细待核销（过渡：从 transitions 表与 settlements 推导）；query_impl_checkpoints 门面签名待核销；Bug 卡依赖 bug 读面（后置）。详见 architecture.md §6、契约 project-management.md §5。
