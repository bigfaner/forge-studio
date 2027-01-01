# studio-read-faces 测试策略（test-master 方案稿）

基线：评审轮「AC → 验证层 → 断言」表。三个读面均为进程内组装（forge-dispatch / forge-project 服务 + 临时文件库），归集成；G4 切换为 chore 质量门 + ui 走查。无 e2e 层——读面由 forge-ui 直调、不经 MCP，装配位置在测试进程内，e2e 只会在 G4 走查覆盖到有数据态时自然出现，不另起黑盒驱动。

## 1. 按 AC 档位的验证方式表

| AC（原文前 20 字） | 档位 | 验证层 | 可数断言 |
|---|---|---|---|
| pending_decisions(project_key) 一次返回… | internal-api | 集成（forge-dispatch + 造数） | 1 四行类型各 ≥1 事项在场，集合与 ui-design §3.3 一致；2 每项断言类型 / 标识 / 标题 / 阶段词 / 参考路径 / 可用动作六字段非空且取值正确（每行抽 2 字段） |
| pending_decision_counts(&[project_k… | internal-api | 集成 | 1 计数 == 同库 pending_decisions 逐项目长度；2 空 slice → 空 vec；3 徽标求和口径 = 各项目计数之和 |
| 效果失败「三次重试用尽」事项… | internal-api | 集成（真实重试路径造数，见 §5） | 1 效果失败事项出现在「受阻 · 失败」行；2 计数投影同步 +1 |
| list_projects() 返回已登记项目… | internal-api | 集成（forge-project，前置 bug-ledger 迁移） | 1 项目键 / 名称 / 工作目录逐字段（无描述字段）；2 只返回已登记项（未登记目录不出现） |
| 每项目附带三类计数（待裁决… | internal-api | 集成 | 1 待裁决计数 == pending_decision_counts 同值；2 Bug 内核落地前返回 0 且带来源不可用标注；3 落地后（前置绿）开放 Bug 计数 == list_bugs(status=[open]) total；4 运行中工人计数 == task_stats 运行值 |
| list_timeline(project_key, &Timeli… | internal-api | 集成 | 1 stream / kind 过滤各自生效（反例：不匹配 kind → 排除）2 offset 超界空页、total 不随窗口变 3 `(created_at DESC, id DESC)` 稳定序（同秒造两条，id 大者在前）4 数据源三来源事件均入流 |
| list_audit(project_key, offset, li… | internal-api | 集成 | 1 只含 task_records actor 三值 + dispatch 任务/调度事件；2 规格流转事件不入审计面（反例造一条规格流转 → 不出现）；3 稳定序断言同上 |
| 前置读面 forge_spec::list_project_transitions / list_awaiting_acceptance… | internal-api | 集成（forge-spec + 造数） | 1 三实体（规格 / 里程碑 / 路线图）流转各造一条 → 倒序返回；2 awaiting_acceptance 过滤只含待验收三实体；3 offset 超界空页 |
| 两读面的过滤与分页 EXPLAIN… | internal-api | 集成 | 对 dispatch_events 来源：EXPLAIN QUERY PLAN 含 `idx_dispatch_events_timeline`、无 `SCAN TABLE dispatch_events`（timeline / audit 各 ≥1 代表性组合）；task_records 来源允许顺序扫描，另断言两来源合并排序正确 |
| forge-ui 三处切换 + cargo check… | chore | 质量门（判据清单，不设测试层） | 1 `cargo check -p forge-ui` 通过；2 `internal_allowed()` 含新增边（forge-ui→forge-dispatch 读面 / forge-ui→forge-project / forge-ui→forge-spec）；3 `grep` 过渡口径关键词（分项求和 / 枚举 `project.runtime_dir` / 空态占位）零命中 |
| 三处切换后走查场景（壳徽标… | ui | 走查（沿 visual_walkthrough.rs + scenarios.rs 基建） | 三场景：壳徽标有数据态、项目切换弹层有数据态、概览时间线 / 审计分段有数据态；每场景与 studio-shell-common / studio-project-list-overview 区块清单逐区块一致 |

## 2. function 档

本 spec 无 function 档任务。过滤 / 分页窗口逻辑随 internal-api 读面在集成层覆盖（G3-AC1 的窗口反例），如实现中抽出具名纯函数（如 TimelineFilter 匹配谓词），按 bug-ledger 策略 §2 同范式补单元测；是否抽取归 code-master 接口设计，本策略不预设。

## 3. internal-api 档

**组装**：
- forge-dispatch 读面：测试进程内开临时文件库 → 跑既有 dispatch 迁移 + bug-ledger 的 project 域迁移（硬前置）→ 造数走真实写径（派发任务 / 规格流转 / 效果链重试）→ 直调 `pending_decisions / list_timeline / list_audit`。
- forge-project `list_projects`：同一迁移基座，经服务写径登记项目（`projects` 表随迁移在场），直调读面。

**错误路径表**：读面为主的面无拒收型错误路径；需钉死的异常面两条——

| 反例 | typed 码（占位，实现时对齐） | 断言 |
|---|---|---|
| project_key 无任何数据 | 空集合返回（非错误） | `pending_decisions` → 空 vec，计数 0；不抛错 |
| 前置迁移缺失（projects 表不在） | 打开即 typed 迁移拒开 | 沿 migration_guards 拒开范式断言错误码 |

**EXPLAIN QUERY PLAN**：对 `list_timeline`（带 stream+kind 过滤）、`list_audit`（带 project_key）各取一条代表性 SQL，对 dispatch_events 来源断言计划含 `idx_dispatch_events_timeline` 且无 `SCAN TABLE dispatch_events`，task_records 来源允许顺序扫描（已裁决）；SQL 来源口径同 bug-ledger 策略 §3（服务层同源，测试不复写漂移 SQL）。

## 4. ui / chore 档（G4）

**走查场景（三处切换后）**，沿 `crates/forge-ui/tests/visual_walkthrough.rs` + `tests/visual/scenarios.rs` 基建，新增三场景：

1. 壳徽标：≥1 项目有待裁决计数 → 徽标显示数值；计数为 0 → 徽标空态。
2. 项目切换弹层：列表来自 `list_projects`，每行三类计数在场且与集成层同值口径。
3. 概览「时间线 / 审计」分段：有数据态渲染事件行（stream/kind 标签可见），非空态占位。

每场景断言与 studio-shell-common、studio-project-list-overview 区块清单逐区块一致（走查 AC 不变的承接承诺）。

**质量门判据**：`cargo check -p forge-ui`；`internal_allowed()` 登记新增边后 `cargo check --workspace`；过渡口径 grep 零命中（关键词：分项求和口径注释 / `project.runtime_dir` 枚举 / 空态占位常量，切换 PR 内跑一次并留痕）。lints 登记本身不设测试层，属质量门。

## 5. 夹具

- 四行待裁决各 ≥1：输入未送达（造一条未送达输入的派发）、等待回答（工人提问写径）、等待验收（规格 awaiting_acceptance 流转 + 里程碑/路线图待验收各一）、受阻 · 失败（任务 blocked + 效果失败见下）。
- 时间线 / 审计事件：经真实派发与规格流转写径造 dispatch_events + task_records 行；规格流转造数依赖 forge-spec 项目级流转读面前置（见 §6）。
- 项目登记：经 forge-project 服务写径登记 ≥2 项目（`list_projects` 多项目断言）。
- 不可手工种行：dispatch_events / task_records / projects / 规格流转行——全部只走写径。
- **效果失败「三次重试用尽」真实造数**：走 dispatch 效果链真实重试路径——派发一个会失败的效果任务，让重试机制自然消耗三次后落「重试用尽」状态行；不做任何手工置计数或直改状态字段。若现有测试基建无驱动重试的入口，属缺口 §6。

## 6. 缺口与前置

- **前置顺序**：bug-ledger 迁移指纹 / 建库测试先绿 → forge-spec 项目级流转读面落地 → 本 spec 三读面集成测 → G4 切换与走查。项目级流转读面（`list_project_transitions` / `list_awaiting_acceptance`）已立为本 spec G3 的 AC，须先补最小实现与集成测（timeline 与 pending_decisions 的等待验收行依赖它）。
- **需补能力的点**：
  1. 效果链重试驱动入口：现测试基建若无「让重试自然耗尽」的触发面（如可控失败注入点），需在 forge-dispatch 测试 support 补一个真实路径驱动器；若实现侧无此缝，上抛 code-master 做注入缝架构决策。
  2. forge-spec 项目级流转读面：本 spec G3-AC4 交付，测试顺序在位。
  3. ui 走查基建对「弹层 / 徽标」两类区块的场景模板若未覆盖，需在 scenarios.rs 增场景定义（属产物作者职责，本策略只声明场景与断言）。
- 真库不涉及：本 spec 全部用临时库，不碰真实 dsh 库。

## 7. 不测什么

- MCP 工具面：读面不经 MCP，不测投影。
- forge-ui 组件单元级渲染细节：走查场景已按区块清单收口，不逐组件单测。
- pending_decisions 与 ui-design §3.3 的文案逐字比对：走查断言到「行类型在场 + 字段非空」，文案一致性归 ui spec 走查职责面。
- 性能 / 大数据量分页：量级与 bug-ledger 同（夹具量级），只测口径与计划，不做基准。
- task_stats 运行中工人数的内部算法：经 forge-task 既有面取值，只测投影一致，不重测其内部。

## 8. G5 页面聚合读模型（追加）

G5 全部为进程内组装（读模型 + 临时文件库 + 页面壳在测试组合根拼装），归集成层；缓存与失效行为沿页面实体的可观察面（重读计数）验证，不起 e2e。依据：ADR 决策 4（trait 注入 + 计数装饰器 + 真实规模夹具）、api-usage §0/§8、handoff §6 原则一（把调用次数写成断言、用真实数据量测）。

### 8.1 装配调用次数断言（计数装饰器）

**注入方式**：`StudioReader` trait 即注入缝（api-usage §0）。测试组合根构造 `CountingReader` 装饰器包裹真实读模型实现，逐次记录 `(方法名, typed 入参)`；页面经构造参数注入装饰器实例，正式装配路径零测试痕迹。装饰器落 `crates/forge-ui/tests/support/`（`mod support` 范式，同 forge-task / forge-dispatch 集成测惯例）。

**场景期望次数表**（数字母本 = api-usage §8，此处加断言落点与可红方式）：

| 场景 | 期望次数（常量） | 断言方式 |
|---|---|---|
| 挂载壳 + 概览 | 四个分区分别断言（architecture 11.4）：trait 面 shell_status 1 + overview_summary 1 + active_workers 1 + spec_cards 1 = **4**；聚合面 pending_decisions **1**；bug 面 list_bugs（概览 Bug 卡首页，limit 3）**1**；右栏面 forge_dirs::resolve 1 + views ≤ 3 = **≤ 4** | 挂载完成后四个分区计数各 == 期望常量 |
| 挂载透视页 | project_tree 1 + roadmap_xray 1 = **2**（左树已缓存时 == 1，见 §8.4） | 同上 |
| 打开规格详情 | spec_detail_card **1** | 同上 |
| 打开 Bug 台账 | bug_stats 1 + list_bugs 首页 1 = **2** | 同上 |
| 点开任务 / Bug 详情 | 各 **+1**（内核 query_task / get_bug 按需调用，不在装配期） | 点开动作后计数增量 == 1 |

**双规模跑法**：同一场景函数以夹具规模 S（§8.2 下限）与 S×2 各跑一遍，断言两轮计数相等且等于期望常量——「次数与规模无关」本身成为断言，而非只测一次。装饰器同时对入参做方法级去重计数，防「次数凑对但逐行换参调用」的假通过（如 spec_cards 被循环传每个 milestone id）。

**可红反例**（断言默认可红，逐条给出弄红路径）：

- 把 `spec_cards` 退回「list_specs 后逐行补读详情」：50 Spec 夹具下挂载壳 + 概览场景计数从 ≤ 11 涨到 ≥ 51+（每 Spec ≥ 1 次补读），`次数 == 11` 必红。
- 把 `spec_detail_card` 退回「query_spec + 逐任务 query_task」：75 任务夹具下计数从 1 涨到 ≥ 76，必红。
- 把分布图退回 `list_bugs` 全量聚合：Bug 台账场景从 2 涨到 ≥ 3，必红。

### 8.2 真实规模夹具（fx_scale_real，与小规模走查夹具分开）

**落点**：shell-common G8 夹具库（`crates/forge-ui/tests/visual/fixtures.rs`）新增规模放大包装 `fx_scale_real()` 及子函数，写径封装复用既有 G8 函数（`fx_multi_roadmap` 的 roadmap/里程碑/Spec 流转、`fx_task_chain` 的任务链、`fx_bug_types_20` / `fx_recurrence_chain` 的 record_bug + recurrence_of 路径），只做循环放大，不另起写径。

| 目标规模 | 造数方式 | 写径接口够用性 |
|---|---|---|
| ≥ 7 Roadmap × 里程碑 | create_roadmap / transition 序列 | 够用 |
| ≥ 50 Spec（含独立 Spec 与归属分布） | create_spec + transition_spec；典型分布 ~75 任务/Spec 对齐 handoff 真实库形态 | 够用 |
| ≥ 1000 任务 | add_tasks（batch 接口）+ 少量状态流转铺 `blocked / in_progress / done` 分布 | 够用；纯进程内 SQLite 本地写径，预估 < 10 s 量级 |
| ≥ 400 缺陷（含 ≥ 2 复发链、20+ error_type） | record_bug（含 recurrence_of） | 够用 |

预计总耗时秒级到十秒级——只在 §8.1 计数场景、§8.3 正确性、§8.6 性能取证调用，**不进提交门禁常规跑**（规模用例 `#[ignore]`，收口轮/nightly 取证跑）。**与小规模走查夹具分离**：五份 UI spec 走查继续用 fx_* 小夹具（截图可读性、区块清单逐行核对），scale 夹具独立模块，两套共享写径封装、不共享数据。

### 8.3 读模型正确性集成断言

| 读模型 | 断言 |
|---|---|
| `shell_status` | 逐字段非空；`pending_total` == 各项目 pending 之和；`open_bugs` == bug_stats open 同值口径 |
| `overview_summary` | 五格各自 == 分项读面同值（pending == pending_decisions 长度、ac_met/total == 各 Spec 投影之和、open_bugs == bug_stats、running == task_stats） |
| `active_workers` / `worker_detail` | 字段非空；worker_detail 事件流与 dispatch 事件同源条数一致 |
| `list_attempts` | offset 超界 → 空页 + total 不变；total == 过滤后总数、不随窗口变 |
| `project_tree` | `spec_total` == list_specs total；roadmap 节点数 == 7；各里程碑下 Spec 节点数之和 + standalone == spec_total（节点计数 == 分项读面）；排序未完成在前、同序 `(created_at DESC, id DESC)` 锚稳定（同秒两条可判先后） |
| `roadmap_xray` | `counts.{specs, tasks, milestones}` == 返回体对应 Vec 长度 == 分项读面之和；连线边可由返回体组装（每 Spec AC 至少可挂到一个任务或显式空态） |
| `milestone_view` | bugs == 该里程碑下属 Spec 的 Bug 集合（== list_bugs 同过滤 total）；其余同上口径 |
| `spec_cards` | `tasks_done/total`、`debt_count`、`ac_met/total` 各 == 对该 Spec 分项读面求和；分页 total 口径同上 |
| `spec_detail_card` | kpi 六值 == 分项和；AC 聚合口径 == project_criterion（全部命中任务最新结算 success 且 met → 达标；反例：一个命中任务结算 success 但未 met → 该 AC 不达标）；**settlement 取新**：对同一任务经真实写径产生两次结算（seq 1 失败、seq 2 success），断言证据行取 seq 大者的 commit/gate/artifacts；tasks 带 deps + waiting_on_me；inspector 字段非空 |

### 8.4 缓存失效

页面实体缓存是 ui 档行为，验证面取「重读计数」——在装配了 CountingReader 的页面实体上：

1. 首次装配：相关读模型计数各 +1。
2. 写径成功（transition_spec / add_tasks / record_bug）→ `invalidate(kind, key)` → 重读：**仅被失效 key 对应的读模型计数 +1**，其余 key 计数不变（断言装饰器计数不动 = 未失效的不重读）。
3. 同 key 连续两次写径：失效后各重读一次，计数恰好 +2，无重复重读。

**可红反例**：写径后不失效直接渲染 → 读到陈旧值（陈旧断言红）；写径后做全量失效 → 无关读模型计数 +1（「精确失效」断言红）。

### 8.5 typed 入参拒收

| 反例 | 断言 |
|---|---|
| Input 结构体携带未知字段（经 JSON 反序列化注入，serde `deny_unknown_fields` 或等价机制） | 返回 typed 错误码（`unknown_field` 类，实现时对齐），**不回退全量**——返回体不含未过滤行 |
| 枚举入参传非法值（如 status 过滤传入不存在状态） | typed 错误码（`invalid_enum` 类），不静默忽略、不当作无过滤 |

两例各断言：错误码精确匹配 + 装饰器证明读模型未被调用（拒收在入参层，不触库）。

### 8.6 性能预算（`#[ignore]` 取证，不进常规门）

- **失效合并**：连续 5 次写径命中同一 key → 重读计数 ≤ 2（300 ms 去抖）；在途重读期间再失效 → 不重复发起。
- **缓存上限**：打开第 17 个 spec 详情后第 1 个 `SpecDetailCard` 被逐出（装饰器重读计数验证）；项目切换后缓存清空。
- **只读连接**：结构守卫 grep `open_readonly` 在生产组合根 + `SharedConn` 不被 `SqliteStudioReader` 引用；连接池形态——`SqliteStudioReader` 内无 `Mutex<Connection>`（grep 结构守卫），在途连接数 ≤ 池上限。
- **读写不互斥**：另一连接持写事务 200 ms 期间发起读模型调用，读延迟 < 100 ms（单连接加锁形态必红）。
- **User 源免去抖**：`Loop` 源失效以 5 次/s 持续注入，期间注入一次 `User` 源失效——该 key 的重读立即发出（≤ 下一帧），不被卷入 300 ms 窗口。
- **首屏预算**：概览首屏装配端到端 ≤ 300 ms（scale 夹具、release、`#[ignore]` 取证）。

真实规模夹具（§8.2）、release 构建、临时文件库，各读模型单次调用端到端计时（冷热各 5 次取中位，沿 handoff §2 方法）：

| 读模型 | 预算 |
|---|---|
| shell_status / overview_summary / pending_decisions / active_workers / spec_cards / list_attempts / project_tree / bug_stats | ≤ 50 ms |
| roadmap_xray / milestone_view / spec_detail_card（聚合体，含 AC 证据与 settlement） | ≤ 100 ms |
| list_bugs 首页 / list_attempts 首页 | ≤ 50 ms |

预算依据：handoff 实测 detail 单次 ~40 ms——聚合读面单次若超预算即聚合层自身做慢（N+1 下沉失败或全量回体），与「装配请求数常量」互为表里（次数对、单次慢同样不可交付）。以 `#[ignore]` 集成测落库，收口轮跑一次留痕；不进提交门禁。

### 8.7 G5 AC → 验证层 → 断言表

| AC（原文前 20 字） | 验证层 | 核心断言 |
|---|---|---|
| 读模型门面 StudioReader 以 trait 暴露… | 集成 + 质量门 | §8.5 两反例红；质量门 grep：页面装配路径无内核逐项 API 直调（只允许点开处） |
| shell_status / overview_summary / …各为一次调用 | 集成 | §8.1 场景次数常量 + §8.3 字段/计数正确性 |
| AC 状态聚合与每任务最新 settlement… | 集成 | §8.3 spec_detail_card 行（聚合口径反例 + 双结算取 seq 大者） |
| 装配请求数断言（计数装饰器 + 规模下限） | 集成（scale 夹具） | §8.1 表 + 双规模次数不变 + 逐行补读反例必红 |
| 缓存与失效（写径后按 (kind,key) 精确失效） | 集成（页面实体可观察面） | §8.4 三条 + 两反例红；无轮询/每帧重读由「未失效 key 计数不变」承证 |

**需补的基建能力**：① `CountingReader` 装饰器（tests/support/，方法+入参记录与去重计数）；② `fx_scale_real()` 规模夹具（G8 库放大包装 + `#[ignore]` 跑法）；③ 页面实体在测试组合根的可装配面（构造参数注入 StudioReader 的壳——若页面构造不接受 trait 参数即缺注入缝，上抛 code-master 做架构决策）；④ 走查基建无需扩——本节全部集成测，不新增截图场景。
