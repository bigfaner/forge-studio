# 任务调度：主 agent 步进领取、原生 subagent 执行，调度状态与编排归 Studio

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。本 spec 承接总纲目标 6（事件驱动调度）与目标 8（执行器适配）在「主 agent 驱动」形态下的交付。
> 前置：[task-kernel/spec.md](../task-kernel/spec.md)（任务卡内核与拆解）。本 spec 只写调度，不写建卡、状态机、结算门与拆解。Antigravity 侧另依赖 [agy-install/spec.md](../agy-install/spec.md) 交付的 `--agent agy` 与落点表。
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
        kernel["步进内核<br/>编排门 · 工人槽 · 原子领取 · 简报合成<br/>结算后处理 · 在途推导 · Spec 联动"]
        hooks["hook 入口集<br/>并入会话参数 · worker 启停 · 收尾守卫"]
        aux["任务记录上的调度行 · 编排链"]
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
  forge-dispatch   调度域：步进内核、调度状态推导、在途推导、编排链、待裁决、简报合成、Spec 联动
  forge-mcp        新增 5 个对外工具
  forge        install 增写 hook 配置、执行阶段专家定义与技能；hook 子命令承载四个入口
```

- 依赖方向：forge-cli → forge-mcp → forge-dispatch → forge-task、forge-spec → forge-infra → forge-db。
- forge-task 是任务卡内核，由 task-kernel 交付。调度域用到它的三样东西：接受前置谓词的领取决词、结算成功后的挂点、任务最近一次进入受阻态的时间。
- 依赖白名单届时登记为：forge-dispatch 允许依赖 forge-task、forge-spec、forge-infra、forge-db；forge-mcp 与 forge-cli 各增加对 forge-dispatch 的依赖（hook 子命令在进程内直接装配调度域）。
- 调度域直接依赖规格域：结算后推进规格目标的联动写在调度域里，将来对 bug 台账的复发候选查询同样直接依赖。
- **将来的无人值守驱动复用本调度域**：领取原子、工人槽、编排门、调度状态都只有这一份。总纲里的效果队列与定时趟只承载驱动方式与副作用，不另写一套调度。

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
- **下一步在下一次领取时现算**。回执有七种：领到、要求处置、处置进行中、工人槽被占、被编排门拒、待裁决、没有任务（附收口指引）。
- **worker 跑完没提交**：由 hook 拦一次（见 2.5）；仍不提交，下一次领取回执「工人槽被占」，主 agent 用 `transition_task` 转已中断后再领。

`claim_task` 的判定顺序：

1. 运行待裁决 → 回执待裁决，不领取。
2. 编排门 → 没有开链时恒过；否则按 2.7 的三种拒绝判定。
3. 有受阻且无活后继的任务 → 有缓存决策的先重放执行，再败则升级待裁决；无缓存决策且不在途的，落「要求处置」行并写处置提示词，回执要求处置；无缓存决策且在途的，回执处置进行中。
4. 工人槽被占 → 回执被占。
5. 领取。选取顺序对齐 dsh：最早的已中断任务优先续接；否则最近到达终态的任务若有就绪的直接后继，优先领它；否则就绪池按修复卡优先、优先级、创建序。
6. 没有可领取任务 → 记 `first-pass-complete` 检查点（运行据此推导为已结束），回执收口指引（收口流程见 2.10）。

**简报落盘在领取事务提交之后**。落盘失败时把这次领取回退到领取前的状态，回执报错，不让槽被占死。处置提示词同样在「要求处置」行的事务之后落盘，写失败不回滚该行，下一次领取重写。领取的回退是补偿性的：经内核的认领退回到领取前的状态，内核的领取记录与会话挂接保留；这次领取不计入在飞尝试，下一次领取照常。

### 2.3 工人槽

工人槽是同一容器内允许同时处于进行中的任务数，首期固定为 1。

- 槽的占用不是计数器，是容器内 `task_status = 'in_progress'` 的行数。
- **槽计数与领取在同一个写事务里**：领取事务内、条件更新之前执行调度域交来的谓词，谓词内数容器内进行中的任务数，未达上限才放行到条件更新。领取决词由 task-kernel 定义并接受前置谓词，调度域把槽的谓词交给它。不在事务外先数再领。内核现有的谓词拿不到连接、谓词为假时与状态竞争共用一个错误码，这两处由本 spec 改内核（见 3.1）。修正时守住两条线：改后的领取谓词统一为带连接、可返回错误的形状，与内核 `requeue` 的占用谓词同形，留在 `claim` 的签名里，调度域只装配谓词、不另建「条件更新加谓词」的写入点；要区分工人槽被占，给内核的错误枚举加专用变体，不在工具层按 from、to、face 改写错误。
- 两个调用并发时在 `BEGIN IMMEDIATE` 上串行：后到者的事务在开始处等待，进事务复读与计数时先到者已提交，此时数到已达上限，领取不生效，回执被占。
- **两者在同一次领取里生效**：后者保证一张任务不被两人同时领，前者保证不同时有多张在进行。谓词先于条件更新执行，两者之间没有间隙。

### 2.4 调度状态与尝试

调度状态不另建表，落在内核已有的 `task_records`（任务记录）与 `task_checkpoints`（检查点）上；调度域只新增编排事件一张表（2.12，裁决 47）。

- **运行属于容器**，不属于会话：换会话、换 agent 可直接接手。
- **运行的开始与结束是推导的**：容器第一行领取记录是开始；`first-pass-complete` 检查点是结束；检查点之后又有领取记录即重开。
- **谁在驱动是推导的**：取最新一行领取记录的会话号，agent 取会话号的前缀；历史就是各次领取记录的会话号。
- **尝试是领取行到终态行之间的记录**：每次领取在任务记录上写一行领取（内核已写）。worker 启动记一行 worker 启动（子代理标识、类型、启动时间），worker 结束记一行 worker 结束（结束时间）。被拦、派错、可疑、跑完未结算各记一行标记，结构化载荷放 `payload_json`。最新一行领取之后还没有终态行的，就是在飞尝试。
- **运行状态是推导的**：有待裁决事项即待裁决；有结束标记且其后没有领取记录即已结束；其余为运行中。

### 2.5 hook 入口集

Studio 定义四个入口，与宿主适配分离。入口统一由 `forge hook <入口> --host <宿主>` 承载，入口名为 `bind-session`、`record-worker-start`、`check-worker-stop`、`check-stop`（内核与本文里的入口标识仍是 `hook_` 前缀的下划线名）：读标准输入的 JSON，归一后调内核，再按宿主约定渲染到标准输出。模型不参与调用。

- **子命令在进程内直接装配调度域**，打开与 MCP 服务同一个库文件，不经 MCP 调用。库是 WAL 加忙等待，hook 的写径都是短事务，两个进程并发安全；比每次起一个 MCP 服务进程便宜。
- **退出码恒为 0**，失败原因写到标准错误。
- **归一与渲染是入口层的格式化**，不承载规则：拦不拦、注入什么都在内核；四个入口的输入结构定义在调度域，`forge` 只做映射。

**入口契约与宿主无关**：每个入口只声明「宿主事件 × 输入字段 × 可返回的效果」。宿主的差异收在 `install` 写入的配置与 `forge hook` 末尾的渲染两处，不进入内核与口语义。

| 入口 | 宿主事件 | 输入 | 可返回的效果 |
|---|---|---|---|
| `hook_bind_session` | 主 agent 调任一 Studio 工具之前 | 会话号、工作目录、子代理标识与类型 | 把这些并入工具参数 |
| `hook_record_worker_start` | 子代理启动 | 子代理标识、子代理类型、是否来自本会话 | 注入内容 |
| `hook_check_worker_stop` | 子代理结束前 | 子代理标识、子代理类型 | 拦停并给理由 |
| `hook_check_stop` | 主 agent 结束响应前 | 会话号、工作目录 | 拦停并给一句话 |

- **会话参数随每次调用到达**，没有跨调用的绑定状态：主 agent 的每次工具调用都携带会话号与工作目录，子代理发起的调用另带子代理标识与类型。
- **子代理的识别**：子代理类型等于该会话最近领取的容器里，某个在飞尝试的专家名或通用 worker 名，才算这个尝试的 worker。对不上时不认作 worker、不注入，在任务记录上记一行偏差标记。通用 worker 名按该会话唯一在飞尝试匹配，前提是工人槽为 1。
- **只拦一次**：同一次尝试的任务记录里有没有拦停行，就是「是否被拦过」。同一次尝试第二次未结算停止时放行，并把任务标为跑完未结算。
- **放行时内核返回空**：渲染层输出该宿主放行所需的最小形状；在子代理结束事件上返回拦停内容才会让它继续干。
- **收尾守卫先问「本会话在调度吗」**：该会话在容器的任务记录里有领取行，且最新一行领取之后还没有终态行，才算在调度。不满足时不返回任何内容，主 agent 正常结束。
- **没调度过 Studio 工具的会话无效果**：任务记录里没有任何领取行属于它，守卫不产生任何输出。
- **别的会话在调度与本会话无关**：同一容器由另一个会话驱动时，本会话的守卫不触发。
- **收尾守卫的另三种放行**：工人槽被占、运行待裁决、运行已结束。
- **一个会话调度多个容器时**，守卫取该会话最近领取的容器。
- **拦停内容只有一句**：容器名加此刻该做的一件事，例如「<容器> 还有 3 张就绪任务，调 claim_task」。不重复回执全文。
- **拦停说的事与 `claim_task` 的回执用同一套计算**，不会出现守卫说该继续、领取却拿不到。
- **领了没派、派错了人都可辨**：领取后超过阈值时间没有匹配的 worker 启动信号，进度里标出。
- **四个入口不是 MCP 工具**，模型看不到也调不到。三个检查只读（跑完未结算的标记除外）。`hook_bind_session` 的副作用是改本次工具调用的参数；在 Antigravity 上拦到 `invoke_subagent` 时另在任务记录上记一行派发类型。
- **每次 Studio 工具调用付一次 `forge` 进程启动与开库的开销**。

内核的输出与宿主无关：注入类返回 `{"inject": "<正文>"}`，拦停类返回 `{"stop_reason": "<一句话>"}`，放行返回 `{}`（裁决 36）。`hook_record_worker_start` 的注入正文形如：

```json
{
  "inject": "<worker 恒定核心段>\n<本档质量门禁>\n任务目录：<路径>\n先读简报：<路径>"
}
```

**宿主适配**（依据 3.3，换宿主时只增一列）：

| 宿主 | 配置落点 | 会话参数 | 注入正文 | 拦停 |
|---|---|---|---|---|
| Claude Code | `settings.json` 的 `hooks`，command 型 | `PreToolUse` 回 `updatedInput` | `SubagentStart` 回 `additionalContext` | `Stop` 回 `block` |
| Antigravity | `hooks.json`，command 型 | `PreToolUse` 回 `overwrite` | 子代理的 `SessionStart` 回 `injectSteps` | `Stop` 回 `continue` |

- **会话参数随每次工具调用到达**：`PreToolUse` 拦截全部 Studio 工具，把会话号、工作目录、子代理标识与类型并入工具参数后放行。并入的值覆盖模型自填的同名值。
- **Antigravity 没有子代理启停事件**：worker 的启动由子代理会话自己的 `SessionStart` 承载，凭 `rootConversationId` 不等于 `conversationId` 认出 worker；`Stop` 上由 `hook_check_stop` 按同一条件分流，是 worker 会话就走 worker 结束语义（记结束时间、只拦一次、跑完未结算的标记），是主会话就走收尾守卫。主会话 `PreToolUse` 拦 `invoke_subagent`，按 `Subagents` 每项的 `TypeName` 取派发的子代理类型，在任务记录上记一行派发类型作为该尝试的期望类型。worker 匹配按「类型等于槽内唯一在飞尝试的专家名」成立，前提是工人槽为 1。
- **续跑防死循环**：Antigravity 的 `Stop` 输入带 `continuationActive`，为真时不拦停；宿主是否有续跑上限未载，以主会话上的拦停次数自兜底，同一运行内超过 8 次不再拦，数值与 Claude Code 的续跑上限相同。
- **Claude Code 的三处怪癖**：收尾拦停连续 8 次后被宿主覆盖，每调一次工具清零；子代理结束事件上返回内容会让它继续；单个注入字段上限一万字符。
- **Antigravity 的输出必填项**：`PreToolUse` 与 `Stop` 的输出里 `decision` 是必填，放行时渲染层也带：`PreToolUse` 用 `allow`，`Stop` 用 `stop`（文档只约束非 `continue` 即放行，取值列入 3.6 第 5 项）。
- **Antigravity 的两处处置**：退出码恒为 0、失败落诊断；命令写 `forge` 绝对路径。依据的两点（非零退出按失败放行、工作目录是 `hooks.json` 所在目录）未在官方 hooks 页载明，处置措施不依赖其结论。

### 2.6 身份与项目寻址

```mermaid
flowchart LR
    hc["install 写入的 hook 条目<br/>--host 给出 agent"] -->|"每次工具调用前"| hook["forge hook bind-session<br/>session_id · cwd · 子代理标识"]
    hook -->|"PreToolUse 并入工具参数"| mcp["Studio MCP 进程"]
    mcp --> row["任务记录里的领取行<br/>会话号前缀给出 agent"]
    mcp --> path["项目寻址缺省<br/>会话工作目录"]
