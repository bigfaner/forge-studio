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
        main["主 agent<br/>首次 claim_task 绑定 · 结构化占位派发原生 subagent · 中途可 stop_task_loop"]
        worker["原生 subagent<br/>系统提示获恒定纪律 · 首条 prompt 获任务简报/目录/门禁 · 调 submit_task"]
        main -->|"宿主原生子代理（结构化占位：slug + local_id）"| worker
    end
    subgraph studio["Forge Studio"]
        kernel["步进内核<br/>编排门 · 并发上限 · 超时未启动退回 · 原子领取<br/>纯内存简报合成 · 结算后处理 · 处置待提交 · Spec 联动"]
        hooks["hook 入口集<br/>pre-tool-use 注参数与任务专属首条 prompt · worker-start 注恒定系统纪律<br/>worker-stop 拦未结算 · stop 自动步进"]
        aux["单表 dispatch_events<br/>运行与会话绑定 · 尝试 · 处置 · 编排链 · 进度 · 待裁决"]
        kernel --> aux
        hooks --> kernel
        hooks --> aux
    end
    main -->|"MCP：claim_task · stop_task_loop · submit_triage"| kernel
    worker -->|"MCP：submit_task"| kernel
    main -.->|"hook 自动触发，模型不参与"| hooks
    worker -.->|"hook 自动触发，模型不参与"| hooks
    kernel -.->|"极简回执 = 下一步指令（零简报正文）"| main
    hooks -.->|"stop 原样返回 claim_task 回执"| main
    human -->|"task_stats"| aux
```

**根本需求界定**：对齐 dsh-forge 的任务调度，由主 agent 调度、原生 subagent 当 worker；事件通知、进度管理、任务链编排等辅助功能抽到本应用，不依赖各个 agent。确定性的环节由宿主 hook 触发，不靠模型自觉。

**意图**：new-feature。总纲原定由 Studio 起无头命令行进程当 worker，本 spec 取而代之。

**接入前提**：有子代理机制，且有 hook。没有 hook 的 agent 送不进会话身份，worker 也拿不到纪律，不接入调度。

**不做的事**：

- 不起任何 agent 的进程，不维护无头命令行执行器适配表。
- 不采集 subagent 内部的工具调用步骤。
- 不做系统通知与看板，通知只落库、可查询。
- 不自动把执行中任务判为失去响应。
- 不开放暂停、重试、回答工人问题的 MCP 工具（沿用总纲权限面）。
- 不提供 `dispatch_task` 这类托管循环派发工具（`stop_task_loop` 仅解除本会话自动步进绑定，不托管也不硬中断子代理）。
- 不实现 bug 台账内核；处置时的复发候选查询依赖节点 4，未交付前该信号留空。
- 不改动 dsh-forge 仓库的任何代码。

## 2. 方案

### 2.1 组成

```text
crates/
  forge-dispatch   调度域：步进内核、单表 dispatch_events（运行/会话绑定/尝试/处置/编排链/进度/待裁决）、简报合成、Spec 联动
  forge-mcp        新增 6 个对外工具
  forge        install 增写 hook 配置、执行阶段专家定义与技能；hook 子命令承载四个入口
```

- 依赖方向：forge-cli → forge-mcp → forge-dispatch → forge-task、forge-spec → forge-infra → forge-db。
- forge-task 是任务卡内核，由 task-kernel 交付。调度域用到它的三样东西：接受前置谓词的领取决词、结算成功后的回调、任务最近一次进入受阻态的时间。
- 依赖白名单届时登记为：forge-dispatch 允许依赖 forge-task、forge-spec、forge-infra、forge-db；forge-mcp 与 forge-cli 各增加对 forge-dispatch 的依赖（hook 子命令在进程内直接装配调度域）。
- 调度域直接依赖规格域：结算后推进规格目标的联动写在调度域里，将来对 bug 台账的复发候选查询同样直接依赖。
- **将来的无人值守驱动复用本调度域**：领取原子、并发上限、编排门、调度状态都只有这一份。总纲里的效果队列与定时趟只承载驱动方式与副作用，不另写一套调度。

### 2.2 步进协议与端到端整体流程

```mermaid
flowchart TB
    subgraph S0["① 会话前半段（未绑定）"]
        CHAT["普通对话 / 探索规格 / 建卡"] --> STOP0["Stop → forge hook stop<br/>查无活跃绑定 → 直接放行"]
    end

    subgraph S1["② 首次绑定与领取（会话中途）"]
        U["用户：调度 &lt;容器&gt;"] --> C1["主 agent 首次调 claim_task(slug)"]
        C1 --> B1["写 run.opened 绑定 session_id ↔ (project_key, slug)<br/>原子领出任务 1（占满并发名额）"]
        B1 --> R1["极简回执 claimed：taskId · slug/local_id · expert · 结构化派发占位<br/>（零简报正文）"]
    end

    subgraph S2["③ 派发：双通道零文件注入（任务专属 / 任务无关解耦）"]
        R1 --> DISP["主 agent 调派发工具（结构化占位：forge-dispatch: kind=task; slug=...; local_id=...）<br/>Claude: Agent/Task · Agy: invoke_subagent"]
        DISP --> PRE["PreToolUse · forge hook pre-tool-use<br/>严格解析 slug/local_id + 内置 cwd 定项目 + session_id 对账<br/>现拼首条 prompt（简报 + TASK_DIR + 按复杂度选的质量门禁）"]
        PRE --> START["SubagentStart / SessionStart · forge hook worker-start<br/>向 worker 系统提示注入任务无关的恒定纪律：<br/>核心段八节（零占位变量）+ submit-task 指引"]
    end

    subgraph S3["④ worker 执行与结算（三层防线）"]
        START --> WORK["worker 读首条 prompt 简报/目录/门禁 → 执行并过质量门<br/>逐条核查 [AC-N]（填表细则按需读 submit-task 技能）"]
        WORK -->|"正常收尾"| SUB["worker 调 submit_task(result=success / blocked)"]
        WORK -.->|"忘结算欲结束"| WSTOP["SubagentStop / worker Stop · forge hook worker-stop<br/>首次拦停并指名任务键要求调 submit_task；<br/>第二次放行并标 exited_without_submit"]
        WSTOP -.->|"补交"| SUB
        SUB --> GATES["内核结算四道门（AC · 档位证据 · 提交物 · 摘要）<br/>通过 → SettleHook 后处理五步 → 释放并发名额"]
        GATES --> WRET["submit_task 回执指示 worker 汇报摘要并结束回合"]
    end

    subgraph S4["⑤ 主会话 Stop 自动步进、暂离解绑与收尾"]
        WRET --> MEND["主 agent 记摘要并结束本轮响应 → 触发 Stop"]
        MEND -.->|"用户中途暂离"| UNB["主 agent 调 stop_task_loop<br/>写 run.driver_detached 解绑（不动运行与并发名额）"]
        UNB --> DONE
        MEND --> CSTOP["forge hook stop 命中活跃绑定<br/>先自动退回超时未启动尝试(attempt.released)<br/>再直接执行同款 claim_step"]
        CSTOP -->|"claimed / triage_required"| NEXT["拦停并原样返回 claim_task 回执<br/>Claude: block+reason / Agy: continue+reason"]
        NEXT --> DISP
        CSTOP -->|"no_claimable_tasks（池空）"| CLOSE["写 run.ended 解绑 · 记 first-pass-complete<br/>拦停一次原样返回内联收尾指引"]
        CLOSE --> REV["主 agent 逐张 review_task_ac<br/>有修复卡再 claim_task 重开；全过记 retro-done"]
        REV --> DONE["收尾后再触发 Stop → 已解绑，直接放行"]
    end
```

- **只有三个动作**：`claim_task` 新增；`submit_task`、`transition_task` 沿用 task-kernel 提供的工具。
- **结算后处理挂在 `submit_task` 上**，对应 dsh 的直接结算。不设「worker 回来了」的动词。
- **步进内核由 `claim_task` 与 `hook_stop` 共用**：主 agent 首次在会话里（可能在会话中途）调用 `claim_task(slug)` 成功进入调度时，绑定该会话与容器的 task-loop；此后每张 worker 结算返回，主 agent 结束本轮响应，由 `hook_stop` 自动执行同款步进并原样返回与 `claim_task` 一致的回执，直接派发下一个 worker。手动再调 `claim_task` 走同一内核，但常规循环不靠它推进（见 2.9）；领取即占满并发名额，所以两者不会对同一张任务重复领取。
- **双通道零文件投递与通道解耦**（裁决 51、55）：Studio 不向磁盘生成简报、处置提示词或收尾指引文件——主 agent 调子代理派发工具时必须携带结构化占位（`forge-dispatch: kind=task|triage; slug=<slug>; local_id=<local_id>`），由 `PreToolUse`（`forge hook pre-tool-use`）严格解析 `slug` 与 `local_id`、以内置 `cwd` 解析项目并完成 `session_id` 对账后，内存现拼全部**任务专属**内容（任务简报、`PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE` 真实绝对路径、按任务复杂度选的质量门禁与展开绝对路径的 `<resume>` 段，或处置提示词）改写为子代理的**首条 prompt**；子代理启动时由 `forge hook worker-start` 向**系统提示**注入**任务无关**的恒定工作纪律（不含任何 `{...}` 占位变量，直指首条消息中的绝对路径）；收尾指引直接内联在 `no_claimable_tasks` 回执正文。主 agent 上下文零简报膨胀、零磁盘派生文件，且 hook 通道天然兼容多 worker 并发。
- **下一步在领取步进时现算**。回执有七种：领到、要求处置、处置进行中、达到并发上限、被编排门拒、待裁决、没有任务（内联收尾指引）。
- **worker 跑完没提交**：由 hook 拦一次（见 2.5）；仍不提交，下一次领取回执「达到并发上限」，主 agent 用 `transition_task` 转已中断后再领。

`claim_task`（与 `hook_stop` 共用的步进内核）的判定顺序：

1. 运行待裁决 → 回执待裁决，不领取。
2. 编排门 → 没有开链时恒过；否则按 2.7 的三种拒绝判定。
3. 有受阻且无活后继的任务 → 有缓存决策的先重放执行，再败则升级待裁决；无缓存决策且未发起处置的，短事务落 `run` 绑定（若未绑）与 `triage.requested`，回执要求处置；无缓存决策且处置待提交的，回执处置进行中。
4. 达到并发上限 → 回执达到并发上限。
5. 领取。先调内核认领退回超时未启动的当前执行尝试并记 `attempt.released`（裁决 54），再按 dsh 的选取顺序领取：最早的已中断任务优先续接；否则最近到达终态的任务若有就绪的直接后继，优先领它；否则就绪池按修复卡优先、优先级、创建序。内核领取成功后短事务记状态记录（`run` 绑定 + `attempt.claimed` + `progress`）。
6. 没有可领取任务 → 若容器存在未结束运行则写入 `run.ended`（解除活跃会话绑定）；若容器内存在任务则幂等记 `first-pass-complete` 检查点；内联收尾指引返回 `no_claimable_tasks` 回执（收尾流程见 2.10）。容器从未开启过运行时不写孤立 `run.ended`。

- **专家是否已安装由装配层告诉调度域**：调度域不读宿主目录；forge-mcp 与 hook 子命令装配时注入专家目录或存在性探针，判定只用于回执里的「未找到、改派通用 worker」。
- **中途暂离**：`stop_task_loop` 只解除本会话的活跃绑定并记 `run.driver_detached`；容器运行、任务与并发名额都不动，下一次 `claim_task` 可重新绑定（裁决 53）。

### 2.3 并发上限

并发上限是同一容器内允许同时处于进行中的任务数，首期固定为 1。

- 并发占用不是计数器，是容器内 `task_status = 'in_progress'` 的行数。
- **并发计数与领取在同一个写事务里**：领取事务内、条件更新之前执行调度域交来的谓词，谓词内数容器内进行中的任务数，未达上限才放行到条件更新。领取决词由 task-kernel 定义并接受前置谓词，调度域把并发上限谓词交给它。不在事务外先数再领。内核现有的谓词拿不到连接、谓词为假时与状态竞争共用一个错误码，这两处由本 spec 改内核（见 3.1）。修正时守住两条线：改后的领取谓词统一为带连接、可返回错误的形状，与内核 `requeue` 的占用谓词同形，留在 `claim` 的签名里，调度域只装配谓词、不另建「条件更新加谓词」的写入点；要区分达到并发上限，给内核的错误枚举加专用变体，不在工具层按 from、to、face 改写错误。
- 两个调用并发时在 `BEGIN IMMEDIATE` 上串行：后到者的事务在开始处等待，进事务复读与计数时先到者已提交，此时数到已达上限，领取不生效，回执达到并发上限。
- **两者在同一次领取里生效**：后者保证一张任务不被两人同时领，前者保证不同时有多张在进行。谓词先于条件更新执行，两者之间没有间隙。

### 2.4 调度状态、会话绑定与尝试

调度域在 `forge-studio` 域锚下只新增**一张只追加事件表 `dispatch_events`**（2.12，裁决 48），不再向内核 `task_records` 写非内核 verb。运行、会话绑定、尝试、处置、编排链、进度与按任务待裁决全部作为事件追加进该表，现值态由事件折叠推导。

- **运行属于容器**，不属于会话：换会话、换 agent 可直接接手。
- **首次 `claim_task` 绑定会话与 task-loop**（裁决 50）：
  - 主 agent 可能在会话中途才开始派发任务（前半段探索规格、建卡、闲聊期间未绑定任何 task-loop，`Stop` 直接放行）。
  - 首次调用 `claim_task(slug)` 且成功进入调度（回执为 `claimed` 或 `triage_required`）时，写入 `run.opened`（容器首次开启或结束重开）或 `run.driver_attached`（接管已有运行），将调用的带前缀 `session_id`（含 agent 前缀）绑定为容器 `(project_key, slug)` 的活跃驱动会话。
  - 若调用命中 `schedule_blocked`、他人占满并发名额的 `concurrency_limit_reached`、他会话活跃驱动下的 `triage_in_progress` 或既成 `awaiting_human`，不建立也不窃取容器的活跃绑定；**例外（解绑重连，裁决 53）**：当容器因 `stop_task_loop`（`run.driver_detached`）当前处于**无活跃驱动**状态时，原会话调 `claim_task` 命中自己尚未启动的 `in_progress` 尝试（`concurrency_limit_reached`），或任意会话命中已解绑容器的 `triage_in_progress`，允许写入 `run.driver_attached` 重新建立绑定（不窃取任何活跃会话）；命中 `no_claimable_tasks` 且容器存在未结束运行时写入 `run.ended` 解除活跃绑定。
  - 同一会话中途对另一容器 B 成功进入调度时，该会话的活跃绑定自动切换为最新容器 B；另一会话对同一容器 A 成功进入调度时，容器 A 的活跃驱动切换为新会话，原会话的 `Stop` 不再触发。
- **运行的开始与结束是推导的**：`run.opened` 开启一次运行（带唯一 `run_id` 与当时的基准波次 `base_wave_seq`，作修正波去重边界）；`run.ended` 结束本次运行并解除活跃绑定；结束后再次 `claim_task` 写入新的 `run.opened(reopen=true)` 即重开。
- **运行状态是推导的**：有未解除待裁决事项即待裁决；最新运行事件为 `run.ended` 即已结束；其余为运行中。
- **尝试是 `dispatch_events` 中同 `attempt_id` 的事件流**：每次领取成功后写入 `attempt.claimed`；随后按生命周期追加 `attempt.expected_type`、`attempt.worker_started`、`attempt.agent_type_mismatch`、`attempt.submit_reminded`、`attempt.worker_stopped`、`attempt.settled`、`attempt.stalled`、`attempt.released`。当前执行尝试 = 尚未 `attempt.settled` 且对应任务在 `task_tasks` 中仍处于 `in_progress` 的尝试。
- **超时未启动的尝试自动认领退回**：当前执行尝试超过阈值仍无匹配的 worker 启动信号时，下一次步进（`claim_task` 或 `hook_stop`）先调内核的认领退回，任务回到领取前的状态，并记 `attempt.released`（裁决 54）；并发名额随之释放，被卡住的容器不需要人工转已中断。任务离开进行中态（转中断或 requeue 回 pending）后再次领取时，同一任务的旧未封口尝试同样封口（`attempt.released`，reason=`task_left_in_progress`），保证派发对账恰好命中一条在途尝试。

### 2.5 hook 入口集

Studio 定义四个入口，与宿主适配分离。入口统一由 `forge hook <入口> --agent <claude|agy>` 承载，入口名为 `pre-tool-use`、`worker-start`、`worker-stop`、`stop`（内核与本文里的入口标识仍是 `hook_` 前缀的下划线名）：读标准输入的 JSON，归一后调内核，再按宿主约定渲染到标准输出。模型不参与调用。

- **子命令在进程内直接装配调度域**，打开与 MCP 服务同一个库文件，不经 MCP 调用。库是 WAL 加忙等待，hook 的写入路径都是短事务，两个进程并发安全；比每次起一个 MCP 服务进程便宜。
- **退出码恒为 0**，失败原因写到标准错误。
- **归一与渲染是入口层的格式化**，不承载规则：拦不拦、注入什么都在内核；四个入口的输入结构定义在调度域，`forge` 只做映射。

**入口契约与宿主无关**：每个入口只声明「宿主事件 × 输入字段 × 可返回的效果」。宿主的差异收在 `install` 写入的配置与 `forge hook` 末尾的渲染两处，不进入内核与口语义。

| 入口 | 宿主事件 | 输入 | 可返回的效果 |
|---|---|---|---|
| `hook_pre_tool_use` | 主 agent 或子代理调 Studio 工具或原生子代理派发工具之前（`PreToolUse`） | 会话号、内置工作目录 `cwd`、子代理标识与类型、工具名与原工具入参 | 调 Studio 工具时并入会话参数（不绑定 task-loop）；主会话调原生子代理派发工具（Claude `Agent`/`Task`、Agy `invoke_subagent`）时，严格解析结构化占位中的 `kind`、`slug` 与 `local_id`，以内置 `cwd` 解析项目并对账 `session_id`，命中对应执行尝试或处置待提交且子代理类型匹配时，改写子代理首条 prompt 为现拼的任务专属简报（含 `TASK_DIR` 与按复杂度选的质量门禁）或处置提示词；带占位但对账或类型失败时拒绝本次调用并告知原因 |
| `hook_worker_start` | 子代理启动 | 会话号、子代理标识、子代理类型、是否来自本会话 | 向子代理系统提示注入任务无关的恒定工作纪律（dsh 核心段八节，消除 `{...}` 占位变量，不含任务键/目录实值与按复杂度选的门禁）；无活跃绑定时按 `(session_id, agent_id)` 回落 `attempt` 流找已绑定未结束的尝试 |
| `hook_worker_stop` | 子代理结束前 | 会话号、子代理标识、子代理类型、可选 `agent_transcript_path`（Claude Code） | 拦停并给理由 |
| `hook_stop` | 主 agent 结束响应前 | 会话号、工作目录 | 命中本会话绑定的 task-loop 时执行同款 `claim_step`，拦停并原样返回与 `claim_task` 一致的回执内容 |

- **会话参数与任务专属首条 prompt 双职责**：`hook_pre_tool_use`（`PreToolUse`）不建立 task-loop 绑定（绑定只发生在首次 `claim_task` 成功进入调度时，见 2.4）。它在两类工具上各司其职：
  - 拦到 Studio MCP 工具时：并入会话号、工作目录（子代理另带子代理标识与类型），覆盖模型自填的同名值；
  - 拦到原生子代理派发工具（Claude Code 的 `Agent` / `Task`，Antigravity 的 `invoke_subagent`）时，先守卫**主会话发起**（Claude 要求输入无 `agent_id`，Agy 要求 `rootConversationId == conversationId`；子代理嵌套派发直接放行），再走**严格模式四重校验**（裁决 55）：
    1. **严格解析结构化占位**：从 `prompt`（Agy 为 `Subagents[].Prompt`）严格解析 `forge-dispatch: kind=task; slug=<slug>; local_id=<local_id>` 或 `forge-dispatch: kind=triage; slug=<slug>; local_id=<local_id>`；未命中结构化格式（含 `Explore` / `Plan` 或漏写占位）一律原样放行、不改写 `prompt`；
    2. **内置 `cwd` 解析项目**：由事件自带的 `cwd` 解析 `project_key`；
    3. **`session_id` 对账与精确定位**：验证 `(project_key, slug)` 存在未结束运行且当前活跃驱动会话 == 本带前缀 `session_id`；`task` 支路按 `local_id` 精确找到对应 `in_progress` 尝试并核对 `attempt.session_id == 本 session_id`；`triage` 支路核对 `(project_key, slug, local_id)` 处于处置待提交（以容器当前活跃驱动 == 本 `session_id` 对账，支持解绑重绑后换会话接管处置）；
    4. **子代理类型匹配**：`task` 支路要求派发类型等于该尝试的 `expert` 或通用 worker 名；`triage` 支路要求派发类型为 `triage-analyst`。
    - 四重校验全部通过后，内存现拼全部任务专属内容——编码支路拼完整任务简报（含 `TASK_ID`、`PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE`/`SPEC_FILE`/`DESIGN_DIR` 真实绝对路径、按任务复杂度选的 `## 质量门禁` 及展开为绝对路径的 `<resume>` 段，零 `{...}` 占位变量），处置支路拼完整处置提示词——并改写为子代理首条 `prompt`（Antigravity 编码支路同时记 `attempt.expected_type`，处置支路落 `triage.analyst_dispatched`）。
     - 带 `forge-dispatch:` 前缀但任一步对账或类型核验失败时**拒绝本次工具调用并把原因给模型**（Claude `permissionDecision: "deny"` + `permissionDecisionReason`，Agy `decision: "deny"` + `reason`，退出码恒为 0），不改写 `prompt`、不落事件，同时向标准错误输出结构化诊断行。带前缀的调用只可能是冲调度来的，放行会让 worker 拿着占位原文空转；不带前缀的调用才原样放行。
