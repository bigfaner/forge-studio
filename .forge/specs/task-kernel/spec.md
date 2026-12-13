# 任务卡内核与拆解：建卡、状态机、领取、结算门、修复链，以及拆解与复核

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。本 spec 承接总纲目标 4（任务卡内核），并给 [task-dispatch/spec.md](../task-dispatch/spec.md) 提供它依赖的内核。
> 两份 spec 共用本文第 1、2 章的全流程总览，总览只在这里写。
> 参照实现：dsh-forge 的 `plugins` 分支 worktree，钉在提交 `91a4736d`；依据见 `.forge/spikes/dsh-forge-function-map/task-loop.md`。内核按它的 TypeScript 领域层重写，只复用数据格式，不复用代码。

## 1. 全流程总览

```mermaid
flowchart TB
    approved["已批准的 spec"] --> decompose["拆解<br/>to-tasks 技能"]
    decompose -->|"单次 add_tasks"| cards["任务卡落库<br/>先校验后落库"]
    cards --> review["task-reviewer 复核<br/>阻断级修订后再复审"]
    review -->|"阻断级清零"| claim["领取<br/>claim_task"]
    claim --> worker["worker 执行<br/>读简报 · 调工具"]
    worker -->|"submit_task"| settle["结算四道门"]
    settle -->|"通过"| done["已完成"]
    settle -->|"受阻"| fix["自动建修复卡 · 阻塞原任务"]
    fix --> claim
    done --> link["结算后处理 · Spec 联动"]
    link -->|"没有可领取任务"| close["收口"]
    review -.->|"问题出在 spec 自身"| human["人裁决"]
```

| 阶段 | 谁驱动 | 程序保障 | 文本约束 | 写在 |
|---|---|---|---|---|
| 拆解 | 主 agent | `add_tasks` 的整批校验 | to-tasks 技能 | 本 spec |
| 复核 | 主 agent 派 `task-reviewer` | 无 | 技能里的复核与修订规则 | 本 spec |
| 领取 | 主 agent | 领取原子、前置守卫、工人槽 | 回执里的下一步 | 本 spec 与调度 spec |
| 执行 | worker | 结算门 | 注入的 worker 纪律 | 调度 spec |
| 结算 | worker 调 `submit_task` | 四道门、判据对齐 | submit-task 技能 | 本 spec |
| 修复链 | 内核 | 同事务建卡、挂边、阻塞、恢复 | 无 | 本 spec |
| 联动与收口 | 内核与主 agent | 推进目标、链推进 | 收口指引 | 调度 spec |

**根本需求界定**：把 dsh-forge 的任务卡内核独立出来重写成 Rust，让任意 agent 经 MCP 工具建卡、拆解、领取、提交；正确性靠工具，不靠技能。

**意图**：new-feature。

**不做的事**：

- 阶段门是 dsh 已退役的死路径，不迁。
- `task_type` 列的旧词表与按类型路由不迁，新任务该列写空串。
- e2e 红灯基线、归因卡、测试基线文档检查属于 dsh 的循环，不迁。
- 启动对账（把循环来源的在飞任务对账成已中断）不迁：Studio 的领取循环来源恒为否，在飞任务不自动判死，见调度 spec。
- 子图校验不迁。
- 拆解前的判例检索（bug 台账与知识库）本期不做，两个域都未交付。
- 不改动 dsh-forge 仓库的任何代码。

## 2. 方案

### 2.1 组成与依赖

```text
crates/
  forge-task       任务域：迁移、仓储、建卡、依赖、状态机、领取、结算、复核、修复链、审计、读面、检查点
  forge-mcp        十一个任务工具
  forge-cli        install 增写拆解技能与 task-reviewer 定义
```

- 依赖方向：forge-cli → forge-mcp → forge-dispatch → forge-task、forge-spec → forge-infra → forge-db。forge-task 只依赖 forge-infra 与 forge-db，不认识规格与调度。
- 调度域用到的三个接口由本 spec 定义：领取决词接受一个前置谓词；结算成功后有通知调度域的挂点；任务的最近一次进入受阻态的时间可查。
- 依赖白名单届时登记为：forge-task 允许依赖 forge-infra、forge-db。

