# 设计：Studio 概览页与右栏项目配置

```yaml
spec: studio-project-list-overview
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

pages/project/overview.rs；KPI 计数读面 list_specs（状态过滤）/ task_stats / query_roadmap_achievement；待裁决区过渡为分项求和；规格进度 UI 层分页（list_specs 全量后按 offset/limit 切页，内核分页支持面核销后切内核分页）；右栏 forge_dirs::resolve + forge_agents::views，宿主识别扫项目目录（.claude/.codex/.agents/.dsh，.dsh 渲染后置）；工人态读 dispatch 运行态（缺口）；行点击 emit NavTarget::SpecDetail。细节与建议签名见 architecture.md §1–§5。

## 4. 测试策略要点

- 分层：纯函数走单元（function 档），读面走进程内集成（真实临时库 + 生产写径造数，internal-api 档），界面走 release 走查 1600 宽逐场景截图（ui 档）；文案类断言在 harness 补 ExpectText 前用结构守卫 + 截图目检。
- 走查基建：Scenario.size 已支持逐场景尺寸，Step::Hover / Keystrokes / ClickUntil / ProbePixel 覆盖悬浮、翻页、取色；需补 ExpectText、hover_settle（等 tooltip 出现）。
- 夹具：统一经 shell-common G8 夹具库以生产写径构造，不手工种行。
- 各节：1. 按 AC 档位的验证方式表；2. function 档；3. internal-api 档：集成组装；4. ui 档：走查场景清单（1600×900）；5. 夹具；6. 缺口数据下的可测性；7. 不测什么。

## 5. Goal ↔ AC 落点（按 AC 组归并；逐 AC 落点见 test-strategy.md §1 验证表）


| Goal | AC | 落点 |
|---|---|---|
| G1 | 区块清单逐行验收 / 三栏与左树 | §4 组合树、§1 overview.rs |
| G1 | KPI 五格（取值/点击/tooltip/选中态） | §4 KpiStrip 参数、§2 KPI 数据流 |
| G1 | KPI 计数读面 | §2 KPI（list_specs/task_stats/achievement） |
| G1 | 待裁决区 / 规格进度行 NavTarget | §2 待裁决与规格进度、§3 事件接线 |
| G1 | 分页拉取 / 时间线审计空态 / 文案 | §2 规格进度（UI 层分页）、§6 风险 2 |
| G2 | 右栏五卡 / 工人态 / forge_dirs / 宿主识别 / 条目行 / 条目弹窗 / views 读面 | §2 右栏各条、§4 右栏区块 |
| G3 | 走查 | §1 文件清单 + 夹具（shell-common G8） |

## 6. 复核处置与未决事项

- ui-review 补遗已全部回写手册 / spec（展开更多 = 点一次全展开、四态阴影不实现、空态文案、KPI 染色、疑似位置列、.dsh 口径、Bug 染色以原型为准——契约裁决 21–23）。
- 未决与风险：待裁决聚合读面；时间线 / 审计读面（空态）；工人运行态读面签名；SpecRow AC 汇总。详见 architecture.md §6、契约 project-management.md §5。