```

- **agent 标识**来自 hook 条目的 `--host` 参数，由 `install --agent` 写入。
- **会话参数由 hook 并入工具参数**：会话号、工作目录、子代理标识与类型随每次 Studio 工具调用到达。工具定义里标明这些参数不供模型填写；模型自填的同名值被 hook 并入的值覆盖。
- **会话参数的可信来源只有 hook**：服务端分不清一个参数是 hook 并入的还是模型填的，所以以「本次调用带没带会话参数」为准。依赖身份的三个工具（`claim_task`、`submit_task`、`review_task_ac`）在调用没带会话参数时拒绝，回执指明安装 hook（裁决 39）；只读工具不受影响。参数在场但系模型伪造的残余风险记在 3.7。`review_task_ac` 的调用者身份入参已由 task-kernel 交付（其裁决 21），hook 并入的值覆盖模型自填的同名值；`submit_task` 的身份字段由本 spec 加。
- **MCP 连接不承载身份**：没有连接绑定，身份与连接、进程的生命周期无关。
- **项目寻址缺省顺序**：调用携带的会话工作目录 → MCP 进程工作目录。
- **领取记录的会话号**写带前缀的标识，形如 `claude-code:<会话号>`；按 3.6 的核实结论降级时标注来源。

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
    check -->|"escalate"| human["标为待裁决"]
    check -->|"不合格"| reject["拒绝 · 任务记录记处置失败行并计次"]
    check -->|"合格且执行成功"| done["任务记录记处置结果行 · 在途随之失效"]
```