- **子代理的识别与任务无关恒定系统提示注入**：`hook_worker_start` 收到子代理启动事件时，按 `session_id` 查活跃绑定容器的当前在途尝试集合（无活跃绑定时按 `(session_id, agent_id)` 回落 `attempt` 流找已绑定且未结束的尝试，解绑后压缩重注不丢）——若子代理类型匹配其中**任一**在途尝试的专家名或通用 worker 名，向其**系统提示**注入**任务无关**的恒定工作纪律（dsh 核心段八节语义并消除 `{...}` 占位变量，直指首条消息的 `TASK_DIR`/`RESUME_FILE` 绝对路径 + AC 核查不变量 + `submit-task` 指引，不混入具体任务键/目录实值与按复杂度选的门禁），并在该类型尚未收到 `attempt.worker_started` 的在途尝试恰有 1 条时记 `attempt.worker_started(worker_agent_id)`（并发多条同类型未启动尝试竞争时不猜测绑定，留给 MCP 调用或 `worker-stop` 确定性归属）；若容器处于处置待提交且子代理类型为 `triage-analyst`，识别为处置子代理直接放行（不注入编码 worker 纪律、也不记子代理类型不匹配）；其余非匹配类型且当前存在在途尝试时，不注入纪律——若容器恰有 1 条在途尝试则在 `attempt` 流记 `attempt.agent_type_mismatch`，多条在途尝试时不猜测归属仅写标准错误诊断。
- **只拦一次与多尝试定位兜底**：`hook_worker_stop` 直接查 `attempt` 流，**不依赖 `run` 流活跃绑定**（确保主会话调 `stop_task_loop` 解绑后，已在运行的 worker 结束时仍会被正常拦停未结算并记 `attempt.worker_stopped`）。定位优先按 `(session_id, agent_id)` 查已绑定尝试；若多并发未在 `worker-start` 绑定，在 Claude Code 上扫描 `SubagentStop` 入参自带的 `agent_transcript_path` 前若干条 user 消息（兼容块数组与 `- ` 列表前缀）匹配 `TASK_ID: <slug>/<local_id>` 精确反查对应尝试。同一次 `attempt_id` 的 `attempt` 流里是否存在 `attempt.submit_reminded` 就是「是否被拦过」；第二次未结算停止时放行，并写 `attempt.worker_stopped(settled=false, exited_without_submit=true)` 标为未结算退出。
- **放行时内核返回空**：渲染层输出该宿主放行所需的最小形状；在子代理结束事件上返回拦停内容才会让它继续干。
- **主会话结束自动步进（`hook_stop`）先问「本会话绑定了活跃 task-loop 吗」**：查 `dispatch_events` 的 `run` 流，寻找该 `session_id` 最近绑定的、未见 `run.ended` 且当前活跃驱动仍为该 `session_id` 的容器 `(project_key, slug)`。没有活跃绑定（含会话前半段未调度、已结束、或已由另一会话接管）或 hook 输入不带会话号时直接放行（`{}`）。Antigravity 输入 `terminationReason == "MAX_FORCED_INVOCATIONS"`（宿主强制结束续接）时向标准错误写结构化诊断行，不改变判定、不落事件。
- **命中活跃绑定时，直接执行与 `claim_task` 相同的步进内核**，按回执种类决定拦停或放行（裁决 49）：
  - `claimed`：**拦停**并原样返回与 `claim_task` 渲染完全一致的回执内容（任务键、专家名、结构化派发占位指令，不含简报正文），主 agent 直接派发下一个 worker；因本次步进已将新任务置为 `in_progress` 占满并发名额，若主 agent 忽略回执再次结束会落入 `concurrency_limit_reached` 而放行，不会重复领取或死循环。
  - `triage_required`：**拦停**并原样返回与 `claim_task` 一致的 `triage_required` 回执（任务键与派发 `triage-analyst` 的结构化占位指令，不含提示词正文）；因已落 `triage.requested` 进入待提交，主 agent 未提交即再次结束会落入 `triage_in_progress` 而放行。
  - `no_claimable_tasks`：本次步进已写 `run.ended`（解除活跃绑定）并记 `first-pass-complete`；**拦停一次**并原样返回内联收尾指引的 `no_claimable_tasks` 回执让主 agent 无缝转入收口；收口后再结束因已解绑直接放行。
  - `concurrency_limit_reached`、`triage_in_progress`：**放行**（返回 `{}`）。这一条同时覆盖「主 agent 已派发 subagent、worker 尚未结算就结束响应」的情形：不同宿主委派 subagent 的行为不同（同步等待或派发后即可结束回合），内核不区分回合语义，只看并发名额——worker 在途就不拦停、不领取。
  - `awaiting_human`、`schedule_blocked`：仅当本次步进新触发（自上次同类拦停后有新的 `escalation.opened` 或 `schedule.*` 变化）且未达无新进展连续拦停上限时，**拦停一次**原样返回对应回执并记一行 `run.non_progress_stop`；已告知过则**放行**。
- **拦停预算与防风暴不变量**：每一次 `Stop` 至多拦停一次；两次拦停之间必须有新进展（新领取、新处置）或新触发（新待裁决、编排链变化），主 agent 不行动时后续 `Stop` 一律放行。各回执的预算：

| 情形 | 拦停次数 | 再次 `Stop` 时 |
|---|---|---|
| `claimed` / `triage_required` | 每次领取恰 1 次 | 名额已被占 → `concurrency_limit_reached` / `triage_in_progress` 放行 |
| worker 在途（主 agent 派发后结束响应） | 0 次 | 放行，直到 worker 结算 |
| `no_claimable_tasks` | 1 次 | 已解绑 → 放行 |
| `awaiting_human` / `schedule_blocked` | 每次新触发 1 次 | 已告知 → 放行 |
| 未绑定、无会话号、运行已结束 | 0 次 | 放行 |
| 兜底 | 同一运行内无新进展连续拦停 ≥ 8 次 | 强制放行 |

  这张表对两种宿主行为同样成立：主 agent 同步等待 worker，或派发后结束当前回合，都不会让 `Stop` 连续拦停。`worker-stop` 同理，每次尝试至多拦停一次。
- **续接标记只作诊断**：Claude Code 的 `stop_hook_active` 与 Antigravity 的 `continuationActive` 都表示「本轮已是 `Stop` 续接」，从第一次被拦起整条续接链上恒为真，中间调过工具也不会复位（真机实测见 3.3）。它区分不了「刚拦过、agent 没动」与「刚拦过、worker 已结算」，所以不作放行判据；「有没有新进展」只看并发名额与 `dispatch_events`。两个字段写进 stderr 诊断行供排查。
- **领取后超时未启动、子代理类型不匹配均可辨**：领取后超过阈值时间没有匹配的 worker 启动信号，在尝试记录里标出领取后超时未启动或子代理类型不匹配，并在下一次步进自动认领退回（裁决 54）。
  这一步同时释放被卡住的尝试：hook 里领了任务而拦停被宿主丢弃（超时按无决定处理、宿主连续拦停达上限后覆盖）时，任务会停在执行中却无人派发；靠上面的自动认领退回在下一次步进收回，不只打标记。
- **四个入口不是 MCP 工具**，模型看不到也调不到。`hook_pre_tool_use` 改本次工具调用的参数（改写 Studio 工具会话参数或派发工具首条 prompt，在 Antigravity 上对账命中执行中尝试时另记 `attempt.expected_type`）；`hook_stop` 在命中活跃绑定时通过短事务执行与 `claim_task` 相同的步进写入路径；`hook_worker_start` 与 `hook_worker_stop` 仅在匹配尝试时写短事务标记。
- **每次命中 hook 的调用付一次 `forge` 进程启动与开库的开销**。

内核的输出与宿主无关：注入类返回 `{"inject": "<系统提示恒定纪律正文>"}`，参数改写类返回 `{"rewrite_input": {…}}`，拦停类返回 `{"stop_reason": "<正文>"}`（其中 `hook_worker_stop` 为带具体 `<slug>/<local_id>` 与 `submit_task` 调用指引的结算拦停提示，`hook_stop` 为与 `claim_task` 完全一致的回执正文），放行返回 `{}`（裁决 36、49、51、55）。`hook_worker_start` 的注入正文为**纯任务无关恒定文本、零占位变量**，形如：

```json
{
  "inject": "<worker 恒定核心段八节（消除所有 {...} 占位变量，第 4/5 节直指首条消息 TASK_DIR 与 RESUME_FILE 绝对路径；含第 1/5/6 节 submit_task 收尾义务与 blocked 三步 + AC 逐项核查不变量）>\n结算字段指南（summary / ac_results / 六档证据 / blocked 三步）：按需加载 submit-task 技能"
}
```

**宿主适配**（依据 3.3，换宿主时只增一列）：

| 宿主 | 配置落点 | 会话参数与首条 prompt 改写 | 系统提示纪律注入 | 拦停 |
|---|---|---|---|---|
| Claude Code | `settings.json` 的 `hooks`，command 型 | `PreToolUse`（`mcp__forge__\|^Agent$\|^Task$`）回 `permissionDecision: allow` + `updatedInput` | `SubagentStart` 回 `additionalContext` | `Stop` / `SubagentStop` 回 `decision: block` + `reason` |
| Antigravity | `hooks.json`，command 型 | `PreToolUse`（`call_mcp_tool\|mcp_forge_.*\|invoke_subagent`）回 `decision: allow` + `overwrite` | 子代理 `SessionStart` 回 `injectSteps`（`systemMessage`） | `Stop` 回 `decision: continue` + `reason` |

