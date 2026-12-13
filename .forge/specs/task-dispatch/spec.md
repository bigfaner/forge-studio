# 任务调度：主 agent 步进领取、原生 subagent 执行，调度状态与编排归 Studio

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。本 spec 承接总纲目标 6（事件驱动调度）与目标 8（执行器适配）在「主 agent 驱动」形态下的交付。
> 前置：[task-kernel/spec.md](../task-kernel/spec.md)（任务卡内核与拆解）。本 spec 只写调度，不写建卡、状态机、结算门与拆解。
> **全流程总览在 task-kernel 的第 1、2 章**：从已批准的规格到收口，每个阶段谁驱动、哪份 spec 承载，只在那里写。
> 参照实现：dsh-forge 的 `plugins` 分支 worktree，钉在提交 `91a4736d`；依据见 `.forge/spikes/dsh-forge-function-map/task-loop.md`。

## 1. 使用场景

```mermaid
flowchart TB
    human["人<br/>在主对话里发起 · 在 Studio 查调度与进度"]
    subgraph agent["任意宿主 Agent"]
        main["主 agent<br/>按回执步进：领一张 → 派原生 subagent → 再领"]
        worker["原生 subagent<br/>读简报文件干活 · 调 submit_task"]
        main -->|"宿主原生子代理"| worker
    end
    subgraph studio["Forge Studio"]
        kernel["步进内核<br/>编排门 · 工人槽 · 原子领取 · 简报合成<br/>结算后处理 · 处置簿 · Spec 联动"]
        hooks["hook 入口集<br/>绑定会话 · worker 启停 · 收尾守卫"]
        aux["调度表 · 尝试记录 · 编排链<br/>进度事件 · 通知记录"]
        kernel --> aux
        hooks --> aux
    end
    main -->|"MCP：claim_task · submit_triage"| kernel
    worker -->|"MCP：submit_task"| kernel
    main -.->|"hook 自动触发，模型不参与"| hooks
    worker -.->|"hook 自动触发，模型不参与"| hooks
    kernel -.->|"极简回执 = 下一步指令"| main
    human -->|"task_stats"| aux
```

**根本需求界定**：对齐 dsh-forge 的任务调度，由主 agent 调度、原生 subagent 当 worker；事件通知、进度管理、任务链编排等辅助功能抽到本应用，不依赖各个 agent。确定性的环节由宿主 hook 触发，不靠模型自觉。

**意图**：new-feature。总纲原定由 Studio 起无头命令行进程当 worker，本 spec 取而代之。

**接入前提**：有子代理机制，且有 hook。没有 hook 的 agent 送不进会话身份，worker 也拿不到纪律，不接入调度。

**不做的事**：

- 不起任何 agent 的进程，不维护无头命令行执行器适配表。
- 不采集 subagent 内部的工具调用步骤。
- 不做系统通知与看板，通知只落库、可查询。
- 不自动把在飞任务判为失联。
- 不开放暂停、重试、回答工人问题的 MCP 工具（沿用总纲权限面）。
- 不提供 `dispatch_task`、`stop_task_loop` 这类循环工具。
- 不实现 bug 台账内核；处置时的复发候选查询依赖节点 4，未交付前该信号留空。
- 不改动 dsh-forge 仓库的任何代码。

## 2. 方案

### 2.1 组成

```text
crates/
  forge-dispatch   调度域：步进内核、调度表、尝试记录、编排链、处置簿、进度与通知、简报合成、Spec 联动
  forge-mcp        新增 5 个对外工具与 4 个 hook 专用工具
  forge-cli        install 增写环境变量、hook 配置、执行阶段专家定义与技能
```

- 依赖方向：forge-cli → forge-mcp → forge-dispatch → forge-task、forge-spec → forge-infra → forge-db。
- forge-task 是任务卡内核，由 task-kernel 交付。调度域用到它的三样东西：接受前置谓词的领取决词、结算成功后的挂点、任务最近一次进入受阻态的时间。
- 依赖白名单届时登记为：forge-dispatch 允许依赖 forge-task、forge-spec、forge-infra、forge-db。
- 调度域直接依赖规格域：结算后推进规格目标的联动写在调度域里，将来对 bug 台账的复发候选查询同样直接依赖。
- **将来的无人值守驱动复用本调度域**：领取原子、工人槽、编排门、尝试记录都只有这一份。总纲里的效果队列与定时趟只承载驱动方式与副作用，不另写一套调度。

### 2.2 步进协议

```mermaid
sequenceDiagram
    participant M as 主 agent
    participant S as Studio 步进内核
    participant W as 原生 subagent
    M->>S: claim_task(project_path, slug)
    S->>S: 编排门 → 处置判定 → 工人槽 → 领取 → 简报落盘
    S-->>M: 任务键 · 专家名 · 简报路径 · 几行指令
    M->>W: 按专家名派发，提示为读简报文件
    W->>S: submit_task
    S->>S: 结算四道门 → 结算后处理 → Spec 联动
    W-->>M: 摘要
    M->>S: claim_task（下一张）
    M->>S: claim_task（没有任务）
    S-->>M: 收口指引
    M->>S: review_task_ac（交叉评审，逐张）
    M->>S: record_impl_checkpoint（retro-done）
```

- **只有三个动作**：`claim_task` 新增；`submit_task`、`transition_task` 沿用 task-kernel 提供的工具。
- **结算后处理挂在 `submit_task` 上**，对应 dsh 的越径结算。不设「worker 回来了」的动词。
- **下一步在下一次领取时现算**。回执有七种：领到、要求处置、处置进行中、工人槽被占、被编排门拒、待人、没有任务（附收口指引）。
- **worker 跑完没提交**：由 hook 拦一次（见 2.5）；仍不提交，下一次领取回执「工人槽被占」，主 agent 用 `transition_task` 转已中断后再领。

`claim_task` 的判定顺序：

1. 运行待人 → 回执待人，不领取。
2. 编排门 → 没有开链时恒过；否则按 2.7 的三种拒绝判定。
3. 有受阻且无活后继的任务 → 有缓存决策的先重放执行，再败则升级待人；无缓存决策且不在途的，落「要求处置」行并写处置提示词，回执要求处置；无缓存决策且在途的，回执处置进行中。
4. 工人槽被占 → 回执被占。
5. 领取。选取顺序对齐 dsh：最早的已中断任务优先续接；否则最近到达终态的任务若有就绪的直接后继，优先领它；否则就绪池按修复卡优先、优先级、创建序。
6. 没有可领取任务 → 写运行的结束时间，记 `first-pass-complete`，回执收口指引（收口流程见 2.10）。

**简报落盘在领取事务提交之后**。落盘失败时把这次领取回退到领取前的状态，回执报错，不让槽被占死。处置提示词同样在「要求处置」行的事务之后落盘，写失败不回滚该行，下一次领取重写。

### 2.3 工人槽

工人槽是同一容器内允许同时处于进行中的任务数，首期固定为 1。

- 槽的占用不是计数器，是容器内 `task_status = 'in_progress'` 的行数。
- **槽计数与领取在同一个写事务里**：领取的条件更新语句附带「容器内进行中的任务数未达上限」的谓词。领取决词由 task-kernel 定义并接受前置谓词，调度域把槽的谓词交给它。不在事务外先数再领。
- 两个调用并发时，后到的在写锁释放后才会执行它的条件更新，此时数到已达上限，领取不生效，回执被占。
- 它与「领取原子」是两道独立防线：后者保证一张任务不被两人同时领，前者保证不同时有多张在进行。两者在同一条语句里生效。

