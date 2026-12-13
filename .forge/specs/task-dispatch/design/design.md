# task-dispatch 设计

> 依据：[../spec.md](../spec.md)（已批准）。档位 internal-api + public-api + function。
> 配套：[api-usage.md](api-usage.md)（五个工具、四个 hook 入口、七种回执的使用说明）、[test-strategy.md](test-strategy.md)（测试策略）。
> 上游内核及其接口：[../../task-kernel/design/design.md](../../task-kernel/design/design.md) 第 3 节。

## 1. 结构

`DispatchService` 是唯一入口，持 `TaskKernel`、`SpecService`、时钟、命令执行器与槽配置。域只出结构化结果；MCP 工具的回执文本由 forge-mcp 渲染，hook 的输出由 forge 的渲染层按宿主生成。

```mermaid
flowchart TB
    subgraph cli["forge-cli"]
        hook["hook/normalize.rs · hook/render.rs<br/>forge hook 入口 --host 宿主<br/>四个入口：读标准输入 → 调内核 → 按宿主渲染"]
    end
    mcp["forge-mcp<br/>五个工具 · 回执渲染"]
    hook --> guards["守卫与注入<br/>worker 启停 · 收尾守卫"]
    mcp --> claim["claim.rs<br/>六步判定序"]
    claim --> slot["slot.rs<br/>工人槽谓词"]
    claim --> sched["schedule.rs<br/>编排门"]
    claim --> triage["triage.rs<br/>处置簿"]
    claim --> kern["TaskKernel::claim"]
    claim --> book["runs.rs · attempts.rs · progress.rs"]
    claim --> brief["brief.rs<br/>简报 · 提示词 · 收口指引"]
    guards --> book
    sub["submit_task"] --> settle["settle.rs<br/>实现 SettleHook"]
    settle --> link["linkage.rs<br/>规格联动"]
    settle --> notices["notices.rs"]
    triage --> notices
    brief --- files[("任务目录下的文件")]
    book --- db[("调度域七表<br/>域锚 forge-studio")]
```

hook 子命令与 MCP 服务是两个进程，打开同一个库文件：库是 WAL 加忙等待，hook 的写径都是短事务，并发安全。

| 文件 | 职责 |
|---|---|
| `lib.rs`、`errors.rs` | 入口与 typed 错误码，错误码映射到回执种类 |
| `claim.rs`、`slot.rs` | `claim_task` 判定序编排；工人槽谓词工厂 |
| `runs.rs`、`attempts.rs`、`progress.rs`、`notices.rs` | 调度运行与驱动行、尝试记录、进度事件、通知推导 |
| `schedule.rs` | 编排事件追加与折叠，编排门判定是纯函数 |
| `triage.rs` | 处置簿：在途推导、决策校验与执行、计次、缓存重放；处置超限与升级保持受阻态，只落待裁决的通知记录（裁决 44） |
| `brief.rs` | 简报、处置提示词、收口指引的合成，纯函数，另管落盘 |
| `settle.rs`、`linkage.rs` | 结算后处理五步；规格域联动 |
| `migrations.rs` | 调度域迁移 |
| `crates/forge-cli/src/hook/normalize.rs` | 宿主的 hook 输入映射成调度域定义的入口输入结构，不含判定 |
| `crates/forge-cli/src/hook/render.rs` | 把内核的宿主无关输出渲染成该宿主的 JSON，补齐必填字段 |
| `crates/forge-mcp/src/tools/task_settle_tools.rs`、`tools/mod.rs`（改） | `submit_task` 改调带挂点的结算入口；任务工具的开库路径并入共享开库 |
| `crates/forge-cli/src/install/mcpjson.rs`（改） | Antigravity 的 eager 清单并入任务工具与新增工具 |

## 2. 数据

域锚 `forge-studio`，不碰 dsh 六表。

| 表 | 关键列 | 写入 | 约束与索引 |
|---|---|---|---|
| 调度运行 | 项目、容器、开始与结束时间 | 现值更新 | 主键为项目加容器；重开写新开始时间 |
| 调度驱动行 | 运行、agent、会话号、启动、最近领取、结束 | 只追加 | 按项目、容器、结束时间建索引 |
| 尝试记录 | 任务三键、序号、专家、会话、子代理标识、启停、终态、标记列 | 现值更新 | 任务加序号唯一；按会话号与未终态建索引 |
| 处置簿 | 任务、行类型、决策、结果、是否计次、时间 | 只追加 | 按任务加时间建索引 |
| 编排事件 | 项目、链序、事件、载荷、时间 | 只追加 | 链状态由事件折叠，不存 |
| 进度事件 | 场景码、动词、状态、计数、时间 | 只追加 | 按容器加时间建索引 |
| 通知记录 | 种类、主体、出现与解除时间 | 现值更新 | 未解除的按种类加主体部分唯一 |