### 2.2 数据与迁移

沿用 dsh 的六张表，不改结构，不给 dsh 的域加版本。

- **迁移原样携带**：task-loop 域 v1 到 v4 的语句文本逐字节照搬，指纹才对得上。v2 是整表重建，v3 加专家列，v4 把档位列改名并换算旧值。
- **域锚 `task-loop`**：版本行与指纹行落在自己的 `(domain, version)` 上。
- **开库同构 dsh**：WAL、忙等待 5000 毫秒、外键约束开、迁移在立即写事务内先重读版本再应用、事务内延迟外键校验、有待应用迁移时先备份。与规格 MCP 切片同一套开库代码。
- **只追加靠触发器**：结算、检查点、记录三张表上有六个禁改禁删触发器，照搬。

真实库的任务域事实（本机共库只读查询）：

| 项 | 值 |
|---|---|
| 已应用版本 | task-loop 域 1 到 4 |
| 四版指纹 | v1 `f94ba6da511fbd8ef8a44567dbacf545d4569dc0438b89ca3e28a8a5450d840c`；v2 `d3cffebe9436c53d58292cef6ff8bff83c9ceeec00e900a072df2c32a0b605f2`；v3 `ff6bc870f2fa3cd58d874d657b721d4a717405751d97723110ec9ddc4de12b3f`；v4 `68c7fd66d108583d096b8041bde7c3ca7a8cc6bb9cab409c152f72e089a04c6f` |
| 表 | `task_tasks`（18 列）、`task_edges`、`task_records`、`task_settlements`、`task_checkpoints`、`task_session_links` |
| 索引与触发器 | 显式索引 8 个、表级唯一约束 3 个、只追加触发器 6 个 |
| 记录表的操作者 | 约束允许 `plugin-tool`、`ui`、`core`；存量只有 `plugin-tool` 与 `core` |
| 记录表的循环来源 | 取值 0 与 1，Studio 恒写 0 |
| 边的来源 | 约束允许 `manual`、`fix-chain`、`autoconfig`；只有前两种有写入点 |
| 档位列 | JSON 数组，取值限六档 |

四个指纹固化为测试期望值。

### 2.3 建卡

- **先校验后落库**：单张与批量都先把全部问题收集完，有任何一项不合格整批拒绝、零落库；全过后在一个事务里两遍式写入（先任务后依赖边）。
- **校验项**：局部键批内唯一；标题非空；判据非空且无空白条目；专家键形制；档位非空且属六档词表，规格在场时是规格档位的子集；范围三键与相对路径；上下文键唯一；依赖无悬空、批内不成环；修复链的源任务与深度。
- **局部键分配**：常规任务顺延主号；修复任务 `fix-<n>`、商议任务 `disc-<n>` 各自取最大值加一。作用域是项目加容器。
- **任务级去重**：同来源、未到终态、简报与上下文都相同的修复请求复用既有卡；既有卡判据为空时补写。
- **环检测**：新边成环即拒，回报完整的环路径。
- **自动阻塞**：带修复来源且要求阻塞源任务的，在同一事务里把源任务置为受阻、挂等待边、写审计行，三者同成同败。
- **专家键**：本期只校验形制，专家注册表归能力管理节点。

### 2.4 修改与依赖

- 只有待领取、受阻、挂起三种状态的任务可改。
- 依赖可整体置换，也可增量增删；增删后做环校验。
- 受阻的任务补上依赖边后，在同一事务里补跑恢复判定：前置全部满足就回到待领取。

### 2.5 状态机

八个状态：待领取、进行中、已完成、受阻、挂起、已中断、已跳过、已拒绝。

- **三张边表**逐边照 dsh：程序面按「动作 + 目标状态」双键校验写入点；工具面是 `transition_task` 可达的边；人工面是八态减自身。
- **复用跨域机制层已有的通用引擎** `forge_infra::status_machine`，不另写状态机；三张边表各是一个 `StateMachine` 实例，任务域只写边表。**通用引擎不内置业务校验**：「人工专属」「必须写理由」由调用方读边表元数据自守；程序面的「动作」键是任务域自己的一张「来源 + 目标 → 允许的动作集」表，调用方先过引擎校验边，再查动作。引擎为此不扩字段。
- **人工专属边经 MCP 调用一律拒绝**。
- **两条程序写入走人工面的边必须保留合法**：落点核验失败把已完成转已中断；判据复核未达成把已完成转已中断。收窄人工面会让这两处失去合法性。
- 转移的现值更新与审计记录在同一事务。

