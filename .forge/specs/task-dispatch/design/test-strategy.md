# 测试策略：task-dispatch

> 依据：`specs/task-dispatch/spec.md`（2.4 调度状态与首次绑定、2.5 hook 入口集与双通道注入、2.6 身份与寻址、2.10 结算后处理、2.12 单表存储、3.4 测试缝、3.5 真机取证、3.6 待真机核实、第 4 章裁决 36–55、第 5 章十目标 186 条判据及档位标注、附录 A–B）、`design/design.md`（单表 `dispatch_events` DDL 与六流契约、`claim_step` 共享路径、双通道零文件注入与按 kind 待裁决解除）、`design/api-usage.md`（六工具与四 hook 入口两宿主形状）、上游 `task-kernel/design/test-strategy.md`、`.forge/docs/architecture.md`、`AGENTS.md`。参照实现 `dsh-forge@91a4736d`。
> 只定「验证什么、在哪验证、拿什么替身」，不写测试代码；模块落点为建议，最终按实现者实际划分一一映射。

## 1. 分层选型

判别锚恒为装配位置。四层与 spec 档位的对应：

| 层 | 判别锚 | 本切片落点 | 对应档位 |
|---|---|---|---|
| 单元 | 白盒，测试进程内、可触内部契约 | 单表六流事件折叠（`runs` / `attempts` / `triage` / `schedule` / `escalations`）、编排门判定、处置待提交与计次推导、简报/处置提示词/内联收尾指引纯内存合成、单源 `render_claim_receipt` 七 kind 渲染、`base_wave_seq` 修正波去重、hook 输入归一、按宿主渲染两组（含 Claude `Agent`/`Task` 与 Agy `invoke_subagent` 首条 prompt 改写、系统提示纪律注入、`block+reason` / `continue+reason`）、场景码/流/错误码常量表 | function |
| 集成（进程内） | 灰盒：测试进程内组装真实 forge-dispatch + forge-task + forge-spec + 真实临时文件库；时钟、git 经 3.4 的缝注入替身 | 单表 `dispatch_events` 迁移/约束/索引/触发器与 dsh 四域隔离、`EXPLAIN QUERY PLAN` 索引命中、claim 六步全链与零生成文件、首次 `claim_task` 绑定与多容器/跨会话切换、空容器 `no_claimable_tasks` 不写孤立 `run.ended`、并发上限双连接并发控制、`PreToolUse` 首条 prompt 改写与非调度子代理透传、`worker-start` 系统提示注入与 `triage-analyst` 放行、`stop` 共享 `claim_step` 七态与防死循环兜底、身份缺席拒绝与寻址、结算后处理五步（含 `branch_check_rollback_failed` 独立解除谓词）、编排链、处置与缓存重放、进度/待裁决/飞轮指标落库、MCP 工具契约（含 `query_task` 完整简报兜底）、安装文件操作（临时 HOME） | internal-api + public-api 的进程内可核部分 |
| 子命令冒烟 | 真子进程：起 `forge hook <入口> --agent <claude\|agy>`，stdin 喂固定 JSON，断言 stdout 形状与退出码 | 四入口 × 两宿主的端到端契约（含 `pre-tool-use` 改写 `Agent`/`invoke_subagent` 首条 prompt、`worker-start` 注入系统提示纪律、`stop` 领出下一张卡并在 `reason` 返回与 `claim_task` 同款回执）、失败路径退出码恒 0 + 标准错误诊断 | public-api |
| 真机取证 | 黑盒：进程外驱动真实 Claude Code 装配链 + 真实共库 | 目标 10 全部、git 真子进程提交分支校验、3.6 第 1、4、7 项 | public-api |

安装的 `settings.json` / `hooks.json` 内容断言按 function 档走集成层临时 HOME；hook 在宿主侧的真实行为（事件触发、宿主对返回 JSON 的处理）fake 全绿不算交付，归真机。Antigravity 适配按裁决 40 只到契约：渲染与归一用单测与冒烟核对，全部真机项不在本期（见 §6）。

### 判据 → 层映射（按 spec 第 5 章十目标，共 186 条）

- **目标 1：步进领取（34 条）**
  - 集成（`crates/forge-dispatch/tests/claim.rs`）：运行建立与重开、编排门放行与三拒绝、达到并发上限回执、三条选取顺序、前置未终态不领、同事务写入、并发上限条件更新不生效、双连接并发不超上限、操作者/循环来源/会话号、零生成文件（断言 `task_dir` 无 `*-dispatch.md`、`triage-prompt`、`closing-guide`）、无任务不改状态并内联收尾指引、有未结束运行才写 `run.ended` 解绑（从未开启容器不写孤立 `run.ended`）、first-pass-complete 幂等、规格转实现中、修复卡重领并重开重绑、同任务并发恰一成功。
  - 单元：简报四条内容约束、内联收尾指引文本、成功回执为纯文本三段且不含 `json:` 行。
  - rmcp 契约集成：领取回执形状（任务键、专家名、宿主无关的派发伪代码 `Agent(type=…, prompt=…)`、不含简报正文、缺专家改派通用 worker）。