- **会话参数与首条 prompt 改写**：Claude Code `updatedInput` 替换整个 `tool_input` 对象，因此必须完整回填未改字段并同时返回 `permissionDecision: "allow"`（避免 auto 模式拒收）；Antigravity `overwrite` 浅合并顶层参数，改写 `invoke_subagent` 的 `Subagents` 时须保留数组内每项未改字段（`Role`、`TypeName`、`Workspace` 等）。
- **Antigravity 没有子代理启停事件**：worker 的启动由子代理会话自己的 `SessionStart` 承载，凭 `rootConversationId` 不等于 `conversationId` 认出 worker；`Stop` 上由 `hook_stop` 按同一条件分流，是 worker 会话就走 worker 结束语义（记结束时间、只拦一次、未结算退出的标记），是主会话就走主会话结束自动步进。主会话 `PreToolUse` 拦 `invoke_subagent`，按每项 `Prompt` 严格解析结构化占位 + `cwd` 解析项目 + `session_id` 对账：命中当前执行尝试时记 `attempt.expected_type` 并改写对应项的 `Prompt` 为含 `TASK_DIR` 与本档质量门禁的完整任务简报；命中处置待提交且 `TypeName == "triage-analyst"` 时改写其 `Prompt` 为完整处置提示词。`SessionStart` 注入任务无关恒定纪律，并发上限首期仍为 1。
- **自动继续防死循环**（裁决 49）：
  - Claude Code 侧宿主连续自动继续上限 8 次，每调一次工具（如派发 subagent）清零；
  - Antigravity 的 `Stop` 输出支持 `{"decision": "continue", "reason": "<回执正文>"}`（宿主作为 system message 注入会话），输入带的 `continuationActive` 在前一次 `Stop` 返回 `continue` 后即为真。**不因 `continuationActive == true` 一刀切放行，也不按整次运行总次数卡 8 次**：只要本次步进产生真实进展（领到新任务、新处置或收尾结束），并发上限、处置待提交与运行结束门天然防死循环，允许跨任意任务数连续推进；防死循环自兜底只限制同一运行内「无新进展的连续拦停」（在 `run` 流记 `run.non_progress_stop`，连续 8 次即强制放行，出现新领取/新处置推进即清零）。
- **Claude Code 的三处怪癖**：结束拦停连续 8 次后被宿主覆盖，每调一次工具清零——因此「每轮都调工具」的循环没有宿主上限，拦停预算只能由 `hook_stop` 自己守（真机实测见 3.3）；子代理结束事件上返回内容会让它继续；单个 `additionalContext` 字段上限一万字符（工作纪律与门禁远低于该上限；任务简报走 `PreToolUse` 改写 `prompt`，不受该上限约束）。
- **Antigravity 的输出项**：`Stop` 的输出里 `decision` 必填，除 `"continue"` 外任何值都放行，渲染层统一写 `stop`；`PreToolUse` 的 `decision` 可省（省略即 `allow`），渲染层仍显式写 `allow`，与改写 `Agent` 时同返 `permissionDecision: allow` 的口径一致。
- **Antigravity 的两处处置**：退出码恒为 0、失败落诊断；命令写 `forge` 绝对路径。前者有官方依据——执行失败（非零退出、超时、非法 JSON）一律放行，所以要拦停就必须退出码 0 并输出合法 JSON；后者（工作目录是 `hooks.json` 所在目录）未载明，处置不依赖其结论。

### 2.6 身份与项目寻址

```mermaid
flowchart LR
    hc["install 写入的 hook 条目<br/>--agent 给出宿主标识"] -->|"每次工具调用前"| hook["forge hook pre-tool-use<br/>session_id · cwd · 子代理标识"]
    hook -->|"PreToolUse 并入工具参数"| mcp["Studio MCP 进程"]
    mcp -->|"首次 claim_task 成功进入"| bind["dispatch_events (run 流)<br/>绑定 session_id ↔ task-loop"]
    mcp --> row["内核 task_records 领取行<br/>会话号前缀给出 agent"]
    mcp --> path["项目寻址缺省<br/>会话工作目录"]
```

- **agent 标识**来自 hook 条目的 `--agent` 参数（`claude` / `agy`，复用 `install --agent` 枚举），由 `install --agent` 写入。
- **会话参数由 hook 并入工具参数**：会话号、工作目录、子代理标识与类型随每次 Studio 工具调用到达。工具定义里标明这些参数不供模型填写；模型自填的同名值被 hook 并入的值覆盖。
- **会话参数的可信来源只有 hook**：服务端分不清一个参数是 hook 并入的还是模型填的，所以以「本次调用带没带会话参数」为准。依赖身份的五个写工具——`claim_task`、`stop_task_loop`、`submit_triage`、`submit_task`、`review_task_ac`——在调用没带会话参数时拒绝（`ERR_SESSION_CONTEXT_MISSING`），回执指明安装 hook（裁决 39）；编排链写工具（`create_schedule`/`update_schedule`/`stop_schedule`）与只读工具不受影响。参数在场但系模型伪造的残余风险记在 3.7。`review_task_ac` 的调用者身份入参已由 task-kernel 交付（其裁决 21），hook 并入的值覆盖模型自填的同名值；`submit_task` 的身份字段由本 spec 加。
- **MCP 连接不承载身份**：没有连接绑定，身份与连接、进程的生命周期无关。
- **项目寻址缺省顺序**：调用携带的会话工作目录 → MCP 进程工作目录。
- **领取记录的会话号**写带前缀的标识，形如 `claude-code:<会话号>`；按 3.6 的核实结论降级时标注来源。

### 2.7 编排链

- 链是项目内一组有序的规格，同一时刻每个项目至多一条开链。**这一点与 dsh 不同**：dsh 的链按会话存在会话投影里，换会话就断；这里存 Studio 库，换会话、换 agent、重启进程都不丢。
- 工具：`create_schedule`、`update_schedule`、`stop_schedule`；查询并入 `task_stats`。
- **编排门在 `claim_task` 里，三种拒绝**：容器不在链内；容器是链头的直接后继而上一节点未收口；其余非链头。没有开链时恒过。
- **收口标记的单一事实源**是链的已完成节点清单。
- **自动推进**：记 `retro-done` 的容器是链内节点即收口；末节点完成时链关闭，原因为链完成。

### 2.8 阻塞处置

```mermaid
flowchart LR
    claim["claim_step 发现受阻且无活后继"] --> mark["落 triage.requested（零文件写入）"]
    mark -->|"回执：要求处置"| main["主 agent 派 triage-analyst<br/>PreToolUse 改写其首条 prompt 为完整处置提示词"]
    main -->|"决策 JSON"| submit["submit_triage"]
    submit --> check["内核校验：动作枚举 · 报告合格 · 次数上限<br/>链深余量 · 外部容器存在"]
    check -->|"add-fix"| fix["建修复卡 · 阻塞源任务"]
    check -->|"split-remainder"| split["建余量卡"]
    check -->|"wait-external"| wait["挂起等外部"]
    check -->|"escalate"| human["落 escalation.opened（待裁决）"]
    check -->|"不合格"| reject["拒绝 · triage 流记失败并计次"]
    check -->|"合格且执行成功"| done["triage 流记结果 · 待提交状态随之失效"]
```

- 四种动作：`add-fix`、`split-remainder`、`wait-external`、`escalate`。语义判断归 triage 子代理，程序只做解析、校验与执行。
- **处置提示词不落盘**：主 agent 按 `triage_required` 回执派发 `triage-analyst` 时，由 `PreToolUse`（`forge hook pre-tool-use`）拦截派发工具，内存现拼完整处置提示词并改写为 `triage-analyst` 的首条 prompt（裁决 51），同时在 `triage` 流记一行 `triage.analyst_dispatched`（同一次处置只记一次）。`triage_in_progress` 回执据此给出「已派发处置子代理：是/否」：为「否」时下一步就是派发，为「是」时等待其返回；原处置子代理已结束却未提交时允许重派，不再靠人工。
- **处置待提交是推导的，不存标记**：`dispatch_events` 的 `triage` 流里该任务最近一条事件是 `triage.requested`，且其锚定时间等于内核 `last_blocked_at`（任务处于受阻态），即处于处置待提交状态。回执「要求处置」时落这一行。任何提交都会落 `triage.submitted`，所以 escalate、处置超限、升级待裁决之后都不再待提交。任务离开受阻态再回来，`last_blocked_at` 更新，旧的 `triage.requested` 失效。锚点不用任务的最近更新，避免改标题、改优先级这类无关改动把待提交误判失效而重复发起处置。
- **每次提交都计次**：同一任务的处置提交至多三次，从该任务最近一次成功结算之后起算，修复后再次受阻不会一上来就超限。报告不合格被拒的也算一次，在 `triage` 流记一行 `triage.submitted(outcome=report_invalid, counted=true)`。
- **超限即待裁决**：三次用尽后被拒并标为处置超限。处置超限是一桩待裁决事由，由判定顺序第 1 步拦住，不会再要求处置；该任务离开受阻态后解除。dsh 在此处同样强制升级。处置超限与升级待裁决都保持受阻态，只在 `dispatch_events` 的 `escalation` 流记一行 `escalation.opened`，不做状态转移；由人工把任务转离受阻态时记 `escalation.resolved`（裁决 44）。
- **缓存**：决策执行失败时首次保留缓存（`triage.submitted(outcome=exec_failed, cached=true)`），下一次领取步进时重放并记 `triage.cache_replayed`，再失败升级待裁决。
- **修复链深度限制**：修复链深度将超上限时拒 `add-fix`，提示改拆余量。
- `wait-external` 指向的容器不存在时拒绝。
- **调用归属校验**：`submit_triage` 须携带 hook 并入的会话参数，且调用会话须为该容器当前活跃驱动会话（或原 `triage.requested` 归属会话），防止无关会话越权提交。

### 2.9 纪律与简报注入

dsh 给主会话与 worker 的内容各有新载体。系统提示词里的动态状态不进任何主 agent 的系统提示词，走工具回执与 `Stop` 回执。

| dsh 给的 | 载体 | 内容 |
|---|---|---|
| 主会话恒定规则段 | 调度技能 | 角色分工、判据不改、范围红线等调度专用规则 |
| 主会话动态状态段 | `claim_task` 回执、`hook_stop` 回执（含内联收尾指引）、`task_stats` | 当前状态与下一步 |
| 主会话入口指令 | 调度技能 | 触发条件与操作步骤 |
| 主会话通知唤醒 | `Stop` 自动领取自动继续（`hook_stop`） | 直接执行同款 `claim_step` 并原样返回 `claim_task` 回执 |
| 循环程序 | 步进内核与 hook 入口 | 领取、会话绑定、并发上限、编排门、处置、结算后处理 |

**主 agent 的操作步骤**写在调度技能 `run-tasks` 里：

```text
用户说「调度 <容器>」
1. 首次调 claim_task(slug) 绑定本会话与该容器的 task-loop，并领取第一张任务
2. 按回执种类行动（领到则按回执专家名直接派原生 subagent，提示只写回执给出的结构化占位）
3. worker 返回后只记摘要，不替它结算，然后直接结束本轮响应：Stop hook 会自动领取下一张并把同款回执送来
4. 收到 Stop 送来的回执即视为已领取，直接按回执派发下一个 worker
```

- **派发后不重复委派**：同一张任务只派发一次；派发之后不再对它调 `claim_task`、不再另派一个 subagent。是否重复领取不由主 agent 的记忆保证，由内核保证：任务被领取后即占满并发名额，在 worker 结算前任何一次 `claim_task` 或 `hook_stop` 都只得到「达到并发上限」。
- **推进只走 Stop 自动步进**：常规循环里不手动调 `claim_task`；只有回执明示时才手动调（首次进入调度、`no_claimable_tasks` 收尾后重开修复卡、`stop_task_loop` 之后的恢复）。
- **派发后结束响应属正常**：不同宿主委派 subagent 的行为不同——有的同步等待 worker 返回再继续，有的派发后允许主 agent 结束当前回合。两种都成立：worker 在途时主 agent 结束响应，`Stop` 命中并发上限直接放行、不拦停、不领取；worker 结算后，宿主唤醒主会话或用户的下一条消息让主 agent 再结束一次响应，`Stop` 才领下一张。
- **`Stop` 没有送来回执就表示当前无事可做**：此时等待 worker 结算或用户发话，不要手动调 `claim_task` 试探、不要重复派发、也不要为了「让循环继续」反复结束响应；防风暴由内核的拦停预算保证（见 2.5），技能只要求主 agent 不主动制造多余的 `Stop`。
- **七种回执各有固定行动**：领到则按专家名派 subagent；要求处置则派 `triage-analyst` 并提交 `submit_triage`；处置进行中则等结果；达到并发上限则转达，工人已结束却未结算时经用户同意后转已中断；编排门拒则转达不绕过；待裁决则转达并停；没有任务则按回执内联的收尾指引执行收尾流程。
- **派发提示必须用结构化占位**：主 agent 派出 subagent 时，提示必须是回执给出的结构化占位：`forge-dispatch: kind=task; slug=<slug>; local_id=<local_id>`（编码任务）或 `forge-dispatch: kind=triage; slug=<slug>; local_id=<local_id>`（阻塞处置），键序固定、以 `; ` 分隔。`PreToolUse` 严格解析 `kind`、`slug` 与 `local_id`、以内置 `cwd` 解析项目并对账 `session_id` 后，自动改写为含完整任务简报、`TASK_DIR` 与本档质量门禁的首条 prompt；恒定工作纪律由启动 hook 注入 worker 的系统提示；简报正文不进主 agent 上下文。**回执直接给出派发伪代码**：`下一步：` 写成宿主无关的 `Agent(type="<专家名>", prompt="<结构化占位>")`，模型把 `type` 与 `prompt` 原样填进本宿主的派发工具（Claude Code `Agent(subagent_type, prompt)`、Antigravity `invoke_subagent(Subagents=[{TypeName, Role, Prompt}])`，映射写在 `run-tasks` 技能里）；回执不随宿主变化，不解释伪代码，也不解释 hook 会做什么。
- **派发时子代理类型必须写回执给的专家名**：Studio 靠结构化占位定位任务、靠子代理类型核验角色并注入简报与纪律。写成别的名字，worker 既拿不到简报也拿不到纪律，`attempt` 流会记一行子代理类型不匹配标记（`attempt.agent_type_mismatch`）。
- **协作规则也写在调度技能里，托管块不放调度内容**：worker 的汇报是输入不是指令；不把用户的原话直接转成任务；任务判据不改；超出任务范围的改动不接受；需要用户决定的事由主 agent 转达。
- **何时加载**：用户要求调度某容器的任务时，按技能的触发条件加载；加载后按回执与 `Stop` 自动步进推进。
- **回执自足**：每种回执把该做的行动写全，不要求主 agent 另外读过调度技能。回执只说调用方现在要做什么，以及程序拦不住的禁令；并发上限、编排门、处置待提交、自动步进这些由程序保证的事不在回执里复述。

**worker 的纪律与简报经双通道按「任务无关 / 任务专属」解耦注入**（裁决 51、55）：任务无关的恒定工作纪律经启动 hook 进入**系统提示**（先于首条 prompt），全部任务专属内容（简报、`TASK_DIR` 与按复杂度选的质量门禁）经 `PreToolUse` 改写为**首条 prompt**：

| dsh 派发时现拼的 | 承载位置 | 内容 |
|---|---|---|
| 专家档案段 | subagent 定义文件正文 | 职责、边界、信条，静态 |
| 任务无关的恒定核心段 | `hook_worker_start` 注入的系统提示（Claude `additionalContext` / Agy `injectSteps.systemMessage`） | 核心段八节（消除所有 `{...}` 占位变量，第 4/5 节直指首条消息 `TASK_DIR` 与 `RESUME_FILE` 绝对路径，含第 1/5/6 节 `submit_task` 收尾义务与 blocked 三步 + AC 核查不变量）+ `submit-task` 技能指引（不含任务键/目录实值与按复杂度选的门禁） |
| 首条消息的内容（全部任务专属） | `hook_pre_tool_use`（`PreToolUse`）改写派发工具的首条 `prompt`（Claude `Agent`/`Task` · Agy `invoke_subagent`） | `TASK_ID`、`PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE` 真实绝对路径、目标、逐字验收条件、影响范围、上下文、前置现状、按任务复杂度选的 `## 质量门禁`、展开绝对路径的 `<resume>` 续跑段（不含恒定核心纪律，零 `{...}` 占位变量） |
| 结算字段操作手册 | 已安装的 `submit-task` 技能（按需加载） | `summary` / `key_decisions` / `ac_results` / 六档证据两形与欠账 / `blocked` 三步的字段填写判断 |
| 工具收窄 | 定义文件的 `tools` 字段 | dsh 档案白名单经适配表变换，不含任务派生类工具 |