### 2.4 调度表与运行

- **运行属于容器**，不属于会话：一个容器一份运行登记，换会话、换 agent 可直接接手。
- **运行的开始与结束**：领取时若运行已结束则重开，写新的开始时间；「没有任务」回执时写结束时间，当前驱动行同时结束。
- **调度表记谁在驱动**：运行登记之下按时间追加驱动行，记 agent、会话号、启动时间、最近领取时间、结束时间。驱动方变了或运行重开就追加一行，旧的不删。
- **每次领取一行尝试记录**：任务、专家名、会话号、领取时间、worker 的子代理标识与启停时间、终态、是否被拦过、是否派错。
- **运行状态是推导的**，不单独存：有待人事项即待人；运行登记有结束时间即结束；其余为运行中。

### 2.5 hook 入口集

Studio 定义四个入口，与宿主适配分离；本期实现 Claude Code 适配。入口都经 MCP 工具承载，模型不参与调用。

**入口契约与宿主无关**：每个入口只声明「宿主事件 × 输入字段 × 可返回的效果」。宿主的怪癖收在适配层与安装资产里，不进入口语义。

| 入口 | 宿主事件 | 输入 | 可返回的效果 |
|---|---|---|---|
| `hook_bind_session` | 主 agent 调任一 Studio 工具之前 | 会话号、工作目录、是否来自子代理 | 无 |
| `hook_record_worker_start` | 子代理启动 | 子代理标识、子代理类型、是否来自本会话 | 注入内容 |
| `hook_check_worker_stop` | 子代理结束前 | 子代理标识、子代理类型 | 拦停并给理由 |
| `hook_check_stop` | 主 agent 结束响应前 | 会话号、工作目录 | 拦停并给一句话 |

- **绑定**：把会话号、会话工作目录绑到这条连接。同一连接后到的绑定生效。调用来自子代理时不改绑定，所以 worker 结算时的工具调用不会动到主会话的身份。
- **绑定不落库**：存在 MCP 连接级状态，生命周期等于连接，断开即失效；重连后首个 Studio 工具调用重新绑定。
- **拦停的返回形状**：工具结果是文本化的 JSON，含 `decision` 与 `reason`；放行时不返回内容（裁决 36）。
- **子代理的识别**：子代理类型等于该会话最近领取的容器里，某个在飞尝试的专家名或通用 worker 名，才算这个尝试的 worker。对不上时不绑定、不注入，进度里记一笔偏差。
- **只拦一次**：「是否被拦过」记在尝试记录上。同一次尝试第二次未结算停止时放行，并把任务标为跑完未结算。
- **放行时不返回任何内容**：在子代理结束事件上返回内容会让它继续干。
- **收尾守卫先问「本会话在调度吗」**：调度表里有一条未结束的驱动行，其会话号等于本连接绑定的会话号，才算在调度。不满足时不返回任何内容，主 agent 正常结束。
- **没绑定过的连接无效果**：会话里没调过 Studio 工具，就没有绑定，守卫不产生任何输出。
- **别的会话在调度与本会话无关**：同一容器由另一个会话驱动时，本会话的守卫不触发。
- **收尾守卫的另三种放行**：工人槽被占、运行待人、运行已结束。
- **一个会话调度多个容器时**，守卫取该会话最近领取的容器。
- **拦停内容只有一句**：容器名加此刻该做的一件事，例如「<容器> 还有 3 张就绪任务，调 claim_task」。不重复回执全文。
- **拦停说的事与 `claim_task` 的回执用同一套计算**，不会出现守卫说该继续、领取却拿不到。
- **领了没派、派错了人都可辨**：领取后超过阈值时间没有匹配的 worker 启动信号，进度里标出。
- **四个工具对模型可见**，名字带 `hook_` 前缀，描述首行写明由宿主自动调用。三个检查只读（跑完未结算的标记除外）。`hook_bind_session` 是唯一有副作用的：被直接调用会改写本连接的绑定。

`hook_record_worker_start` 返回的内容形如：

```json
{
  "hookSpecificOutput": {
    "hookEventName": "SubagentStart",
    "additionalContext": "<worker 恒定核心段>\n<本档质量门禁>\n任务目录：<路径>\n先读简报：<路径>"
  }
}
```

**Claude Code 适配层的怪癖**（依据 3.3 的实测与官方文档，换宿主时重谈）：

- 四个事件上 `mcp_tool` 型可用；会话启动事件上不可用，所以绑定挂在工具调用之前。
- 主 agent 的收尾拦停连续 8 次后会被宿主覆盖，每调一次工具清零。
- 子代理结束事件上返回任何内容都会让它继续。
- 单个注入字段上限一万字符。
- 子代理共享父会话的 MCP 连接。

### 2.6 身份与项目寻址

```mermaid
flowchart LR
    env["MCP 条目的环境变量<br/>FORGE_AGENT"] -->|"启动时"| mcp["Studio MCP 进程"]
    hook["hook_bind_session<br/>session_id · cwd"] -->|"首次工具调用前"| mcp
    mcp --> row["调度表驱动行<br/>agent · 会话号"]
    mcp --> path["项目寻址缺省<br/>会话工作目录"]
```

- **agent 标识**来自 MCP 条目的 `env`，由 `install --agent` 写入。
- **会话号**由 hook 送入，主 agent 不知道也不传。
- **项目寻址缺省顺序**：已绑定的会话工作目录 → MCP 进程工作目录。
- **领取记录的会话号**写带前缀的标识，形如 `claude-code:<会话号>`。核实为「一条连接不对应一个主会话」时，改用连接标识并标注来源。

### 2.7 编排链

- 链是项目内一组有序的规格，同一时刻每个项目至多一条开链。**这一点与 dsh 不同**：dsh 的链按会话存在会话投影里，换会话就断；这里存 Studio 库，换会话、换 agent、重启进程都不丢。
- 工具：`create_schedule`、`update_schedule`、`stop_schedule`；查询并入 `task_stats`。
- **编排门在 `claim_task` 里，三种拒绝**：容器不在链内；容器是链头的直接后继而上一节点未收口；其余非链头。没有开链时恒过。
- **收口标记的单一事实源**是链的已收口清单。
- **自动推进**：记 `retro-done` 的容器是链内节点即收口；末节点收口时链关闭，原因为链完成。

### 2.8 阻塞处置

```mermaid
flowchart LR
    claim["claim_task 发现受阻且无活后继"] --> mark["落要求处置行 · 写处置提示词"]
    mark -->|"回执：要求处置"| main["主 agent 派 triage-analyst"]
    main -->|"决策 JSON"| submit["submit_triage"]
    submit --> check["内核校验：动作枚举 · 报告合格 · 次数上限<br/>链深余量 · 外部容器存在"]
    check -->|"add-fix"| fix["建修复卡 · 阻塞源任务"]
    check -->|"split-remainder"| split["建余量卡"]
    check -->|"wait-external"| wait["挂起等外部"]
    check -->|"escalate"| human["标为待人"]
    check -->|"不合格"| reject["拒绝 · 处置簿记失败行并计次"]
    check -->|"合格且执行成功"| done["处置簿记结果行 · 在途随之失效"]
```