- **目标 2：调度状态、会话绑定与尝试（13 条）**
  - 单元 + 集成：首次 `claim_task` 成功进入（`claimed`/`triage_required`）建立绑定；命中编排门拒/他人占满并发名额/他会话活跃驱动下处置待提交/既成待裁决不建也不抢绑；`stop_task_loop` 解绑与无活跃驱动时的重绑恢复；驱动切换只追加；同会话切换容器绑定最新容器；`run.ended` 与重开推导；`attempt` 流开启、worker 启停、子代理类型不匹配；`task_stats` 调度面（rmcp）；`sqlite_master` 按名断言 `dispatch_events` 与 3 个 `idx_dispatch_events_*` 索引 + 2 触发器、`task_records` 无非内核 verb、dsh 四域版本行不变。
- **目标 3：会话身份与项目寻址（10 条）**
  - 冒烟：`--agent claude` / `--agent agy` 读 agent 标识并映射会话号前缀（`claude-code:` / `agy:`）。
  - 集成 + rmcp：并入覆盖自填、缺会话参数五写工具拒（`ERR_SESSION_CONTEXT_MISSING`：`claim_task`/`stop_task_loop`/`submit_triage`/`submit_task`/`review_task_ac`）、只读与编排链工具不受影响、双会话互不影响、寻址两级缺省。
  - 真机：PreToolUse 并入生效、子代理调用带标识与类型、降级来源标注。
- **目标 4：hook 入口集（35 条）**
  - 集成 + 冒烟：四入口非 MCP 工具（rmcp `tools/list` 负向断言）、附录 A 输入形状、内核输出四形状（`inject`/`rewrite_input`/`stop_reason`/`{}`）、真子进程端到端契约、退出码恒 0 + stderr 诊断。
  - 单元：输入归一、两宿主渲染两组（含 `PreToolUse` `Agent`/`Task` 改写 `updatedInput.prompt` + `permissionDecision: allow`、`invoke_subagent` 改写 `overwrite.Subagents[].Prompt`、Claude Code `block+reason`、Antigravity `continue+reason` 与放行必填 `decision`）、`stop` 与 `claim_task` 复用同一 `render_claim_receipt`、Antigravity `continuationActive=true` 在有新推进时不截断。
  - 集成：`PreToolUse` 严格解析结构化占位（`forge-dispatch: kind=task|triage; slug=<slug>; local_id=<local_id>`）、以内置 `cwd` 解析项目并完成 `session_id` 对账后改写首条 prompt（含 `TASK_DIR`/`RESUME_FILE`/`SPEC_FILE`/`DESIGN_DIR` 与按复杂度选的质量门禁，或处置提示词），漏写占位或非调度子代理（如 `Explore`）原样放行不改 prompt，带占位前缀但对账/类型失败（含照抄伪代码 `Agent(type=…)` 缺 `subagent_type`）则拒绝本次调用并把原因给模型；无新进展连续结束拦停 8 次自兜底及进展清零、Antigravity worker `Stop` 分流、`invoke_subagent` 仅在结构化占位对账命中执行中尝试时写 `attempt.expected_type`、triage 支路改写时记 `triage.analyst_dispatched`、worker 启动匹配任一在途尝试注任务无关恒定系统提示纪律（唯一未启动尝试时写 `worker_started`，`triage-analyst` 放行不记偏差，类型不匹配记偏差；无活跃绑定时按 `(session_id, agent_id)` 回落 `attempt` 流仍注入）、worker 未结算拦停三态（含多尝试未绑定下 Claude Code 经 `agent_transcript_path` 首条 `TASK_ID` 定位）、`stop` 命中绑定直接领出下一张任务或要求处置并原样返回回执、未绑定会话与无会话号放行、达到并发上限/处置待提交/已结束放行、`no_claimable_tasks` 写 `run.ended` 解绑并拦停一次送内联收尾指引随后再停放行、`awaiting_human`/`schedule_blocked` 仅新触发拦一次已告知放行、领出新任务占满并发名额防二次停止重复领取、领取后超时未启动超阈值标记超时告警。
  - 集成（临时 HOME）：`install --agent claude`（四入口，`PreToolUse` matcher 为 `mcp__forge__|^Agent$|^Task$`）、`install --agent agy`（三入口不含 `worker-stop`）、重复幂等、`uninstall` 仅摘自己且保留他人内容。
- **目标 5：结算后处理与跨域联动（17 条）**——全集成（假 git 执行器）：分支校验与游离 HEAD、失败转中断及转移失败写 `escalation.opened(branch_check_rollback_failed)`（仅在离开 `completed` 时解除）、纯文档豁免、修正波三触发与按 `run.opened.base_wave_seq` 去重及收尾期归属、报告回收先于欠账派生、欠账卡派生、报告落点、Spec 联动四条、联动失败折叠诊断不回滚。波次现算另在单元固化。
- **目标 6：编排链（11 条）**——单元（折叠与编排门）+ 集成（建链/替换/空拒/增删收敛/停链/关链不生效/收口幂等/retro-done 收口/末节点关链/`schedule` 流只追加/`task_stats` 链面/重开持久）。
- **目标 7：阻塞处置（22 条）**——单元（待提交与计次推导、处置提示词六节）+ 集成（`triage` 流要求处置且零文件写入/派发处置子代理记 `triage.analyst_dispatched` 且 `triage_in_progress` 回执按它区分等待与重派/待提交/任何提交终结/离受阻失效/无关改动不失效/缓存重放/四动作与拒绝族/报告不合格计次/超限与升级保持受阻态落 `escalation.opened`/离受阻解除/只追加）。
- **目标 8：进度、待裁决与查询（8 条）**——单元（迁入场景码封闭常量表、按 kind 解除谓词）+ 集成（`progress` 流留行、`run.flywheel_recorded` 落库、`escalation.opened`/`escalation.resolved` 去重与按 kind 解除、健康不记、`task_stats` 响应、超时标记告警不改任务状态）。
- **目标 9：纪律分发（24 条）**——文本类按 spec 标注人核；单元覆盖系统提示恒定纪律合成（对齐 dsh 八节语义且零 `{...}` 占位变量，不含简报/任务目录实值/复杂度门禁，长度远低于上限）与首条 prompt 简报合成（不含恒定纪律、零 `{...}` 占位变量、含 `TASK_ID`/`PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE` 绝对路径/按复杂度选的 `## 质量门禁`/判据/展开绝对路径的续跑两态）；集成临时 HOME 覆盖安装落盘（含 `run-tasks` 技能首次绑定、结构化占位、同一任务只派发一次与常规循环不手动调 `claim_task` 而靠 `Stop` 自动步进、worker 在途时结束响应属正常、本宿主派发调用形制（`run-tasks` 技能写明回执里的 `Agent(type=…, prompt=…)` 是伪代码，并给出到本宿主真实派发工具的参数映射）、通用 worker、`submit-task`（人核分工：仅讲字段填写判断，不重复收尾义务）、`grilling` 欠账规则、工具白名单变换）。
- **目标 10：Claude Code 真机走通（12 条）**——除 Antigravity 契约一条归单测+集成外，其余全部归 §6 真机清单。

