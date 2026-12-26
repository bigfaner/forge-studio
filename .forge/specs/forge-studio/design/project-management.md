# 项目管理页设计：以 studio-v4 原型为准
```yaml
spec: forge-studio
scope: 应用壳、概览、Roadmap 透视、里程碑、规格详情、Bug 台账、各只读弹窗
status: 草案（布局与文案已与用户逐项核对，数据缺口见第 5 节）
prototype: prototype/studio-v4.html
supersedes: ui-design.md 4.2、4.5–4.10 的布局描述（语义与状态词汇表仍以 ui-design.md 为准）
```
> 实现时布局、尺寸、配色一律对照原型源码，不凭记忆复刻；本文件只记原型表达不了的契约：数据从哪来、哪些是本轮裁决、哪些缺口要先补。
## 1. 应用壳与三栏工作台
```mermaid
flowchart TB
    T["顶栏 42px：品牌 · 项目切换弹层 · 面包屑 · 同步状态 · 命令面板 ⌘K"]
    T --> B["主体：图标栏 52px ｜ 舞台"]
    B --> S["状态栏 24px：待裁决 N · 工人 N/槽位 · forge.db"]
    B -.->. W["舞台内三栏：左树 224 ｜ 画布 1fr ｜ 右检查器 310"]
```
- 图标栏自上而下：项目管理（待裁决徽标）、分隔线、专家团、技能清单、Hook、MCP、知识库；底部设置。
- 三栏变体：概览 / Spec 详情 `224 / 1fr / 310`；Roadmap 透视、里程碑、Bug 台账两栏 `224 / 1fr`；主区宽度 < 1120 时隐藏右栏、左树收至 200、KPI 变三列、图表变单列。
- 左树是项目上下文栏，所有项目页共用（实现与手册正本归 studio-shell-common §4）：概览、Bug 台账、Roadmap → 里程碑 → Spec 三级树（可折叠）、独立 Spec。
- 面包屑按当前选中动态生成：`Roadmap › 里程碑 › spec › 文档`，前几级可点回跳。
- 设计令牌（原型的 `:root`）：应用底 `#f6f7f9`、面板 `#fff`、边线 `#e6e8ec`/`#d4d8df`、正文 `#111827`、次级 `#4b5563`/`#6b7280`/`#9ca3af`；状态三色：琥珀 `#b45309/#d97706/#fffbeb/#fde68a`、绿 `#15803d/#16a34a/#f0fdf4/#bbf7d0`、红 `#b91c1c/#dc2626/#fef2f2/#fecaca`；圆角 10/7/5；字体 13px，路径与标识用等宽。只有「等你」与「完成」染色，与 ui-design.md 原则 2 一致。
## 2. 页面与区块 → 数据来源
| 页面 | 区块（自上而下） | 数据 |
|---|---|---|
| 概览 | KPI 五格：待裁决 / 待验收规格 / AC 达标 / 未闭环 Bug / 正在执行的任务 | forge-spec、forge-task、bug 内核计数；槽位来自调度 |
| | 待裁决（有才显示） | 待裁决聚合（见第 5 节） |
| | 进行中：工人 / 尝试 / 时间线 / 审计 四分段 | 调度运行态、`dispatch_attempts`、过程时间线、审计流水 |
| | 规格进度（可按里程碑筛选） | `list_specs` + AC 投影 |
| | 待修复 Bug（前 3 条，全部 → Bug 台账） | `list_bugs status=open` |
| | 右栏：项目配置（只读） | 产物目录经 `forge_dirs` 注册表；专家 / 技能 / MCP / Hook 经 `forge_agents::views` 按宿主落点读盘 |
| Roadmap 透视 | 四列：产品 AC / 模块 AC / Spec / 任务 + SVG 连线；节点点击开摘要弹窗；修订记录卡 | `query_roadmap` + 里程碑模块 AC + `list_tasks` |
| 里程碑 | 里程碑头 + 下属 Spec 清单 + 修订记录卡 | `query_milestone` |
| Spec 详情 | 四视图：AC 连线 / AC 证据 / DAG / 泳道；修订记录卡；右栏：档位、AC 达标、检查点、文档（不含证据，证据只在 AC 证据视图）；验收走状态 pill 的流转弹窗，不另设「一键验收」 | `query_spec include=goals,acProjection,latestReviews,transitions`、`query_impl_checkpoints` |
| Bug 台账 | 三张分布图（状态 / 错误类型 / 复发链）+ 筛选条 + 全表 | `list_bugs` 聚合 |
## 3. 只读弹窗
- **节点弹窗**（任务、Bug、技能 / 专家 / Hook / MCP、透视节点）两型：`stacked` 宽 690 单列元信息（透视 / 里程碑 / Spec / AC 摘要）、`wide` 宽 800 两列（任务、Bug、宿主条目）；头部 `标题 + 状态 pill + ×`，正文分段有则显示；**只读弹窗无 footer**，有跳转动作时 footer 只放该动作。
- **文档序列弹窗**：宽度固定 1200px（上限 94vw），高度随内容、上限 80vh；翻页不改宽，头部 `文档名 + N/M + ← 上一个 / 下一个 → + ×`；正文顶部元信息块（路径、类型 / 更新 / 大小、关联 AC 与任务或裁决项；**点击路径在系统文件浏览器中打开所属文件夹**），其下 markdown 渲染（正文限宽 860px 居中）；图片按宽度自适应，点击切换 1:1 后在正文内滚动，图片下方不再重复显示路径。序列 = 同一 AC 全部任务的产物并集或同一裁决项的全部参考文件；←/→ 键盘翻页；单文件不显示翻页与计数。
- **状态流转弹窗**：守卫检查 + 可用边 + 必填理由 + 动作 footer（保留）。
- 任务详情字段对齐 `query_task`：任务标识、所属 Spec、专家、交付档位、优先级、复杂度、修复来源、挂接会话数、实际耗时、创建 / 更新时间；正文：简报、验收标准（回查 Goal AC 文案与达标态）、范围（新建 / 修改 / 删除）、上下文、依赖关系（前置任务 / 后继任务，可点）、最近结算（结果、提交哈希、质量门 + 覆盖率、AC 汇总、改动文件、证据欠账）、运行证据、挂接会话（派发 / 执行），最下方一段「修订记录」（`task_records`：verb、from → to、actor、会话、loop 标记、note、时间）。**不显示 `task_type`**。
- Bug 详情字段：错误类型、首发任务（格式 `{slug}/{local_id} {title}`，单行过长省略并悬停全文）、疑似位置、前序 Bug（可点跳转，无则「无 · 链根」）、报告人、修复人、提交哈希（可点 `commit_pill`）、分支、登记 / 更新时间；Bug 列表行不展示首发任务，展示分支与可点、带悬浮 tooltip 的 `commit_pill`。
## 4. 本轮裁决
| # | 事项 | 结论 |
|---|---|---|
| 1 | 「项目总览」命名 | 统一为「概览」（左树、面包屑、AC 文案） |
| 2 | 概览右栏 | 只读的项目配置：产物目录、项目专家、项目技能、MCP、Hook（此序）；替换原「项目信息 / 推荐宿主 / 托管块」 |
| 3 | 产物目录项 | 文档根、规格、ADR、探针、Spike、圆桌纪要、临时区、Worktree、知识库（`.knowledge/`）、Lint |
| 4 | 宿主适配 | 一个项目只有一个宿主应用，不设切换 tab；四类条目按该宿主的落点与文件命名展示（Claude Code / Codex / Antigravity / DSH 各一张落点表） |
| 5 | 条目形态 | 技能只显示名称 + 描述，描述单行省略、悬停全文；四类条目点击开只读详情弹窗 |
| 6 | Hook | 标题「Hook」，只显示类型 + 名称，置最下 |
| 7 | 元信息中文化 | 任务与 Bug 弹窗字段名一律中文；`source_task_id` = 「首发任务」，`recurrence_of` = 「前序 Bug」 |
| 8 | 证据入口 | 去掉「检视」；证据 chip 统一开文档序列弹窗 |
| 9 | 分布图 | 按状态、按复发链两张环形图固定宽 230（图例列全状态与计数，占比只在悬浮）；按错误类型纵向柱图在最右吃满、带横纵坐标，条数按容器宽每 56px 一条上限 20，`TYPE_PALETTE` 相邻不同色；点击片段即筛选 |
| 10 | 不显示 | WAL 徽标、宿主应用行、顶栏同步 pill（无数据源，已去掉） |
| 11 | 概览 KPI 文案 | 「运行中工人」改「正在执行的任务」 |
| 12 | 修订记录 | Roadmap / 里程碑 / Spec 页底部统一一张「修订记录」卡（流转与复核，只追加）；任务详情弹窗最下方同样放「修订记录」（task_records） |
| 13 | AC 与任务的关系 | 多对多：一条判据可被多张任务覆盖（含修复卡）。AC 达标 = 全部命中任务的最新结算都是 success 且该条 met，任一未达即 unmet，零命中为 no-task-data（`forge-dispatch::linkage::project_criterion`）。AC 证据视图按 Goal 分组，逐 AC 展示 Worker 完成依据（`ac_results[].evidence`）及 `任务 / 提交 / 门禁（通过/未通过）/ 证据` 标签分簇；**不展示源码文件**（源码改动归同行 `提交` Diff），UI 任务展示视频/截图、非 UI 任务展示日志/报告（排序：视频 → 截图 → 日志/报告）；AC 连线视图从同一 AC 引出多条线 |
| 14 | 证据入口收敛 | 右栏只保留「文档」（规格、设计），证据只在 AC 证据视图 |
| 15 | 概览 KPI | 五格都是跳转入口，悬停显示去向 tooltip（待裁决 → 定位待裁决区；待验收规格 → 全部规格；AC 达标 → Roadmap 透视；未闭环 Bug → Bug 台账；正在执行的任务 → 定位进行中区）；选中态不用粗边框，数字加浅灰下划线 |
| 16 | 验收入口 | 不设「一键验收」；验收统一走状态 pill → 流转弹窗 |
| 17 | 列表与树的量控 | 所有行列表分页拉取（内核 `offset` / `limit`），每页 10 条，容器最大高度约 10 行、内部滚动，底部「共 N 条 · 第 i / n 页」+ 上一页 / 下一页；Bug 表等宽表同样封顶并固定表头。左树子节点每批 5 个，超出显示「展开更多（还有 n 项）」逐步展开 |
| 18 | 排序 | 列表与树的同级节点一律未完成在前：待裁决类（待评审 / 待验收 / 阻塞 / 待修复）→ 进行中 / 无法复现 → 待开始 / 草稿 → 已完成 / 已修复 / 已关闭 / 已废弃；同级保持原序 |
| 19 | 实现栈与 spec 拆分 | 界面用 gpui-kit，不写 CSS：翻译层（CSS → GPUI、令牌 → ThemeColor、类名 → gpui-kit 组件签名）在 `studio-shell-common/design/ui-usage.md` §0；五份 spec 依序为 studio-shell-common（地基）→ studio-project-list-overview（概览）、studio-roadmap-xray（透视 + 里程碑）、studio-spec-detail（规格详情 + 任务弹窗）、studio-project-ledger（Bug 台账） |
| 20 | 已知偏差 | 图标栏折叠宽取 gpui-kit `Sidebar` 常量 48（原型 52）；Popover 触发间距 4（原型 6）；Tooltip 锚定元素不跟随鼠标；无盒阴影与过渡动画（四态边框阴影值不实现）——均接受，不作验收偏差 |
| 21 | Bug 染色 | 以原型为准：「无法复现」（unresolved）与「复发」标记染琥珀，覆盖 ui-design.md §5 的「unresolved 灰点 / 复发不加色」；环形图、筛选分段、台账表同口径 |
| 22 | 「展开更多」语义 | 左树子节点每批 5 个，「展开更多（还有 n 项）」点一次全展开（非逐批） |
| 23 | 打开文件夹 | 文档弹窗点击路径经可注入的 opener 发出打开请求；UI 档只验「点击后请求状态正确」，真机开窗属进程外行为不作截图验收 |
| 24 | 读模型分层 | 内核全能力 API → 工具面按 dsh 投影 / UI 面读模型按页裁剪（ADR 2026-12-19-read-model-layering）；页面只调读模型，装配请求数与行数无关，集成测断言调用次数（真实规模夹具）；写径后精确失效重读，不轮询。读模型契约：studio-read-faces/design/api-usage.md |
| 25 | 性能约束 | 壳级计数只在写径失效后重读，无定时刷新；失效同 key 300 ms 合并（仅 task-loop 源；用户发起的写径免去抖立即重读）、ShellStatus 按项目拆 key；UI 读走独立只读连接池（每次调用取一条 `open_readonly` 连接，在途上限 4，禁止单连接加锁）；`highlight` O(V+E) + 版本未变不 notify；节点列默认 20 + 展开更多；搜索 300 ms 去抖；Markdown 实体复用与图片 / 详情缓存 LRU 上限；diagrams 缓存 Arc<Image>；首屏 ≤ 300 ms 与 scale 渲染场景 #[ignore] 取证（审计 `.forge/tmp/studio-perf-audit.md`） |
| 26 | ui-design §4.5 规格列表页、§4.8 任务列表页 | 不做独立页面：规格列表重构为概览「规格进度」块（studio-project-list-overview），任务列表归进行中 / 过程记录（路线图节点 10 任务调度）；本里程碑四份 spec 均不承载 |
| 27 | ui-design §4.1 项目列表页 | 不在本里程碑：已登记项目清单归路线图节点 11（项目与 worktree），届时在项目切换弹层承载 |
| 28 | ui-design §4.11 项目级检查点时间线 | 不做独立视图：过程事件已在概览「进行中 · 时间线 / 审计」分段呈现；规格详情「复盘」只保留检查点指标五项 |
| 29 | 里程碑达成确认 / 派生子容器、任务详情待答区与人工动作 | 归路线图节点 10（任务调度控制面）；本里程碑的任务详情保持只读弹窗，里程碑卡不设达成确认与派生按钮 |
| 30 | Bug 详情弹窗归属 | 唯一实现在 studio-project-ledger；概览「待修复 Bug」与规格详情「Bug」卡只引用，不另实现 |
## 5. 数据缺口与前置
- **宿主应用判定**：项目没有「推荐宿主」存储。按项目目录下已存在的项目级产物识别（`.claude/` `.codex/` `.agents/`），显示态即生效态；多宿主并存时各自列出，不做选择。
- **DSH 宿主**：已裁决不做——右栏只支持 Claude Code / Codex / Antigravity 三宿主，DSH 行不渲染。
- **待裁决聚合 / 已登记项目 / 时间线与审计读面**：由 spec `studio-read-faces` 补 `pending_decisions / list_projects / list_timeline / list_audit`（聚合落 forge-dispatch，项目清单落 forge-project）；落地前页面按过渡口径（分项求和 / 枚举目录 / 空态）。
- **项目登记读面**：项目切换弹层与项目列表需要「已登记项目」清单，归路线图节点 11（项目与 worktree）的读部分；未落地前以 `project.runtime_dir` 下已有项目枚举。
- **原型正本**：studio-v4.html 已随 `f5fa35d` 合入主仓 `main`（2026-12-19），`.forge/specs/forge-studio/design/prototype/studio-v4.html` 即事实源。
- **模块 AC 读面**：透视列与里程碑连线需要模块 AC 的编号、文案、承接产品 AC（address）、挂接 Spec；`query_milestone` 返回里程碑 `ac_json`，开工前用真机核销字段可得性，不可得则补过渡方案。
- **Bug 内核读面**：由 spec `bug-ledger`（forge-studio 节点 4，新 crate forge-project，原样携带 dsh project 域 v1–v2 迁移）交付 `list_bugs / bug_stats / get_bug`；落地前 studio-project-ledger 整页空态，有值态 AC 后置。
- **待核销读面**：`get_spec` 返回的 SpecDetail 是否含 AC 投影 / 最近复核 / 流转明细；`query_impl_checkpoints` 的内核门面签名；模块 AC 字段（query_milestone ac_json）——开工前真机核销。
- **走查基建补能力**：渲染文本断言（`ExpectText`）、Tooltip 出现等待（`hover_settle`）、自绘元素稳定 `ElementId` 命名约定（见 components.md §8）。
- **工具面输出剪裁（借鉴 dsh-forge N-7）**：forge-mcp `list_tasks` 已按一行一卡投影（不含 brief / 判据 / scope）；节点 6 新增工具一律在边界剪裁返回体，大文本按需取；`list_tasks` 无 limit 参数，千级容器回执约 60 KB——是否加 `limit` 默认值待节点 6 与 dsh 参数口径一并裁决。
- **已核无 N-1 形态**：forge-task `hydrate_task_cards` 的耗时 / 前置 / 会话挂接聚合均限定请求行集（`WHERE task_id IN (...)`，list.rs:161/199/271），单卡成本与全表规模无关。
- **knowledge 热度聚合（借鉴 N-6）**：节点 10 知识库落地时热度与条目解码须限定范围，不做全表聚合。
- **读面依赖边与 lints 登记**：forge-ui 直调领域内核读面（forge-spec / forge-task / forge-dispatch / forge-agents::views / forge-infra::forge_dirs），不经 MCP 层；新增内部依赖边须先在 `lints` 的 `internal_allowed()` 登记。内核 list_* 的 offset / limit 支持面（尤其 list_specs、list_tasks）开工前核销。
- **组件体系**：分层（L0 令牌 → L1 gpui-kit 原子 → L2 自研原子 → L3 公共复合 → L4 页面区块 → L5 页面）、复用 / 自研归属与组合规则见 `studio-shell-common/design/components.md`。
- **范围排除**：命令面板（⌘K）与画布内文档宽读视图不在 studio-project-list-overview / studio-project-ledger 两份 spec 范围内；所有文档入口统一走文档序列弹窗，宽读视图入口不实现。