- 四种动作：`add-fix`、`split-remainder`、`wait-external`、`escalate`。语义判断归 triage 子代理，程序只做解析、校验与执行。
- **处置在途是推导的，不存标记**：任务记录里该任务最近一条处置行是「要求处置」，且它晚于任务最近一次进入受阻态的时间，即在途。回执「要求处置」时落这一行。任何提交都会落结果行，所以 escalate、处置超限、升级待裁决之后都不在途。任务离开受阻态再回来，锚点更新，旧的要求处置行失效。锚点不用任务的最近更新，避免改标题、改优先级这类无关改动把在途误判失效而双开处置。
- **每次提交都计次**：同一任务的处置提交至多三次，从该任务最近一次成功结算之后起算，修复后再次受阻不会一上来就超限。报告不合格被拒的也算一次，任务记录上记一行处置失败。
- **超限即待裁决**：三次用尽后被拒并标为处置超限。处置超限是一桩待裁决事由，由判定顺序第 1 步拦住，不会再要求处置；该任务离开受阻态后解除。dsh 在此处同样强制升级。处置超限与升级待裁决都保持受阻态，只在任务记录上记一行待裁决出现，不做状态转移；由人工把任务转离受阻态时记解除（裁决 44）。
- **缓存**：决策执行失败时首次保留缓存，下一次领取时重放，再失败升级待裁决。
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

- **七种回执各有固定行动**：领到则按专家名派 subagent；要求处置则派 `triage-analyst` 并提交 `submit_triage`；处置进行中则等结果；槽被占则转达，工人已结束却未结算时经用户同意后转已中断；编排门拒则转达不绕过；待裁决则转达并停；没有任务则按收口指引执行收口流程。
- **派发提示只写一句**：按专家名派出，提示写执行哪张任务。简报路径由 hook 放进 worker 上下文，简报正文不进主 agent 的上下文。
- **派发时子代理类型必须写回执给的专家名**：Studio 靠它认出 worker。写成别的名字，worker 拿不到纪律，任务记录里会有一行派错标记。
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
    match -->|"否"| skip["不认作 worker · 不注入 · 记偏差"]
    match -->|"是"| compose["按 dsh 的拼接函数现拼<br/>核心段 + 本档门禁"]
    compose --> inject["注入内容<br/>纪律 · 任务目录 · 简报路径"]