- 四种动作：`add-fix`、`split-remainder`、`wait-external`、`escalate`。语义判断归 triage 子代理，程序只做解析、校验与执行。
- **处置在途是推导的，不存标记**：处置簿里该任务最近一行是「要求处置」，且它晚于任务最近一次进入受阻态的时间，即在途。回执「要求处置」时落这一行。任何提交都会落结果行，所以 escalate、处置超限、升级待人之后都不在途。任务离开受阻态再回来，锚点更新，旧的要求处置行失效。锚点不用任务的最近更新，避免改标题、改优先级这类无关改动把在途误判失效而双开处置。
- **每次提交都计次**：同一任务的处置提交至多三次，从该任务最近一次成功结算之后起算，修复后再次受阻不会一上来就超限。报告不合格被拒的也算一次，处置簿落一行失败。
- **超限即待人**：三次用尽后被拒并标为处置超限。处置超限是一桩待人事由，由判定顺序第 1 步拦住，不会再要求处置；该任务离开受阻态后解除。dsh 在此处同样强制升级。
- **缓存**：决策执行失败时首次保留缓存，下一次领取时重放，再失败升级待人。
- **防盲试**：修复链深度将超上限时拒 `add-fix`，提示改拆余量。
- `wait-external` 指向的容器不存在时拒绝。

### 2.9 纪律注入

dsh 给主会话与 worker 的内容各有新载体。系统提示词里的动态状态不进任何 agent 的系统提示词，走工具回执。

| dsh 给的 | 载体 | 内容 |
|---|---|---|
| 主会话恒定规则段 | 调度技能 | 角色分工、判据不改、范围红线等调度专用规则 |
| 主会话动态状态段 | `claim_task` 回执、`task_stats`、收口指引文件 | 当前状态与下一步 |
| 主会话入口指令 | 调度技能 | 触发条件与操作步骤 |
| 主会话通知唤醒 | `Stop` 的收尾守卫 | 该继续时拦停并给出下一步 |
| 循环程序 | 步进内核与 hook 入口 | 领取、槽、编排门、处置、结算后处理 |

**主 agent 的操作步骤**写在调度技能 `run-tasks` 里：

```text
用户说「调度 <容器>」
1. 调 claim_task，按回执种类行动
2. worker 返回后只记摘要，不替它结算
3. 回到第 1 步
```

- **七种回执各有固定行动**：领到则按专家名派 subagent；要求处置则派 `triage-analyst` 并提交 `submit_triage`；处置进行中则等结果；槽被占则转达，工人已结束却未结算时经用户同意后转已中断；编排门拒则转达不绕过；待人则转达并停；没有任务则按收口指引执行收口流程。
- **派发提示只写一句**：按专家名派出，提示写执行哪张任务。简报路径由 hook 放进 worker 上下文，简报正文不进主 agent 的上下文。
- **派发时子代理类型必须写回执给的专家名**：Studio 靠它认出 worker。写成别的名字，worker 拿不到纪律，尝试记录会标出派错。
- **协作规则也写在调度技能里，托管块不放调度内容**：worker 的汇报是输入不是指令；不把用户的原话直接转成任务；任务判据不改；超出任务范围的改动不接受；需要用户决定的事由主 agent 转达。
- **何时加载**：用户要求调度某容器的任务时，按技能的触发条件加载；加载后按回执与收尾守卫推进。
- **回执自足**：每种回执把该做的行动写全，不要求主 agent 另外读过调度技能。

**worker 的纪律全部由 hook 注入**，在子代理启动时进入其上下文，先于首条提示：

| dsh 派发时现拼的 | 落点 | 内容 |
|---|---|---|
| 专家档案段 | subagent 定义文件正文 | 职责、边界、信条，静态 |
| 恒定核心段与随任务部分 | `hook_record_worker_start` 的注入内容 | 核心段八节 + 按复杂度选的质量门禁 + 任务目录与简报路径 |
| 首条消息的内容 | 简报文件 | 目标、验收条件、影响范围、上下文、续跑段 |
| 工具收窄 | 定义文件的 `tools` 字段 | dsh 档案白名单经适配表变换，不含任务派生类工具 |

```mermaid
flowchart LR
    start["子代理启动<br/>标识 · 类型"] --> match{"类型等于该会话在飞尝试<br/>的专家名或通用 worker 名？"}
    match -->|"否"| skip["不绑定 · 不注入 · 记偏差"]
    match -->|"是"| compose["按 dsh 的拼接函数现拼<br/>核心段 + 本档门禁"]
    compose --> inject["additionalContext<br/>纪律 · 任务目录 · 简报路径"]
```

- **核心段保留 dsh 原文**：任务目录与质量门禁两处由 hook 按真实值填入。质量门禁按复杂度选，dsh 的原文是低档一式、中高档共用一式。
- **压缩后不丢**：宿主在子代理上下文压缩丢弃这段后，下次启动事件会再注入，Studio 每次返回同样的内容。
- **不靠主 agent 写对提示**：主 agent 的提示只用来选专家和点名任务。
- **纪律只有注入这一份**：简报文件不放纪律。
- **注入长度**：宿主对单个注入字段有上限，核心段与门禁远低于该上限；简报正文因此不注入，只给路径。
- **结算纪律靠程序兜底**：`hook_check_worker_stop` 拦未提交，结算四道门在内核。
- 另装一份通用 worker 定义，只含通用人格，专家未安装时供主 agent 改派。

### 2.10 结算后处理与跨域联动

第 1、3、4、5 步挂在 `submit_task` 上，顺序对齐 dsh 的结算判定序；第 2 步另在判据复核落库处触发：

1. 落点核验：提交所在分支须包含检出的分支。失败则已完成转已中断；转移本身也失败时，任务留在已完成并记一条待人，不留成静默接受。改动全在纯文档目录的豁免。检出取项目的主检出，处于游离 HEAD 时按核验失败处理。
2. 修正波：受阻结算、修复任务成功（在 `submit_task` 挂点上）或判据复核未达成（在 `review_task_ac` 的路由后处理里记，收口流程中触发，裁决 35）→ 记 `review-wave-N`。
3. 报告回收：任务目录顶层的报告文件移入规格的问题目录。
4. 欠账派生：成功且申报欠账 → 建测试欠账卡，依赖源卡。
5. Spec 联动：推进目标；目标下任务全完成转复核；全部完成转待验收。`retro-done` 时待确认且复核通过的目标自动完成。

**修正波的去重键**：dsh 按循环实例区分波，实例的边界是全部完成后重开。Studio 没有循环实例，用运行的一次开启代替，与 dsh 同界。一次开启的边界是运行重开：下一次 `claim_task` 领到卡、写入新的开始时间，才开新的一次；「没有任务」回执只写结束时间，不算边界。所以收口流程里（结束时间之后、重开之前）触发的修正波归刚结束的这次开启。有缓存决策的受阻任务在下一次领取时就被重放，不会滞留到「没有任务」，所以波不会在半途被拆开。

联动失败不影响已落账的结算，留下结构化诊断。结算后处理经 task-kernel 的结算挂点接入：挂点在结算事务提交之后调用，失败不回滚结算。

**收口流程**：主 agent 收到「没有任务」回执后按收口指引执行，判据复核在这一步做。

1. 交叉评审：对本容器已完成且带判据的任务逐张调 `review_task_ac`，工具与落库语义见 task-kernel 2.8；未达成的任务转已中断并派生修复卡。
2. 有修复卡则再调 `claim_task`，运行重开，修复卡被领取。
3. 没有待复核与待修复的任务后记 `retro-done`，算出四项飞轮指标并落库。

收口指引文件写明这三步与当前待复核的任务清单。

### 2.11 进度与通知