### 2.6 领取决词

内核给调度域一个领取决词，不在 MCP 上直接暴露。

- **原子**：事务内复读状态，再按状态条件更新。条件更新语句接受调度域交来的前置谓词，工人槽由它表达。
- **守卫**：前置任务未全部到达终态（已完成或已跳过）即拒，回报未满足清单。
- **选取**：已中断的最早一张优先；否则最近到达终态的任务有就绪的直接后继就领它；否则就绪池按修复卡优先、优先级、创建序。
- **记录**：写一行领取记录，操作者 `plugin-tool`，循环来源 0，会话号由调度域给。
- **认领退回**：领取之后、worker 启动之前可以条件更新回领取前的状态，只有仍处于进行中的行才生效。
- 简报合成不在这里，见调度 spec。

### 2.7 结算

`submit_task` 是 worker 的收尾义务。结果两种：成功、受阻。

**四道门**，任何一道不过即拒、零落库：

1. **判据逐项闭环**：有判据的任务必须逐条给出是否达成与证据，任一条未达成不能以成功结算；修复任务的判据必须核销。
2. **档位逐档核对**：界面与对外接口两档要有真机证据或欠账申报；边界之内一档要有集成测试路径；纯函数一档要有单元测试路径；多档取且。
3. **欠账申报**：只对界面与对外接口两档开放；申报的规格文件须在检出里存在。
4. **提交物一致性**：申报了改动的文件却没有提交哈希即拒；顶层文件清单须等于分组清单的并集减去删除项。

- **判据同序对齐**：提交的判据与定义侧逐条对齐，条数不符即拒。文本比较先去首尾空白并折叠全半角，相等即对齐；否则互为前缀且短边不少于长边的六成才对齐。
- **两种补充报告**：等待，带结构化的问题，转待人；无需处理，发现没有活可干。
- **证据形状**：真机证据是产物路径列表，路径必须存在于盘上；欠账是欠的规格文件清单。
- **结算行只追加**：同一任务链内序号递增，带判据核销快照、提交哈希、证据全文。

### 2.8 判据复核

主 agent 在 worker 结算后逐条复核判据，是「做完没做对」的对账关口。

- 只能由主 agent 调用；调用来自 worker 时拒绝。
- 每条结论必须命中定义侧判据或历史结算项的原文。
- 追加一行来源为复核的结算记录，不改旧行。
- 复核未达成时，已完成的任务转为已中断，并按修复链派生修复卡。

### 2.9 修复链

- **受阻即建卡**：结算为受阻时自动建一张修复任务，以出问题的任务为来源，挂等待边并阻塞源任务，同一事务。
- **修好即恢复**：修复任务完成或跳过时，反查它的后继，受阻且前置全部满足的回到待领取。
- **深度上限**：修复链深度超过 6 时拒绝建卡并提示人工介入。商议任务不占深度。
- **修复卡可复用**：见 2.3 的任务级去重。

### 2.10 流转与纠偏

- `transition_task`：人工纠偏入口，必须带理由；校验走人工面还是工具面由调用方声明。
- `requeue_task`：把进行中或已中断的任务修订简报后排回待领取，事务内复验没有在飞的占用。
- 解除阻塞：受阻回到待领取。

### 2.11 审计与读面

- **每个动作一行只追加的审计记录**：动作、前后状态、原因、操作者、会话号、时间。
- **读面**：列表（按状态与关键词过滤）、单任务（前置、等待我的、记录、会话四节）、统计（八态分布与未满足前置的待领取数）、依赖图、详情、结算记录。
- 列表与就绪集的查询走容器索引，不全表扫描。

### 2.12 检查点