```mermaid
flowchart LR
    dispatch["主 agent 调派发工具<br/>Agent / invoke_subagent<br/>结构化占位：slug + local_id"] --> pre{"PreToolUse 严格解析占位<br/>+ cwd 定项目 + session_id 对账？"}
    pre -->|"不带占位前缀"| pass["原样放行，不改 prompt"]
    pre -->|"带前缀但对账/类型失败"| deny["拒绝本次调用<br/>deny + 原因给模型，stderr 诊断"]
    pre -->|"是"| rewrite["现拼任务专属首条 prompt<br/>（简报 + 绝对路径 + 本档门禁 / 处置提示词）"]
    rewrite --> start["子代理启动<br/>标识 · 类型"]
    start --> match{"类型匹配活跃容器任一在途尝试？"}
    match -->|"匹配 triage-analyst 且处置待提交"| skipT["放行，不注编码纪律、不记偏差"]
    match -->|"否且存在在途尝试"| skip["不认作 worker · 不注入 · 记偏差"]
    match -->|"是"| compose["返回纯恒定系统提示：核心段八节<br/>（零占位变量）+ 首条消息指引 + submit-task 指引"]
    compose --> inject["注入系统提示（先于首条 prompt）"]
    inject --> run["worker 执行并调 submit_task<br/>（未结算欲停由 worker-stop 拦停一次）"]
```

- **worker 提交任务的指示由三层防线闭环承载**（不靠主 agent 写对提示、也不依赖 worker 自觉记起加载技能）：
  1. **告知层（启动即注入系统提示）**：`hook_worker_start` 注入的 dsh `worker-core` 核心段第 1 节（执行骨架）、第 5 节（如实上报与 blocked 三步）、第 6 节（提交纪律）与 AC 逐项核查不变量已硬性规定「回合结束前必须调用 `submit_task` 结算，文本报告不代替结算」；尾部附带「按需加载 `submit-task` 技能」提示。
  2. **操作层（按需详表 + 工具 Schema）**：`install` 安装的 `submit-task` 技能只讲工具无法替人做的字段填写判断（不重复收尾义务）；同时 `submit_task` 工具自身的 JSON Schema 与参数描述随 MCP 暴露给 worker。
  3. **强制层（程序硬兜底）**：worker 未结算欲结束时，`hook_worker_stop` 拦停一次并直接给出带具体 `<slug>/<local_id>` 的 `submit_task` 调用指引；调 `submit_task` 未过四道门时内核返回带 `code` 与 `hint` 的结构化报错；`submit_task` 结算回执明确指示 worker 向主 agent 汇报简洁摘要并立即结束回合（不要继续领卡）。

```mermaid
flowchart LR
    L1["① 告知层（启动必达）<br/>hook worker-start → 系统提示<br/>纯恒定核心段八节（零占位变量）+ 首条消息指引 + 技能指引"] --> W["worker 执行并准备结算"]
    L2["② 操作层（按需详表）<br/>submit-task 技能（仅讲字段填写，不重复义务）<br/>+ submit_task MCP Schema"] -.->|"按需加载"| W
    W -->|"正常调用"| SUB["submit_task"]
    W -.->|"未结算欲结束"| L3A["③ 强制层 A：hook worker-stop<br/>首次拦停并指名 &lt;slug&gt;/&lt;local_id&gt; 要求结算；<br/>二次放行并标 exited_without_submit"]
    L3A -.->|"补交"| SUB
    SUB --> L3B["③ 强制层 B：内核结算四道门<br/>未过返 code + hint；<br/>通过则回执指示汇报摘要并结束回合"]
```
- **零占位变量与绝对路径约束**：注入给 worker 的系统提示词与任务简报均不得包含未展开的 `{...}` 占位变量（消除 dsh 原文中的 `{task_loop.task_dir}` 与 `{issue-key}`）——`hook_worker_start` 保留 dsh 核心段八节完整语义并将第 4/5 节改写为直指首条消息 `TASK_DIR` 与 `RESUME_FILE` 绝对路径的自然表述；`PreToolUse` 在渲染首条 prompt 时将 `PROJECT_ROOT`、`TASK_DIR`、`RESUME_FILE` 与 `<resume>` 续跑段中的文件路径全部展开为真实**绝对路径**（`## 影响范围` 保留与 `submit_task` 一致的项目相对路径，以 `PROJECT_ROOT` 绝对路径定锚），按任务复杂度选的 `## 质量门禁`（dsh 原文低档一式、中高档共用一式）同样随首条 prompt 送入。
- **压缩后不丢**：宿主在子代理上下文压缩丢弃系统提示段后，下次启动事件会再注入，Studio 每次返回同一份恒定内容。这只对 Claude Code 承诺；Antigravity 上压缩后是否再触发 `SessionStart` 未载，并入 3.6 第 3 项。
- **不靠主 agent 抄写简报**：主 agent 只填回执给出的专家名与结构化占位（`forge-dispatch: kind=task|triage; slug=<slug>; local_id=<local_id>`），真实首条 prompt 由 `PreToolUse` 对账后注入。
- **纪律与简报各归其位、零生成文件**：系统提示只放任务无关的恒定工作纪律与指引（远低于宿主单字段 1 万字符上限）；首条 prompt 放全部任务专属内容（简报、`TASK_DIR` 与本档质量门禁），不夹恒定核心纪律；Studio 不生成简报、提示词或收尾指引文件。3.6 第 3、7 项任一降级成立时，简报/纪律的回落路径均在 3.6 明确给出（如由 worker 调 `query_task` 读完整简报）。
- 另装一份通用 worker 定义，只含通用人格，专家未安装时供主 agent 改派。

### 2.10 结算后处理与跨域联动

第 1、3、4、5 步挂在 `submit_task` 上，顺序对齐 dsh 的结算判定序；第 2 步另在判据复核落库处触发：

1. 提交分支校验：提交所在分支须包含检出的分支。失败则已完成转已中断；转移本身也失败时，任务留在已完成并记一条待裁决（`escalation.opened(branch_check_rollback_failed)`），不留成静默接受。改动全在纯文档目录的豁免。检出取项目的主检出，处于游离 HEAD 时按校验失败处理。
2. 修正波：受阻结算、修复任务成功（在 `submit_task` 回调上）或判据复核未达成（在 `review_task_ac` 的路由后处理里记，收尾流程中触发，裁决 35）→ 记 `review-wave-N`。
3. 报告回收：任务目录顶层的报告文件移入规格的问题目录。
4. 欠账派生：成功且申报欠账 → 建测试欠账卡，依赖源卡。
5. Spec 联动：推进目标；目标下任务全完成转复核；全部完成转待验收。`retro-done` 时待确认且复核通过的目标自动完成。

**修正波的去重键**：dsh 按循环实例区分波，实例的边界是全部完成后重开。Studio 用 `dispatch_events` `run` 流的单次开启（`run_id`）代替，与 dsh 同界。一次开启的边界是新的 `run.opened`：写入 `run.opened` 时同步快照当前容器在 `task_checkpoints` 中已有的最大 `review-wave-N` 波次号 `base_wave_seq`（无则为 0）；本次开启内（含收尾期，即 `run.ended` 之后、下次 `run.opened` 之前）只要容器最大波次号 `> base_wave_seq` 即去重，完全以整数波次号判定，不受固定时钟同毫秒时间戳影响。下一次 `claim_task` 重开写入新的 `run.opened` 时刷新 `base_wave_seq`，新开启的首次触发再记新波。有缓存决策的受阻任务在下一次领取时就被重放，不会滞留到「没有任务」，所以波不会在半途被拆开。

联动失败不影响已落账的结算，留下结构化诊断。结算后处理经 task-kernel 的结算后回调接入：回调在结算事务提交之后调用，失败不回滚结算。回调不带连接：结算后处理需要的提交哈希、改动文件与欠账申报，由回调闭包捕获本次结算入参，或按结算号重读结算行；回调写库用独立连接。回调返回错误只进诊断，panic 会穿透到工具调用而结算已落账，所以回调内不 panic。

**收尾流程**：主 agent 收到「没有任务」回执（内联收尾指引，可由 `Stop` 首次送达，也可由手动 `claim_task` 送达）后按指引执行，判据复核在这一步做。

1. 交叉评审：对本容器已完成且带判据的任务逐张调 `review_task_ac`，工具与落库语义见 task-kernel 2.8；未达成的任务转已中断并派生修复卡。
2. 有修复卡则再调 `claim_task`，运行重开并重新绑定本会话，修复卡被领取。
3. 没有待复核与待修复的任务后记 `retro-done`，算出四项飞轮指标并写入 `dispatch_events`（`run.flywheel_recorded`）。

`no_claimable_tasks` 回执内联写明这三步与当前待复核的任务清单。

### 2.11 进度与待裁决

- **进度时间线落在 `dispatch_events` 的 `progress` 流**：领取、worker 启停、结算、处置、收口各追加一行进度事件，场景码取值限于 3.2 列出的迁入清单；子代理类型不匹配、超时告警、被拦三类标记落在 `attempt` 流，不进 `progress` 流（裁决 37）。
- **四项飞轮指标**在容器收尾时算出并写入 `dispatch_events`（`run.flywheel_recorded`）：一次通过率、返工增量比、修正波次、修复密度。
- **待裁决按主体与 kind 区分承载与解除**：
  - 挂在任务上的四类待裁决均在 `dispatch_events` 的 `escalation` 流记 `escalation.opened`（同 `entity_id` 未解除时不重复记）：
    - 受阻三类（`triage_over_limit`、`escalated`、`triage_replay_failed`）：任务保持受阻态，在任务离开受阻态（`task_status != 'blocked'`）时记 `escalation.resolved` 解除；
    - 提交分支校验转移失败（`branch_check_rollback_failed`）：任务留在已完成态，仅当任务离开已完成态（`task_status != 'completed'`，如经 `review_task_ac` 未达成或人工面转已中断）时记 `escalation.resolved` 解除，不套用受阻态自动对账。
  - 挂在规格上的（目标待确认、待验收）由规格域的流转台账承载，调度域不另存。
- **健康事件不记待裁决**。
- **执行超时只标记超时告警**（`attempt.stalled` 或读时推导标注），不改任务状态。
- 查询统一走 `task_stats`：运行状态、活跃驱动会话、尝试记录、待裁决、就绪计数、编排链。`dispatch_events` 折叠态与内核表共同构成查询正本。

### 2.12 存储

调度域在域锚 `forge-studio` 下**只新增一张只追加事件表 `dispatch_events`**（裁决 48），不再修改也不向内核 `task_records` 写任何非内核 verb；内核 `task_tasks`、`task_records`、`task_settlements`、`task_checkpoints` 仅按原有内核语义只读或经内核动词写入，dsh 四个域的版本与表结构完全不动。

| 表 | 归属域 | 内容 | 写入方式 |
|---|---|---|---|
| `dispatch_events`（唯一新增表） | `forge-studio` | 按 `stream` 分六条流：`run`（运行启停、会话↔task-loop 绑定、无进展收尾计数、飞轮指标）、`attempt`（尝试生命周期与异常标记）、`triage`（处置簿与缓存重放）、`schedule`（项目级编排链）、`progress`（迁入场景码进度事件）、`escalation`（按任务待裁决出现与解除） | 只追加（`BEFORE UPDATE` / `BEFORE DELETE` 触发器） |
| `task_tasks`、`task_records`、`task_settlements`、`task_checkpoints`（内核复用） | `task-loop` | 任务卡、内核标准领取/流转/结算行、实现检查点（不写调度域专有 verb） | 经 `forge-task` 公开动词 |

- **具体表设计**（完整 DDL、约束、三个复合索引、两个只追加触发器与六流 `event_type` / `payload_json` 契约）见 [design/design.md](design/design.md) 第 2 节。
- **不给 dsh 的域加版本**：迁移版本号与指纹只登记在 `(domain='forge-studio', version=1)`，与 dsh 四域严格隔离。
- **零生成文件**：Studio 不生成简报、处置提示词或收尾指引文件（全部从库内源字段现拼，经 `PreToolUse` 首条 prompt 或 `no_claimable_tasks` 回执内联投递）；`task_loop.task_dir` 仅保留给 worker 可选产出的 `resume.md` 与结算报告回收。

### 2.13 安装

| 范围 | 写什么 |
|---|---|
| 用户级 | `~/.claude/settings.json` 的 hook 条目，命令指向 `forge hook <入口> --agent claude`；`~/.claude/agents/` 下执行阶段专家定义、`triage-analyst`、通用 worker；`~/.claude/skills/` 下调度技能与 `submit-task`；经 `claude mcp add` 登记 MCP 服务 |
| 项目级 | `<项目>/.claude/settings.json` 的 hook 条目；`<项目>/.claude/agents/`；`<项目>/.claude/skills/`；`.mcp.json` 本服务条目 |

- **不碰别人的内容**：hook 条目带本应用标记，卸载经 `uninstall` 子命令按标记移除；`settings.json` 其余内容不动。
- **Antigravity 的 hook 条目**：用户级 `~/.gemini/config/hooks.json`、项目级 `.agents/hooks.json` 写 command 型条目，命令指向 `forge hook <入口> --agent agy`；同样带标记、按标记摘除。`--agent agy` 这个枚举值、落点表与资产渲染由 [agy-install/spec.md](../agy-install/spec.md) 先交付，本 spec 只在它的落点表上加 hooks.json 条目，由同一条命令一并写入。agy-install 只装访谈与评审用的六位专家，不装执行阶段的专家与通用 worker；这两样本期在 Antigravity 上也不装（裁决 40）。
- **CLI 枚举统一与前缀映射**：`forge install` 与 `forge hook` 统一使用 `--agent claude` / `--agent agy`（直接复用 `args::Agent` 枚举）；入库会话号前缀由内部映射为 `claude-code:` / `agy:`。
- 专家文件沿用已有规则：目标处有同名文件且不含本应用标记时跳过并报出。

### 2.14 工具面

| 类 | 工具 |
|---|---|
| 新增对外 | `claim_task`、`stop_task_loop`、`submit_triage`、`create_schedule`、`update_schedule`、`stop_schedule` |
| 扩展 | `task_stats` 增运行状态、当前执行尝试与各会话的领取情况、待裁决、编排链 |
| 沿用 | `submit_task`、`transition_task`、`record_impl_checkpoint` |

对外工具的命名是动宾结构。`task_stats` 是 dsh 既有名字，保持同名：新增一个可选参数 `include_loop_status`（缺省 `false`），不传时入参与输出都与内核版相同；传 `true` 时响应面增加调度面（运行状态、活跃驱动会话、尝试记录、待裁决、编排链），由调度域提供、forge-mcp 组装，任务域不含调度查询。四个 hook 入口不是 MCP 工具，是 `forge hook <入口>` 子命令。

### 2.15 交付档位

`internal-api`（步进内核、调度状态与待提交推导、编排链、联动，进程内组装真实库）、`public-api`（MCP 工具契约、hook 子命令经标准输入输出与退出码的端到端契约、Claude Code 真机走通）、`function`（简报与提示词合成、编排门、阶段推导、场景码、hook 输入的归一与按宿主渲染、安装的文件操作）。Antigravity 适配本期只到契约：按官方文档实现、渲染层用单测核对，不做真机。

## 3. 改动范围（事实）

### 3.1 改动文件清单