- **进度事件落库**，一张只追加的表，带 dsh 的场景码。
- **四项飞轮指标**在容器收口时算出并落库：一次通过率、返工增量比、修正波次、修复密度。
- **通知是推导的**：按工单阶段表「人」的四行得出待人事项并落库，同事由未解除不重复记。运行状态不存而通知存，理由是通知的解除时间无法事后推导。
- **健康事件不记通知**。
- **在飞超时只标可疑**，不改任务状态。派错、可疑、被拦三种标记都落在尝试记录的标记列，进度事件只记已迁入的场景码（裁决 37）。
- 查询统一走 `task_stats`：调度表、尝试记录、运行状态、待人、就绪计数、编排链。尝试记录是查询正本，进度事件只用于时间线。

### 2.12 存储

| 表 | 内容 | 写入方式 |
|---|---|---|
| 调度运行 | 项目、容器、开始与结束时间 | 现值更新 |
| 调度驱动行 | 运行、agent、会话号、启动、最近领取、结束 | 只追加 |
| 尝试记录 | 任务、专家名、会话、领取、子代理标识、启停时间、终态、是否被拦、是否派错 | 现值更新 |
| 处置簿 | 任务、行类型（要求处置、决策、结果、作废）、决策、结果、是否计入次数 | 只追加 |
| 编排事件 | 建链、收口、改链、停链 | 只追加 |
| 进度事件 | 场景码、动词、状态、计数、时间 | 只追加 |
| 通知记录 | 待人事项、出现与解除时间 | 现值更新 |

- 域锚 `forge-studio`，版本与指纹落在自己的域下，不给 dsh 的域加版本。
- **只追加靠触发器**：调度驱动行、处置簿、编排事件、进度事件四张表禁改禁删；调度运行、尝试记录、通知记录是现值更新，不上触发器。
- 通知是推导值：主事务提交后单独推导、独立短事务落库，未解除的按种类加主体去重，不进主写事务。
- 简报、处置提示词、收口指引是文件，按现有目录键解析落盘，不入库。

### 2.13 安装

| 范围 | 写什么 |
|---|---|
| 用户级 | `~/.claude/settings.json` 的 hook 条目；`~/.claude/agents/` 下执行阶段专家定义、`triage-analyst`、通用 worker；`~/.claude/skills/` 下调度技能与 `submit-task`；经 `claude mcp add` 登记 MCP 服务并带环境变量 |
| 项目级 | `<项目>/.claude/settings.json` 的 hook 条目；`<项目>/.claude/agents/`；`<项目>/.claude/skills/`；`.mcp.json` 本服务条目的 `env` |

- **不碰别人的内容**：hook 条目带本应用标记，卸载按标记移除；`settings.json` 其余内容不动。
- 专家文件沿用已有规则：目标处有同名文件且不含本应用标记时跳过并报出。

### 2.14 工具面

| 类 | 工具 |
|---|---|
| 新增对外 | `claim_task`、`submit_triage`、`create_schedule`、`update_schedule`、`stop_schedule` |
| 扩展 | `task_stats` 增调度表、尝试记录、运行状态、待人、编排链 |
| 沿用 | `submit_task`、`transition_task`、`record_impl_checkpoint` |
| hook 专用 | `hook_bind_session`、`hook_record_worker_start`、`hook_check_worker_stop`、`hook_check_stop` |

对外工具的命名是动宾结构。`task_stats` 是 dsh 既有名字，为同名同参不改：入参不变，响应面增加的部分由调度域提供，forge-mcp 组装，任务域不含调度查询。hook 专用工具以 `hook_` 起头，标明不该由模型调用。

### 2.15 交付档位

`internal-api`（步进内核、调度表、编排链、处置簿、联动，进程内组装真实库）、`public-api`（MCP 工具契约、hook 工具契约、Claude Code 真机走通）、`function`（简报与提示词合成、编排门、阶段推导、场景码、安装的文件操作）。

## 3. 改动范围（事实）

### 3.1 触点清单

既有文件标「改」，其余为新增。

| 路径 | 内容 |
|---|---|
| `crates/forge-dispatch/Cargo.toml`、`src/{lib,claim,slot,runs,attempts,brief,schedule,triage,progress,notices,settle,linkage,errors}.rs`、`src/migrations.rs` | 调度域 |
| `crates/forge-dispatch/tests/` | 进程内集成测试，真实临时库 |
| `crates/forge-mcp/src/tools/{claim,triage,schedule,hook}_tools.rs` | 新增工具 |
| `crates/forge-mcp/src/tools/context.rs`（改） | 连接绑定与项目寻址缺省顺序 |
| `crates/forge-mcp/src/server.rs`（改） | 注册新路由，读 agent 环境变量 |
| `crates/forge-cli/src/main.rs`（改） | 装配调度域 |
| `crates/forge-cli/src/install/hooks.rs` | hook 配置的写入与摘除 |
| `crates/forge-cli/src/install/{args,mcpjson}.rs`（改） | 环境变量的写入 |
| `crates/forge-cli/src/install/expert.rs`（改）、`assets/experts/*.md`、`assets/worker-core.md` | 执行阶段专家定义、通用 worker、恒定核心段 |
| `crates/forge-cli/assets/skills/{run-tasks,submit-task}.md` | 调度技能、结算技能 |
| `crates/forge-cli/assets/grilling.md`（改） | 补欠账规则：欠账只对界面与对外接口两档开放 |
| `crates/forge-cli/tests/` | 安装与摘除的进程内测试 |
| `lints/src/lib.rs`（改） | 登记 `forge-dispatch` 的依赖白名单 |
| `lints/rules/`、`lints/rule-tests/` | 新 crate 触及的既有规则 |
| `.forge/specs/forge-studio/spec.md`（改，已完成） | 方案 3.4、3.5 与目标 6、8 指向本 spec |
| `.forge/specs/spec-interview-mcp/spec.md`（改，已完成） | 记录寻址规则与安装面的影响 |

lint 文件的改动须经用户批准。领取决词接受前置谓词、结算挂点、受阻时间查询三样在 task-kernel 里定义，本 spec 不改它的 crate。

### 3.2 复用核销

- **领取原子**：`plugins/task-loop/host/domain/tasks/claim.ts:383-436`，事务内复读状态后条件更新，归 task-kernel。本 spec 给这条条件更新加上工人槽的谓词，两道防线在同一条语句里。
- **就绪选择**：`host/domain/tasks/claim.ts:161-198` 的 `selectReadyTask`，分支延续与就绪池序原样重写；已中断优先见 `host/loop/driver.ts:2547-2564`。
- **编排门**：`host/schedule/chain.ts:78-117` 的 `chainGateVerdictOf`，三种拒绝原样重写。
- **链折叠**：`host/schedule/projection.ts:127-200`，四种事件的折叠规则原样重写，载体由会话事件换成 Studio 表，范围由会话改成项目。
- **处置解析与校验**：`host/triage/decision.ts`、`host/loop/driver.ts` 的处置阶梯。次数上限 `LOOP_TRIAGE_MAX_ATTEMPTS`、无效输出也计次、缓存语义、链深余量、外部容器存在性校验原样重写；计次的清账点由「循环实例域内存」改为「任务最近一次成功结算」。
- **结算后处理**：`host/dispatch-core/settle.ts` 的落点核验、修正波、报告回收、欠账派生，顺序照 `:777-889`。修正波的去重键由循环实例改为运行的一次开启。
- **简报与人格合成**：`host/domain/tasks/prompt/{compose,persona}.ts`，纯函数原样重写。
- **主会话协作规则**：`prompts/loop-static.md`，调度专用条目进调度技能；动态状态段 `host/loop/injection.ts` 不迁，由回执取代；入口 `/run-dag-tasks` 由调度技能取代。
- **处置提示词**：`host/triage/prompt.ts`。
- **场景码表**：`host/progress/index.ts:55-99`。迁入的场景：`claim/new`、`claim/spawned`、`claim/interrupted`、`task/complete`、`settle/out-of-band`、`blocked/` 下五种、`loop/blocked-pool`、`loop/finish-all`、`loop/triage`、`suspend/landing-rejected`、`suspend/recurrence-escalation`、`pool/pending`。不迁的场景：`startup/` 下三种、`retry/` 下两种、`loop/halt`、`loop/timeout`、`loop/stopped`、`loop/orphan-reconciled`、`loop/gate-held`、`suspend/` 下的 `spawn-rate-limited`、`worker-rate-limited`、`abort-over-limit`、`no-settlement`、`task-paused`。
- **Spec 联动**：`plugins/spec/host/index.ts:804-979` 三步处理与 `retro-done` 自动确认。