- 检查点行只追加，里程碑类的唯一键是项目、容器、标记、波次。
- `review-wave-N` 缺省取当前最大波次加一；同一波只落一行。
- 四项指标按容器现算：首过率、返工比、评审波次、修复密度。复核来源的结算行不计入。

### 2.13 工具面

| 类 | 工具 |
|---|---|
| 建卡与改卡 | `add_tasks`、`update_task` |
| 查询 | `list_tasks`、`query_task`、`task_stats` |
| 结算与复核 | `submit_task`、`review_task_ac` |
| 流转与纠偏 | `transition_task`、`requeue_task` |
| 检查点 | `record_impl_checkpoint`、`query_impl_checkpoints` |

- 名字与参数同 dsh 的内置工具。
- 工具回执末尾带下一步指引。
- 人专流转经 MCP 调用被拒并返回明确错误。
- 领取决词不单独成工具，由调度 spec 的 `claim_task` 承载。

### 2.14 拆解与复核

**拆解技能 `to-tasks`**，随 `install` 安装，给主 agent 用。在 dsh 原文基础上去掉判例检索一节，其余照搬：

- **只拆已批准的规格**；待评审的先请用户批准，已完成的冻结不可拆。
- **一条判据一个任务**：每条验收判据逐字落到恰好一个任务的判据里，禁转述。
- **粒度**：一张任务是 worker 一次能独立收口的量；判据超过 3 条或范围跨 4 个以上不相关目录是过大的信号。
- **每张卡必填专家与档位**：档位取自判据写明的验证方式，是规格档位的子集；界面与对外接口的真机取证独立成卡；档位一经定下不为过结算门而改。
- **实机取证类任务的环境前置**写进简报：被测版本下限、宿主入口来源、隔离要求，缺一不提交。
- **单次 `add_tasks` 提交全批**，禁散调拼批。
- **提交前十条自查**。
- **收尾复核**：建卡后、派发前，主 agent 派 `task-reviewer` 复核整批；修订只经 `update_task`；改完交同一专家复审；仍有阻断级问题或问题出在规格自身时停下呈给用户。

**复核专家 `task-reviewer`**，装成 Claude Code 子代理定义，只读：

- 工具：读文件、搜索，外加继承的规格与任务查询工具。
- 五个复核面：对规格的忠实度、判据自身矛盾、任务间冲突、可执行性、档位。
- 结论分两级：阻断级穷举（漏判据、判据改写、判据互斥、任务冲突、不可执行、夹带、承诺无承载、档位越界、真机取证混入实现卡）；其余为建议级。
- **复核结论不落库、不作领取的门**，沿用 dsh，只靠技能约束。

### 2.15 交付档位

`internal-api`（内核、迁移、结算门、修复链，进程内组装真实库）、`public-api`（十一个工具的契约、拆解真机走通）、`function`（状态机边表、判据对齐、环检测、局部键分配、检查点指标、技能与专家文本、安装的文件操作）。

## 3. 改动范围（事实）

### 3.1 触点清单

| 路径 | 内容 |
|---|---|
| `crates/forge-task/Cargo.toml`、`src/{lib,migrations,repos,machines,add,update,claim,submit,review,fixchain,transition,query,list,checkpoints,audit,errors}.rs` | 任务域 |
| `crates/forge-task/tests/`、`tests/fixture/` | 进程内集成测试；共库样本与指纹期望 |
| `crates/forge-mcp/src/tools/{task_cards,task_query,task_settle,task_transition,checkpoint}_tools.rs` | 十一个工具 |
| `crates/forge-cli/src/install/{skill,expert}.rs`（改）、`assets/skills/to-tasks.md`、`assets/experts/task-reviewer.md` | 拆解技能与复核专家 |
| `lints/src/lib.rs`（改） | 登记 `forge-task` 的依赖白名单 |
| `.forge/specs/forge-studio/spec.md`（改） | 目标 4 指向本 spec |
| `.forge/specs/task-dispatch/spec.md`（改） | 前置改为本 spec |

lint 文件的改动须经用户批准。

### 3.2 复用核销