## 2. 纯函数面单元测试要点

被测面全部无 IO、无时钟（时钟作入参），输入输出即契约：

- **单表六流折叠（`runs.rs` / `attempts.rs` / `triage.rs` / `schedule.rs` / `escalations.rs`）**：给定 `dispatch_events` 行切片（含固定时钟同时间戳、仅凭 `seq` 排序的样本），断言运行开启/重开/结束、活跃驱动会话切换、同会话多容器取最新未结束绑定、尝试生命周期聚合、跨流无进展连续拦停计数与进展清零、按 kind 待裁决解除谓词。
- **编排门判定（`schedule.rs`）**：无链放行、`not_in_schedule`、`prev_not_completed`、`not_head`；已完成收敛、重复收口幂等、末节点关链；dsh 期望从 `host/schedule/chain.ts:78-117`、`projection.ts:127-200@91a4736d` 固化。
- **处置待提交与计次推导（`triage.rs`）**：`triage.requested` 锚定 `last_blocked_at` → 处置待提交；任意 `triage.submitted` → 未发起处置；受阻锚更新 → 旧行失效；无关改动（锚不动）→ 不失效；计次按 `since_settlement_id` 起算（结算前 2 次 + 结算后 1 次 ≠ 超限）；上限常量 3 对齐 `LOOP_TRIAGE_MAX_ATTEMPTS`。
- **简报、处置提示词、内联收尾指引与结构化占位解析（`brief.rs`）**：附录 B 行序键序确定性快照；目标/判据逐字取自任务卡；包含 `TASK_ID`、`PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE`/`SPEC_FILE`/`DESIGN_DIR` 绝对路径与按复杂度选的 `## 质量门禁`（低/中高两档）；续跑段两态均展开为 `RESUME_FILE` 绝对路径；**机械断言简报（含 `<resume>` 两态）不含恒定核心纪律、不含 `{task_loop.` / `{issue-key}` / `{{` 等任何未展开占位变量**；处置提示词六节；内联收尾指引三步与待复核清单；结构化占位（`forge-dispatch: kind=task|triage; slug=<slug>; local_id=<local_id>`，键序固定、以 `; ` 分隔）严格解析单测（合法通过、缺键/多键/旧格式/自然语言/空值拒绝）。
- **单源回执渲染（`render_claim_receipt` 与调度写回执）**：表驱动覆盖 [api-usage.md](api-usage.md) 第 1 节全部 8 个 `ClaimReceipt` 渲染样本（`claimed` 与 `triage_required` 含 `taskId` 与宿主无关的派发伪代码 `Agent(type="<专家名>", prompt="<结构化占位>")`，渲染器不接收宿主参数）、第 2 节 `submit_triage` 4 动作回执、第 3–5 节编排链回执与第 6 节面向 worker 的 `submit_task` 三态回执（断言回执为纯文本三段、不含 `json:` 行；断言精准 `下一步：` 角色红线——worker 结算后汇报即止不续领、主 agent 不代结算、`claimed` 写明本任务只派发一次且 worker 返回后直接结束响应、`claimed` 不含简报正文也不解释 hook 行为、`no_claimable_tasks` 内联收尾指引）；验证 `claim_task` 与 `hook_stop` 调用同一渲染函数且输出逐字一致。
- **修正波次现算（`base_wave_seq` 整数比较）**：固定时钟下同一次 `run.opened` 内多触发 → 仅记 1 行；`run.ended` 后收尾期 → `max_wave_seq > base_wave_seq` 仍去重归刚结束开启；重开新 `run.opened` 刷新 `base_wave_seq` 后 → 首触发记新波。
- **hook 输入归一（`hook/normalize.rs`）**：Claude Code 与 Antigravity 各一组公共字段与事件字段；Claude `Agent`/`Task` 的 `prompt`/`subagent_type`/`description`/`model`、`SubagentStop` 可选 `agent_transcript_path`；Antigravity `call_mcp_tool` 参数重组、`invoke_subagent` `Subagents[]` 提取；worker 认定条件（Claude `agent_type`、Antigravity `rootConversationId ≠ conversationId`）；`Stop` 的 `executionNum`/`continuationActive`/`terminationReason`；缺失字段容错。
- **按宿主渲染两组（`hook/render.rs`）**：内核四输出（`inject` / `rewrite_input` / `stop_reason` / `{}`）× 两宿主矩阵断言，对照 api-usage 9.5——Claude Code：`PreToolUse` `permissionDecision: allow` + 完整 `updatedInput`（含保留未改字段的 `Agent` prompt 改写）、`SubagentStart` `additionalContext`（纯恒定纪律不含简报/任务目录实值/复杂度门禁）、`Stop` `{"decision":"block","reason":…}`、放行输出空；Antigravity：`PreToolUse` `{"decision":"allow","overwrite":…}`（含完整 `Subagents` 数组改写）、`SessionStart` `{"injectSteps":[{"systemMessage":{"systemMessage":…}}]}`、`Stop` `{"decision":"continue","reason":…}`、放行带必填 `decision: "stop"`（渲染层单点常量）。
- **系统提示恒定纪律合成**：核心段八节语义完整对齐 dsh 正本（含第 1/5/6 节 `submit_task` 收尾义务与 blocked 三步 + AC 核查不变量），第 4/5 节直指首条消息 `TASK_DIR`/`RESUME_FILE` 绝对路径，附 `submit-task` 技能指引；**机械断言输出为纯任务无关常量、不含 `{task_loop.` / `{issue-key}` / `{{` 等任何花括号占位变量**（且不含任务键实值、任务目录实值、按复杂度选的门禁与简报），长度远低于一万字符。
- **常量表防漂移**：六条流名、`event_type` 词表、迁入场景码清单（spec 3.2）、错误码词表、六工具名、四 hook 入口名、结构化占位键名（`kind` / `slug` / `local_id`）与派发伪代码形制（`Agent(type=…, prompt=…)`）固化为常量表。