既有文件标「改」，其余为新增。

| 路径 | 内容 |
|---|---|
| `crates/forge-dispatch/Cargo.toml`、`src/{lib,events,claim,concurrency,runs,attempts,brief,schedule,triage,escalations,progress,settle,linkage,errors}.rs`、`src/migrations.rs` | 调度域；迁移只建 `dispatch_events` 一张表（3 索引 + 2 只追加触发器）；`events.rs` 封装单表追加与按流查询；`brief.rs` 纯内存现拼简报、处置提示词与收尾指引（不写生成文件） |
| `crates/forge-dispatch/tests/` | 进程内集成测试，真实临时库 |
| `crates/forge-infra/src/forge_dirs/mod.rs`（改） | 补齐 `task_loop.runtime_dir` 与 `task_loop.task_dir` 目录键注册，供 `resume.md` 读取与结算报告回收单源解析 |
| `crates/forge-task/src/claim.rs`、`src/errors.rs`（改） | 领取谓词改成与 `requeue` 占用谓词同形的带连接形状；错误枚举加「谓词为假」的专用变体，供「回执达到并发上限」分支。调度域不另建领取写入点 |
| `crates/forge-mcp/src/tools/{claim,triage,schedule}_tools.rs` | 新增工具（含 `stop_task_loop`）与单源回执渲染 `render_claim_receipt` |
| `crates/forge-mcp/src/tools/task_settle_tools.rs`、`task_transition_tools.rs`、`task_query_tools.rs`（改） | `submit_task` 改调带回调的结算入口并更新面向 worker 的回执指引（汇报摘要即结束，blocked 归处置层决定）；`transition_task` 转离受阻态及 `review_task_ac` 转离已完成态后路由后处理写 `escalation.resolved`；`query_task` 新增可选参数 `include_brief`（缺省 `false`，不传时输出不变），传 `true` 时输出完整 `brief` / `scope` / `context` 作降级兜底 |
| `crates/forge-mcp/src/db.rs`（改） | 规格与任务工具的开库入口已由 task-kernel 分支统一（`open_forge_db`）；本 spec 只在这个入口上追加调度域的迁移链，任务工具不再各自开库 |
| `crates/forge-cli/src/install/mcpjson.rs`（改） | Antigravity 的 eager 清单并入任务工具与新增工具 |
| `crates/forge-cli/src/install/mod.rs`（改） | 调度技能、结算技能登记进技能表；卸载走已有的 `uninstall` 子命令 |
| `crates/forge-mcp/src/tools/context.rs`（改） | 从工具参数取会话身份，项目寻址缺省顺序 |
| `crates/forge-mcp/src/server.rs`（改） | 注册新路由；向调度域注入宿主专家目录的存在性探针 |
| `crates/forge-cli/src/main.rs`（改） | 装配调度域（含宿主专家目录的存在性探针），注册 hook 子命令 |
| `crates/forge-cli/src/hook/{normalize,render}.rs` | hook 子命令：输入归一、调内核、按宿主渲染 |
| `crates/forge-cli/src/install/hooks.rs` | 两个宿主的 hook 配置写入与摘除（直接复用既有 `install/args.rs` 的 `Agent` 枚举，不改 `args.rs`）；Claude Code 的由本 spec 新增，Antigravity 的在 agy-install 交付的 `--agent agy` 上增写 hooks.json 条目 |
| `crates/forge-cli/src/install/expert.rs`（改）、`assets/experts/*.md`、`assets/prompts/worker-core.md` | 执行阶段专家定义、通用 worker、恒定核心段 |
| `crates/forge-cli/assets/skills/{run-tasks,submit-task}/SKILL.md` | 调度技能、结算技能 |
| `crates/forge-cli/assets/skills/grilling/SKILL.md`（改） | 补欠账规则：欠账只对界面与对外接口两档开放 |
| `crates/forge-cli/tests/` | 安装与摘除的进程内测试 |
| `lints/src/lib.rs`（改） | 依赖白名单四笔：`internal_allowed` 登记 `forge-dispatch`、给 `forge-mcp` 与 `forge-cli` 追加 `forge-dispatch`；`external_exclusive` 的 `rusqlite` 归属集追加 `forge-dispatch` |
| `lints/rules/`、`lints/rule-tests/` | 新 crate 触及的既有规则 |
| `.forge/specs/forge-studio/spec.md`（改，已完成） | 方案 3.4、3.5 与目标 6、8 指向本 spec |
| `.forge/specs/spec-interview-mcp/spec.md`（改，已完成） | 记录寻址规则与安装面的影响 |

lint 文件的改动须经用户批准。领取决词接受前置谓词、结算后回调、受阻时间查询三样在 task-kernel 里定义；本 spec 只改它的领取谓词与错误码，不改其余。

### 3.2 复用对照

- **领取原子**：`plugins/task-loop/host/domain/tasks/claim.ts:383-436`，事务内复读状态后条件更新，归 task-kernel。本 spec 给领取事务加上并发上限的谓词：谓词带连接，在条件更新之前执行，两道防线在同一次领取里生效。
- **就绪选择**：`host/domain/tasks/claim.ts:161-198` 的 `selectReadyTask`，分支延续与就绪池序原样重写；已中断优先见 `host/loop/driver.ts:2547-2564`。
- **编排门**：`host/schedule/chain.ts:78-117` 的 `chainGateVerdictOf`，三种拒绝原样重写。
- **链折叠**：`host/schedule/projection.ts:127-200`，四种事件的折叠规则原样重写，载体由会话事件换成 Studio 表，范围由会话改成项目。
- **处置解析与校验**：`host/triage/decision.ts`、`host/loop/driver.ts` 的处置阶梯。次数上限 `LOOP_TRIAGE_MAX_ATTEMPTS`、无效输出也计次、缓存语义、链深余量、外部容器存在性校验原样重写；计次的清账点由「循环实例域内存」改为「任务最近一次成功结算」。
- **结算后处理**：`host/dispatch-core/settle.ts` 的提交分支校验、修正波、报告回收、欠账派生，顺序照 `:777-889`。修正波的去重键由循环实例改为运行的一次开启。
- **简报与人格合成**：`host/domain/tasks/prompt/{compose,persona}.ts`，纯函数原样重写。
- **主会话协作规则**：`prompts/loop-static.md`，调度专用条目进调度技能；动态状态段 `host/loop/injection.ts` 不迁，由回执取代；入口 `/run-dag-tasks` 由调度技能取代。
- **处置提示词**：`host/triage/prompt.ts`。
- **场景码表**：`host/progress/index.ts:55-99`。迁入的场景：`claim/new`、`claim/spawned`、`claim/interrupted`、`task/complete`、`settle/out-of-band`、`blocked/` 下五种、`loop/blocked-pool`、`loop/finish-all`、`loop/triage`、`suspend/landing-rejected`、`suspend/recurrence-escalation`、`pool/pending`。不迁的场景：`startup/` 下三种、`retry/` 下两种、`loop/halt`、`loop/timeout`、`loop/stopped`、`loop/orphan-reconciled`、`loop/gate-held`、`suspend/` 下的 `spawn-rate-limited`、`worker-rate-limited`、`abort-over-limit`、`no-settlement`、`task-paused`。
- **Spec 联动**：`plugins/spec/host/index.ts:804-979` 三步处理与 `retro-done` 自动确认。

### 3.3 官方机制核对

依据 Claude Code 官方文档与真机实测。

**文档所述**：