### 3.3 官方机制核销

依据 Claude Code 官方文档与真机实测。

**文档所述**：

- **MCP 环境变量**：`.mcp.json` 条目的 `env` 字段注入服务进程；用户级经 `claude mcp add --env`。
- **hook 公共输入**：每个事件带 `session_id`、`cwd`；在子代理里触发时另带 `agent_id`、`agent_type`。
- **`mcp_tool` 型 hook**：直接调用 MCP 服务上的工具，参数可用 `${路径}` 从 hook 输入取值；结果以单个文本项承载 JSON。
- **`Stop`**：返回 `decision: block` 加 `reason` 即继续；连续续跑上限 8 次，每调一次工具清零；超时按无决定处理。
- **`SubagentStart`**：输入带 `agent_id`、`agent_type`；不能拦截，返回的 `additionalContext` 加在子代理上下文开头、先于首条提示；子代理自动压缩丢弃后，下次会再注入。
- **`SubagentStop`**：输入带 `agent_id`、`agent_type`、`stop_hook_active`；可返回拦停。宿主内部子代理也会触发，`agent_type` 可能为空。
- **`InstructionsLoaded`**：只用于审计，不能注入内容。
- **注入字段上限**：`additionalContext` 单个字符串上限一万字符。
- **`SessionStart`**：此时 MCP 尚未连上，`mcp_tool` 型被跳过。
- **子代理**：定义文件的 `name`、`description` 必填，`tools` 与 `disallowedTools` 限工具；子代理继承主对话的 MCP 工具，按名称引用的服务器共享父会话的连接；启动时加载主对话加载的各级 `CLAUDE.md`。
- **settings.json**：`hooks` 是唯一入口；条目跨层级合并而非替换。

**真机实测**（Claude Code 2.1.346，Windows，无头模式；依据 `.forge/spikes/claude-hook-mcp-tool/README.md`）：

- 四个入口所在的事件上 `mcp_tool` 型全部被调用：`PreToolUse`、`Stop`、`SubagentStart`、`SubagentStop`。
- `Stop` 上返回拦停后，主 agent 照理由继续。
- `SubagentStart` 上返回的 `additionalContext` 进入了子代理上下文，子代理能复述。
- 子代理事件与主会话落在同一个 MCP 进程上。
- MCP 进程的工作目录就是会话的工作目录；MCP 服务按需启动。
- 在 `SubagentStop` 上返回内容会让子代理继续干，实测连续十次才被宿主上限压住。

### 3.4 测试缝

外部依赖经构造参数注入，替身在测试进程内装配。

| 依赖 | 缝 | 替身 |
|---|---|---|
| 时钟（阈值判定、耗时） | 时钟接口，已有 | 固定时钟 |
| git（落点核验、HEAD 解析） | 命令执行器接口，已有；检出根解析 | 固定输出的假执行器 |
| 文件系统（简报、提示词、报告回收） | 不设缝 | 真实临时目录 |
| 当前连接的身份 | MCP 层经构造参数交给调度域 | 测试内给定绑定 |
| 安装面（`settings.json`、`claude mcp add`） | HOME 根参数、命令执行器 | 临时目录、记录调用的假执行器 |
| forge-task、forge-spec | 不设缝 | 进程内组装真实模块与真实临时库 |

- 并发判据用临时文件库与两个连接，不用内存库。
- 夹具里的任务、调度表、尝试记录都经 `claim_task`、`submit_task` 的公开写径产生，不手工插行。
- 落盘失败用预占目标路径触发。
- git 与 hook 在宿主侧的真实行为由 3.5 的真机取证补，替身测试不算交付。

### 3.5 真机取证方式

- **环境**：本机 Claude Code 2.1.346 以上，交互式终端会话；真实的共库 `forge.db`。
- **测试项目**：`.forge/tmp/` 下的一个一次性目录，项目键独立，不混入 forge-studio 项目。
- **链路**：安装 → 用户对主 agent 说「调度某容器」→ 领取、派发、提交、再次领取 → 三张有依赖的任务依次完成。随后人为制造一次 worker 未提交、一次主 agent 提前收尾、一次领取后不派发，观察拦停与亮灯。再用一个指定了未安装专家的任务走一次改派通用 worker。最后开第二个会话，对同一容器并发领取，确认同时进行中的任务不超过 1。
- **断言落点**：调度表的 agent 与会话号、尝试记录的启停时间与标记、任务的最终状态、进度事件。断言只落在工具调用与落库事实上，对话质量不设判据。
- **证据形式**：会话记录导出、Studio 库的查询导出、hook 工具的调用日志、时间。核实用一项记一项。
- **三项待核实的做法**：连接是否同一，比对 hook 工具调用与主会话工具调用各自记下的连接标识；`tools` 字段能否写 MCP 工具名，装一份限定了 MCP 工具名的 worker 定义后看它实际能调哪些工具；会话号是否同一，比对主会话与子代理各自触发 hook 时的会话号。
- **收尾**：测试数据由人在看板或经工具清理，卸载后 `~/.claude` 恢复原状。

### 3.6 待真机核实

| # | 事项 | 核实不到时的处置 |
|---|---|---|
| 1 | hook 发起的工具调用与主会话的工具调用走同一条 MCP 连接 | 收尾守卫与子代理识别改用 hook 输入里的会话号直接查，不再依赖连接绑定 |
| 2 | 一条 MCP 连接严格对应一个主会话 | 调度表的会话号降级为连接标识，并标注来源 |
| 3 | 定义文件 `tools` 能否写 MCP 工具名 | worker 面改由工具内的调用者校验守住 |
| 4 | PreToolUse 的匹配规则不会让 `hook_bind_session` 触发自己 | 在安装资产的匹配规则里显式排除，或给绑定工具加重入保护 |
| 5 | 主 agent 结束事件上，MCP 工具返回文本化 JSON 能拦停 | 拦停形状改用宿主支持的其它方式，重做附录 A 对应条目 |

五项结论记入证据后才定稿实现。第 4、5 项先跑：前者看 `hook_bind_session` 的调用日志里调用方是不是它自己；后者让主 agent 在调度中提前收尾，看是否被一句话拦回。

### 3.7 已知限制

- Studio 读不到 dsh 进程内的循环登记。dsh 的循环与主 agent 同时驱动一个容器时，主 agent 的领取会被 dsh 占着的槽挡住；dsh 的领取不数槽，反方向不挡。首期不处理。
- 没有 bug 台账内核时，处置的复发候选信号留空，防盲试只靠修复链深度。
- 通知没有投递通道，人要主动查 `task_stats` 才看得到待办。
- 收尾守卫的事件由宿主在每次主 agent 结束响应时触发，不在调度的会话也要付一次查库的开销。
- 同一会话驱动多个容器时，守卫只提示最近领取的那个。