- 只追加靠触发器：驱动行、处置簿、编排事件、进度事件四张表禁改禁删。运行、尝试记录、通知是现值更新，不上触发器。
- 进度事件的插入与触发它的写同事务，单行追加不拉长事务。
- 通知是推导值：主事务提交后单独推导、独立短事务落库，不进主写事务。
- 派错、可疑、被拦三种标记落在尝试记录的标记列，不进进度事件。

## 3. claim_task 的事务边界

```mermaid
flowchart LR
    ro["只读推导段<br/>待裁决 · 编排门 · 槽预检"] -->|"命中"| r1["直接回执，零写"]
    ro --> tri["处置分支<br/>独立短事务落要求处置行"]
    tri --> k["TaskKernel::claim<br/>一个事务<br/>槽谓词带连接<br/>先于条件更新"]
    k --> b["调度簿记<br/>短事务<br/>运行 · 驱动行 · 尝试行 · 进度"]
    b --> f["简报落盘<br/>事务之后"]
    f -->|"失败"| back["认领退回 · 删尝试行<br/>回执报错"]
```

1. **只读推导段**：待裁决判定、编排门、槽的快速预检。命中即回执，不写。
2. **处置分支**：以内核的 `last_blocked_at` 为锚推在途；要求处置时独立短事务落行，提示词文件在事务之后落盘，写失败不回滚、下次领取重写。
3. **内核领取**：`TaskKernel::claim`，槽谓词经 `ClaimRequest.predicate` 进入领取事务：谓词带连接，在 `BEGIN IMMEDIATE` 之后、条件更新之前数进行中的行。并发时后到者的事务在开始处等待，进事务时先到者已提交，数到上限，谓词为假，回执被占。
4. **调度簿记**：领取提交后独立短事务写运行、驱动行、尝试行与进度事件。规格首次转实现中的联动挂在这一步之后，失败落诊断不影响领取。
5. **简报落盘**：事务之后写任务目录下的编号文件。失败则内核认领退回、删除刚插的尝试行、回执报错，槽不会被占死。
6. **没有任务**：独立短事务写运行结束时间、结束当前驱动行、经内核记 `first-pass-complete`，回执收口指引路径。

编排门的数据流：三个编排工具只追加事件，事件折叠成链状态，领取时的门判定是读它的纯函数。

## 4. 结算后处理与收口

`settle.rs` 实现内核的 `SettleHook`，在结算事务提交之后被调用一次，失败折叠进诊断、不回滚结算。挂点不带连接：落点核验要的提交哈希与改动文件、欠账派生要的欠账申报，由 `settle.rs` 捕获本次结算入参或按结算号重读结算行；写库用独立连接；挂点内不 panic。

| 步 | 做什么 | 事务外的事 |
|---|---|---|
| 1 落点核验 | 提交所在分支须包含检出的分支 | 起子进程 git；失败经内核流转把已完成转已中断，转移也失败则落一条待裁决 |
| 2 修正波 | 受阻结算、修复成功、判据复核未达成 | 判据复核那一次在 `review_task_ac` 的路由后处理里记；波次以运行的一次开启为界；判定式是最近一行 `review-wave-N` 的落库时间落在本次开启的时间区间内即去重 |
| 3 报告回收 | 任务目录顶层报告移入规格问题目录 | 文件移动 |
| 4 欠账派生 | 成功且申报欠账，经内核建欠账卡 | |
| 5 规格联动 | 推进目标，目标全完成转复核，全部完成转待验收 | 直接调规格域 |

收口流程不挂 hook，由回执驱动主 agent：没有任务 → 逐张 `review_task_ac` → 有修复卡再 `claim_task`（运行重开）→ 记 `retro-done`。`retro-done` 的路由后处理做链节点收口、末节点关链、四项飞轮指标落库、待确认且复核通过的目标自动完成。

## 5. 会话身份

没有连接绑定，身份与 MCP 连接、进程的生命周期无关。

- agent 标识来自 hook 条目的 `--host` 参数，由 `install --agent` 写入，决定会话号前缀。
- 宿主的 `PreToolUse` 拦截全部 Studio 工具，`hook_bind_session` 把会话号、工作目录、子代理标识与类型并入工具参数后放行；并入的值覆盖模型自填的同名值。
- forge-mcp 从工具参数取出会话身份交给调度域，调度域再把调用者类别作为 `CallerKind` 传给内核。`review_task_ac` 的调用者身份入参已由 task-kernel 交付（其裁决 21），hook 并入的值覆盖模型自填的同名值。
- 会话参数的可信来源只有 hook：`claim_task`、`submit_task`、`review_task_ac` 在调用没带会话参数时拒绝并提示安装 hook，只读工具不受影响。模型伪造参数的残余风险不设防。
- worker 认领：子代理类型等于该会话最近领取容器里某个在飞尝试的专家名或通用 worker 名，前提是工人槽为 1；对不上则不注入、在尝试记录的标记列记偏差。
- 两个宿主的差异只在配置与渲染：