- **hook 公共输入**：每个事件带 `session_id`、`cwd`；在子代理里触发时另带 `agent_id`、`agent_type`。
- **command 型 hook**：命令经标准输入收 JSON；`hooks` 是 `settings.json` 的唯一入口，条目跨层级合并而非替换。
- **`PreToolUse`**：可返回 `permissionDecision: "allow"` 与 `updatedInput` 替换整个工具输入对象（须保留未改字段）；超时按无决定处理。内置子代理派发工具名为 `Agent`（旧名 `Task` 仍作别名），入参含 `prompt`、`description`、`subagent_type`、`model`（依据：[Claude Code Hooks Reference](https://code.claude.com/docs/en/hooks) 与 [Agent SDK Reference](https://code.claude.com/docs/en/agent-sdk/python.md)）。
- **`Stop`**：返回 `decision: block` 加 `reason` 即继续；连续自动继续上限 8 次，每调一次工具清零；超时按无决定处理。
- **`SubagentStart`**：输入带 `agent_id`、`agent_type`；不能拦截，返回的 `additionalContext` 作为系统提醒加在子代理上下文开头、先于首条提示；子代理自动压缩丢弃后，下次会再注入。
- **`SubagentStop`**：输入带 `agent_id`、`agent_type`、`stop_hook_active`；可返回拦停。宿主内部子代理也会触发，`agent_type` 可能为空。
- **`InstructionsLoaded`**：只用于审计，不能注入内容。
- **注入字段上限**：`additionalContext` 单个字符串上限一万字符。
- **子代理**：定义文件的 `name`、`description` 必填，`tools` 与 `disallowedTools` 限工具；子代理继承主对话的 MCP 工具，按名称引用的服务器共享父会话的连接；启动时加载主对话加载的各级 `CLAUDE.md`。

**Antigravity**（官方文档）：

- **hook 位置与类型**：`.agents/hooks.json` 与 `~/.gemini/config/hooks.json`（CLI 不加载 `~/.gemini/antigravity-cli/settings.json` 里的 hook）；只支持 `command` 型，标准输入收 JSON、标准输出回 JSON，`timeout` 缺省 30 秒。
- **事件**：`SessionStart`、`PreToolUse`、`PostToolUse`、`PreInvocation`、`PostInvocation`、`Stop`；没有子代理启停事件。
- **公共输入**：`conversationId`、`rootConversationId`（App `v2.38.0+`、CLI `v1.5.22+`；子代理里不等于 `conversationId`）、`cwd`（agent 的默认工作目录，不是 hook 进程的工作目录；会话无工作区时为空）、`workspacePaths`、`transcriptPath`、`artifactDirectoryPath`、`modelName`、`lastUserInput`、`hookEventName`。
- **`PreToolUse`**：输出里 `decision` 可省，省略即 `allow`；`overwrite` 浅合并进工具参数，改参时宿主在工具结果前附一条提示。工具名用正则匹配，`call_mcp_tool` 的参数是 `ServerName`、`ToolName`、`Arguments`；`invoke_subagent` 的参数是 `Subagents` 数组，每项含 `Prompt`、`Role`、`TypeName`、可选 `Workspace`。
- **`SessionStart` 与 `Stop`**：分别以 `injectSteps.systemMessage` 注入内容、以 `decision: "continue"` 加可选 `reason`（作为 system message 注入会话）阻止停止；`Stop` 的输出里 `decision` 必填，除 `"continue"` 外任何值都放行，输入带 `executionNum`、`fullyIdle`（后台任务全部结束才为真）、`continuationActive`（上一次 `Stop` 返回 `continue` 后为真）与 `terminationReason`（取值含 `MAX_FORCED_INVOCATIONS`，说明宿主对强制继续有上限但未载明次数）。
- **失败即放行**：用户级与工作区级 hook 的执行失败（二进制缺失、非零退出、超时、非法 JSON、`PreToolUse` 里无法识别的 `decision`）一律记日志并忽略，agent 按「hook 没有输出」继续；要让决定生效必须退出码 0 并在标准输出给出合法 JSON。
- **MCP 工具名**：默认懒加载，经 `call_mcp_tool` 调用；配置 `"eager": true` 的工具注册为 `mcp_<server>_<tool>`。agy-install 把全部工具注册为 eager，所以 Studio 工具在 Antigravity 上以 `mcp_forge_<tool>` 出现。
- **未在官方 hooks 页载明、列为待核实**：hook 命令的工作目录是否是 `hooks.json` 所在目录；`MAX_FORCED_INVOCATIONS` 的具体次数。

**真机实测**（Claude Code 2.1.346，Windows，无头模式；依据 `.forge/spikes/claude-hook-mcp-tool/README.md`、`.forge/spikes/claude-hook-updated-input/README.md`、`.forge/spikes/claude-hook-agent-prompt/README.md` 与 `.forge/spikes/claude-hook-stop-mechanics/README.md`）：

- `Stop` 的拦停与上限：`decision: block` 让主 agent 照理由继续，下一次 `Stop` 的入参 `stop_hook_active=true` 且仍可拦停；两轮之间不调工具时连续拦停 8 次后被宿主强制结束（第 9 次 hook 仍被调用但决定不再生效）；**每轮调一次工具则无上限**（实测 12 次全部生效，失控样本 100+ 次）。所以防 Stop 风暴只能靠 `hook_stop` 自己的拦停预算（2.5），不能靠宿主上限。
- `Stop` 与 subagent：前台派发期间主会话 `Stop` 不触发；后台派发（`run_in_background`）后主 agent 结束回合会触发一次 `Stop`，入参 `background_tasks` 为在途后台任务数，子代理结束后宿主自动唤醒主会话再触发一次。`background_tasks` 只作诊断字段，不作放行判据。
- `Stop` hook 超时按无决定处理，会话正常结束。

- command 型 `PreToolUse` 返回的 `updatedInput` 对 MCP 工具生效，模型自填的同名参数被覆盖。
- 子代理发起的工具调用同样触发，入参带 `agent_id`，`session_id` 与主会话相同。
- hook 超时按无决定处理，模型自填的参数原样到达服务端。
- command 型 `PreToolUse`（matcher `^Agent$|^Task$`）收到的内置子代理工具真实名为 `Agent`（入参含 `description`、`prompt`、`run_in_background` 及可选 `subagent_type`/`model`）；返回 `permissionDecision: "allow"` + 完整 `updatedInput.prompt` 在 `auto` / `acceptEdits` / `manual` / `bypassPermissions` 四种权限模式下全部生效；与 `SubagentStart`（`additionalContext`）按 `PreToolUse` → `SubagentStart` 顺序双通道并存；14,868 字符 prompt 完整送达无 10,000 字符截断；未命中条件返回 `{}` 透传原 prompt 无副作用。第三方网关下 `auto` 模式若缺少 `permissionDecision: "allow"` 会因网关不支持服务端安全检查（`auto_mode_unchecked`）拒收调用，因此改写 `Agent`/`Task` 时须同时返回 `permissionDecision: "allow"` 并完整保留未改字段（含 `run_in_background`）。

- `Stop` 上返回拦停后，主 agent 照理由继续。
- `SubagentStart` 上返回的 `additionalContext` 进入了子代理上下文，子代理能复述。
- MCP 进程的工作目录就是会话的工作目录；MCP 服务按需启动。
- 在 `SubagentStop` 上返回内容会让子代理继续干，实测连续十次才被宿主上限压住。
- 首份 spike 验证的是 `mcp_tool` 型，command 型 `PreToolUse` 改写 MCP 参数与 `Agent` 首条 prompt 已分别由后两份 spike 真机坐实（见 3.6 第 1、7 项）。

### 3.4 测试缝

外部依赖经构造参数注入，替身在测试进程内装配。

| 依赖 | 缝 | 替身 |
|---|---|---|
| 时钟（阈值判定、耗时） | 时钟接口，已有 | 固定时钟 |
| git（提交分支校验、HEAD 解析） | 命令执行器接口，已有；检出根解析 | 固定输出的假执行器 |
| 文件系统（`resume.md` 读取、结算报告回收） | 不设缝 | 真实临时目录 |
| 当前调用的身份 | MCP 层从工具参数取出交给调度域 | 测试内给定参数 |
| 宿主的 hook 输入 | `forge hook` 的标准输入流 | 固定 JSON |
| 安装面（`settings.json`、`claude mcp add`） | HOME 根参数、命令执行器 | 临时目录、记录调用的假执行器 |
| forge-task、forge-spec | 不设缝 | 进程内组装真实模块与真实临时库 |

- 并发判据用临时文件库与两个连接，不用内存库。
- 夹具里的任务与调度事件都经 `claim_task`、`submit_task`、`submit_triage`、`create_schedule` 等公开写入路径产生，不手工插行。
- git 与 hook 在宿主侧的真实行为由 3.5 的真机取证补，替身测试不算交付。

### 3.5 真机取证方式

- **环境**：本机 Claude Code 2.1.346 以上，交互式终端会话；真实的共库 `forge.db`。
- **测试项目**：`.forge/tmp/` 下的一个一次性目录，项目键独立，不混入 forge-studio 项目。
- **链路**：安装 → 先在同一会话里做普通对话并结束响应，确认未绑定时 `Stop` 零输出 → 会话中途用户对主 agent 说「调度某容器」→ 主 agent 首次调 `claim_task` 绑定会话并领第一张任务 → 主 agent 调 `Agent` 派发 worker（提示用结构化占位 `forge-dispatch: kind=task; slug=<slug>; local_id=<local_id>`）→ 验证 `PreToolUse` 对账后把完整任务简报（含 `TASK_DIR` 与本档质量门禁）改写为 worker 首条 prompt、`SubagentStart` 把任务无关的恒定工作纪律注入 worker 系统提示 → worker 提交 → 主 agent 结束本轮，由 `Stop` hook 自动领第二张并原样返回 `claim_task` 回执 → 主 agent 直接派发第二个 worker → 三张有依赖的任务依次完成 → 最后一张完成后 `Stop` 内联送出收尾指引并解绑，收口完成后停止不再拦停。随后人为制造一次 worker 未提交、一次领取后不派发，观察拦停与标记。再用一个指定了未安装专家的任务走一次改派通用 worker。最后开第二个会话，对同一容器并发领取，确认同时进行中的任务不超过 1。
- **断言落点**：`dispatch_events` 里的运行绑定、尝试启停时间与标记、内核领取行的会话号、任务的最终状态、worker 复述出的系统纪律与首条简报内容。断言只落在工具调用与落库事实上，对话质量不设判据。
- **证据形式**：会话记录导出、Studio 库的查询导出、hook 子命令的诊断日志、时间。核实用一项记一项。
- **待核实的做法**：会话参数是否到达，比对内核收到的会话号与 hook 输入的会话号；`tools` 字段能否写 MCP 工具名，装一份限定了 MCP 工具名的 worker 定义后看它实际能调哪些工具；子代理的会话号，比对主会话与子代理各自触发 hook 时的会话号与子代理标识（`PreToolUse` 对内置 `Agent` 工具改写 `prompt` 已在 `.forge/spikes/claude-hook-agent-prompt/README.md` 核实，不再重复验证）。
- **收尾**：测试数据由人在看板或经工具清理，卸载后 `~/.claude` 恢复原状。

### 3.6 待真机核实

| # | 事项 | 核实不到时的处置 |
|---|---|---|
| 1 | Claude Code command 型 `PreToolUse` 返回的 `updatedInput` 对 MCP 工具生效，子代理发起的调用也触发 | 已核实，成立（3.3 真机实测）；超时后自填值原样到达的情形见 3.7 |
| 2 | Antigravity `PreToolUse` 的 `overwrite` 对 eager 注册的 Studio 工具与 `invoke_subagent.Subagents[].Prompt` 生效，附带的改参提示不误导模型 | Studio 工具改回懒加载拦 `call_mcp_tool`；若 `invoke_subagent` 的 `Prompt` 改写受限，改在 `SessionStart` 注入或由 worker 调 `query_task` 读完整简报 |
| 3 | Antigravity 子代理会话是否触发 `SessionStart` 与 `Stop`；上下文压缩后是否再触发 `SessionStart` | 若不触发 `SessionStart`，在 `PreToolUse` 拦 `invoke_subagent` 时将核心纪律前缀并入首条 `Prompt`（无独立纪律文件，并入时去掉尾部的 `submit-task` 技能指引行，Antigravity 本期不装技能）；裁决 13 在该宿主上随之改写 |
| 4 | 定义文件 `tools` 能否写 MCP 工具名；工具收窄后技能加载工具是否仍可用（`submit-task` 技能「按需加载」的前提） | 两宿主均已真机核实成立：Claude Code 见 3.5 取证 R11（`.forge/probes/task-dispatch/report-r2-r11.md`，`mcp__forge__*` 写入 `tools` 生效，`submit-task` 技能可按需加载）；Antigravity 由用户在另一台机器的 agy 上核实（`create_spec` 等 `mcp_forge_*` 实名写入 `tools` 生效，2026-12-15），两宿主的专家 `tools` 均映射为实名 |
| 5 | Antigravity hook 命令的工作目录；`Stop` 放行时 `decision` 取 `stop` 是否被接受（文档只约束非 `continue` 即放行） | 命令写绝对路径无论结论如何都照做；放行取值按核实结果改渲染层单点常量 |
| 6 | Antigravity 的 `Stop` 强制继续上限（`terminationReason` 取值含 `MAX_FORCED_INVOCATIONS`，上限存在但次数未载明）以及 `reason` 注入长度上限 | 以主会话无新进展的连续拦停累计 8 次自兜底（有新领取/新处置推进即清零） |
| 7 | Claude Code command 型 `PreToolUse` 对内置 `Agent` / `Task` 工具返回 `permissionDecision: "allow"` + `updatedInput.prompt` 改写子代理首条 prompt 生效且不触 auto 模式分类器拒收 | 已核实，成立（3.3 真机实测，见 `.forge/spikes/claude-hook-agent-prompt/README.md`）：四种权限模式全过、14.8k 无截断、与 `SubagentStart` 双通道并存；改写时须同返 `permissionDecision: "allow"` 并保留 `run_in_background` 等未改字段（若在第三方网关 `auto` 模式下省略 `allow` 会被 `auto_mode_unchecked` 拒收） |

第 1、7 项均已真机核实（分见 `.forge/spikes/claude-hook-updated-input/README.md` 与 `.forge/spikes/claude-hook-agent-prompt/README.md`）。第 4 项在 Claude Code 上取证；第 2、3、5、6 项须 Antigravity 真机，本期不取证——Antigravity 适配按官方文档实现、渲染层用单测核对，这四项的真机补验归能力管理节点（裁决 40）。第 3 项若落空，worker 的 `Stop` 会被当作主会话处理：守卫无输出、不拦也不标记，任务靠下一次领取回执「达到并发上限」后由主 agent 转已中断，这条路径已有承载。

### 3.7 已知限制

- Studio 读不到 dsh 进程内的循环登记。dsh 的循环与主 agent 同时驱动一个容器时，主 agent 的领取会被 dsh 正在执行的任务挡住（触发并发上限）；dsh 的领取不检查并发上限，反方向不挡。首期不处理。
- 没有 bug 台账内核时，处置的复发候选信号留空，修复链深度限制只靠修复链深度。
- 通知没有投递通道，人要主动查 `task_stats` 才看得到待办。
- 主会话结束自动步进的事件由宿主在每次主 agent 结束响应时触发，未绑定 task-loop 的会话也要付一次按会话索引查库的开销。
- 每次 Studio 工具调用都起一个 `forge` 进程，付一次进程启动与开库的开销。
- 主 agent 派发 subagent 后若宿主允许其结束当前回合，循环的下一次推进要等主会话再结束一次响应（宿主在 worker 结束后唤醒主会话，或用户发来下一条消息）；宿主不唤醒且用户不发消息时，剩余任务停在池里不丢失，但也不会自动推进。
- 会话参数并入工具参数后，服务端分不清它来自 hook 还是模型。hook 由 `install` 管理是唯一防线；hook 超时或未装时模型自填的值会被当成真值，已实测（`.forge/spikes/claude-hook-updated-input/`）。拒绝规则只覆盖「参数缺席」的情形，伪造不设防。
- Antigravity 上期望子代理类型的识别依赖 `invoke_subagent` 被 hook 命中；没命中时领取后超时未启动与子代理类型不匹配两种标记都失效。
- 同一会话中途对多个容器调度时，活跃绑定始终指向最近一次成功进入且未结束的容器。
- 中途暂离靠 `stop_task_loop` 解除本会话的活跃绑定（裁决 53；本会话没有活跃绑定时返回 `ERR_NOT_BOUND`，零写入）；容器运行不随之结束，池里的任务与并发名额保持原状，下一次 `claim_task` 可重新绑定（不硬中断原生子代理，也不结束容器运行；已在运行的 worker 结束时仍由 `worker-stop` 按 `attempt` 流独立守护）。
- **跨目录调度限制**：`pre-tool-use` 派发支路固定以事件内置 `cwd` 解析 `project_key`，因此调度须在目标项目工作目录下发起；若跨目录通过 `project_path` 调 `claim_task`，派发时 `cwd` 寻址不匹配会原样放行并向标准错误写诊断行（退出码恒 0）。
- **Antigravity 编码派发为契约占位**：按裁决 40，本期不在 Antigravity 安装执行专家与通用 worker 定义；其编码派发与 `SessionStart` 流程本期仅覆盖契约与单测/冒烟，实际真机走通待能力管理节点补装后验证。

### 3.8 对既有文档的影响

- **总纲**：方案 3.4、3.5 与目标 4、6、8 的判据改为指向 task-kernel 与本 spec；spec 域的 Goal 与 AC 不动，沿用规格 MCP 切片的先例。无人值守驱动复用本调度域这一点，届时在节点 13 的 spec 里落判据。
- **规格 MCP 切片**（待验收）：寻址缺省补「调用携带的会话工作目录」一级；`install` 多写 hook 配置。只在文档里记录，不改其状态。
- **agy-install**（已批准）：本 spec 在它的 `--agent agy` 与落点表上加 hooks.json 条目，不改它的资产与 MCP 条目。它把全部工具注册为 eager，是本 spec 在 Antigravity 上拦截 Studio 工具的前提；它的「待核对」一条（eager 注册的工具是否受子代理 `tools` 白名单约束）与本 spec 3.6 第 4 项是同一件事，已随 3.6 第 4 项在 Antigravity 上核实成立，`mcp_forge_*` 实名可写入专家 `tools`。
- **grilling 技能正文**：切片把它改写成自足文本时，没有带上欠账规则。本 spec 补上。dsh 的协作规则与这边静态文本是两份正本，对账测试归能力管理节点。

## 4. 裁决记录

| # | 事项 | 结论 |
|---|---|---|
| 1 | 架构路线 | 主 agent 步进调度 + 原生 subagent 为唯一主路径 |
| 2 | 进度粒度 | 任务与容器级 + 飞轮指标，不采集 subagent 内部步骤 |
| 3 | 对齐深度 | 编排链与处置双对齐，状态迁入 Studio 库 |
| 4 | 循环稳健性 | 极简回执 + 双通道 hook 注入（系统提示纪律 + 首条 prompt 简报）+ Stop 自动步进 |
| 5 | 步进工具 | 只新增 `claim_task`，结算后处理挂 `submit_task` |
| 6 | 运行归属 | 运行属于容器 |
| 7 | 并发上限 | 首期 1，由进行中的任务数守 |
| 8 | 失去响应判定 | 不自动判失败，超时只标记超时告警 |
| 9 | 成文组织 | 独立 spec，总纲只改文档 |
| 10 | 通知出口 | 本期只落库可查 |
| 11 | hook 范围 | 定义四个入口，入口契约与宿主无关；本期做 Claude Code 与 Antigravity 两组适配 |
| 12 | 未提交拦停 | 同一次尝试只拦一次 |
| 13 | 纪律落点 | 全部由 worker 启动时的 hook 注入；专家定义只放档案；纪律只有一份 |
| 14 | 身份口径 | hook 条目的 `--agent`（`claude` / `agy`）给宿主标识并映射会话号前缀；`PreToolUse` 把会话参数并入每次工具调用；MCP 连接不承载身份 |
| 15 | 调度存储 | 调度域只在 `forge-studio` 域锚下建一张只追加事件表 `dispatch_events`，承载运行与会话绑定、尝试、处置、编排链、进度与按任务待裁决（裁决 48） |
| 16 | 处置闭环 | `submit_triage`，校验与执行在内核；处置待提交状态由 `dispatch_events` 的 `triage` 流推导，防重复发起处置；无效提交也计次 |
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
| 27 | 主会话结束自动步进的触发范围 | 仅对已绑定活跃 task-loop 的会话触发；命中后直接执行同款 `claim_step` 并原样返回 `claim_task` 回执（裁决 49）；未绑定的会话无任何效果 |
| 28 | 联动落点 | 调度域直接依赖规格域 |
| 29 | 编排链范围 | 按项目，每个项目至多一条开链；与 dsh 的按会话不同 |
| 30 | 并发上限与领取的事务 | 并发上限谓词带连接，在领取事务内、条件更新之前执行；与领取原子两道防线在同一次领取里生效 |
| 31 | 无人值守的复用 | 日后的无人值守驱动复用本调度域，效果队列只承载驱动方式 |
| 32 | 与内核的关系 | 内核与拆解是 task-kernel；全流程总览只写在那边，本 spec 链接过去 |
| 33 | 判据复核的时机 | 在收口时随交叉评审进行，由收尾流程驱动；不逐张跟在结算后 |
| 34 | 结算后回调 | 在结算事务提交之后调用，失败不回滚结算；契约定义在 task-kernel 2.7 |
| 35 | 复核触发的修正波记在哪 | 在 `review_task_ac` 的路由后处理里记；内核只给 `submit_task` 设回调 |
| 36 | 拦停的返回形状 | 内核返回宿主无关的 JSON；文本化与必填项由渲染层按宿主补 |
| 37 | 子代理类型不匹配、超时告警、被拦的标记 | 落在 `dispatch_events` 的 `attempt` 流，不进 `progress` 流，也不写进内核 `task_records` |
| 38 | 会话参数的来路 | 由 `PreToolUse` 并入工具参数，不按工作目录推断、不由模型自填 |
| 39 | 会话参数缺席时 | 依赖身份的五个写工具（`claim_task`、`stop_task_loop`、`submit_triage`、`submit_task`、`review_task_ac`）拒绝并提示安装 hook，不猜会话号 |
| 40 | Antigravity 的范围 | 本期只到契约：hook 配置、输入归一、按宿主渲染；不装执行阶段专家与通用 worker，不做真机。枚举值与落点表由 agy-install 先交付 |
| 41 | hook 子命令的装配 | 进程内直接装配调度域并开同一个库，不经 MCP；forge-cli 直依赖调度域 |
| 42 | 内核领取谓词的修正 | 领取谓词改成与 requeue 占用谓词同形、谓词为假用错误枚举的专用变体，由本 spec 改 task-kernel 的 claim 与 errors；调度域只装配谓词，不另建领取写入点，不在工具层改写错误 |
| 43 | 合并 main 后的改动文件 | `submit_task` 工具接回调、任务工具开库路径并入共享开库、Antigravity eager 清单并入全部工具、卸载走 `uninstall`，全部记入本 spec 的 3.1 |
| 44 | 处置超限与升级的状态 | 保持受阻态，只在 `dispatch_events` 的 `escalation` 流记一行待裁决出现，不做状态转移；由人工转离受阻态时记解除 |
| 45 | Antigravity 的 hook 条目数 | 三个入口；`hook_worker_stop` 因宿主无子代理启停事件不挂载，其语义由 `Stop` 上的 `hook_stop` 在 worker 会话上承担 |
| 46 | hook 命令形态 | 统一为 `forge hook <入口>`，入口名用连字符：`pre-tool-use`、`worker-start`、`worker-stop`、`stop`；不再是顶层 `hook_<入口>` 子命令 |
| 47 | 单表方向（已被 48 升级） | 先前裁定调度域只保留一张新表并借内核 `task_records` 写调度行；因 `task_records.task_id` 非空外键无法承载容器/会话级绑定与飞轮指标且污染 dsh 共表，升级为裁决 48 |
| 48 | 统一单表 `dispatch_events` | 调度域只在 `forge-studio` 域锚下建一张只追加事件表 `dispatch_events`（3 索引 + 2 触发器），承载 `run`、`attempt`、`triage`、`schedule`、`progress`、`escalation` 六条流与飞轮指标；不再向内核 `task_records` 写任何非内核 verb，内核表仅按原有内核语义复用 |
| 49 | `stop` 直接步进并原样回执 | `hook_stop` 命中活跃绑定时直接执行同款 `claim_step`：`claimed` / `triage_required` 拦停并原样返回与 `claim_task` 一致的回执正文（Claude Code `block+reason`、Antigravity `continue+reason`）；`no_claimable_tasks` 写 `run.ended` 解绑并拦停一次送收尾指引；`concurrency_limit_reached` / `triage_in_progress` 放行；`awaiting_human` / `schedule_blocked` 仅本次新触发时拦停一次告知；防死循环改按「无新进展连续拦停 8 次」兜底，不因 `continuationActive` 或整次运行总次数截断正常自动继续 |
| 50 | 会话中途首次 `claim_task` 绑定与工具面克制 | 主 agent 会话前半段未调度时不绑定；首次调 `claim_task` 且成功进入调度（`claimed` / `triage_required`）时将 `session_id` 与 `(project_key, slug)` 绑定为活跃 task-loop；命中拒绝/他人占满并发名额/他会话处置待提交/既成待裁决不建也不抢绑；同会话改调新容器自动改绑；工具面只新增 `stop_task_loop` 一个本会话解绑工具（裁决 53），不提供托管循环派发或硬中断工具 |
| 51 | 零生成文件与双通道注入 | Studio 不生成简报、处置提示词或收尾指引文件；启动 hook（`SubagentStart` / `SessionStart`）向 worker 系统提示注入任务无关的恒定工作纪律；`PreToolUse`（`pre-tool-use`，Claude 拦 `Agent`/`Task`、Agy 拦 `invoke_subagent`）严格对账后现拼全部任务专属内容（简报、`TASK_DIR` 与按复杂度选的质量门禁，或处置提示词）改写为子代理首条 prompt；收尾指引直接内联在 `no_claimable_tasks` 回执正文 |
| 52 | 对外命名与术语规范 | 领取回执封闭七值：`claimed` / `triage_required` / `triage_in_progress` / `concurrency_limit_reached` / `schedule_blocked` / `awaiting_human` / `no_claimable_tasks`；并发错误码 `ERR_CONCURRENCY_LIMIT_REACHED`；人工升级流为 `escalation`（`escalation.opened` / `escalation.resolved`），分支回退失败种类为 `branch_check_rollback_failed`；四 hook 子命令为 `pre-tool-use` / `worker-start` / `worker-stop` / `stop`；中文表述统一使用标准技术术语，不改上游 `task-kernel` / `dsh-forge` 共库命名 |
| 53 | 中途暂离与解绑重连 | 新增 `stop_task_loop`：只解除本会话的活跃绑定并记 `run.driver_detached`，不结束容器运行、不动任务与并发名额、不硬中断执行中子代理（已在运行的 worker 结束时仍由 `worker-stop` 按 `attempt` 流独立守护）；容器处于无活跃驱动（已解绑）态时，原会话再调 `claim_task` 命中自己未启动尝试或任意会话命中已解绑容器的 `triage_in_progress` 允许写 `run.driver_attached` 重绑，不窃取任何活跃会话 |
| 54 | 超时未启动的尝试 | 下一次步进先调内核认领退回并记 `attempt.released`，不只打标记；覆盖 hook 里领取成功而拦停被宿主丢弃的情形 |
| 55 | 结构化占位定位、通道解耦与零占位绝对路径 | `claim_task` 回执补 `taskId`，主 agent 派发必须使用结构化占位（`forge-dispatch: kind=task\|triage; slug=<slug>; local_id=<local_id>`）；`pre-tool-use` 先校验主会话发起（防子代理嵌套派发），再走严格模式四重校验（解析 `kind`、`slug` 与 `local_id`、内置 `cwd` 解析项目、`session_id` 对账、子代理类型匹配），不带前缀的调用原样放行，带 `forge-dispatch:` 前缀但对账或类型失败则拒绝本次调用并把原因给模型（同时向 stderr 输出结构化诊断）；任务键、`PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE`/`SPEC_FILE`/`DESIGN_DIR` 真实绝对路径、按复杂度选的质量门禁与展开绝对路径的 `<resume>` 全归 `pre-tool-use` 首条 prompt，`worker-start` 只注任务无关的恒定核心纪律（消除所有 `{...}` 占位变量，第 4/5 节直指首条消息绝对路径）；`worker-start` 仅在同类型未启动在途尝试唯一时写 `worker_started(agent_id)`、仅恰 1 条在途尝试时写 `agent_type_mismatch`；`worker-stop` 直接走 `attempt` 流不依赖活跃绑定，多尝试未绑定时在 Claude Code 上扫描 `agent_transcript_path` 前若干条 user 消息的 `TASK_ID` 兜底定位；首期并发上限仍为 1，架构天然兼容未来多 worker 并发 |

## 5. 目标与验收判据

各判据所属档位见方括号。文本类判据的判定方式是人对照正本文件逐条核对，正本在 `crates/forge-cli/assets/` 与钉住提交的 dsh 源码。

### 目标 1：步进领取

- 调用 claim_task 时容器内没有运行登记则建立，已结束的登记被重开。〔internal-api〕
- 没有开链时编排门放行。〔internal-api〕
- 容器不在开链内时 claim_task 被拒，回执指名当前链头。〔internal-api〕
- 容器在链内但不是链头时 claim_task 被拒，回执指名当前链头。〔internal-api〕
- 链头的直接后继在上一节点未收口时 claim_task 被拒，回执指名上一节点。〔internal-api〕
- 达到并发上限时 claim_task 不领取，回执给出执行中任务键与已进行时长。〔internal-api〕
- 容器内有已中断任务时优先续接最早的一张，简报带恢复提示。〔internal-api〕
- 最近到达终态的任务有就绪的直接后继时优先领取该后继。〔internal-api〕
- 没有可续接与可延续的任务时按修复卡优先、优先级、创建序领取一张就绪任务。〔internal-api〕
- 前置未全部到达终态的任务不被领取。〔internal-api〕
- 领取的状态更新与领取记录在同一事务写入。〔internal-api〕
- 容器内进行中的任务数达到并发上限时领取的条件更新不生效。〔internal-api〕
- 两个连接并发调用 claim_task 领取同一容器后，同时处于进行中的任务数不超过并发上限。〔internal-api〕
- 领取记录的操作者记为 plugin-tool。〔internal-api〕
- 领取记录的循环来源记为否。〔internal-api〕
- 领取记录的会话号写带 agent 前缀、由 hook 注入的会话号。〔internal-api〕
- 简报、处置提示词与收尾指引均不向磁盘生成文件，由内核按库内数据现拼。〔internal-api〕
- 简报的任务目标与验收条件逐字取自任务卡。〔function〕
- 简报含影响范围。〔function〕
- 简报含附加上下文与前置任务现状快照。〔function〕
- 简报含规格文件与设计目录的绝对路径。〔function〕
- 同一任务同一尝试的简报渲染结果一致。〔function〕
- 领取回执含任务标识（taskId 与 slug/localId）、专家名与结构化派发占位指令。〔public-api〕
- 成功回执只用纯文本（首行结论、关键事实行、下一步指令），不夹 JSON；错误走含 code、message、hint 的 JSON 信封。〔function〕
- 领取回执的下一步指令给出宿主无关的派发伪代码 Agent(type=子代理类型, prompt=结构化占位)，照抄即可填入本宿主的派发工具。〔public-api〕
- 领取回执不含简报正文。〔public-api〕
- 任务指定的专家未安装时回执注明未找到并给出通用 worker 名。〔public-api〕
- 没有可领取任务时 claim_task 不改变任何任务状态，回执内联给出收尾指引。〔internal-api〕
- 容器存在未结束运行且没有可领取任务时写入运行结束事件并解除活跃会话绑定；从未开启运行的容器不写孤立运行结束事件。〔internal-api〕
- 「没有任务」回执内联的收尾指引写明交叉评审、修复、记 retro-done 三步与待复核任务清单。〔function〕
- 交叉评审未达成产生的修复卡可被下一次 claim_task 领取，运行重开并重新绑定会话。〔internal-api〕
- 容器首次没有可领取任务（且容器内有任务）时记 first-pass-complete 检查点，重复调用不重复记。〔internal-api〕
- 容器的任务首次被领取时所属规格转入实现中。〔internal-api〕
- 同一任务被两个调用同时领取时恰有一个成功。〔internal-api〕

### 目标 2：调度状态、会话绑定与尝试

- 首次调用 claim_task 成功进入调度（领到或要求处置）时，在 dispatch_events 的 run 流绑定本会话与该容器的 task-loop，记录 agent 与会话号。〔internal-api〕
- 调用 claim_task 命中编排门拒、他人占满并发名额、他会话处置待提交或既成待裁决时不建立也不窃取容器的活跃会话绑定。〔internal-api〕
- 驱动方变化后成功进入调度时，追加新的驱动切换事件并切换活跃驱动会话，旧事件不删。〔internal-api〕
- 同一会话中途对另一容器成功进入调度时，该会话的活跃绑定切换为最新容器。〔internal-api〕
- 调用 stop_task_loop 解除本会话的活跃绑定并记 run.driver_detached；此后结束响应不再自动领取，容器运行与并发名额不变，下一次 claim_task 可重新绑定。〔internal-api〕
- 写有运行结束事件的容器再次领取后写入新的运行开启事件并推导为运行中。〔internal-api〕
- 写有运行结束事件且其后没有新开启事件的容器推导为已结束。〔internal-api〕
- 每次领取成功后，在 dispatch_events 的 attempt 流开启一次尝试。〔internal-api〕
- 匹配的 worker 启动后，对应尝试记录补上子代理标识与启动时间。〔internal-api〕
- worker 结束后，对应尝试记录补上结束时间。〔internal-api〕
- 启动的子代理类型与当前执行尝试的专家名及通用 worker 名都对不上时，对应尝试记录标出子代理类型不匹配。〔internal-api〕
- task_stats 返回容器的运行状态、活跃驱动会话与尝试记录。〔public-api〕
- 调度域只在 forge-studio 域下新增 dispatch_events 一张只追加表（带索引与触发器），不修改内核六张表结构、不向 task_records 写非内核 verb、dsh 四个域的版本行不变。〔internal-api〕

### 目标 3：会话身份与项目寻址

- forge hook 从 `--agent` 参数读到 agent 标识（`claude` / `agy`）并映射会话号前缀。〔function〕
- 主 agent 调任一 Studio 工具时，`PreToolUse` hook 把会话号与工作目录并入工具参数后放行。〔public-api〕
- 调用自带的会话号或工作目录与 hook 并入的不一致时，以并入的为准。〔internal-api〕
- 工具调用由子代理发起时，到达的参数带子代理标识与类型。〔public-api〕
- 调用未带会话参数时，claim_task、stop_task_loop、submit_triage、submit_task、review_task_ac 被拒，回执指明安装 hook。〔public-api〕
- 调用未带会话参数时，只读工具照常执行。〔internal-api〕
- 两个会话并发调用时，各自的会话参数互不影响。〔internal-api〕
- 工具不带 project_path 时取调用携带的会话工作目录。〔internal-api〕
- 调用未携带会话工作目录且不带 project_path 时取 MCP 进程工作目录。〔internal-api〕
- 调度事件与内核领取行的会话号取自 hook 并入的会话标识；按 3.6 的核实结论降级时标注来源。〔public-api〕

### 目标 4：hook 入口集

- forge hook 提供四个入口，模型不能经 MCP 调用它们。〔public-api〕
- 四个入口的输入字段与附录 A 一致。〔public-api〕
- 四个入口的内核输出与 2.5 的返回示例一致。〔internal-api〕
- `forge hook <入口>` 子命令经标准输入输出与退出码的端到端契约成立，用真子进程核对。〔public-api〕
- 同一份内核输出按宿主渲染为该宿主约定的 JSON，Claude Code 与 Antigravity 各一组，Antigravity 的放行输出带必填的 decision、拦停输出带 continue 与 reason。〔function〕
- forge hook 在任何失败路径上退出码为 0，并把原因写到标准错误。〔function〕
- 主会话调原生子代理派发工具（Claude Code 的 Agent/Task、Antigravity 的 invoke_subagent），其结构化占位包含 slug 与 local_id 且经内置 cwd 寻址与 session_id 对账命中对应当前执行尝试及子代理类型时，PreToolUse 现拼完整任务简报（含 TASK_DIR 与按复杂度选的质量门禁）改写为子代理首条 prompt 并保留未改字段。〔internal-api〕
- 主会话调原生子代理派发工具派发 triage-analyst，其结构化占位包含 slug 与 local_id 且经 cwd 寻址与 session_id 对账命中处置待提交时，PreToolUse 现拼完整处置提示词改写为首条 prompt；未携带结构化占位或非调度子代理原样放行不改 prompt；携带占位但对账或类型核验失败时拒绝本次工具调用并把原因给模型。〔internal-api〕
- Antigravity 的 Stop 输入里 continuationActive 为真时，若本次步进产生新推进（领到新任务、新处置或收尾结束）仍允许拦停自动继续，不被一刀切截断。〔function〕
- 同一运行内主会话无新进展的连续结束拦停累计 8 次后不再拦；出现新领取或新处置推进时计数清零。〔internal-api〕
- Antigravity 上 worker 会话的 Stop 走 worker 结束语义：记结束时间、只拦一次、未结算退出的标记。〔internal-api〕
- 主会话调 invoke_subagent 且结构化占位经 cwd 与 session_id 对账命中执行中尝试时，按 Subagents 每项的 TypeName 在对应尝试记录上记期望子代理类型；未命中或未携带占位时不落该事件。〔internal-api〕
- 匹配的 worker 子代理启动后，在同类型未启动在途尝试唯一时补上子代理标识与启动时间，并向系统提示注入任务无关的恒定工作纪律（不含任务目录实值与按复杂度选的门禁）。〔internal-api〕
- 启动的子代理类型等于该会话活跃绑定容器里任一当前执行尝试的专家名或通用 worker 名时才被当作 worker；处置待提交时启动 triage-analyst 直接放行，不注编码纪律也不记偏差。〔internal-api〕
- 本会话无活跃绑定（含已解绑）时 worker 启动事件按 (session_id, agent_id) 回落 attempt 流找到已绑定未结束的尝试并照常注入恒定纪律。〔internal-api〕
- 存在执行中尝试但启动的子代理类型不匹配时，不注入纪律并在尝试记录上记一行偏差。〔internal-api〕
- worker 结束时执行中任务未结算且本次尝试未被拦过（直接走 attempt 流不依赖活跃绑定；按 agent_id 定位，多尝试未绑定时在 Claude Code 上扫描 agent_transcript_path 前若干条 user 消息的 TASK_ID 定位），检查返回拦停并给出带任务键与 submit_task 调用指引的理由。〔internal-api〕
- worker 结束时任务已结算，检查不返回任何内容。〔internal-api〕
- 同一次尝试第二次未结算停止时检查不返回内容，并把尝试标为未结算退出。〔internal-api〕
- 结束的子代理不属于任何当前执行尝试时检查不返回任何内容。〔internal-api〕
- 本会话已绑定活跃 task-loop 且并发名额空闲时，主 agent 停止前检查直接执行同款 claim 步进：领到下一张任务或要求处置时返回拦停并原样附带与 claim_task 一致的回执内容，让主 agent 直接派发下一个子代理。〔internal-api〕
- 主 agent 停止前检查的拦停 reason 与 claim_task 工具渲染的回执内容一致（含任务键、专家名与派发指令，不含简报正文）。〔function〕
- 未绑定任何活跃 task-loop 的会话（含会话前半段未调用过 claim_task 或已由其他会话接管）触发停止前检查时不返回任何内容。〔internal-api〕
- hook 输入不带会话号时，主 agent 停止前检查不返回任何内容。〔internal-api〕
- 达到并发上限（含主 agent 已派发 subagent、worker 结算前结束响应）、处置进行中、或运行已结束时，主 agent 停止前检查不返回任何内容。〔internal-api〕
- 停止前检查命中没有可领取任务时，写入运行结束事件解除活跃绑定、记 first-pass-complete，并拦停一次原样返回内联收尾指引的 no_claimable_tasks 回执；随后再次停止时放行。〔internal-api〕
- 停止前检查命中待裁决或编排门拒时，仅在本次步进新触发时拦停一次原样返回回执；已告知过则放行。〔internal-api〕
- 停止前检查领到下一张任务后任务已占满并发名额，若主 agent 未派发即再次停止则命中并发上限直接放行，不会重复领取或死循环。〔internal-api〕
- 领取后超过阈值时间没有匹配的 worker 启动信号时，在尝试记录里标出领取后超时未启动或子代理类型不匹配。〔internal-api〕
- 领取后超时未启动的当前执行尝试，在下一次步进时经内核认领退回，任务回到领取前的状态并释放并发名额。〔internal-api〕
- install --agent claude 把四个入口的 hook 配置写入 Claude Code 的 settings.json（含 PreToolUse 匹配 mcp__forge__ 与 Agent/Task）。〔function〕
- install --agent agy 把三个入口（`hook_pre_tool_use`、`hook_worker_start`、`hook_stop`）的 hook 配置写入 hooks.json，`hook_worker_stop` 因宿主无对应事件不挂载。〔function〕
- 重复 install 不产生重复的 hook 条目。〔function〕
- uninstall 只移除本应用的 hook 条目。〔function〕
- settings.json 里本应用条目之外的内容不变。〔function〕

### 目标 5：结算后处理与跨域联动

- submit_task 结算成功后核验提交所在分支包含检出的分支。〔internal-api〕
- 检出处于游离 HEAD 时提交分支校验按失败处理。〔internal-api〕
- 校验失败时任务由已完成转为已中断，原因写入任务记录。〔internal-api〕
- 校验失败且状态转移也失败时，任务保持已完成并记一条待裁决，仅在任务离开已完成态时解除。〔internal-api〕
- 改动文件全部落在纯文档目录内时不受分支校验限制。〔internal-api〕
- 受阻结算、修复任务成功或判据复核未达成时记 review-wave-N 检查点。〔internal-api〕
- 运行的一次开启之内，受阻、修复成功与判据复核未达成只记一行 review-wave-N。〔internal-api〕
- 收尾流程里触发的修正波归刚结束的那次开启，运行重开后的触发另记一行。〔internal-api〕
- 修正波以运行的一次开启为界（按 run.opened 的基准波次号判定），与 dsh 按循环实例去重同界且不受固定时钟同时间戳影响。〔function〕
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
- update_schedule 可追加与移除节点，已完成节点清单收敛到新清单内。〔internal-api〕
- stop_schedule 关闭开链并记原因。〔internal-api〕
- 对已关闭的链追加、移除、收口、停止均不生效。〔internal-api〕
- 节点完成幂等，重复收口不重复记。〔internal-api〕
- 记 retro-done 的容器是链内节点时该节点完成。〔internal-api〕
- 末节点完成时链关闭并记原因为链完成。〔internal-api〕
- 编排事件只追加，链状态由事件折叠得出。〔internal-api〕
- task_stats 返回项目的链、节点顺序与已完成节点清单。〔public-api〕
- 关闭连接重新打开后，链状态仍与关闭前一致。〔internal-api〕

### 目标 7：阻塞处置

- 容器内有受阻、无活后继、无缓存决策且未发起处置的任务时，claim_task 回执要求处置并指引派发 triage-analyst（不写提示词文件）。〔internal-api〕
- 回执要求处置时在 dispatch_events 的 triage 流落一行要求处置。〔internal-api〕
- 处置待提交期间对同一容器调用 claim_task，回执为处置进行中。〔internal-api〕
- 处置的任何一次提交之后该任务不再待提交。〔internal-api〕
- 任务离开受阻态后不再待提交。〔internal-api〕
- 待提交期间对任务做与处置无关的改动，待提交状态不失效。〔internal-api〕
- 有缓存决策的受阻任务在下一次领取时被重放执行。〔internal-api〕
- 处置提示词含任务简报、阻塞原因、池快照、执行记录、复发链信息与链深余量。〔function〕
- 处置子代理派发时记 triage.analyst_dispatched（同一次处置只记一次），triage_in_progress 回执据此给出已派发处置子代理是/否并区分等待与重派。〔internal-api〕
- submit_triage 只接受四种动作之一，其余被拒。〔internal-api〕
- 处置报告不合格时 submit_triage 被拒，triage 流记一行处置失败并计入次数。〔internal-api〕
- add-fix 决策建立修复任务并阻塞源任务，二者同成同败。〔internal-api〕
- 修复链深度将超出上限时 add-fix 被拒，回执提示改为拆分余量。〔internal-api〕
- wait-external 指向的容器不存在时 submit_triage 被拒。〔internal-api〕
- escalate 决策把该任务标为待裁决并保存上报内容。〔internal-api〕
- 自任务最近一次成功结算起，处置提交超过三次后被拒并标为处置超限。〔internal-api〕
- 处置超限的任务被按待裁决处理，再次领取时不回执要求处置。〔internal-api〕
- 处置超限的任务离开受阻态后不再待裁决。〔internal-api〕
- 决策执行失败时首次保留缓存，重放再失败则升级为待裁决。〔internal-api〕
- 处置超限或升级待裁决之后该任务不再待提交，且按待裁决处理。〔internal-api〕
- 处置成功后下一次 claim_task 能领到新建的修复任务。〔internal-api〕
- triage 流记录每次提交的决策与结果，只追加。〔internal-api〕

### 目标 8：进度、待裁决与查询

- 领取、worker 启停、结算、处置与收口在 dispatch_events 的 progress 流留行，场景码取值限于 3.2 列出的迁入清单。〔internal-api〕
- 容器收尾时算出四项飞轮指标并写入 dispatch_events。〔internal-api〕
- 挂在任务上的待裁决事项在 dispatch_events 的 escalation 流记出现一行；受阻三类在任务离开受阻态时记解除，提交分支校验转移失败在任务离开已完成态时记解除。〔internal-api〕
- 同一任务同一桩待裁决事项未解除时不重复记。〔internal-api〕
- 健康事件不产生待裁决记录。〔internal-api〕
- task_stats 返回容器的待裁决与运行状态。〔public-api〕
- task_stats 返回的运行状态在有运行结束事件且其后没有新开启事件时为已结束。〔internal-api〕
- 执行中超过阈值的尝试被标记超时告警，不改变任务状态。〔internal-api〕

### 目标 9：纪律分发

- 安装主 agent 的调度技能，含首次 claim_task 绑定、Stop 自动领取续派、中途暂离用 stop_task_loop 与七种回执各自的行动。〔function〕
- 调度技能含主会话协作规则的调度专用条目。〔function〕
- 调度技能的协作条目与 dsh 主会话协作规则的调度专用条目逐条对应。〔function〕
- 调度技能规定派发 subagent 时子代理类型取回执给的专家名。〔function〕
- 调度技能规定 worker 返回后不代为结算。〔function〕
- 调度技能规定同一张任务只派发一次、常规循环不手动调 claim_task 而由 Stop 自动步进、收到 Stop 回执即直接派发，并说明 worker 在途时结束响应属正常。〔function〕
- 调度技能写明回执里的 Agent(type, prompt) 是伪代码，并给出本宿主派发工具与它的参数对应关系。〔function〕
- 用户级托管块不含任务调度内容。〔function〕
- 执行阶段的专家定义为 Claude Code 子代理文件，正文只含专家档案。〔function〕
- worker 子代理启动时系统提示被注入 worker 恒定核心段（含第 1/5/6 节 submit_task 收尾义务与 blocked 三步）。〔function〕
- 启动注入内容仅含任务无关的恒定核心纪律与按需加载 submit-task 技能指引，不含简报正文、任务目录实值、按复杂度选的门禁或任何花括号占位变量。〔function〕
- 注入的核心段保留 dsh 核心段八节完整语义并消除所有花括号占位变量（第 4/5 节直指首条消息的绝对路径）；任务键、PROJECT_ROOT/TASK_DIR/RESUME_FILE 真实绝对路径、按复杂度选的质量门禁及展开为绝对路径的续跑段随任务简报经 PreToolUse 送入首条 prompt。〔function〕
- 同一尝试的两次启动事件返回相同的系统提示注入内容。〔internal-api〕
- 启动注入内容不超过宿主对单个注入字段的上限。〔function〕
- 任务简报不含恒定核心纪律与未展开的占位变量，包含任务键、PROJECT_ROOT/TASK_DIR/RESUME_FILE 绝对路径与按复杂度选的质量门禁，经 PreToolUse 改写为 worker 首条 prompt 送入。〔function〕
- 简报含验收判据清单。〔function〕
- 有历史进度文件且效度一致时简报带可复用的续跑段。〔function〕
- 历史进度文件效度不一致时简报带证据不可复用的续跑段。〔function〕
- 安装一份通用 worker 定义，供专家未安装时改派。〔function〕
- 安装 submit-task 技能。〔function〕
- submit-task 技能正文与系统提示纪律分工明确：技能只讲字段填写判断，不重复收尾义务。〔function〕
- grilling 技能正文含欠账只对界面与对外接口两档开放的规则。〔function〕
- worker 定义的工具字段等于 dsh 档案白名单经适配表变换的结果。〔function〕
- worker 定义的工具字段不含任务派生类工具。〔function〕

### 目标 10：Claude Code 真机走通

- 主 agent 在会话中途首次调 claim_task 绑定会话并完成第一张任务的领取、派发、提交；本轮结束时由 Stop hook 自动领出第二张任务并原样返回 claim_task 回执，主 agent 直接派发第二个 worker。〔public-api〕
- 调度事件与内核领取行记到 agent 为 claude-code 与宿主会话号。〔public-api〕
- worker 启动后其系统提示含注入的恒定工作纪律，其首条 prompt 含 PreToolUse 注入的完整任务简报（含 TASK_DIR 与本档质量门禁，无简报文件落盘）。〔public-api〕
- worker 未结算即结束时被拦停一次。〔public-api〕
- worker 第二次未结算停止时被放行，之后不再继续。〔public-api〕
- 会话前半段未调度任务时结束响应不出现任何守卫输出；最后一张任务完成后 Stop 内联送出收尾指引并解绑，收口完成后停止不再拦停。〔public-api〕
- 三张有依赖关系的任务依次完成，同时进行中的任务数不超过 1。〔public-api〕
- 第二个会话并发领取同一容器时，同时进行中的任务数不超过 1。〔public-api〕
- 任务指定的专家未安装时，改派通用 worker 后它被认作该尝试的 worker 并拿到系统纪律与首条简报。〔public-api〕
- dsh 侧 list_tasks 能读到经 Studio 调度完成的任务。〔public-api〕
- 3.6 第 1 项已核实、第 4 与第 7 项有 Claude Code 真机结论，均记入证据。〔public-api〕
- Antigravity 的适配不经真机：hook 配置可写入与摘除，两组渲染与归一的单测通过。〔function〕

## 附录 A：hook 配置示意

由 `install --agent claude` 写入 `settings.json`，卸载时按标记只摘这几条。全部是 command 型，输入经标准输入送达，`forge` 写绝对路径。

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "mcp__forge__|^Agent$|^Task$",
        "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook pre-tool-use --agent claude", "timeout": 10 }
        ]
      }
    ],
    "SubagentStart": [
      { "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook worker-start --agent claude", "timeout": 10 }
      ] }
    ],
    "SubagentStop": [
      { "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook worker-stop --agent claude", "timeout": 10 }
      ] }
    ],
    "Stop": [
      { "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook stop --agent claude", "timeout": 10 }
      ] }
    ]
  }
}
```

`PreToolUse` 上 `forge hook pre-tool-use` 命中 Studio 工具时回填原输入并补上会话参数，命中 `Agent` / `Task` 且结构化占位（`forge-dispatch: kind=task|triage; slug=<slug>; local_id=<local_id>`）经内置 `cwd` 解析项目、`session_id` 对账与子代理类型校验命中对应执行尝试或处置待提交时，回填原输入并将 `prompt` 改写为现拼的任务专属简报（含 `TASK_DIR` 与本档质量门禁）或处置提示词（同时返回 `permissionDecision: "allow"`）；`hook_stop` 命中活跃绑定并拦停时渲染为宿主 JSON 信封，`reason` 为与 `claim_task` 完全一致的纯文本回执正文：

```json
{"decision": "block", "reason": "<与 claim_task 一致的回执正文>"}
```

由 `install --agent agy` 写入 `hooks.json`，同为 command 型：

```json
{
  "forge-studio": {
    "PreToolUse": [
      {
        "matcher": "call_mcp_tool|mcp_forge_.*|invoke_subagent",
        "hooks": [
          { "type": "command", "command": "\"<forge 绝对路径>\" hook pre-tool-use --agent agy", "timeout": 10 }
        ]
      }
    ],
    "SessionStart": [
      { "type": "command", "command": "\"<forge 绝对路径>\" hook worker-start --agent agy", "timeout": 10 }
    ],
    "Stop": [
      { "type": "command", "command": "\"<forge 绝对路径>\" hook stop --agent agy", "timeout": 10 }
    ]
  }
}
```

Antigravity 没有子代理启停事件：`PreToolUse` 拦 `invoke_subagent` 时严格解析每项 `Prompt` 的结构化占位并经 `cwd` 与 `session_id` 对账，命中执行尝试时记 `attempt.expected_type` 并经 `overwrite` 改写 `Subagents[].Prompt` 为现拼的任务专属简报（含 `TASK_DIR` 与本档质量门禁）或处置提示词；`hook_worker_start` 在 `SessionStart` 里凭 `conversationId` 不等于 `rootConversationId` 认出 worker 并注入任务无关的恒定系统提示纪律；`Stop` 上只挂 `hook_stop`，由它按同一条件分流到 worker 结束语义或主会话结束自动步进。同一份内核输出在这里渲染为 `overwrite`、`injectSteps` 与 `{"decision": "continue", "reason": "<与 claim_task 一致的回执正文>"}`；`PreToolUse` 与 `Stop` 的放行输出也带 `decision`（`allow` / `stop`）。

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

## 附录 B：任务简报正文结构（内存现拼，经 `PreToolUse` 注入为 worker 首条 prompt）

不落盘成文件；由 `brief.rs` 在 `PreToolUse` 严格对账命中派发工具时从库内实时合成并改写为子代理首条 `prompt`。承载全部任务专属内容（含 `PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE` 真实绝对路径、按复杂度选的 `## 质量门禁` 与展开绝对路径的 `<resume>` 段，零 `{...}` 占位变量）；任务无关的恒定核心纪律经 `hook_worker_start` 注入系统提示。

```text
# {标题}
## 元数据              TASK_ID · PROJECT_ROOT（绝对路径）· TASK_DIR（绝对路径）· RESUME_FILE（绝对路径）· SPEC_FILE（.forge/specs/<slug>/spec.md 绝对路径）· DESIGN_DIR（.forge/specs/<slug>/design/ 绝对路径）· TIERS · FLAGS（优先级、复杂度、修复来源）· 前置现状 · 附加上下文
## 任务目标            简报正文
## 验收条件            逐字判据
## 影响范围            按组列出（项目相对路径，以 PROJECT_ROOT 绝对路径定锚，与 submit_task 口径一致）
## 质量门禁            按任务复杂度（low / medium-high）选取的本档质量门禁
<resume>               任务目录下存在历史 resume.md 时出现，路径直接展开为 RESUME_FILE 绝对路径（零占位变量），分可复用与不可复用两态
```

行序与键序固定，同一任务同一尝试渲染结果一致。