- **迁移语句**：`plugins/task-loop/host/db/migrations/version-{1,2,3,4}.ts`，原样携带。
- **建卡**：`host/domain/tasks/add.ts`：局部键分配 `:123-164`、环检测 `:170-202`、链深上溯 `:223-296`、修复卡复用 `:391-460`、自动阻塞 `:531-548`、单张 `:556-846`、批量与零写点校验 `:900-1182`、批内环 `:1185-1241`。
- **修改**：`host/domain/tasks/update.ts:69-258`。
- **状态机三面**：`host/domain/tasks/state-machine.ts:70-126`、`:161-218`。
- **领取**：`host/domain/tasks/claim.ts`：就绪谓词 `:72-74`、就绪选择 `:161-198`、认领退回 `:483-507`、主体 `:240-464`。
- **结算**：`host/domain/tasks/submit.ts`：四道门 `:463-675`、主体 `:411-706`；欠账文件 `host/domain/tasks/evidence-debt-files.ts`。
- **判据对齐**：`host/domain/tasks/ac-match.ts:17-259`；判据合格谓词 `ac-predicate.ts:10-21`。
- **判据复核**：`host/domain/tasks/service.ts:301-520`。
- **修复链**：恢复钩子 `host/domain/tasks/transition.ts:47-108`；修复判别 `fix-predicate.ts`。
- **流转与纠偏**：`transition.ts:126-182`、`unblock.ts:30-74`、`requeue.ts:41-92`。
- **读面**：`query.ts`、`list.ts`、`detail.ts`、`session-links.ts`。
- **检查点**：`host/domain/checkpoints/service.ts:243-332`、`metrics.ts:52-132`。
- **仓储与迁移 DDL**：`host/db/repositories/settlement-repo.ts:182-282`；`version-1.ts:53-172`。
- **拆解技能**：`skills/to-tasks/SKILL.md`，去第五节。
- **复核专家**：`experts/task-reviewer.md`，正文照搬，只换工具名。
- **工具描述**：`host/tools/add-tasks.ts` 的规则清单是工具描述文本的来源。
- **规则先转契约测试**：dsh 的现有测试当规格，先写测试再写实现。

### 3.3 测试缝

| 依赖 | 缝 | 替身 |
|---|---|---|
| 时钟 | 时钟接口 | 固定时钟 |
| 检出根（欠账规格文件存在性、证据产物存在性） | 检出根解析 | 临时目录 |
| 文件系统 | 不设缝 | 真实临时目录 |
| forge 根候选、库文件存在性 | 环境探针，已有 | 临时目录与假探针 |
| 调度域交来的前置谓词 | 构造参数 | 恒真与恒假的谓词 |

- 并发写用临时文件库与两个连接。
- 夹具经 `add_tasks`、`submit_task` 的公开写径产生，不手工插行。

### 3.4 真机取证方式

- **环境**：本机 Claude Code，交互式会话；真实的共库。
- **测试项目**：`.forge/tmp/` 下的一次性目录；一份已批准的小规格，含四到六条判据。
- **链路**：用户对主 agent 说「拆解某规格」→ 单次 `add_tasks` → 派 `task-reviewer` 复核 → 按意见修订 → 复审通过。
- **断言落点**：`list_tasks` 读到的任务数与判据文本、dsh 侧 `list_tasks` 读到同一批。
- **证据形式**：会话记录导出、两侧 `list_tasks` 的输出。

### 3.5 已知限制

- 专家键只校验形制，指向不存在的专家要到派发时才由调度 spec 的回执注明。
- 复核结论不落库，阻断级问题带着派发只能靠技能约束。
- dsh 循环写下的循环来源为是的记录，Studio 不碰。

## 4. 裁决记录

| # | 事项 | 结论 |
|---|---|---|
| 1 | 组织 | 内核与拆解成本 spec；全流程总览只在这里写，调度 spec 链接过来 |
| 2 | 数据 | 六表与四版迁移原样携带，不给 dsh 的域加版本 |
| 3 | 状态机 | 三张边表逐边照 dsh；两条程序写入人工面的边保留合法 |
| 4 | 领取 | 内核出领取决词，不在 MCP 上暴露；前置谓词表达工人槽 |
| 5 | 复核约束 | 沿用 dsh，复核结论不落库、不作领取的门 |
| 6 | 判例检索 | 本期不做 |
| 7 | 对齐基线 | 未单独裁决的行为按 dsh 在钉住提交上的实现 |
| 8 | 档位 | internal-api + public-api + function |