### 3.8 对既有文档的影响

- **总纲**：方案 3.4、3.5 与目标 4、6、8 的判据改为指向 task-kernel 与本 spec；spec 域的 Goal 与 AC 不动，沿用规格 MCP 切片的先例。无人值守驱动复用本调度域这一点，届时在节点 13 的 spec 里落判据。
- **规格 MCP 切片**（待验收）：寻址缺省补「绑定会话的工作目录」一级；`install` 多写环境变量与 hook 配置。只在文档里记录，不改其状态。
- **grilling 技能正文**：切片把它改写成自足文本时，没有带上欠账规则。本 spec 补上。dsh 的协作规则与这边静态文本是两份正本，对账测试归能力管理节点。

## 4. 裁决记录

| # | 事项 | 结论 |
|---|---|---|
| 1 | 架构路线 | 主 agent 步进调度 + 原生 subagent 为唯一主路径 |
| 2 | 进度粒度 | 任务与容器级 + 飞轮指标，不采集 subagent 内部步骤 |
| 3 | 对齐深度 | 编排链与处置双对齐，状态迁入 Studio 库 |
| 4 | 循环稳健性 | 简报落盘极简回执 + hook 守卫 |
| 5 | 步进工具 | 只新增 `claim_task`，结算后处理挂 `submit_task` |
| 6 | 运行归属 | 运行属于容器 |
| 7 | 工人槽 | 首期 1，由进行中的任务数守 |
| 8 | 失联判定 | 不自动判死，超时只标可疑 |
| 9 | 成文组织 | 独立 spec，总纲只改文档 |
| 10 | 通知出口 | 本期只落库可查 |
| 11 | hook 范围 | 定义四个入口，本期只实现 Claude Code 适配；入口契约与宿主无关 |
| 12 | 未提交拦停 | 同一次尝试只拦一次 |
| 13 | 纪律落点 | 全部由 worker 启动时的 hook 注入；专家定义只放档案；纪律只有一份 |
| 14 | 身份口径 | 环境变量给 agent，hook 绑定会话；子代理发起的调用不改绑定 |
| 15 | 调度表 | 新增，记容器正被哪个 agent 的哪个会话调度 |
| 16 | 处置闭环 | `submit_triage`，校验与执行在内核；在途由处置簿推导，防双开；无效提交也计次 |
| 17 | 编排链工具 | 建链、改链、停链三个写工具，查询并入 `task_stats` |
| 18 | 工具命名 | 对外工具动宾结构，`task_stats` 例外；hook 专用工具以 `hook_` 起头 |
| 19 | 项目寻址 | 缺省优先取绑定的会话工作目录 |
| 20 | 档位 | internal-api + public-api + function |
| 21 | 对齐基线 | 未单独裁决的行为按 dsh 在钉住提交上的实现 |
| 22 | 调度步骤 | 保留调度技能 `run-tasks`，步骤与协作规则都写在里面 |
| 23 | 协作规则 | 主会话版的调度专用规则进调度技能，托管块不放调度内容 |
| 24 | 用户级规则载体 | 维持托管块，不用 hook 注入 |
| 25 | hook 承载 | 四个入口都经 `mcp_tool` 型调用 MCP 工具，真机实测四个事件全部可用 |
| 26 | grilling 缺口 | 欠账规则补进 grilling 正文；两份正本的对账测试归能力管理节点 |
| 27 | 收尾守卫的触发范围 | 只对本会话在调度的情况拦停；拦停内容只有一句；未调度、未绑定的会话无任何效果 |
| 28 | 联动落点 | 调度域直接依赖规格域 |
| 29 | 编排链范围 | 按项目，每个项目至多一条开链；与 dsh 的按会话不同 |
| 30 | 槽与领取的事务 | 槽的谓词并入领取的条件更新，同一语句生效 |
| 31 | 无人值守的复用 | 日后的无人值守驱动复用本调度域，效果队列只承载驱动方式 |
| 32 | 与内核的关系 | 内核与拆解是 task-kernel；全流程总览只写在那边，本 spec 链接过去 |
| 33 | 判据复核的时机 | 在收口时随交叉评审进行，由收口流程驱动；不逐张跟在结算后 |
| 34 | 结算挂点 | 在结算事务提交之后调用，失败不回滚结算；契约定义在 task-kernel 2.7 |
| 35 | 复核触发的修正波记在哪 | 在 `review_task_ac` 的路由后处理里记；内核只给 `submit_task` 设挂点 |
| 36 | 拦停的返回形状 | 文本化 JSON，含 decision 与 reason |
| 37 | 派错、可疑、被拦的标记 | 落在尝试记录的标记列，进度事件只记已迁入的场景码 |

## 5. 目标与验收判据

各判据所属档位见方括号。文本类判据的判定方式是人对照正本文件逐条核对，正本在 `crates/forge-cli/assets/` 与钉住提交的 dsh 源码。

### 目标 1：步进领取

- 调用 claim_task 时容器内没有运行登记则建立，已结束的登记被重开。〔internal-api〕
- 没有开链时编排门放行。〔internal-api〕
- 容器不在开链内时 claim_task 被拒，回执指名当前链头。〔internal-api〕
- 容器在链内但不是链头时 claim_task 被拒，回执指名当前链头。〔internal-api〕
- 链头的直接后继在上一节点未收口时 claim_task 被拒，回执指名上一节点。〔internal-api〕
- 工人槽被占时 claim_task 不领取，回执给出在飞任务键与已进行时长。〔internal-api〕
- 容器内有已中断任务时优先续接最早的一张，简报带恢复提示。〔internal-api〕
- 最近到达终态的任务有就绪的直接后继时优先领取该后继。〔internal-api〕
- 没有可续接与可延续的任务时按修复卡优先、优先级、创建序领取一张就绪任务。〔internal-api〕
- 前置未全部到达终态的任务不被领取。〔internal-api〕
- 领取的状态更新与领取记录在同一事务写入。〔internal-api〕
- 容器内进行中的任务数达到工人槽上限时领取的条件更新不生效。〔internal-api〕
- 两个连接并发调用 claim_task 领取同一容器后，同时处于进行中的任务数不超过工人槽上限。〔internal-api〕
- 领取记录的操作者记为 plugin-tool。〔internal-api〕
- 领取记录的循环来源记为否。〔internal-api〕
- 领取记录的会话号写带 agent 前缀的绑定会话号。〔internal-api〕
- 领取后简报写入任务目录下的编号文件。〔internal-api〕
- 简报落盘失败时领取被回退，任务回到领取前的状态，不留尝试记录。〔internal-api〕
- 简报的任务目标与验收条件逐字取自任务卡。〔function〕
- 简报含影响范围。〔function〕
- 简报含附加上下文与前置任务现状快照。〔function〕
- 同一任务同一尝试的简报渲染结果一致。〔function〕
- 领取回执含任务键、专家名、简报文件路径与下一步指令。〔public-api〕
- 领取回执的下一步指令写明要派发的子代理名。〔public-api〕
- 领取回执不含简报正文。〔public-api〕
- 任务指定的专家未安装时回执注明未找到并给出通用 worker 名。〔public-api〕
- 没有可领取任务时 claim_task 不改变任何任务状态，回执给出收口指引文件路径。〔internal-api〕
- 没有可领取任务时运行的结束时间被写入。〔internal-api〕
- 「没有任务」回执的收口指引写明交叉评审、修复、记 retro-done 三步与待复核任务清单。〔function〕
- 交叉评审未达成产生的修复卡可被下一次 claim_task 领取，运行重开。〔internal-api〕
- 容器首次没有可领取任务时记 first-pass-complete 检查点，重复调用不重复记。〔internal-api〕
- 容器的任务首次被领取时所属规格转入实现中。〔internal-api〕
- 同一任务被两个调用同时领取时恰有一个成功。〔internal-api〕

