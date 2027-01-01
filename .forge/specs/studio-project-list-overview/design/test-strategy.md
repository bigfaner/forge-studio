# 测试策略：Studio 概览页与右栏项目配置（studio-project-list-overview）

本 spec 无 function 档：纯函数（sort/pager/crumbs/highlight）正本在 shell-common，此处只消费。验证层两档：internal-api → 集成，ui → e2e 走查（1600 宽，harness 逐场景尺寸）。夹具复用 shell-common G8 夹具库。

## 1. 按 AC 档位的验证方式表

| AC（前 20 字） | 档位 | 验证层 | 具体断言 |
|---|---|---|---|
| 按「区块清单」逐行验收… | ui | e2e 走查 | §4 场景逐行对应区块清单 10 行，每行一张 1600 宽截图 |
| 三栏 224 / 1fr / 310；左树复用… | ui | e2e 走查 | overview-tree-home：ExpectWidth 224 / 310 + Snapshot（概览行 active、琥珀计数） |
| 中画布区块顺序… | ui | e2e 走查 | 各区块独立 Snapshot；顺序断言 = 各场景按序截图落盘（index 顺序即验收序） |
| KPI 五格：标签、取值、点击去向… | ui | e2e 走查 | overview-kpi / overview-kpi-active：ProbePixel（选中态无黑边、下划线浅灰）+ Hover tooltip Snapshot |
| KPI 计数来自三内核读面… | internal-api | 集成 | 临时库（fx_multi_roadmap + fx_task_chain + fx_transition_states）→ 读面函数断言五格数值：待裁决 N、待验收规格 N、AC 达标比、未闭环 Bug、执行中任务 |
| 待裁决区：阶段 pill、标题… | ui | e2e 走查 | overview-decisions：Snapshot（pill/标题/描述/chip/按钮）；chip 点击 → ExpectState 文档弹窗打开 → Snapshot |
| 规格进度行…行点击 NavTarget… | ui | e2e 走查 | overview-specs-p1：行点击 → ExpectState 导航栈顶 = SpecDetail{slug} |
| 规格进度与进行中分页拉取… | ui + internal-api | 集成 + 走查 | 集成：读面 返回切片恰 10 条（内核分页核销后改为断言内核 offset/limit）与总数；走查：overview-specs-p1/p2 两张 Snapshot（第 2 页 offset=10、分页条首禁用）+ 排序未完成在前（ExpectState 读数据序） |
| 「时间线 / 审计」两分段空态… | ui | e2e 走查 | overview-active-timeline / -audit：Snapshot 空态文案；读面落地后增强：Segmented 切换断言数据行 |
| 文案：左树与面包屑用「概览」… | ui | e2e 走查 | Snapshot 目检 + 结构守卫：grep 页面模块无「项目总览」字样（CI 快层） |
| 右栏 310px 五张只读卡… | ui | e2e 走查 | overview-config：Snapshot + 无编辑入口结构守卫（window.try_find 编辑按钮 id 均为 None） |
| 工人态：选中工人后右栏切换… | ui + internal-api | 集成 + 走查 | 集成：调度运行态读面返回工人与事件流；走查 overview-inspector-worker：Snapshot（状态/任务/会话号/事件流 .trace-row）+ × 关闭回默认态 ExpectState |
| 产物目录经 forge_dirs 解析… | internal-api | 集成 | 临时项目目录造 .forge 结构 → forge_dirs::resolve 断言十类目录逐项返回且路径存在 |
| 宿主落点按已有项目级产物识别… | internal-api | 集成 | 临时目录分别造 .claude / .codex / .agents → 读面断言三宿主落点与文件命名 |
| DSH 宿主落点行不渲染… | ui | e2e 走查 | overview-config：结构守卫 try_find 无 DSH 行 |
| 条目行「名称 | 描述」省略 + tooltip… | ui | e2e 走查 | Hover 条目 → settle → Snapshot（tooltip 全文）+ 省略号 |
| 条目点击打开宿主条目详情弹窗… | ui | e2e 走查 | overview-host-item-dialog：点击 → Snapshot（wide 800 两列、无 footer——try_find footer 按钮 None） |
| 专家 / 技能 / MCP / Hook 数据经… | internal-api | 集成 | 临时宿主落点造文件 → forge_agents::views 读盘断言条目数与来源目录 |
| release 构建 1600 宽覆盖全部行… | ui | e2e 走查 | 收口轮 `--release` 全场景跑，index.html 逐行核对 |