## 5. 目标与验收判据

各判据所属档位见方括号。文本类判据由人对照正本文件逐条核对。

### 目标 1：数据与迁移

- 能打开按 dsh 迁移链建出的共库样本并读出任务域六张表。〔internal-api〕
- 打开前后库结构快照零差异。〔internal-api〕
- 打开前后其它域的版本行不变。〔internal-api〕
- task-loop 域四版的迁移指纹与 2.2 所列的期望值一致。〔internal-api〕
- 空库可自行应用 task-loop 域 v1 到 v4 迁移。〔internal-api〕
- 空库应用迁移后落下与 dsh 同算法的指纹。〔internal-api〕
- 本域指纹不一致时拒绝打开。〔internal-api〕
- 本域版本高于代码上限时拒绝打开。〔internal-api〕
- 六个只追加触发器在建库后存在。〔internal-api〕

### 目标 2：建卡与依赖

- 任务卡可单张创建。〔internal-api〕
- 任务卡可批量创建。〔internal-api〕
- 批量创建时任一项不合格则整批被拒。〔internal-api〕
- 批量创建被拒时零落库。〔internal-api〕
- 局部键在批内重复时被拒。〔internal-api〕
- 常规任务的局部键按容器内最大主号顺延。〔function〕
- 修复任务的局部键按 `fix-<n>` 取最大值加一。〔function〕
- 验收判据缺失或含空白条目时被拒。〔internal-api〕
- 档位为空或不在六档词表内时被拒。〔internal-api〕
- 任务档位超出规格档位时被拒。〔internal-api〕
- 依赖指向不存在的任务时被拒。〔internal-api〕
- 新增依赖成环时被拒。〔internal-api〕
- 成环被拒时回报完整的环路径。〔internal-api〕
- 依赖可整体置换。〔internal-api〕
- 依赖可增量增删。〔internal-api〕
- 增删依赖后成环时被拒且依赖不变。〔internal-api〕
- 只有待领取、受阻、挂起三种状态的任务可改。〔internal-api〕
- 其余状态的任务修改被拒。〔internal-api〕

### 目标 3：状态机

- 任务状态按程序面边表校验写入。〔internal-api〕
- 任务状态按工具面边表校验写入。〔internal-api〕
- 任务状态按人工面边表校验写入。〔internal-api〕
- 三张边表与 dsh 逐边一致。〔function〕
- 流转缺必填理由时被拒。〔internal-api〕
- 流转的现值更新与审计记录在同一事务写入。〔internal-api〕
- 人工专属边经 MCP 调用被拒并返回明确错误。〔public-api〕

### 目标 4：领取决词

- 领取在事务内复读状态后按状态条件更新。〔internal-api〕
- 前置未全部到达终态时领取被拒并返回未满足清单。〔internal-api〕
- 前置谓词为假时领取不生效。〔internal-api〕
- 已中断的任务里最早的一张优先被领取。〔internal-api〕
- 最近到达终态的任务有就绪的直接后继时领取该后继。〔internal-api〕
- 没有可续接与可延续的任务时按修复卡优先、优先级、创建序领取。〔internal-api〕
- 同一任务被两个并发调用领取时恰有一个成功。〔internal-api〕
- 领取记录的操作者记为 plugin-tool。〔internal-api〕
- 领取记录的循环来源记为否。〔internal-api〕
- 认领退回只对仍处于进行中的行生效。〔internal-api〕

### 目标 5：结算