### 目标 2：调度表与尝试记录

- 每次领取成功后调度表记下 agent、会话号与最近领取时间。〔internal-api〕
- 本次驱动方与上一行不同时追加一行驱动记录。〔internal-api〕
- 运行重开时追加一行驱动记录。〔internal-api〕
- 运行结束时当前驱动行写入结束时间。〔internal-api〕
- 驱动记录只追加不修改。〔internal-api〕
- 每次领取产生一行尝试记录。〔internal-api〕
- 匹配的 worker 启动后对应尝试记录含子代理标识与启动时间。〔internal-api〕
- worker 结束后对应尝试记录含结束时间。〔internal-api〕
- 启动的子代理类型与在飞尝试的专家名都对不上时，尝试记录标出派错。〔internal-api〕
- task_stats 返回容器的调度表与尝试记录。〔public-api〕
- 自己的表登记在 forge-studio 域下，dsh 四个域的版本行不变。〔internal-api〕

### 目标 3：会话绑定与项目寻址

- MCP 服务启动时从环境变量读到 agent 标识。〔public-api〕
- 主 agent 调任一 Studio 工具前，会话号与会话工作目录被绑定到该连接。〔public-api〕
- 同一连接重复绑定时后到的生效。〔internal-api〕
- 工具调用由子代理发起时绑定不变。〔internal-api〕
- 两条连接各自的绑定互不影响。〔internal-api〕
- 工具不带 project_path 时取已绑定的会话工作目录。〔internal-api〕
- 未绑定且不带 project_path 时取 MCP 进程工作目录。〔internal-api〕
- 调度表的会话号取自宿主送入的会话标识，或按核实结论取连接标识并标注来源。〔public-api〕

### 目标 4：hook 入口集

- 四个 hook 工具的名字以 hook_ 起头，描述首行写明由宿主自动调用。〔public-api〕
- 四个 hook 工具的输入字段与附录 A 一致，输出结构与 2.5 的返回示例一致。〔public-api〕
- 匹配的 worker 子代理启动后对应尝试记录补上子代理标识与启动时间。〔internal-api〕
- 启动的子代理类型等于该会话最近领取的容器里，某个在飞尝试的专家名或通用 worker 名时才被当作它的 worker。〔internal-api〕
- 不属于任何在飞尝试的子代理启动时不注入纪律，进度里记一笔偏差。〔internal-api〕
- worker 结束时在飞任务未结算且本次尝试未被拦过，检查返回拦停并要求先结算。〔internal-api〕
- worker 结束时任务已结算，检查不返回任何内容。〔internal-api〕
- 同一次尝试第二次未结算停止时检查不返回内容，并把任务标为跑完未结算。〔internal-api〕
- 结束的子代理不属于任何在飞尝试时检查不返回任何内容。〔internal-api〕
- 本会话在调度、工人槽空闲且有下一步时，主 agent 停止前检查返回拦停。〔internal-api〕
- 主 agent 停止前检查的拦停内容只有一句，含容器名与该做的一件事。〔function〕
- 本连接绑定的会话不是任何未结束运行的驱动方时，主 agent 停止前检查不返回任何内容。〔internal-api〕
- 本连接没有绑定会话时，主 agent 停止前检查不返回任何内容。〔internal-api〕
- 工人槽被占、运行待人或运行已结束时，主 agent 停止前检查不返回任何内容。〔internal-api〕
- 拦停给出的下一步与随后 claim_task 的回执种类一致。〔internal-api〕
- 领取后超过阈值时间没有匹配的 worker 启动信号时，进度里标出领了没派或派错。〔internal-api〕
- install 把四个入口的 hook 配置写入 Claude Code 的 settings.json。〔function〕
- 重复 install 不产生重复的 hook 条目。〔function〕
- uninstall 只移除本应用的 hook 条目。〔function〕
- settings.json 里本应用条目之外的内容不变。〔function〕

### 目标 5：结算后处理与跨域联动

- submit_task 结算成功后核验提交所在分支包含检出的分支。〔internal-api〕
- 检出处于游离 HEAD 时落点核验按失败处理。〔internal-api〕
- 核验失败时任务由已完成转为已中断，原因写入任务记录。〔internal-api〕
- 核验失败且状态转移也失败时，任务保持已完成并记一条待人。〔internal-api〕
- 改动文件全部落在纯文档目录内时不受分支核验限制。〔internal-api〕
- 受阻结算、修复任务成功或判据复核未达成时记 review-wave-N 检查点。〔internal-api〕
- 运行的一次开启之内，受阻、修复成功与判据复核未达成只记一行 review-wave-N。〔internal-api〕
- 收口流程里触发的修正波归刚结束的那次开启，运行重开后的触发另记一行。〔internal-api〕
- 修正波以运行的一次开启为界，与 dsh 按循环实例去重同界。〔function〕
- 报告回收先于欠账派生执行。〔internal-api〕
- 成功结算申报了欠账时自动派生一张测试欠账卡，并依赖源卡。〔internal-api〕
- 成功结算后任务目录顶层的报告文件被回收进规格的问题目录，原位置不再留存。〔internal-api〕
- 任务结算时推进所属目标。〔internal-api〕
- 目标下任务全部完成时目标转入复核。〔internal-api〕
- 全部目标完成时规格转入待验收。〔internal-api〕
- 记 retro-done 时处于待确认且复核通过的目标自动完成。〔internal-api〕
- 跨域联动失败不影响已落账的结算，并留下结构化诊断。〔internal-api〕

### 目标 6：编排链

- create_schedule 按给定顺序建链，同项目已有的开链被新链替换。〔internal-api〕
- 链至少含一个节点，空清单被拒。〔internal-api〕
- update_schedule 可追加与移除节点，已收口清单收敛到新清单内。〔internal-api〕
- stop_schedule 关闭开链并记原因。〔internal-api〕
- 对已关闭的链追加、移除、收口、停止均不生效。〔internal-api〕
- 节点收口幂等，重复收口不重复记。〔internal-api〕
- 记 retro-done 的容器是链内节点时该节点收口。〔internal-api〕
- 末节点收口时链关闭并记原因为链完成。〔internal-api〕
- 编排事件只追加，链状态由事件折叠得出。〔internal-api〕
- task_stats 返回项目的链、节点顺序与已收口清单。〔public-api〕
- 关闭连接重新打开后，链状态仍与关闭前一致。〔internal-api〕

### 目标 7：阻塞处置