## 3. 进程内集成的装配

- **库**：`tempfile` 临时文件库为默认；经 `open_forge_db` 挂入 `forge-studio` 迁移链，断言仅新增 `dispatch_events` 一张表（按名验 3 个 `idx_dispatch_events_*` 索引与 2 触发器，知悉 `id UNIQUE` 生成的 `sqlite_autoindex_dispatch_events_1`）、`ck_dispatch_events_slug` 约束生效、内核 `task_records` 无非内核 verb、dsh 四域版本行不变；**并发上限双连接并发用例必须临时文件库双连接**。
- **组装**：真实 `forge-dispatch` + 真实 `forge-task` + 真实 `forge-spec` 开同一临时库；时钟与 git 命令执行器经 3.4 的缝注入。夹具状态一律经公开写入路径产生（`add_tasks` → `claim_task` → `submit_task` → `transition_task` → `create_schedule`），禁手工插行。
- **替身装配点**：

| 缝 | 替身 | 用在 |
|---|---|---|
| 时钟 | 固定时钟 | 任务已执行时长、领取后超时未启动与执行中超时告警阈值、尝试启停时间、同时间戳 `seq` 定序、`base_wave_seq` 修正波去重 |
| git 命令执行器 | 假执行器（分支/HEAD/改动文件）及错误注入变体 | 提交分支校验与 `branch_check_rollback_failed`；真子进程归 §6 |
| 当前调用身份 | 测试内给定会话参数（在场/缺席/不同会话） | 首次绑定、多会话切换、缺席五写工具拒、寻址缺省、并入覆盖 |
| 宿主 hook 输入 | 固定 JSON → 归一产物 | 四入口内核语义集成直调（真子进程归 §4） |
| 文件系统 | 真实临时目录 | 只读历史 `resume.md`、结算报告回收、断言 `task_dir` 无生成简报/提示词/收口文件 |
| 安装面 | 临时 HOME 根 + 假命令执行器 | install / uninstall 与资产落盘 |
| forge-task / forge-spec | 真实模块 + 真实库 | 一切集成 |

- **并发上限谓词并发**：临时文件库双连接，A `claim_task` 成功后 B 调 `claim_task`，断言回执 `concurrency_limit_reached`、无第二次领取记录、容器内进行中数不变。
- **查询计划核验**：在集成测试中对三条热路径 SQL（会话反查、容器单流折叠、实体反查）及 `escalation.opened` 写前查重执行 `EXPLAIN QUERY PLAN`，断言分别命中 `idx_dispatch_events_session` / `idx_dispatch_events_scope` / `idx_dispatch_events_entity`，无 `SCAN dispatch_events`。
- **MCP 契约测试**：rmcp 进程内成对传输直连完整 server，验证六新工具（含 `stop_task_loop`）、`task_stats` 扩展面（`include_loop_status=true` 时追加，缺省输出与内核版逐字相同）、`query_task` 在 `include_brief=true` 时输出完整 `brief`/`scope`/`context`（缺省不变）、无 `hook_*`/`dispatch_task` 工具、`claim_task` 与 `hook_stop` 回执渲染同源一致。

## 4. 子命令冒烟层（真子进程）

**形态**：`std::process::Command` 起编译出的 `forge` 真子进程（Windows 带 `CREATE_NO_WINDOW`），stdin 喂附录 A / api-usage 9.1–9.4 形状 JSON，断言 stdout 与退出码。

**覆盖矩阵**——每宿主每入口至少一条正例：

