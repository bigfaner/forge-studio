# 设计：Studio 壳与公共组件

```yaml
spec: studio-shell-common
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

模块落位（lib/theme/shell/pages/common 九文件）与建议签名（NavTarget / PageSeed / PageMeta / Studio::navigate·switch_project / sort·pager·highlight·graph）；读面：list_specs·task_stats·forge_dirs::resolve·list_roadmaps→list_milestones→list_milestone_specs·task_detail.allowed_transitions；Studio 根持有 current_project / nav_stack / views / shell_counts；PAGES 改 Vec 注册表 + PageGroup；lint 登记 forge-spec / forge-task / forge-dispatch。细节与建议签名见 architecture.md §1–§5。

## 4. 测试策略要点

- 分层：纯函数走单元（function 档），读面走进程内集成（真实临时库 + 生产写径造数，internal-api 档），界面走 release 走查 1600 宽逐场景截图（ui 档）；文案类断言在 harness 补 ExpectText 前用结构守卫 + 截图目检。
- 走查基建：Scenario.size 已支持逐场景尺寸，Step::Hover / Keystrokes / ClickUntil / ProbePixel 覆盖悬浮、翻页、取色；需补 ExpectText、hover_settle（等 tooltip 出现）。
- 夹具：统一经 shell-common G8 夹具库以生产写径构造，不手工种行。
- 各节：1. 按 AC 档位的验证方式表；2. function 档：纯函数用例清单（模块单测文件）；3. internal-api 档：集成测试组装方式；4. ui 档：走查场景清单（1600 宽）；5. 夹具（G8 夹具库）；6. 缺口数据下的可测性；7. 不测什么 / 预算配比。

## 5. Goal ↔ AC 落点（按 AC 组归并；逐 AC 落点见 test-strategy.md §1 验证表）


| Goal | AC | 落点 |
|---|---|---|
| G1 | 主题注册 / 逐组件取色 / Tooltip | §1 theme.rs、§2 G1；取色纪律见 ui-usage §0.B |
| G1 | sort helper | §1 建议签名、§2 G1 |
| G1 | 分页窗口 helper | §1 pager 签名（0/整页/超界单测） |
| G1 | 列表分页组件 | §4 Pager/ListCap（392/460px） |
| G2 | 顶栏 / 图标栏 / 状态栏 | §4 壳组合、§2 G2 |
| G3 | 项目切换弹层 / 清单 / 切换重置 / 面包屑 | §2 G3、§3.1 switch_project、§1 crumbs.rs |
| G4 | 文档序列 / 节点详情 / 修订卡 / 流转弹窗 / 写径守卫 | §2 G4、§4 L3 弹窗 |
| G5 | 左树三区 / 展开更多 / 内核读面 / NavTarget | §2 G5、§3.2 TreeRail 状态 |
| G6 | 画布元素 / highlight / 四态 / 悬浮不命中 / DAG | §1 highlight+graph、§4 WireCanvas |
| G7 | NavTarget/PageSeed / 注册表 / 目录落位 / 分层 / lints | §1 建议签名、§3.3、§5 |
| G8 | 走查夹具 | §2 G8 |
| G9 | 走查 | 区块清单逐行，依赖 §2 各读面就绪 |

## 6. 复核处置与未决事项

- ui-review 补遗已全部回写手册 / spec（展开更多 = 点一次全展开、四态阴影不实现、空态文案、KPI 染色、疑似位置列、.dsh 口径、Bug 染色以原型为准——契约裁决 21–23）。
- 未决与风险：待裁决聚合读面（过渡：分项求和）；bug 读面缺失（切换行与左树 Bug 计数显示 0）；SpecRow 是否含 AC 汇总待核销（过渡：显示任务数）；工人 / 槽位运行态读面签名待核销（过渡：静态槽位数）。详见 architecture.md §6、契约 project-management.md §5。