```

- **核心段保留 dsh 原文**：任务目录与质量门禁两处由 hook 按真实值填入。质量门禁按复杂度选，dsh 的原文是低档一式、中高档共用一式。
- **压缩后不丢**：宿主在子代理上下文压缩丢弃这段后，下次启动事件会再注入，Studio 每次返回同样的内容。这只对 Claude Code 承诺；Antigravity 上压缩后是否再触发 `SessionStart` 未载，并入 3.6 第 3 项。
- **不靠主 agent 写对提示**：主 agent 的提示只用来选专家和点名任务。
- **纪律只有注入这一份**：简报文件不放纪律。3.6 第 3 项的降级成立时，纪律改写入任务目录下独立的纪律文件，不混进简报，届时裁决 13 在该宿主上按此改写。
- **注入长度**：宿主对单个注入字段有上限，核心段与门禁远低于该上限；简报正文因此不注入，只给路径。
- **结算纪律靠程序兜底**：`hook_check_worker_stop` 拦未提交，结算四道门在内核。
- 另装一份通用 worker 定义，只含通用人格，专家未安装时供主 agent 改派。

### 2.10 结算后处理与跨域联动

第 1、3、4、5 步挂在 `submit_task` 上，顺序对齐 dsh 的结算判定序；第 2 步另在判据复核落库处触发：

1. 落点核验：提交所在分支须包含检出的分支。失败则已完成转已中断；转移本身也失败时，任务留在已完成并记一条待裁决，不留成静默接受。改动全在纯文档目录的豁免。检出取项目的主检出，处于游离 HEAD 时按核验失败处理。
2. 修正波：受阻结算、修复任务成功（在 `submit_task` 挂点上）或判据复核未达成（在 `review_task_ac` 的路由后处理里记，收口流程中触发，裁决 35）→ 记 `review-wave-N`。
3. 报告回收：任务目录顶层的报告文件移入规格的问题目录。
4. 欠账派生：成功且申报欠账 → 建测试欠账卡，依赖源卡。
5. Spec 联动：推进目标；目标下任务全完成转复核；全部完成转待验收。`retro-done` 时待确认且复核通过的目标自动完成。

**修正波的去重键**：dsh 按循环实例区分波，实例的边界是全部完成后重开。Studio 没有循环实例，用运行的一次开启代替，与 dsh 同界。一次开启的边界是运行重开：下一次 `claim_task` 领到卡、写入新的开始时间，才开新的一次；「没有任务」回执只写结束时间，不算边界。所以收口流程里（结束时间之后、重开之前）触发的修正波归刚结束的这次开启。有缓存决策的受阻任务在下一次领取时就被重放，不会滞留到「没有任务」，所以波不会在半途被拆开。去重的判定式：查该容器最近一行 `review-wave-N` 的落库时间，落在本次开启的时间区间内（开始时间之后、结束时间之前，未结束则到当前）即去重，不另设去重状态。

联动失败不影响已落账的结算，留下结构化诊断。结算后处理经 task-kernel 的结算挂点接入：挂点在结算事务提交之后调用，失败不回滚结算。挂点不带连接：结算后处理需要的提交哈希、改动文件与欠账申报，由挂点闭包捕获本次结算入参，或按结算号重读结算行；挂点写库用独立连接。挂点返回错误只进诊断，panic 会穿透到工具调用而结算已落账，所以挂点内不 panic。

**收口流程**：主 agent 收到「没有任务」回执后按收口指引执行，判据复核在这一步做。

1. 交叉评审：对本容器已完成且带判据的任务逐张调 `review_task_ac`，工具与落库语义见 task-kernel 2.8；未达成的任务转已中断并派生修复卡。
2. 有修复卡则再调 `claim_task`，运行重开，修复卡被领取。
3. 没有待复核与待修复的任务后记 `retro-done`，算出四项飞轮指标并落库。

收口指引文件写明这三步与当前待复核的任务清单。

### 2.11 进度与待裁决

- **时间线由任务记录给出**：领取、worker 启停、结算、处置各在任务记录上留行，不另存进度事件；场景码取值限于 3.2 列出的迁入清单（裁决 37）。
- **四项飞轮指标**在容器收口时算出并落库：一次通过率、返工增量比、修正波次、修复密度。
- **待裁决按主体分两处承载**：挂在任务上的（处置超限、升级、落点核验且转移失败）在任务记录上记出现一行，由人工把任务转离受阻态时记解除一行，同一事由未解除时不重复记。挂在规格上的（目标待确认、待验收）由规格域的流转台账承载，调度域不另存。
- **健康事件不记待裁决**。
- **在飞超时只标可疑**，不改任务状态。
- 查询统一走 `task_stats`：运行状态、在飞尝试与各会话的领取情况、待裁决、就绪计数、编排链。任务记录是查询正本。

### 2.12 存储

| 表 | 内容 | 写入方式 |
|---|---|---|
| 编排事件 | 建链、收口、改链、停链 | 只追加 |
| `task_records`（内核，复用） | worker 启停、各类标记、处置各行、待裁决的出现与解除 | 只追加，已有触发器 |
| `task_checkpoints`（内核，复用） | `first-pass-complete`、`review-wave-N`、`retro-done` 与四项指标 | 只追加，已有触发器 |

- 调度域只新增编排事件一张表。域锚 `forge-studio`，版本与指纹落在自己的域下，不给 dsh 的域加版本。
- **只追加靠触发器**：编排事件禁改禁删。
- **调度域写到任务记录上的 verb**：`worker-start`、`worker-stop`、`stop-blocked`、`misrouted`、`suspicious`、`unsettled-exit`、`dispatch-type`、`triage-required`、`triage-decision`、`triage-result`、`triage-failed`、`ruling-raised`、`ruling-released`、`landing-verification-failed`。
- **共表纪律**：`task_records` 与 dsh 共用。调度域只往里写新的 verb，不改结构、不加域版本；`from_status` 与 `to_status` 只在状态转移行上写，其余行留空，dsh 按它认识的 `to_status` 取数不受影响；排查时按 `session_id` 的前缀区分写者（裁决 47）。
- 简报、处置提示词、收口指引是文件，按现有目录键解析落盘，不入库。

### 2.13 安装

| 范围 | 写什么 |
|---|---|
| 用户级 | `~/.claude/settings.json` 的 hook 条目，命令指向 `forge hook <入口> --host claude-code`；`~/.claude/agents/` 下执行阶段专家定义、`triage-analyst`、通用 worker；`~/.claude/skills/` 下调度技能与 `submit-task`；经 `claude mcp add` 登记 MCP 服务 |
| 项目级 | `<项目>/.claude/settings.json` 的 hook 条目；`<项目>/.claude/agents/`；`<项目>/.claude/skills/`；`.mcp.json` 本服务条目 |

- **不碰别人的内容**：hook 条目带本应用标记，卸载经 `uninstall` 子命令按标记移除；`settings.json` 其余内容不动。
- **Antigravity 的 hook 条目**：用户级 `~/.gemini/config/hooks.json`、项目级 `.agents/hooks.json` 写 command 型条目，命令指向 `forge hook <入口> --host agy`；同样带标记、按标记摘除。`--agent agy` 这个枚举值、落点表与资产渲染由 [agy-install/spec.md](../agy-install/spec.md) 先交付，本 spec 只在它的落点表上加 hooks.json 条目，由同一条命令一并写入。agy-install 只装访谈与评审用的六位专家，不装执行阶段的专家与通用 worker；这两样本期在 Antigravity 上也不装（裁决 40）。
- **枚举值映射**：安装用 `--agent claude` / `--agent agy`，hook 命令用 `--host claude-code` / `--host agy`，Claude Code 的会话号前缀是 `claude-code:`；三处取值不同名，实现时按此映射，不混用。
- 专家文件沿用已有规则：目标处有同名文件且不含本应用标记时跳过并报出。

### 2.14 工具面

| 类 | 工具 |
|---|---|
| 新增对外 | `claim_task`、`submit_triage`、`create_schedule`、`update_schedule`、`stop_schedule` |
| 扩展 | `task_stats` 增运行状态、在飞尝试与各会话的领取情况、待裁决、编排链 |
| 沿用 | `submit_task`、`transition_task`、`record_impl_checkpoint` |

对外工具的命名是动宾结构。`task_stats` 是 dsh 既有名字，为同名同参不改：入参不变，响应面增加的部分由调度域提供，forge-mcp 组装，任务域不含调度查询。四个 hook 入口不是 MCP 工具，是 `forge hook <入口>` 子命令。

### 2.15 交付档位

`internal-api`（步进内核、调度状态与在途推导、编排链、联动，进程内组装真实库）、`public-api`（MCP 工具契约、hook 子命令经标准输入输出与退出码的端到端契约、Claude Code 真机走通）、`function`（简报与提示词合成、编排门、阶段推导、场景码、hook 输入的归一与按宿主渲染、安装的文件操作）。Antigravity 适配本期只到契约：按官方文档实现、渲染层用单测核对，不做真机。

## 3. 改动范围（事实）

### 3.1 触点清单

既有文件标「改」，其余为新增。

| 路径 | 内容 |
|---|---|
| `crates/forge-dispatch/Cargo.toml`、`src/{lib,claim,slot,runs,attempts,brief,schedule,triage,rulings,settle,linkage,errors}.rs`、`src/migrations.rs` | 调度域；迁移只建编排事件一张表 |
| `crates/forge-dispatch/tests/` | 进程内集成测试，真实临时库 |
| `crates/forge-task/src/claim.rs`、`src/errors.rs`（改） | 领取谓词改成与 `requeue` 占用谓词同形的带连接形状；错误枚举加「谓词为假」的专用变体，供「回执被占」分支。调度域不另建领取写入点 |
| `crates/forge-mcp/src/tools/{claim,triage,schedule}_tools.rs` | 新增工具 |
| `crates/forge-mcp/src/tools/task_settle_tools.rs`（改） | `submit_task` 改调带挂点的结算入口，接结算后处理 |
| `crates/forge-mcp/src/db.rs`（改） | 规格与任务工具的开库入口已由 task-kernel 分支统一（`open_forge_db`）；本 spec 只在这个入口上追加调度域的迁移链，任务工具不再各自开库 |
| `crates/forge-cli/src/install/mcpjson.rs`（改） | Antigravity 的 eager 清单并入任务工具与新增工具 |
| `crates/forge-cli/src/install/mod.rs`（改） | 调度技能、结算技能登记进技能表；卸载走已有的 `uninstall` 子命令 |
| `crates/forge-mcp/src/tools/context.rs`（改） | 从工具参数取会话身份，项目寻址缺省顺序 |
| `crates/forge-mcp/src/server.rs`（改） | 注册新路由 |
| `crates/forge-cli/src/main.rs`（改） | 装配调度域，注册 hook 子命令 |
| `crates/forge-cli/src/hook/{normalize,render}.rs` | hook 子命令：输入归一、调内核、按宿主渲染 |
| `crates/forge-cli/src/install/args.rs`（改）、`install/hooks.rs` | 两个宿主的 hook 配置写入与摘除；Claude Code 的由本 spec 新增，Antigravity 的在 agy-install 交付的 `--agent agy` 上增写 hooks.json 条目 |
| `crates/forge-cli/src/install/expert.rs`（改）、`assets/experts/*.md`、`assets/prompts/worker-core.md` | 执行阶段专家定义、通用 worker、恒定核心段 |
| `crates/forge-cli/assets/skills/{run-tasks,submit-task}/SKILL.md` | 调度技能、结算技能 |
| `crates/forge-cli/assets/skills/grilling/SKILL.md`（改） | 补欠账规则：欠账只对界面与对外接口两档开放 |
| `crates/forge-cli/tests/` | 安装与摘除的进程内测试 |
| `lints/src/lib.rs`（改） | 依赖白名单三笔：登记 `forge-dispatch` 的依赖；forge-mcp 追加 forge-dispatch；forge-cli 追加 forge-dispatch |
| `lints/rules/`、`lints/rule-tests/` | 新 crate 触及的既有规则 |
| `.forge/specs/forge-studio/spec.md`（改，已完成） | 方案 3.4、3.5 与目标 6、8 指向本 spec |
| `.forge/specs/spec-interview-mcp/spec.md`（改，已完成） | 记录寻址规则与安装面的影响 |

lint 文件的改动须经用户批准。领取决词接受前置谓词、结算挂点、受阻时间查询三样在 task-kernel 里定义；本 spec 只改它的领取谓词与错误码，不改其余。

### 3.2 复用核销

- **领取原子**：`plugins/task-loop/host/domain/tasks/claim.ts:383-436`，事务内复读状态后条件更新，归 task-kernel。本 spec 给领取事务加上工人槽的谓词：谓词带连接，在条件更新之前执行，两道防线在同一次领取里生效。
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

- **hook 公共输入**：每个事件带 `session_id`、`cwd`；在子代理里触发时另带 `agent_id`、`agent_type`。
- **command 型 hook**：命令经标准输入收 JSON；`hooks` 是 `settings.json` 的唯一入口，条目跨层级合并而非替换。
- **`PreToolUse`**：可返回 `updatedInput` 替换本次工具的输入；超时按无决定处理。
- **`Stop`**：返回 `decision: block` 加 `reason` 即继续；连续续跑上限 8 次，每调一次工具清零；超时按无决定处理。
- **`SubagentStart`**：输入带 `agent_id`、`agent_type`；不能拦截，返回的 `additionalContext` 加在子代理上下文开头、先于首条提示；子代理自动压缩丢弃后，下次会再注入。
- **`SubagentStop`**：输入带 `agent_id`、`agent_type`、`stop_hook_active`；可返回拦停。宿主内部子代理也会触发，`agent_type` 可能为空。
- **`InstructionsLoaded`**：只用于审计，不能注入内容。
- **注入字段上限**：`additionalContext` 单个字符串上限一万字符。
- **子代理**：定义文件的 `name`、`description` 必填，`tools` 与 `disallowedTools` 限工具；子代理继承主对话的 MCP 工具，按名称引用的服务器共享父会话的连接；启动时加载主对话加载的各级 `CLAUDE.md`。

**Antigravity**（官方文档）：

- **hook 位置与类型**：`.agents/hooks.json` 与 `~/.gemini/config/hooks.json`；只支持 `command` 型，标准输入收 JSON、标准输出回 JSON。
- **事件**：`SessionStart`、`PreToolUse`、`PostToolUse`、`PreInvocation`、`PostInvocation`、`Stop`；没有子代理启停事件。
- **公共输入**：`conversationId`、`cwd`、`transcriptPath`、`hookEventName`；`rootConversationId`（App `v2.38.0+`、CLI `v1.5.22+`）在子代理里不等于 `conversationId`。
- **`PreToolUse`**：输出里 `decision` 必填；`overwrite` 浅合并进工具参数，改参时宿主在工具结果前附一条提示。工具名用正则匹配，`call_mcp_tool` 的参数是 `ServerName`、`ToolName`、`Arguments`；`invoke_subagent` 的参数是 `Subagents` 数组，每项含 `Prompt`、`Role`、`TypeName`。
- **`SessionStart` 与 `Stop`**：分别以 `injectSteps.systemMessage` 注入内容、以 `decision: continue` 阻止停止；`Stop` 的输出里 `decision` 必填，输入带 `fullyIdle`、`continuationActive` 与 `terminationReason`，文档要求返回 `continue` 前先看 `continuationActive`。
- **MCP 工具名**：默认懒加载，经 `call_mcp_tool` 调用；配置 `"eager": true` 的工具注册为 `mcp_<server>_<tool>`。agy-install 把全部工具注册为 eager，所以 Studio 工具在 Antigravity 上以 `mcp_forge_<tool>` 出现。
- **未在官方 hooks 页载明、列为待核实的两点**：非零退出码是否按失败放行；hook 命令的工作目录是否是 `hooks.json` 所在目录。

**真机实测**（Claude Code 2.1.346，Windows，无头模式；依据 `.forge/spikes/claude-hook-mcp-tool/README.md` 与 `.forge/spikes/claude-hook-updated-input/README.md`）：

- command 型 `PreToolUse` 返回的 `updatedInput` 对 MCP 工具生效，模型自填的同名参数被覆盖。
- 子代理发起的工具调用同样触发，入参带 `agent_id`，`session_id` 与主会话相同。
- hook 超时按无决定处理，模型自填的参数原样到达服务端。

- `Stop` 上返回拦停后，主 agent 照理由继续。
- `SubagentStart` 上返回的 `additionalContext` 进入了子代理上下文，子代理能复述。
- MCP 进程的工作目录就是会话的工作目录；MCP 服务按需启动。
- 在 `SubagentStop` 上返回内容会让子代理继续干，实测连续十次才被宿主上限压住。
- 该 spike 验证的是 `mcp_tool` 型；command 型在本方案用到的机制列入 3.6 第 1 项待核实。

### 3.4 测试缝

外部依赖经构造参数注入，替身在测试进程内装配。

| 依赖 | 缝 | 替身 |
|---|---|---|
| 时钟（阈值判定、耗时） | 时钟接口，已有 | 固定时钟 |
| git（落点核验、HEAD 解析） | 命令执行器接口，已有；检出根解析 | 固定输出的假执行器 |
| 文件系统（简报、提示词、报告回收） | 不设缝 | 真实临时目录 |
| 当前调用的身份 | MCP 层从工具参数取出交给调度域 | 测试内给定参数 |
| 宿主的 hook 输入 | `forge hook` 的标准输入流 | 固定 JSON |
| 安装面（`settings.json`、`claude mcp add`） | HOME 根参数、命令执行器 | 临时目录、记录调用的假执行器 |
| forge-task、forge-spec | 不设缝 | 进程内组装真实模块与真实临时库 |

- 并发判据用临时文件库与两个连接，不用内存库。
- 夹具里的任务与任务记录都经 `claim_task`、`submit_task` 的公开写径产生，不手工插行。
- 落盘失败用预占目标路径触发。
- git 与 hook 在宿主侧的真实行为由 3.5 的真机取证补，替身测试不算交付。

### 3.5 真机取证方式

- **环境**：本机 Claude Code 2.1.346 以上，交互式终端会话；真实的共库 `forge.db`。
- **测试项目**：`.forge/tmp/` 下的一个一次性目录，项目键独立，不混入 forge-studio 项目。
- **链路**：安装 → 用户对主 agent 说「调度某容器」→ 领取、派发、提交、再次领取 → 三张有依赖的任务依次完成。随后人为制造一次 worker 未提交、一次主 agent 提前收尾、一次领取后不派发，观察拦停与亮灯。再用一个指定了未安装专家的任务走一次改派通用 worker。最后开第二个会话，对同一容器并发领取，确认同时进行中的任务不超过 1。
- **断言落点**：任务记录里领取行的会话号、worker 启停行的时间与标记、任务的最终状态。断言只落在工具调用与落库事实上，对话质量不设判据。
- **证据形式**：会话记录导出、Studio 库的查询导出、hook 子命令的诊断日志、时间。核实用一项记一项。
- **待核实的做法**：会话参数是否到达，比对内核收到的会话号与 hook 输入的会话号；`tools` 字段能否写 MCP 工具名，装一份限定了 MCP 工具名的 worker 定义后看它实际能调哪些工具；子代理的会话号，比对主会话与子代理各自触发 hook 时的会话号与子代理标识。
- **收尾**：测试数据由人在看板或经工具清理，卸载后 `~/.claude` 恢复原状。

### 3.6 待真机核实

| # | 事项 | 核实不到时的处置 |
|---|---|---|
| 1 | Claude Code command 型 `PreToolUse` 返回的 `updatedInput` 对 MCP 工具生效，子代理发起的调用也触发 | 已核实，成立（3.3 真机实测）；超时后自填值原样到达的情形见 3.7 |
| 2 | Antigravity `PreToolUse` 的 `overwrite` 对 eager 注册的 Studio 工具生效，附带的改参提示不误导模型 | Studio 工具改回懒加载，改拦 `call_mcp_tool` 并重组其 `Arguments`；内层同名键能否被覆盖届时一并核实 |
| 3 | Antigravity 子代理会话是否触发 `SessionStart` 与 `Stop`；上下文压缩后是否再触发 `SessionStart` | 纪律改由主会话 `PreToolUse` 拦 `invoke_subagent` 时写入任务目录下独立的纪律文件，worker 启动后先读；裁决 13 在该宿主上随之改写 |
| 4 | 定义文件 `tools` 能否写 MCP 工具名 | worker 面改由工具内的调用者校验守住 |
| 5 | Antigravity hook 进程非零退出是否按失败放行；hook 命令的工作目录；`Stop` 放行时 `decision` 取 `stop` 是否被接受 | 退出码恒为 0 与绝对路径两条无论结论如何都照做；放行取值按核实结果改渲染层 |
| 6 | Antigravity 的 `Stop` 是否有续跑上限 | 以主会话上的拦停次数自兜底，同一运行内超过 8 次不再拦 |

第 1 项已核实。第 4 项在 Claude Code 上取证；第 2、3、5、6 项须 Antigravity 真机，本期不取证——Antigravity 适配按官方文档实现、渲染层用单测核对，这四项的真机补验归能力管理节点（裁决 40）。第 3 项若落空，worker 的 `Stop` 会被当作主会话处理：守卫无输出、不拦也不标记，任务靠下一次领取回执「工人槽被占」后由主 agent 转已中断，这条路径已有承载。

### 3.7 已知限制

- Studio 读不到 dsh 进程内的循环登记。dsh 的循环与主 agent 同时驱动一个容器时，主 agent 的领取会被 dsh 占着的槽挡住；dsh 的领取不数槽，反方向不挡。首期不处理。
- 没有 bug 台账内核时，处置的复发候选信号留空，防盲试只靠修复链深度。
- 通知没有投递通道，人要主动查 `task_stats` 才看得到待办。
- 收尾守卫的事件由宿主在每次主 agent 结束响应时触发，不在调度的会话也要付一次查库的开销。
- 每次 Studio 工具调用都起一个 `forge` 进程，付一次进程启动与开库的开销。
- 会话参数并入工具参数后，服务端分不清它来自 hook 还是模型。hook 由 `install` 管理是唯一防线；hook 超时或未装时模型自填的值会被当成真值，已实测（`.forge/spikes/claude-hook-updated-input/`）。拒绝规则只覆盖「参数缺席」的情形，伪造不设防。
- Antigravity 上派发类型的识别依赖 `invoke_subagent` 被 hook 命中；没命中时领了没派与派错两种标记都失效。
- 同一会话驱动多个容器时，守卫只提示最近领取的那个。

### 3.8 对既有文档的影响

- **总纲**：方案 3.4、3.5 与目标 4、6、8 的判据改为指向 task-kernel 与本 spec；spec 域的 Goal 与 AC 不动，沿用规格 MCP 切片的先例。无人值守驱动复用本调度域这一点，届时在节点 13 的 spec 里落判据。
- **规格 MCP 切片**（待验收）：寻址缺省补「调用携带的会话工作目录」一级；`install` 多写 hook 配置。只在文档里记录，不改其状态。
- **agy-install**（已批准）：本 spec 在它的 `--agent agy` 与落点表上加 hooks.json 条目，不改它的资产与 MCP 条目。它把全部工具注册为 eager，是本 spec 在 Antigravity 上拦截 Studio 工具的前提；它的「待核销」一条（eager 注册的工具是否受子代理 `tools` 白名单约束）与本 spec 3.6 第 4 项是同一件事，取证结果两边共用。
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
| 11 | hook 范围 | 定义四个入口，入口契约与宿主无关；本期做 Claude Code 与 Antigravity 两组适配 |
| 12 | 未提交拦停 | 同一次尝试只拦一次 |
| 13 | 纪律落点 | 全部由 worker 启动时的 hook 注入；专家定义只放档案；纪律只有一份 |
| 14 | 身份口径 | hook 条目的 `--host` 给 agent；`PreToolUse` 把会话参数并入每次工具调用；MCP 连接不承载身份 |
| 15 | 调度状态 | 不新增表：运行、驱动方与尝试由内核任务记录推导（裁决 47） |
| 16 | 处置闭环 | `submit_triage`，校验与执行在内核；在途由任务记录上的处置行推导，防双开；无效提交也计次 |
| 17 | 编排链工具 | 建链、改链、停链三个写工具，查询并入 `task_stats` |
| 18 | 工具命名 | 对外工具动宾结构，`task_stats` 例外；hook 入口是 `forge hook <入口>` 子命令 |
| 19 | 项目寻址 | 缺省优先取调用携带的会话工作目录 |
| 20 | 档位 | internal-api + public-api + function |
| 21 | 对齐基线 | 未单独裁决的行为按 dsh 在钉住提交上的实现 |
| 22 | 调度步骤 | 保留调度技能 `run-tasks`，步骤与协作规则都写在里面 |
| 23 | 协作规则 | 主会话版的调度专用规则进调度技能，托管块不放调度内容 |
| 24 | 用户级规则载体 | 维持托管块，不用 hook 注入 |
| 25 | hook 承载 | 四个入口统一为 `forge hook <入口>` 子命令，不设 hook 专用 MCP 工具；宿主差异只在配置与渲染 |
| 26 | grilling 缺口 | 欠账规则补进 grilling 正文；两份正本的对账测试归能力管理节点 |
| 27 | 收尾守卫的触发范围 | 只对本会话在调度的情况拦停；拦停内容只有一句；未调度任务的会话无任何效果 |
| 28 | 联动落点 | 调度域直接依赖规格域 |
| 29 | 编排链范围 | 按项目，每个项目至多一条开链；与 dsh 的按会话不同 |
| 30 | 槽与领取的事务 | 槽的谓词并入领取的条件更新，同一语句生效 |
| 31 | 无人值守的复用 | 日后的无人值守驱动复用本调度域，效果队列只承载驱动方式 |
| 32 | 与内核的关系 | 内核与拆解是 task-kernel；全流程总览只写在那边，本 spec 链接过去 |
| 33 | 判据复核的时机 | 在收口时随交叉评审进行，由收口流程驱动；不逐张跟在结算后 |
| 34 | 结算挂点 | 在结算事务提交之后调用，失败不回滚结算；契约定义在 task-kernel 2.7 |
| 35 | 复核触发的修正波记在哪 | 在 `review_task_ac` 的路由后处理里记；内核只给 `submit_task` 设挂点 |
| 36 | 拦停的返回形状 | 内核返回宿主无关的 JSON；文本化与必填项由渲染层按宿主补 |
| 37 | 派错、可疑、被拦的标记 | 各在任务记录上记一行，不另存进度事件 |
| 38 | 会话参数的来路 | 由 `PreToolUse` 并入工具参数，不按工作目录推断、不由模型自填 |
| 39 | 会话参数缺席时 | 依赖身份的三个工具拒绝并提示安装 hook，不猜会话号 |
| 40 | Antigravity 的范围 | 本期只到契约：hook 配置、输入归一、按宿主渲染；不装执行阶段专家与通用 worker，不做真机。枚举值与落点表由 agy-install 先交付 |
| 41 | hook 子命令的装配 | 进程内直接装配调度域并开同一个库，不经 MCP；forge-cli 直依赖调度域 |
| 42 | 内核领取谓词的修正 | 领取谓词改成与 requeue 占用谓词同形、谓词为假用错误枚举的专用变体，由本 spec 改 task-kernel 的 claim 与 errors；调度域只装配谓词，不另建领取写入点，不在工具层改写错误 |
| 43 | 合并 main 后的触点 | `submit_task` 工具接挂点、任务工具开库路径并入共享开库、Antigravity eager 清单并入全部工具、卸载走 `uninstall`，全部记入本 spec 的 3.1 |
| 44 | 处置超限与升级的状态 | 保持受阻态，只在任务记录上记一行待裁决出现，不做状态转移；由人工转离受阻态时记解除 |
| 45 | Antigravity 的 hook 条目数 | 三个入口；`hook_check_worker_stop` 因宿主无子代理启停事件不挂载，其语义由 `Stop` 上的 `hook_check_stop` 在 worker 会话上承担 |
| 47 | 调度状态的存储 | 不新增调度表、驱动行、尝试记录、处置簿、进度事件、通知记录；运行、驱动方、尝试、处置与按任务的待裁决都落在内核的 task_records 与 task_checkpoints 上，调度域只新增编排事件一张表；写任务记录只加 verb，不改结构、不加域版本 |
| 46 | hook 命令形态 | 统一为 `forge hook <入口>`，入口名用连字符：`bind-session`、`record-worker-start`、`check-worker-stop`、`check-stop`；不再是 `forge hook <入口>` 顶层子命令 |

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
- 领取记录的会话号写带 agent 前缀、由 hook 注入的会话号。〔internal-api〕
- 领取后简报写入任务目录下的编号文件。〔internal-api〕
- 简报落盘失败时领取被回退，任务回到领取前的状态，下一次领取照常。〔internal-api〕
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

### 目标 2：调度状态与尝试

- 每次领取成功后，容器最新一行领取记录带会话号，其前缀给出 agent。〔internal-api〕
- 驱动方变化后再领取，新领取记录带新的会话号，旧记录不删。〔internal-api〕
- 有结束标记的容器再次领取后推导为运行中。〔internal-api〕
- 记有 first-pass-complete 且其后没有领取记录的容器推导为已结束。〔internal-api〕
- 每次领取在任务记录上开启一次尝试：从领取行到终态行之间的记录属于同一次尝试。〔internal-api〕
- 匹配的 worker 启动后，该任务的记录含子代理标识与启动时间的 worker 启动行。〔internal-api〕
- worker 结束后，该任务的记录含结束时间的 worker 结束行。〔internal-api〕
- 启动的子代理类型与在飞尝试的专家名都对不上时，任务记录里有一行派错标记。〔internal-api〕
- task_stats 返回容器的在飞尝试与各会话的领取情况。〔public-api〕
- 调度域只新增编排事件一张表，不修改内核六张表的结构。〔internal-api〕
- 调度域写到任务记录上的行不改结构、不加域版本，dsh 四个域的版本行不变。〔internal-api〕


### 目标 3：会话身份与项目寻址

- forge hook 从 `--host` 参数读到 agent 标识。〔function〕
- 主 agent 调任一 Studio 工具时，`PreToolUse` hook 把会话号与工作目录并入工具参数后放行。〔public-api〕
- 调用自带的会话号或工作目录与 hook 并入的不一致时，以并入的为准。〔internal-api〕
- 工具调用由子代理发起时，到达的参数带子代理标识与类型。〔public-api〕
- 调用未带会话参数时，claim_task、submit_task、review_task_ac 被拒，回执指明安装 hook。〔public-api〕
- 调用未带会话参数时，只读工具照常执行。〔internal-api〕
- 两个会话并发调用时，各自的会话参数互不影响。〔internal-api〕
- 工具不带 project_path 时取调用携带的会话工作目录。〔internal-api〕
- 调用未携带会话工作目录且不带 project_path 时取 MCP 进程工作目录。〔internal-api〕
- 任务记录里领取行的会话号取自 hook 并入的会话标识；按 3.6 的核实结论降级时标注来源。〔public-api〕

### 目标 4：hook 入口集

- forge hook 提供四个入口，模型不能经 MCP 调用它们。〔public-api〕
- 四个入口的输入字段与附录 A 一致。〔public-api〕
- 四个入口的内核输出与 2.5 的返回示例一致。〔internal-api〕
- `forge hook <入口>` 子命令经标准输入输出与退出码的端到端契约成立，用真子进程核对。〔public-api〕
- 同一份内核输出按宿主渲染为该宿主约定的 JSON，Claude Code 与 Antigravity 各一组，Antigravity 的放行输出带必填的 decision。〔function〕
- forge hook 在任何失败路径上退出码为 0，并把原因写到标准错误。〔function〕
- Antigravity 的 Stop 输入里 continuationActive 为真时不拦停。〔function〕
- 同一运行内主会话的收尾拦停累计 8 次后不再拦。〔internal-api〕
- Antigravity 上 worker 会话的 Stop 走 worker 结束语义：记结束时间、只拦一次、跑完未结算的标记。〔internal-api〕
- 主会话调 invoke_subagent 时，按 Subagents 每项的 TypeName 在任务记录上记一行派发类型。〔internal-api〕
- 匹配的 worker 子代理启动后，该任务的记录补上带子代理标识与启动时间的 worker 启动行。〔internal-api〕
- 启动的子代理类型等于该会话最近领取的容器里，某个在飞尝试的专家名或通用 worker 名时才被当作它的 worker。〔internal-api〕
- 不属于任何在飞尝试的子代理启动时不注入纪律，在任务记录上记一行偏差。〔internal-api〕
- worker 结束时在飞任务未结算且本次尝试未被拦过，检查返回拦停并要求先结算。〔internal-api〕
- worker 结束时任务已结算，检查不返回任何内容。〔internal-api〕
- 同一次尝试第二次未结算停止时检查不返回内容，并把任务标为跑完未结算。〔internal-api〕
- 结束的子代理不属于任何在飞尝试时检查不返回任何内容。〔internal-api〕
- 本会话在调度、工人槽空闲且有下一步时，主 agent 停止前检查返回拦停。〔internal-api〕
- 主 agent 停止前检查的拦停内容只有一句，含容器名与该做的一件事。〔function〕
- hook 输入的会话不是任何未结束运行的驱动方时，主 agent 停止前检查不返回任何内容。〔internal-api〕
- hook 输入不带会话号时，主 agent 停止前检查不返回任何内容。〔internal-api〕
- 工人槽被占、运行待裁决或运行已结束时，主 agent 停止前检查不返回任何内容。〔internal-api〕
- 拦停给出的下一步与随后 claim_task 的回执种类一致。〔internal-api〕
- 领取后超过阈值时间没有匹配的 worker 启动信号时，任务记录里标出领了没派或派错。〔internal-api〕
- install --agent claude 把四个入口的 hook 配置写入 Claude Code 的 settings.json。〔function〕
- install --agent agy 把三个入口（`hook_bind_session`、`hook_record_worker_start`、`hook_check_stop`）的 hook 配置写入 hooks.json，`hook_check_worker_stop` 因宿主无对应事件不挂载。〔function〕
- 重复 install 不产生重复的 hook 条目。〔function〕
- uninstall 只移除本应用的 hook 条目。〔function〕
- settings.json 里本应用条目之外的内容不变。〔function〕

### 目标 5：结算后处理与跨域联动

- submit_task 结算成功后核验提交所在分支包含检出的分支。〔internal-api〕
- 检出处于游离 HEAD 时落点核验按失败处理。〔internal-api〕
- 核验失败时任务由已完成转为已中断，原因写入任务记录。〔internal-api〕
- 核验失败且状态转移也失败时，任务保持已完成并记一条待裁决。〔internal-api〕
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
- 回执要求处置时在该任务的任务记录上落一行要求处置。〔internal-api〕
- 处置在途期间对同一容器调用 claim_task，回执为处置进行中。〔internal-api〕
- 处置的任何一次提交之后该任务不再在途。〔internal-api〕
- 任务离开受阻态后不再在途。〔internal-api〕
- 在途期间对任务做与处置无关的改动，在途不失效。〔internal-api〕
- 有缓存决策的受阻任务在下一次领取时被重放执行。〔internal-api〕
- 处置提示词含任务简报、阻塞原因、池快照、执行记录、复发链信息与链深余量。〔function〕
- submit_triage 只接受四种动作之一，其余被拒。〔internal-api〕
- 处置报告不合格时 submit_triage 被拒，任务记录上记一行处置失败并计入次数。〔internal-api〕
- add-fix 决策建立修复任务并阻塞源任务，二者同成同败。〔internal-api〕
- 修复链深度将超出上限时 add-fix 被拒，回执提示改为拆分余量。〔internal-api〕
- wait-external 指向的容器不存在时 submit_triage 被拒。〔internal-api〕
- escalate 决策把该任务标为待裁决并保存上报内容。〔internal-api〕
- 自任务最近一次成功结算起，处置提交超过三次后被拒并标为处置超限。〔internal-api〕
- 处置超限的任务被按待裁决处理，再次领取时不回执要求处置。〔internal-api〕
- 处置超限的任务离开受阻态后不再待裁决。〔internal-api〕
- 决策执行失败时首次保留缓存，重放再失败则升级为待裁决。〔internal-api〕
- 处置超限或升级待裁决之后该任务不再在途，且按待裁决处理。〔internal-api〕
- 处置成功后下一次 claim_task 能领到新建的修复任务。〔internal-api〕
- 任务记录上的处置行记录每次提交的决策与结果，只追加。〔internal-api〕

### 目标 8：进度、待裁决与查询

- 时间线由任务记录给出：领取、worker 启停、结算各在任务记录上留行。〔internal-api〕
- 容器收口时算出四项飞轮指标并落库。〔internal-api〕
- 挂在任务上的待裁决事项在任务记录上记出现一行；由人工转离受阻态时记解除一行。〔internal-api〕
- 同一任务同一桩待裁决事项未解除时不重复记。〔internal-api〕
- 健康事件不产生待裁决记录。〔internal-api〕
- task_stats 返回容器的待裁决与运行状态。〔public-api〕
- task_stats 返回的运行状态在有结束标记且其后没有领取记录时为已结束。〔internal-api〕
- 在飞超过阈值的尝试在任务记录里被标为可疑。〔internal-api〕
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
- 任务记录里的领取行记到 agent 为 claude-code 与宿主会话号。〔public-api〕
- worker 启动后其上下文含注入的纪律。〔public-api〕
- worker 未结算即结束时被拦停一次。〔public-api〕
- worker 第二次未结算停止时被放行，之后不再继续。〔public-api〕
- 主 agent 提前收尾时被拦停并继续。〔public-api〕
- 未调度任务的会话结束响应时不出现任何守卫输出。〔public-api〕
- 三张有依赖关系的任务依次完成，同时进行中的任务数不超过 1。〔public-api〕
- 第二个会话并发领取同一容器时，同时进行中的任务数不超过 1。〔public-api〕
- 任务指定的专家未安装时，改派通用 worker 后它被认作该尝试的 worker 并拿到纪律。〔public-api〕
- dsh 侧 list_tasks 能读到经 Studio 调度完成的任务。〔public-api〕
- 3.6 第 1 项已核实、第 4 项有 Claude Code 真机结论，均记入证据。〔public-api〕
- Antigravity 的适配不经真机：hook 配置可写入与摘除，两组渲染与归一的单测通过。〔function〕

## 附录 A：hook 配置示意

由 `install --agent claude` 写入 `settings.json`，卸载时按标记只摘这几条。全部是 command 型，输入经标准输入送达，`forge` 写绝对路径。

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "mcp__forge__",
        "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook bind-session --host claude-code", "timeout": 10 }
        ]
      }
    ],
    "SubagentStart": [
      { "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook record-worker-start --host claude-code", "timeout": 10 }
      ] }
    ],
    "SubagentStop": [
      { "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook check-worker-stop --host claude-code", "timeout": 10 }
      ] }
    ],
    "Stop": [
      { "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook check-stop --host claude-code", "timeout": 10 }
      ] }
    ]
  }
}
```

`PreToolUse` 上 `forge hook bind-session` 回填原工具输入并补上会话参数；`hook_check_stop` 拦停时渲染为文本化 JSON：

```json
{"decision": "block", "reason": "<一句话>"}
```

由 `install --agent agy` 写入 `hooks.json`，同为 command 型：

```json
{
  "forge-studio": {
    "PreToolUse": [
      {
        "matcher": "call_mcp_tool|mcp_forge_.*|invoke_subagent",
        "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook bind-session --host agy", "timeout": 10 }
        ]
      }
    ],
    "SessionStart": [
      { "type": "command", "command": "\"<forge 绝对路径>\" hook record-worker-start --host agy", "timeout": 10 }
    ],
    "Stop": [
      { "type": "command", "command": "\"<forge 绝对路径>\" hook check-stop --host agy", "timeout": 10 }
    ]
  }
}
```

Antigravity 没有子代理启停事件：`hook_record_worker_start` 在 `SessionStart` 里凭 `conversationId` 不等于 `rootConversationId` 认出 worker；`Stop` 上只挂 `hook_check_stop`，由它按同一条件分流到 worker 结束语义或收尾守卫。同一份内核输出在这里渲染为 `overwrite`、`injectSteps` 与 `decision: continue`；`PreToolUse` 与 `Stop` 的放行输出也带必填的 decision。

MCP 条目：

```json
{
  "mcpServers": {
    "forge": {
      "command": "<forge 绝对路径>",
      "args": ["mcp"]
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