| 入口 | Claude Code 用例 | Antigravity 用例 |
|---|---|---|
| `pre-tool-use` | ①喂 MCP `PreToolUse` 断言 `permissionDecision=allow` + `updatedInput` 含会话参数且零绑定行；②已领取当前执行尝试后喂主会话（无 `agent_id`）、带结构化占位 `forge-dispatch: kind=task; slug=<slug>; local_id=<local_id>`、匹配 `cwd` 与 `session_id` 的 `Agent` `PreToolUse`，断言 `updatedInput.prompt` 被改写为含 `PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE`/`SPEC_FILE`/`DESIGN_DIR` 与本档门禁的完整任务简报且保留 `description`/`subagent_type`/`model`；③喂子代理嵌套调用（带 `agent_id`）、漏写结构化占位、`Explore` 断言放行不改 `prompt`；④喂带 `forge-dispatch:` 前缀但 `session_id`/`cwd` 不符或缺 `subagent_type`（照抄伪代码 `Agent(type=…)`）断言 `permissionDecision=deny`、`permissionDecisionReason` 指明缺项且 stderr 含结构化诊断行 | ①喂 `call_mcp_tool` 断言 `{"decision":"allow","overwrite":{…}}`；②当前执行尝试下喂主会话（`rootConversationId == conversationId`）、带结构化占位、匹配 `cwd` 与 `session_id` 的 `invoke_subagent`，断言 `overwrite.Subagents[0].Prompt` 改为含 `PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE`/`SPEC_FILE`/`DESIGN_DIR` 与本档门禁的完整任务简报、保留 `Role`/`TypeName` 且 `attempt.expected_type` 落表；③子代理嵌套调用、无结构化占位喂 `invoke_subagent` 断言不落事件不改 `Prompt`；带 `forge-dispatch:` 前缀对账失败断言 `decision=deny` + `reason` 且写 stderr 诊断 |
| `worker-start` | ①喂匹配在途尝试的 `SubagentStart`，断言 `additionalContext` 为任务无关恒定核心纪律（零 `{...}` 占位变量，含 `submit_task` 收尾义务与 `submit-task` 指引，不含简报/任务目录实值/复杂度门禁）；②处置待提交下喂 `triage-analyst` 断言 stdout 空且无 `attempt.agent_type_mismatch`；③主会话解绑后喂同 `agent_id` 的 `SubagentStart`，断言仍注入同一份纪律 | 喂 `rootConversationId ≠ conversationId` 的 `SessionStart`，断言 `injectSteps[0].systemMessage.systemMessage` 为任务无关恒定核心纪律与指引（零占位变量，不含简报/目录实值/复杂度门禁） |
| `worker-stop` | ①喂未结算执行中 worker 的 `SubagentStop`（按 `agent_id` 命中，且在主会话已 `stop_task_loop` 解绑后仍成立），断言 `{"decision":"block","reason":…}` 且 `reason` 含具体 `<slug>/<local_id>` 与 `submit_task` 调用指引；②多尝试未绑定场景喂带 `agent_transcript_path`（首条为非简报包装、后续 user 块数组含 `- TASK_ID: <slug>/<local_id>`）的 `SubagentStop`，断言精确命中对应尝试并拦停 | 无对应事件——由 `stop` 分流用例覆盖 |
| `stop` | ①未绑定会话喂 `Stop`，断言 stdout 空；②先经 `claim_task` 绑定并结算任务 1，再喂 `Stop`，断言 stdout 为 `{"decision":"block","reason":…}` 且 `reason` 与 `claim_task` 渲染任务 2 的回执逐字一致、任务 2 已进入 `in_progress` | ①未绑定会话喂 `Stop`，断言 `{"decision":"stop"}`；②已绑定且结算任务 1 后喂 `continuationActive=true` 的 `Stop`，断言 `{"decision":"continue","reason":…}` 领出任务 2；③worker 会话（`root ≠ conversation`）分流到 worker 结束语义；④喂 `terminationReason=MAX_FORCED_INVOCATIONS` 的 `Stop`，断言 stderr 含诊断行、stdout 仍为 `{"decision":"stop"}`、零事件 |

**退出码反例**：每宿主至少一条失败输入（非法 JSON、缺必填字段、库不可开），断言**退出码恒为 0** 且 stderr 含诊断、stdout 无半截 JSON。

## 5. 关键机制的断言可红性（反例设计）

