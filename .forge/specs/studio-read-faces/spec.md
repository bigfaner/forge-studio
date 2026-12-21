# Studio 读面补齐：待裁决聚合、已登记项目、过程时间线与审计

档位：internal-api / ui / chore（任务档位须为其子集）

五份 Studio UI spec 的页面按过渡口径先行（分项求和 / 枚举目录 / 空态）；本 spec 在内核补三个正式读面，落地后页面切换数据源、走查 AC 不变。读面由 forge-ui 直调，不经 MCP 层。

## 落位（已裁决）

| 读面 | crate | 依赖方向 |
|---|---|---|
| `pending_decisions` / `pending_decision_counts` | forge-dispatch | 已允许依赖 forge-spec 与 forge-task（architecture.md），是唯一不破坏单向性的既有落位 |
| `list_timeline` / `list_audit` | forge-dispatch（聚合） | 数据源：dispatch_events（六流）+ task_records + 规格流转（见前置） |
| `list_projects` | forge-project（与 bug-ledger 同 crate） | `projects` 表随 dsh project 域 v1 迁移落地；运行中工人计数经注入的 `worker_counts` 闭包提供（forge-ui 侧接 forge-task `task_stats`），forge-project 不新增对 forge-task 的依赖边 |
| 页面聚合读模型（§G5） | forge-dispatch `studio_read`（依赖 spec / task）；bug 类直接用 forge-project `bug_stats / list_bugs / get_bug` | forge-ui 只调这一层；内核逐项 API 不在装配期调用 |

前置：`bug-ledger` 的 project 域迁移（含 `projects` 表）；forge-spec 新增**项目级规格流转读面**（现有只有按 spec 查询的 transitions 尾），归本 spec G3 交付。

## Goals

1. G1 待裁决聚合（forge-dispatch）
   - AC: `pending_decisions(project_key)` 一次返回项目内全部等人事项，集合与 ui-design §3.3 四行一致：输入未送达 / 等待回答（工人提问）/ 等待验收（规格 awaiting_acceptance、里程碑与路线图待验收）/ 受阻 · 失败（任务 blocked、效果失败三次重试用尽）；每项带类型、标识、标题、阶段词、参考文件路径、可用动作（internal-api）
   - AC: `pending_decision_counts(&[project_key]) -> Vec<(project_key, u64)>` 为聚合的计数投影，供壳徽标（全项目求和）与概览 KPI（internal-api）
   - AC: 效果失败「三次重试用尽」事项经 dispatch 效果链的真实重试路径造数，不可手工置计数（internal-api）
2. G2 已登记项目清单（forge-project）
   - AC: `list_projects()` 返回已登记项目（项目键、名称、工作目录；project 域 v1–v2 的 projects 表无描述列，不提供），读 `projects` 表（随 bug-ledger 的 project 域迁移落地，硬前置）；落地后页面枚举 `project.runtime_dir` 的过渡口径移除（internal-api）
   - AC: 每项目附带三类计数（待裁决、开放 Bug、运行中工人）；Bug 计数在 bug 内核落地前返回 0 并标注来源不可用；运行中工人计数经注入闭包（internal-api）
3. G3 过程时间线与审计流水（forge-dispatch）
   - AC: `list_timeline(project_key, &TimelineFilter { streams, kinds }, offset, limit)` 返回项目级过程事件流，数据源为 dispatch_events + task_records + 规格流转（前置读面），按 `(created_at DESC, id DESC)` 稳定排序，带 stream 与 kind 标签，分页由内核承担（internal-api）
   - AC: `list_audit(project_key, offset, limit)` 返回只追加审计流水，范围限任务与调度事件（task_records 的 actor 三值 + dispatch 事件），规格域流转不入审计面；按 `(created_at DESC, id DESC)` 排序（internal-api）
   - AC: 索引取证：`list_timeline` 与 `list_audit` 对 `dispatch_events` 来源的 EXPLAIN QUERY PLAN 含具体索引名、无 `SCAN TABLE dispatch_events`（新增 dispatch 域 v2 索引 `(project_key, created_at, id)`）；`task_records` 来源按 `(created_at, id)` 倒序 + LIMIT 读取，其域迁移指纹冻结不加索引，允许顺序扫描，集成测断言两来源的合并排序正确（internal-api）
   - AC: 前置读面 `forge_spec::list_project_transitions(project_key, offset, limit)` 与 `list_awaiting_acceptance(project_key)`（规格 / 里程碑 / 路线图三实体）：按 `(created_at, id)` 倒序，供 `list_timeline` 与 `pending_decisions` 的等待验收行消费（internal-api）
4. G4 接入切换
   - AC: forge-ui 壳徽标、项目切换、概览「时间线 / 审计」分段改走正式读面，过渡口径代码删除；`cargo check -p forge-ui` 通过、`internal_allowed()` 登记新增依赖边、grep 无过渡口径残留（chore）
   - AC: 两处切换后走查场景（壳徽标 / 项目切换弹层有数据态）与 studio-shell-common 的区块清单一致（ui）
   - 范围说明（不入 AC）：概览「进行中 · 时间线 / 审计」分段的产品面归 studio-project-list-overview（M3-3），其有数据态走查由该 spec 的走查 Goal 承接；本 spec 只交付读面，不建分段。

5. G5 页面聚合读模型（UI 面，契约见 design/api-usage.md）
   - AC: 读模型门面 `StudioReader` 以 trait 暴露（十方法）、经构造参数注入页面；入参 typed 结构体，未知字段 / 非法枚举 typed 拒收，不静默忽略、不回退全量（internal-api）
   - AC: `shell_status / overview_summary / active_workers / worker_detail / list_attempts / project_tree / roadmap_xray / milestone_view / spec_cards / spec_detail_card` 各为一次调用返回区块全部字段（字段表见 api-usage §1–§5），排序在读模型内固定，列表型带 offset / limit 与 total（internal-api）
   - AC: AC 状态聚合与每任务最新 settlement 的 commit / gate / artifacts 在 `spec_detail_card` 内一次带齐；AC 投影口径同 forge-dispatch `project_criterion`（全部命中任务最新结算 success 且 met → 达标）（internal-api）
   - AC: 装配请求数断言：集成测以计数装饰器替换 `StudioReader`，按 api-usage §8 场景断言调用次数为常量；夹具规模 ≥ 1000 任务 / ≥ 400 缺陷 / ≥ 50 Spec / ≥ 7 Roadmap，规模翻倍次数不变（internal-api）
   - AC: 缓存与失效：页面实体缓存读模型结果（按 kind 容量 LRU：SpecDetailCard ≤ 16、BugCard ≤ 64），写径成功后按 (kind, key) 精确失效再重读，同 key 在 300 ms 窗口内或在途时合并为一次重读，ShellStatus 按项目粒度拆 key；无轮询、无每帧整块重读（ui）
   - 风险（不入 AC）：`dispatch_attempts` 表不存在，`active_workers / worker_detail / list_attempts` 从 dispatch_events attempt 流折叠投影，字段不足则升裁决；G5 实施排在 bug_stats（bug-ledger）与 list_projects（G2）落地之后；页面构造须接受 StudioReader 注入。
   - AC: `SqliteStudioReader` 生产组合根持有独立只读连接（`forge_db::open_readonly`），UI 后台读不与写事务共用 `SharedConn`；结构守卫 + 装配断言（internal-api）
   - AC: 概览首屏装配端到端 ≤ 300 ms（真实规模夹具、release、`#[ignore]` 取证，不进常规门）（internal-api）