| 宿主 | 会话参数 | 注入正文 | 拦停 |
|---|---|---|---|
| Claude Code | `PreToolUse` 回 `updatedInput` | `SubagentStart` 回 `additionalContext` | `Stop` 回 `block` |
| Antigravity | `PreToolUse` 回 `overwrite`，放行也带 `decision` | 子代理会话的 `SessionStart` 回 `injectSteps` | `Stop` 回 `continue`，放行也带 `decision` |

- Antigravity 没有子代理启停事件：`SessionStart` 凭 `rootConversationId` 不等于 `conversationId` 认出 worker；`Stop` 上只挂 `hook_check_stop`，由它按同一条件分流到 worker 结束语义或收尾守卫。`continuationActive` 为真时不拦停；同一运行内收尾拦停累计 8 次后不再拦。主会话拦 `invoke_subagent` 时按 `Subagents` 每项的 `TypeName` 取派发类型。

## 6. 工具面

- 七种回执是结构化枚举，forge-mcp 按形态渲染文本与下一步指令。
- 四个 hook 入口不是 MCP 工具，是 `forge hook <入口>` 子命令，入口名 `bind-session`、`record-worker-start`、`check-worker-stop`、`check-stop`；退出码恒为 0，失败原因写标准错误。
- `submit_triage`：调度域做解析与预校验，执行经内核的建卡与阻塞，链深上限与外部容器存在性由内核错误码判定；无效提交也落失败行并计次。
- `task_stats` 在内核统计之上追加运行、尝试记录、待裁决、编排链四个键，入参不变。
- 逐工具的参数、回执、错误码，以及每个入口在两个宿主上的输入输出见 [api-usage.md](api-usage.md)。

## 7. 受保护文件改动

`lints/src/lib.rs` 三笔，须经用户批准：

1. `internal_allowed()` 登记 `forge-dispatch` 允许 `forge-task`、`forge-spec`、`forge-infra`、`forge-db`。
2. `internal_allowed()` 给 `forge-mcp` 追加 `forge-dispatch`。
3. `internal_allowed()` 给 `forge-cli` 追加 `forge-dispatch`，供 hook 子命令在进程内装配调度域。

调度域不直接依赖 rusqlite，`external_exclusive()` 不动。

## 8. 待核实项与降级

| 待核实 | 在哪取证 | 核实不到时 |
|---|---|---|
| Claude Code 的 command 型 `PreToolUse` 返回的 `updatedInput` 对 MCP 工具生效，子代理发起的调用也触发 | 已核实，成立 | 超时后模型自填的值原样到达，见 spec 3.7 |
| Antigravity 的 `overwrite` 对 eager 注册的 Studio 工具生效 | Antigravity，本期不取证 | Studio 工具改回懒加载，改拦 `call_mcp_tool` 并重组其参数 |
| Antigravity 子代理会话触发 `SessionStart` 与 `Stop`，压缩后再触发 | Antigravity，本期不取证 | 纪律改写入任务目录下独立的纪律文件，裁决 13 在该宿主上随之改写 |
| 定义文件 `tools` 能否写 MCP 工具名 | Claude Code | worker 面改由内核的调用者类别校验守住 |
| Antigravity hook 进程的退出码语义、工作目录、`Stop` 放行的取值 | Antigravity，本期不取证 | 退出码恒为 0 与绝对路径两条照做；放行取值只改渲染层常量 |
| Antigravity 的 `Stop` 有无续跑上限 | Antigravity，本期不取证 | 同一运行内收尾拦停累计 8 次后不再拦 |

Antigravity 本期只到契约：按官方文档实现、渲染层用单测核对；须真机的四项由能力管理节点补验。

## 9. 逐目标对齐

| 目标 | 设计落点 | 验证层 |
|---|---|---|
| 1 步进领取 | 第 3 节 | 判定序与回执单元；领取与簿记集成；并发真机 |
| 2 调度表与尝试记录 | 第 2 节 | 集成 |
| 3 会话身份与项目寻址 | 第 5 节：`forge hook` 并入参数，forge-mcp 取身份 | 缺席拒绝集成；参数是否到达已真机核实 |
| 4 hook 入口集 | 第 1 节 hook 子命令，第 5 节，[api-usage.md](api-usage.md) | 归一与两组渲染单元；每宿主每入口子命令冒烟；拦停真机 |
| 5 结算后处理与跨域联动 | 第 4 节 | 编排集成，git 走命令执行器缝；落点核验真机 |
| 6 编排链 | `schedule.rs` | 门判定单元；事件折叠集成 |
| 7 阻塞处置 | `triage.rs` | 在途矩阵单元；决策执行集成 |
| 8 进度、通知与查询 | 第 2 节 | 推导单元；落库集成 |
| 9 纪律分发 | `forge` 的安装资产，[api-usage.md](api-usage.md) | 文本人核；注入生效真机 |
| 10 Claude Code 真机走通 | 第 8 节 | 第 8 节第一、四项的真机结论入证据；Antigravity 适配不经真机，渲染与归一单测 |

判据到测试层的逐条映射、可红性反例、真机清单与预算见 [test-strategy.md](test-strategy.md)。