| 机制 | 反例设计 |
|---|---|
| 单表约束、索引与只追加 | ①直查 `sqlite_master` 断言 `forge-studio` 域仅 1 张表（`dispatch_events`）、按名存在 3 个 `idx_dispatch_events_*` 索引（知悉 `id UNIQUE` 的自动索引 `sqlite_autoindex_dispatch_events_1`）、2 个触发器；`UPDATE`/`DELETE` 必报触发器错。②插 `stream='schedule', slug='a'` 或 `stream='run', slug=NULL` 必触 `ck_dispatch_events_slug`。③`EXPLAIN QUERY PLAN` 全部单流热路径（含 `escalation.opened` 查重）必走索引。④结算后 `task_records` 无外域 verb，dsh 四域版本不变 |
| 双通道解耦、零占位绝对路径与四重对账（裁决 51、55） | ①当前执行尝试下调主会话 `pre-tool-use(Agent)`，带结构化占位 `forge-dispatch: kind=task; slug=<slug>; local_id=<local_id>` + 匹配 `cwd` + 匹配 `session_id`：断言 `updatedInput.prompt` 等于含 `PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE`/`SPEC_FILE`/`DESIGN_DIR` 绝对路径、该卡复杂度对应 `## 质量门禁` 及绝对路径 `<resume>` 的 `compose_dispatch_brief` 渲染结果，**不含 `{task_loop.`/`{issue-key}`/`{{` 等未展开占位变量**，且保留 `description`/`model`，同时断言 `task_dir` 无生成简报文件（改写遗漏未改字段、残留占位变量、用相对路径代替任务绝对路径或仍写文件即红）。②**严格模式与防嵌套反例**：同一执行尝试下调 `pre-tool-use(Agent, subagent_type=同专家)`，若来自子代理（带 `agent_id`）或 `prompt` 为普通自然语言（未含结构化占位），断言**原样放行不改 `prompt`**（放宽猜匹配或允许子代理嵌套改写即红）；若 `session_id` 为另一会话、`cwd` 指向另一项目、`local_id` 不在执行中、或照抄伪代码只带 `type` 缺 `subagent_type`，断言返回 `permissionDecision=deny` 且 `permissionDecisionReason` 指明缺项、stderr 含诊断行、不落事件（静默放行即红）。③处置待提交下调 `pre-tool-use(Agent, subagent_type="triage-analyst")` 带 `forge-dispatch: kind=triage; slug=<slug>; local_id=<local_id>`：断言 `prompt` 改为完整处置提示词、`triage.analyst_dispatched` 落表且重复派发不重复落行，随后 `claim_task` 回执「已派发处置子代理：是」；随后调 `worker-start(triage-analyst)` 断言放行且无 `attempt.agent_type_mismatch`。④匹配 worker 调 `worker-start`：断言 `inject` 为纯任务无关恒定核心纪律、**零 `{...}` 占位变量**（不含简报正文、不含具体任务目录路径与按复杂度选的门禁），且不同复杂度的两张卡收到的 `worker-start` 注入逐字一致、远低于一万字符；恰 1 条在途尝试时 `worker-start(Explore)` 记 `attempt.agent_type_mismatch` 且不注纪律（多条在途尝试时不猜测写事件，仅写 stderr 诊断）；主会话 `stop_task_loop` 解绑后再调 `worker-start(同 agent_id)`，断言仍按 `attempt` 流命中并注入同一份纪律（解绑后注入丢失即红）。⑤多尝试未绑定场景调 `worker-stop` 并给临时 `agent_transcript_path`（首条 user 消息为非简报包装，第 2 条为块数组含 `- TASK_ID: <slug>/<local_id>`），断言精确命中对应未结算尝试并拦停 |
| 会话中途首次 `claim_task` 绑定与不窃取 | ①会话前段仅调 `pre-tool-use`、`create_spec`、`add_tasks` 后调 `stop`，断言返回空（误在 `pre-tool-use` 建绑即红）。②会话 1 调 `claim_task` 命中 `schedule_blocked` / 他人 `concurrency_limit_reached` / 他会话活跃驱动下的 `triage_in_progress` / 既成 `awaiting_human` 后调 `stop`，断言无绑定行且放行（误建绑或抢绑即红）。③空容器或从未开启运行的容器首调 `claim_task` 命中 `no_claimable_tasks`：断言返回内联收尾指引且 `dispatch_events` 无孤立 `run.ended`（写孤立 `run.ended` 即红）。④会话 1 中途改对容器 B 调 `claim_task` 成功后 `stop` 指向 B；会话 2 接管 A 后会话 1 对 A 的 `stop` 放行 |
| `stop` 直接领下一张并原样回执 | ①任务 1 结算后调 `stop`：断言任务 2 已变 `in_progress`、返回 `stop_reason` 与直接调 `render_claim_receipt` 逐字相等（退化为只读一句提示即红）。②不派发任务 2 立即再次调 `stop`：断言命中 `concurrency_limit_reached` 返回空且未领任务 3（同一张任务被拦停两次即红）。③派发任务 2 后在 worker 结算前连续调 `stop` 三次：断言三次均返回空、`dispatch_events` 无新事件（worker 在途被拦停即红） |
| `stop` 非派发回执（`no_claimable_tasks` / `awaiting_human` / `schedule_blocked`） | ①最后一张任务结算后调 `stop`：断言写 `run.ended` + `first-pass-complete` 并拦停一次原样返回内联收尾指引的 `no_claimable_tasks` 回执；立即再次调 `stop` 断言放行。②缓存重放失败新升级 `awaiting_human`：本次 `stop` 拦停一次送出 `awaiting_human` 回执并写 `run.non_progress_stop`；再次 `stop` 断言放行。③改链导致 `schedule_blocked` 同理仅新触发拦一次 |
| 无新进展连续 8 次自兜底与 `continuationActive` | ①Antigravity 连续 3 张任务，第 2、3 次 `Stop` 均带 `continuationActive=true`：断言第 2、3 张任务均正常领出并 `continue+reason`（见 `continuationActive=true` 就一刀切放行即红）。②同一运行内每轮新注入一条不同的 `escalation.opened` 或新的 `schedule.*`（使每轮均为新触发，绕开单次通报去重以实测 8 次上限）：第 1–8 次拦停，第 9 次断言放行；随后产生一次新 `attempt.claimed`（或 `triage.requested`）后跨流归并计数清零、再次可拦 |
| `branch_check_rollback_failed` 独立解除谓词（防误解除与防卡死） | ①构造提交分支校验失败且状态转移也失败（任务留在 `completed`），断言 `escalation.opened(branch_check_rollback_failed)` 落表；②立即调 `claim_task` 与 `task_stats`，断言该待裁决**仍活跃**不被「非 blocked」自动对账误解除（误套受阻自动对账即红）；③通过 `review_task_ac`（met=false）或人工面把任务转离 `completed`（→ `interrupted`），断言写 `escalation.resolved` 且容器恢复可领取（永不解除卡死即红）。对照组：受阻三类待裁决在 `transition_task` 转离 `blocked` 后立即解除 |
| 修正波 `base_wave_seq` 去重与收尾期归属 | 全程使用**固定时钟（同毫秒时间戳）**：一次 `run.opened(base_wave_seq=0)` 内连续触发受阻结算 + 修复成功，断言 `review-wave-1` 恰一行；无可领取任务写 `run.ended` 后收尾期判据复核未达成，断言仍去重不增行；修复卡重开新 `run.opened(base_wave_seq=1)` 后再触发，断言写 `review-wave-2`（用时间戳 `>=` 比较在固定时钟下即红） |
| 并发上限控制、编排门与结算后回调 | ①双连接并发 `claim_task`，B 得 `concurrency_limit_reached`、`in_progress=1`。②建链 [A,B,C] 测三拒绝码与无链放行。③回调注入错误断言结算仍成功且诊断落录 |
| 解绑守护、解绑重连与超时释放（裁决 53、54） | 集成：①绑定并派发 worker 后调 `stop_task_loop`，断言活跃绑定解除、运行与任务状态不变、之后 `hook_stop` 返回空；随后该在途 worker 未结算触发 `worker-stop`，断言**仍被拦停一次**并二次放行写 `attempt.worker_stopped`（误受活跃绑定门禁拦截即红）。②领取任务未派发即 `stop_task_loop`，原会话再调 `claim_task` 断言写 `run.driver_attached` 重新绑定且 `pre-tool-use` 对账通过；同理已解绑容器的 `triage_in_progress` 经 `claim_task` 重绑后可正常派发 `triage-analyst` 与 `submit_triage`（非归属会话 `submit_triage` 报 `ERR_TRIAGE_SESSION_MISMATCH`）。③夹具一次领取后不派发并推进固定时钟超阈值，再 `claim_task`，断言任务回到领取前状态、`attempt` 流有 `attempt.released`、并发名额释放 |
| 处置待提交、计次与超限 | ①受阻任务 `claim_task` → `triage_required` 写 `triage.requested`（不写盘）；再 `claim_task` → `triage_in_progress`。②无关 `update_task` 后仍待提交。③提交 3 次不合格后第 4 次报 `ERR_TRIAGE_ATTEMPTS_EXCEEDED`、任务保持 `blocked` 且 `escalation.opened` 恰一行；再 `claim_task` 返回 `awaiting_human`。④人工 `transition_task` 转离 `blocked` 后解除 |
| worker 未结算只拦一次与会话缺席拒 | ①首次未结算 `worker-stop` 拦停并写 `attempt.submit_reminded`；第二次放行并写 `attempt.worker_stopped(settled=false, exited_without_submit=true)`。②五个依赖身份的写工具——`claim_task`、`stop_task_loop`、`submit_triage`、`submit_task`、`review_task_ac`——缺会话参数均报 `ERR_SESSION_CONTEXT_MISSING` 且零落库；编排链与只读工具照常执行 |