## 2. function 档

无本 spec 专属纯函数。消费的 sort/pager 行为不在本 spec 重测（正本在 shell-common 单测），本页只在走查与集成里验证「调用方给的秩映射 / offset 正确传递」。

## 3. internal-api 档：集成组装

落点：`crates/forge-ui/tests/overview_kernel.rs`。组装：tempfile 临时库 + 临时项目目录（含 .forge 结构与宿主落点目录），测试进程内直调 forge-spec / forge-task / forge-agents::views / forge-infra::forge_dirs——全真实模块，无替身。用例：① KPI 五格计数（三个内核联合造数）；② 规格进度 / 进行中 offset=10 limit=10 窗口；③ forge_dirs 十类目录解析；④ 三宿主落点识别；⑤ forge_agents::views 按落点读盘。

## 4. ui 档：走查场景清单（1600×900）

| 区块清单行 | 场景名 | 期望锚点 / 截图 |
|---|---|---|
| 概览行高亮 + 左树计数 | overview-tree-home | Snapshot + ExpectWidth |
| KPI 五格默认 / 选中 / 悬浮 | overview-kpi / overview-kpi-active | Snapshot + ProbePixel；hover 需 settle（tooltip 延迟） |
| 待裁决区 | overview-decisions | Snapshot + chip→文档弹窗联动 |
| 进行中四分段 | overview-active-worker/attempt/timeline/audit | 各 Snapshot；后两段空态 |
| 规格进度 p1 / p2 | overview-specs-p1 / overview-specs-p2 | Snapshot + 分页条状态 |
| 待修复 Bug 有 / 空 | overview-bugs / overview-bugs-empty | Snapshot |
| 右栏五卡 | overview-config | Snapshot + 无编辑入口守卫 |
| 右栏工人态 | overview-inspector-worker | Snapshot + × 关闭回默认 |
| 宿主条目详情弹窗 | overview-host-item-dialog | Snapshot（wide 800） |
| 响应式 <1120 | overview-narrow | Resize 到 1120 以下 → Snapshot（右栏隐藏、KPI 三列） |

## 5. 夹具

复用 shell-common `tests/visual/fixtures.rs`：`fx_two_projects`（项目切换聚合）、`fx_multi_roadmap`（规格进度与 AC 计数）、`fx_task_chain`（进行中四分段、KPI 执行中任务）、`fx_docs`（待裁决 chip）。本 spec 新增：`fx_host_entries()`——临时项目目录造 .claude/.codex/.agents 落点文件与 .forge 目录结构（写径：直接落盘文件，属宿主产物目录事实，非内核种行）；`fx_worker_running()`——调度运行态经 `forge_task::add_task` + claim（`forge_task::claim::claim`）造一名「运行中」工人与 dispatch 事件流。Bug 数据读面未落地前 KPI「未闭环 Bug」只能验 0 值（见 §6）。

## 6. 缺口数据下的可测性

- **时间线 / 审计分段**：读面落地前只验空态文案；落地后补增强场景（Segmented 切换 + 数据行 Snapshot）。
- **bug 内核读面**：未落地前 KPI「未闭环 Bug」与待修复区空态可验；有值态截图后补。
- **已登记项目读面**：过渡实现（枚举 runtime_dir）即可支撑两项目切换走查；落地后断言升级为登记清单。

## 7. 不测什么

- 过渡动画、盒阴影、Popover 间距偏差（已裁决）；
- shell-common 公共组件内部（左树、文档弹窗）只在集成面确认复用行为正确，不在本页重复取色走查；
- 调度器自身状态机（归 forge-dispatch 域），本页只消费读面。
- 预算：集成测试进提交门禁；走查截图收口轮 `--release` 取证，开发期 `--profile walkthrough`。