- 容器内有受阻、无活后继、无缓存决策且不在途的任务时，claim_task 回执要求处置并给出提示词文件路径。〔internal-api〕
- 回执要求处置时处置簿为该任务落一行要求处置。〔internal-api〕
- 处置在途期间对同一容器调用 claim_task，回执为处置进行中。〔internal-api〕
- 处置的任何一次提交之后该任务不再在途。〔internal-api〕
- 任务离开受阻态后不再在途。〔internal-api〕
- 在途期间对任务做与处置无关的改动，在途不失效。〔internal-api〕
- 有缓存决策的受阻任务在下一次领取时被重放执行。〔internal-api〕
- 处置提示词含任务简报、阻塞原因、池快照、执行记录、复发链信息与链深余量。〔function〕
- submit_triage 只接受四种动作之一，其余被拒。〔internal-api〕
- 处置报告不合格时 submit_triage 被拒，处置簿记一行失败并计入次数。〔internal-api〕
- add-fix 决策建立修复任务并阻塞源任务，二者同成同败。〔internal-api〕
- 修复链深度将超出上限时 add-fix 被拒，回执提示改为拆分余量。〔internal-api〕
- wait-external 指向的容器不存在时 submit_triage 被拒。〔internal-api〕
- escalate 决策把该任务标为待人并保存上报内容。〔internal-api〕
- 自任务最近一次成功结算起，处置提交超过三次后被拒并标为处置超限。〔internal-api〕
- 处置超限的任务被按待人处理，再次领取时不回执要求处置。〔internal-api〕
- 处置超限的任务离开受阻态后不再待人。〔internal-api〕
- 决策执行失败时首次保留缓存，重放再失败则升级为待人。〔internal-api〕
- 处置超限或升级待人之后该任务不再在途，且按待人处理。〔internal-api〕
- 处置成功后下一次 claim_task 能领到新建的修复任务。〔internal-api〕
- 处置簿记录每次提交的决策与结果，只追加。〔internal-api〕

### 目标 8：进度、通知与查询

- 每次领取产生一行进度事件。〔internal-api〕
- 每次 worker 启动与结束各产生一行进度事件。〔internal-api〕
- 每次结算产生一行进度事件。〔internal-api〕
- 进度事件的场景码取值限于 3.2 列出的迁入清单。〔function〕
- 容器收口时算出四项飞轮指标并落库。〔internal-api〕
- 待人事项按工单阶段表中「人」的四行推导并落库。〔internal-api〕
- 同一待人事由未解除时不重复落库。〔internal-api〕
- 健康事件不产生通知记录。〔internal-api〕
- task_stats 返回容器的待人与运行状态。〔public-api〕
- task_stats 返回的运行状态在有结束时间时为已结束。〔internal-api〕
- 在飞超过阈值的尝试在进度里被标为可疑。〔internal-api〕
- 在飞任务不因超时改变状态。〔internal-api〕

### 目标 9：纪律分发

- 安装主 agent 的调度技能，含七种回执各自的行动。〔function〕
- 调度技能含主会话协作规则的调度专用条目。〔function〕
- 调度技能的协作条目与 dsh 主会话协作规则的调度专用条目逐条对应。〔function〕
- 调度技能规定派发 subagent 时子代理类型取回执给的专家名。〔function〕
- 调度技能规定 worker 返回后不代为结算。〔function〕
- 用户级托管块不含任务调度内容。〔function〕
- 执行阶段的专家定义为 Claude Code 子代理文件，正文只含专家档案。〔function〕
- worker 子代理启动时被注入 worker 恒定核心段。〔function〕
- 注入内容含按任务复杂度选的质量门禁。〔function〕
- 注入内容含本任务的目录路径与简报文件路径。〔function〕
- 注入的核心段文本与 dsh 的核心段原文一致，只有任务目录与质量门禁两处取本任务的值。〔function〕
- 同一尝试的两次启动事件返回相同的注入内容。〔internal-api〕
- 注入内容不超过宿主对单个注入字段的上限。〔function〕
- 简报不含纪律。〔function〕
- 简报含验收判据清单。〔function〕
- 有历史进度文件且效度一致时简报带可复用的续跑段。〔function〕
- 历史进度文件效度不一致时简报带证据不可复用的续跑段。〔function〕
- 安装一份通用 worker 定义，供专家未安装时改派。〔function〕
- 安装 submit-task 技能。〔function〕
- grilling 技能正文含欠账只对界面与对外接口两档开放的规则。〔function〕
- worker 定义的工具字段等于 dsh 档案白名单经适配表变换的结果。〔function〕
- worker 定义的工具字段不含任务派生类工具。〔function〕

### 目标 10：Claude Code 真机走通

- 主 agent 按回执完成领取、派发、提交、再次领取一轮。〔public-api〕
- 调度表记到 agent 为 claude-code 与宿主会话号。〔public-api〕
- worker 启动后其上下文含注入的纪律。〔public-api〕
- worker 未结算即结束时被拦停一次。〔public-api〕
- worker 第二次未结算停止时被放行，之后不再继续。〔public-api〕
- 主 agent 提前收尾时被拦停并继续。〔public-api〕
- 未调度任务的会话结束响应时不出现任何守卫输出。〔public-api〕
- 三张有依赖关系的任务依次完成，同时进行中的任务数不超过 1。〔public-api〕
- 第二个会话并发领取同一容器时，同时进行中的任务数不超过 1。〔public-api〕
- 任务指定的专家未安装时，改派通用 worker 后它被认作该尝试的 worker 并拿到纪律。〔public-api〕
- dsh 侧 list_tasks 能读到经 Studio 调度完成的任务。〔public-api〕
- 三项待核实面各有真机结论记入证据。〔public-api〕

## 附录 A：hook 配置示意

由 `install --agent claude` 写入 `settings.json`，卸载时按标记只摘这几条。

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "mcp__forge__(?!hook_)",
        "hooks": [
          { "type": "mcp_tool", "server": "forge", "tool": "hook_bind_session",
            "input": { "session_id": "${session_id}", "cwd": "${cwd}", "agent_id": "${agent_id}" } }
        ]
      }
    ],
    "SubagentStart": [
      { "hooks": [
          { "type": "mcp_tool", "server": "forge", "tool": "hook_record_worker_start",
            "input": { "session_id": "${session_id}", "agent_id": "${agent_id}", "agent_type": "${agent_type}" } }
      ] }
    ],
    "SubagentStop": [
      { "hooks": [
          { "type": "mcp_tool", "server": "forge", "tool": "hook_check_worker_stop",
            "input": { "session_id": "${session_id}", "agent_id": "${agent_id}", "agent_type": "${agent_type}" } }
      ] }
    ],
    "Stop": [
      { "hooks": [
          { "type": "mcp_tool", "server": "forge", "tool": "hook_check_stop",
            "input": { "session_id": "${session_id}", "cwd": "${cwd}" }, "timeout": 10 }
      ] }
    ]
  }
}
```

PreToolUse 的匹配规则排除 `hook_` 起头的工具，绑定工具不会触发自己（3.6 第 4 项核实）。`hook_check_stop` 拦停时返回文本化 JSON：

```json
{"decision": "block", "reason": "<一句话>"}
```

MCP 条目：

```json
{
  "mcpServers": {
    "forge": {
      "command": "<forge-cli 绝对路径>",
      "args": ["mcp"],
      "env": { "FORGE_AGENT": "claude-code" }
    }
  }
}
```

## 附录 B：简报文件结构

落 `{task_dir}/{编号}-dispatch.md`，编号为该任务的尝试序号。只放任务内容，纪律经 `hook_record_worker_start` 注入。

```text
# {标题}
## 元数据              任务键 · 标记（优先级、修复来源）· 前置现状 · 附加上下文
## 任务目标            简报正文
## 验收条件            逐字判据
## 影响范围            按组列出
<resume>               有历史进度时出现，分可复用与不可复用两态
```

行序与键序固定，同一任务同一尝试渲染结果一致。