- 结算成功时任务终态与结算行在同一事务写入。〔internal-api〕
- 判据任一条未达成时不能以成功结算。〔internal-api〕
- 有判据的任务未逐条给出结论时被拒。〔internal-api〕
- 提交的判据条数与定义侧不符时被拒。〔internal-api〕
- 提交的判据与定义侧仅首尾空白或全半角不同时对齐。〔function〕
- 提交的判据与定义侧互为前缀且短边不少于六成时对齐。〔function〕
- 界面与对外接口两档没有真机证据也没有欠账申报时被拒。〔internal-api〕
- 边界之内一档没有集成测试路径时被拒。〔internal-api〕
- 纯函数一档没有单元测试路径时被拒。〔internal-api〕
- 界面与对外接口两档以外的任务申报欠账时被拒。〔internal-api〕
- 申报欠账时规格文件不存在于检出即拒。〔internal-api〕
- 申报了改动文件而没有提交哈希时被拒。〔internal-api〕
- 证据里的产物路径不存在于盘上时被拒。〔internal-api〕
- 结算被拒时零落库。〔internal-api〕
- 结算可提交等待报告并带结构化问题。〔internal-api〕
- 结算可提交无需处理报告。〔internal-api〕
- 结算行只追加，修改与删除被触发器拒绝。〔internal-api〕

### 目标 6：判据复核与修复链

- 判据复核只能由主 agent 调用。〔public-api〕
- 复核结论未命中定义侧或历史结算项时被拒。〔internal-api〕
- 复核追加一行来源为复核的结算记录，旧行不变。〔internal-api〕
- 复核未达成时任务转为已中断。〔internal-api〕
- 复核未达成时按修复链派生修复卡。〔internal-api〕
- 结算为受阻时自动建一张修复任务。〔internal-api〕
- 受阻结算时建卡、挂等待边、阻塞源任务在同一事务。〔internal-api〕
- 修复任务完成后源任务回到待领取。〔internal-api〕
- 修复链深度超过 6 时拒绝建卡。〔internal-api〕
- 深度超限时回执提示人工介入。〔internal-api〕
- 同来源同内容的修复请求复用既有卡而不新建。〔internal-api〕

### 目标 7：审计、读面与检查点

- 每个动作写入一行只追加的审计记录。〔internal-api〕
- 审计记录带前后状态、原因与操作者。〔internal-api〕
- 任务可按状态与关键词过滤列出。〔internal-api〕
- 单任务查询带前置、等待我的、记录、会话四节。〔internal-api〕
- 统计返回八态分布。〔internal-api〕
- 依赖图返回容器内的任务与边。〔internal-api〕
- 就绪集查询走容器索引。〔internal-api〕
- 检查点行只追加。〔internal-api〕
- 同一里程碑类的检查点重复登记时被拒。〔internal-api〕
- `review-wave-N` 缺省取当前最大波次加一。〔function〕
- 四项指标按容器现算，复核来源的结算行不计入。〔function〕

### 目标 8：工具面

- 提供的任务工具恰为 2.13 所列十一个。〔internal-api〕
- 十一个工具的名字与 dsh 内置工具一致。〔internal-api〕
- 十一个工具的参数与 dsh 内置工具一致。〔internal-api〕
- 工具集里没有派发循环、停止循环工具。〔internal-api〕
- 写工具的回执末尾带下一步指引。〔public-api〕
- `review_task_ac` 由 worker 调用时被拒。〔public-api〕

### 目标 9：拆解与复核

- 安装拆解技能 to-tasks。〔function〕
- 拆解技能规定只拆已批准的规格。〔function〕
- 拆解技能规定每条验收判据逐字落到恰好一个任务。〔function〕
- 拆解技能规定每张卡必填专家与档位。〔function〕
- 拆解技能规定界面与对外接口的真机取证独立成卡。〔function〕
- 拆解技能规定单次 `add_tasks` 提交全批。〔function〕
- 拆解技能含提交前的十项自查。〔function〕
- 拆解技能规定建卡后派 task-reviewer 复核。〔function〕
- 拆解技能规定阻断级问题修订后复审。〔function〕
- 拆解技能规定问题出在规格自身时停下呈给用户。〔function〕
- 拆解技能不含判例检索。〔function〕
- 安装 task-reviewer 的子代理定义。〔function〕
- task-reviewer 的正文与 dsh 档案逐字相同，只换工具名。〔function〕
- task-reviewer 的工具只有读文件与搜索。〔function〕
- Claude Code 会话里主 agent 经单次 `add_tasks` 建出一批任务。〔public-api〕
- 主 agent 派 task-reviewer 复核并按意见修订。〔public-api〕
- dsh 侧 list_tasks 读到同一批任务。〔public-api〕