## 6. 真机清单

**环境**：本机 Claude Code 2.1.346 以上，交互式终端会话，真实共库 `forge.db`；测试项目用 `.forge/tmp/` 一次性目录，项目键独立。证据落 `.forge/probes/task-dispatch/`，不进门禁。

**Claude Code 真机取证（目标 10 与 3.6 第 1、4、7 项）**：

| # | 真机项 | 对应 3.6 / 目标 10 | 备注 |
|---|---|---|---|
| R0 | 3.6 第 1 项：command 型 `PreToolUse` 的 `updatedInput` 对 MCP 工具生效、子代理调用也触发 | 已在 `.forge/spikes/claude-hook-updated-input/README.md` 核实 | 直接归档入证据，不重跑 |
| R1 | 3.6 第 7 项：command 型 `PreToolUse` 对内置 `Agent` 工具返回 `permissionDecision: allow` + `updatedInput.prompt` 生效且四权限模式（含 `auto`）全过、14.8k 无截断、与 `SubagentStart` 双通道并存 | 已在 `.forge/spikes/claude-hook-agent-prompt/README.md` 核实；目标 10 第 3、11 条 | 直接归档入证据，不重跑；实现须保留 `run_in_background` 等未改字段并同返 `permissionDecision: allow` |
| R2 | 同一会话前半段普通对话结束响应 `Stop` 零输出；中途首次调 `claim_task` 绑定会话并完成任务 1 领取→派发→提交；主 agent 结束本轮由 `Stop` 自动领出任务 2 并原样返回 `claim_task` 回执，主 agent 直接派发第二个 worker | 目标 10 第 1、6 条 | 核心端到端链路 |
| R3 | `dispatch_events` 与内核领取行记到 `claude-code:<会话号>` | 目标 10 第 2 条 | 只断言工具调用与落库事实 |
| R4 | worker 系统提示复述注入的恒定工作纪律（不含简报、目录实值与本档门禁），首条 prompt 复述完整简报（含 `TASK_DIR` 与本档质量门禁） | 目标 10 第 3 条 | fake/冒烟不算交付 |
| R5 | worker 未结算即停被拦一次；第二次停止被放行且不再继续 | 目标 10 第 4–5 条 | |
| R6 | 三张依赖任务依次完成、`in_progress ≤ 1`；最后一张完成后 `Stop` 内联送收尾指引并解绑，收口完成后停止不再拦停 | 目标 10 第 6–7 条 | |
| R7 | 第二会话并发领取同一容器，`in_progress ≤ 1` | 目标 10 第 8 条 | |
| R8 | 未安装专家改派通用 worker 被认作 worker 并拿到系统纪律与首条简报 | 目标 10 第 9 条 | |
| R9 | dsh 侧 `list_tasks` 读到调度完成的任务，且 `task_records` 无外域 verb 污染 | 目标 10 第 10 条 | 共库两侧对照 |
| R10 | git 提交分支校验真子进程 | 目标 5 提交分支校验黑盒面 | 假执行器全绿不算交付 |
| R11 | 3.6 第 4 项：定义文件 `tools` 能否写 MCP 工具名 | 目标 10 第 11 条 | 核实不到则 worker 面由内核调用者类别校验守住 |

**须 Antigravity 真机、本期不取证（裁决 40，环境问题非欠账）**：3.6 第 2、3、5、6 项的真机补验归能力管理节点；目标 10 最后一条由集成临时 HOME 与 §2/§4 的归一、渲染与冒烟测试收口。

## 7. 与内核测试策略的衔接

- **共享点唯一**：若两侧共享建库/建卡助手，抽到 `crates/forge-task/tests/fixture/`，仅共享建库与建卡，不共享断言与谓词语义。
- **边界**：内核用恒真/恒假谓词测领取决词语义，调度侧用真实并发上限谓词经双连接并发覆盖；内核测回调调用时机与失败不回滚，调度侧测回调五步业务。

## 8. 预算与实现顺序

| 目标 | 用例量级 | 优先级 | 要点 |
|---|---|---|---|
| 1 步进领取 | 24–28 | P0 | 选取序各一正例；简报与单源回执渲染单元穷举；零生成文件与空容器孤立 `run.ended` 防护必测 |
| 2 调度状态、会话绑定与尝试 | 12–15 | P0 | 单表 DDL/约束/索引/触发器 + 首次绑定/不窃取/切换/接管 + `EXPLAIN QUERY PLAN` 断言 |
| 3 身份寻址 | 8–10 | P0 | 缺席拒五写工具共用夹具；寻址两级各一 |
| 4 hook 入口集 | 28–34 | P0 | `PreToolUse` 改写 `Agent`/`invoke_subagent` 首条 prompt + `worker-start` 系统提示纪律与 `triage-analyst` 放行 + `stop` 共享 `claim_step` 七态 + 防死循环 8 次与 `continuationActive` + 每宿主每入口冒烟 |
| 5 结算后处理 | 16–18 | P0 | 联动递进夹具；`base_wave_seq` 固定时钟去重；`branch_check_rollback_failed` 独立解除反例 |
| 6 编排链 | 9–11 | P1 | 折叠与门判定单元大头，集成留持久与收口 |
| 7 阻塞处置 | 18–20 | P0/P1 | 待提交与计次矩阵单元穷举，集成留执行与重放 |
| 8 进度、待裁决与查询 | 8–10 | P1 | 场景码与按 kind 解除谓词 + 飞轮落库 + `query_task` 完整简报兜底 |
| 9 纪律分发 | 5–6 单元 + 4–5 安装 | P2 | 系统纪律合成 + 首条简报合成 + 技能与资产落盘 |
| 10 真机 | 主链 + 专项 + R11 | P0（交付门） | R0、R1 已真机核实归档（分见 `.forge/spikes/claude-hook-updated-input/README.md` 与 `.forge/spikes/claude-hook-agent-prompt/README.md`）；Antigravity 真机零条 |

**实现顺序建议**：

1. **先落单表骨架与目录键**：`migrations.rs`（`dispatch_events` 单表 + 3 索引 + 2 触发器）+ `events.rs` + `errors.rs` + `forge_dirs` 补 `task_loop.runtime_dir` / `task_loop.task_dir`；完成目标 2 地基与 `EXPLAIN QUERY PLAN` 断言。
2. **纯函数面契约测试先行**：六流折叠、编排门、待提交与计次、纯内存简报/处置提示词/内联收尾指引合成、单源 `render_claim_receipt`、`base_wave_seq` 波次去重、hook 归一与两组渲染、系统提示纪律合成。
3. **步进内核与首次绑定**：改造 `forge-task` 并发上限谓词与错误码（裁决 42）→ 实现 `claim_step`（含首次绑定、并发上限控制、空容器防护）→ `triage` 与 `submit_triage` → 结算后处理五步（含 `branch_check_rollback_failed` 独立解除）。
4. **双通道 hook 管线与 MCP 面**：`PreToolUse` 会话并入 + `Agent`/`invoke_subagent` 首条 prompt 改写 → `worker-start` 系统提示纪律注入 → `stop` 复用 `claim_step` 与 `render_claim_receipt` → 集成反例 → 真子进程冒烟 → rmcp 契约（含 `query_task` 完整简报）→ 安装面。
5. **真机取证收口**：R0、R1 已由前置 spike 核实直接归档；按 §6 执行 R2–R11，证据落 `.forge/probes/task-dispatch/`。
