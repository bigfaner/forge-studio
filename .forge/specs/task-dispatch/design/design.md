# task-dispatch 设计

> 依据：[../spec.md](../spec.md)（已批准）。档位 internal-api + public-api + function。
> 配套：[api-usage.md](api-usage.md)（六个工具、四个 hook 入口、七种回执的使用说明）、[test-strategy.md](test-strategy.md)（测试策略）。
> 上游内核及其接口：[../../task-kernel/design/design.md](../../task-kernel/design/design.md) 第 3 节。

## 1. 结构

`DispatchService` 是唯一入口，持共享库连接、时钟、命令执行器、并发配置，以及对 `forge-task` 与 `forge-spec` 的直接装配。领域层只出结构化枚举（`ClaimReceipt`、`HookOutcome`）；`claim_task` 的回执文本由 `forge-mcp` 单源渲染，`forge hook stop` 复用同一份渲染函数，再由 `forge-cli` 的渲染层按宿主包装成 JSON。Studio 不生成简报、处置提示词或收尾指引文件：`brief.rs` 在内存中实时合成文本，经 `PreToolUse` 改写为子代理首条 prompt 或内联进 `no_claimable_tasks` 回执（裁决 51）。

```mermaid
flowchart TB
    subgraph cli["forge-cli"]
        hook["hook/normalize.rs · hook/render.rs<br/>forge hook 入口 --agent claude|agy<br/>四个入口：读 stdin → 调内核 → 按宿主渲染"]
    end
    mcp["forge-mcp<br/>六个工具 · 单源 render_claim_receipt"]
    hook -->|"stop 复用同一回执渲染"| mcp
    hook --> guards["hook 内核<br/>PreToolUse 会话与首条 prompt 改写<br/>启动系统提示纪律 · worker 停拦 · stop"]
    mcp --> claim["claim.rs<br/>六步判定序 + 首次绑定"]
    guards --> claim
    guards --> brief["brief.rs（纯内存合成）<br/>简报 · 处置提示词 · 内联收尾指引"]
    claim --> slot["concurrency.rs<br/>并发上限谓词（带连接）"]
    claim --> sched["schedule.rs<br/>编排门"]
    claim --> triage["triage.rs<br/>处置与待提交推导"]
    claim --> kern["forge-task::claim"]
    claim --> ev["events.rs<br/>单表追加与按流索引查询"]
    claim --> fold["runs.rs · attempts.rs · escalations.rs · progress.rs"]
    claim --> brief
    guards --> ev
    guards --> fold
    sub["submit_task"] --> settle["settle.rs<br/>实现 SettleHook"]
    settle --> link["linkage.rs<br/>规格联动"]
    settle --> ev
    triage --> ev
    ev --- db[("单表 dispatch_events<br/>域锚 forge-studio")]
```

hook 子命令与 MCP 服务是两个进程，通过同一开库路径（`forge-db` WAL + 5 秒忙等待）访问同一库文件；hook 写入路径全部走 `BEGIN IMMEDIATE` 短事务，并发安全。

| 文件 | 职责 |
|---|---|
| `crates/forge-dispatch/src/lib.rs`、`errors.rs` | `DispatchService` 外观与 typed 错误码，错误码映射到回执种类 |
| `crates/forge-dispatch/src/migrations.rs`、`events.rs` | `forge-studio` 域 v1 迁移（唯一一张表 `dispatch_events` + 3 索引 + 2 触发器）；单表追加与按作用域/会话/实体索引查询 |
| `crates/forge-dispatch/src/claim.rs`、`concurrency.rs` | `claim_step` 六步判定序、首次 `claim_task` 绑定会话与 task-loop、并发上限谓词工厂 |
| `crates/forge-dispatch/src/runs.rs`、`attempts.rs`、`escalations.rs`、`progress.rs` | 纯函数事件折叠：运行与活跃会话绑定、尝试生命周期、按任务待裁决出现与按 kind 解除、迁入场景码进度时间线 |
| `crates/forge-dispatch/src/schedule.rs` | `schedule` 流事件追加与折叠，编排门判定是纯函数 |
| `crates/forge-dispatch/src/triage.rs` | `triage` 流待提交推导、决策校验与执行、计次与缓存重放；超限/升级保持受阻态并写 `escalation.opened`（裁决 44） |
| `crates/forge-dispatch/src/brief.rs` | 简报、处置提示词、内联收尾指引的确定性纯内存合成（仅在存在历史 `resume.md` 时只读该文件，不向磁盘写生成文件） |
| `crates/forge-dispatch/src/settle.rs`、`linkage.rs` | 结算后处理五步（实现 `SettleHook`）；规格域目标与规格联动 |
| `crates/forge-infra/src/forge_dirs/mod.rs`（改） | 补齐 `task_loop.runtime_dir` 与 `task_loop.task_dir` 目录键注册，供 `resume.md` 只读探查与结算报告回收单源解析 |
| `crates/forge-task/src/claim.rs`、`errors.rs`（改） | 领取谓词改成带 `&Connection`、可返错的形状（同 `requeue` 占用谓词）；新增谓词拒绝专用错误变体（裁决 42） |
| `crates/forge-mcp/src/tools/{claim,triage,schedule}_tools.rs` | 六个对外工具（含 `stop_task_loop`）与单源 `render_claim_receipt` |
| `crates/forge-mcp/src/tools/task_settle_tools.rs`、`task_transition_tools.rs`、`task_query_tools.rs`、`db.rs`（改） | `submit_task` 接 `SettleHook` 并更新面向 worker 的回执指引（汇报摘要即结束，blocked 由处置流程决定）；`transition_task`（转离 `blocked`）与 `review_task_ac`（转离 `completed`）路由后处理写 `escalation.resolved`；`query_task` 以可选参数 `include_brief`（缺省 `false`，不传时输出不变）控制输出完整 `brief`/`scope`/`context`，作 3.6 第 7 项降级兜底；`open_forge_db` 追加 `forge-studio` 迁移链 |
| `crates/forge-cli/src/hook/{normalize,render}.rs` | 宿主输入归一（无判定）与按宿主 JSON 渲染（Claude Code / Antigravity），`stop` 复用 `forge-mcp` 的 `render_claim_receipt` |
| `crates/forge-cli/src/install/mcpjson.rs`、`install/hooks.rs`、`install/mod.rs`（改） | Antigravity eager 工具清单补全、两宿主 hook 配置写入与摘除（Claude `PreToolUse` 匹配 `mcp__forge__\|^Agent$\|^Task$`）、调度与结算技能登记 |

---

## 2. 数据设计（唯一一张表 `dispatch_events`）

调度域在域锚 `forge-studio`（`STUDIO_DOMAIN = "forge-studio"`，`STUDIO_VERSION_CEILING = 1`）下**只新增一张只追加事件表 `dispatch_events`**（裁决 48）。

- 不修改 `task-loop`、`spec`、`knowledge`、`project` 四个 dsh 域的任何表结构与版本号。
- 不向内核 `task_records` 写任何调度域专有 verb；内核 `task_tasks`、`task_records`、`task_settlements`、`task_checkpoints` 仅按原有内核语义只读或经 `forge-task` 公开动词写入。

### 2.1 完整 DDL（迁移 v1，6 条语句）

```sql
CREATE TABLE dispatch_events (
    seq          INTEGER PRIMARY KEY,
    id           TEXT NOT NULL UNIQUE,
    project_key  TEXT NOT NULL,
    slug         TEXT,
    stream       TEXT NOT NULL
                 CONSTRAINT ck_dispatch_events_stream CHECK (stream IN (
                   'run', 'attempt', 'triage', 'schedule', 'progress', 'escalation'
                 )),
    event_type   TEXT NOT NULL,
    entity_id    TEXT,
    session_id   TEXT,
    payload_json TEXT NOT NULL DEFAULT '{}'
                 CONSTRAINT ck_dispatch_events_payload CHECK (json_valid(payload_json)),
    created_at   TEXT NOT NULL,
    CONSTRAINT ck_dispatch_events_slug CHECK (
      (stream = 'schedule' AND slug IS NULL)
      OR (stream <> 'schedule' AND slug IS NOT NULL AND length(slug) > 0)
    )
);

CREATE INDEX idx_dispatch_events_scope
    ON dispatch_events(project_key, stream, slug, seq);

CREATE INDEX idx_dispatch_events_session
    ON dispatch_events(session_id, stream, seq)
    WHERE session_id IS NOT NULL;

CREATE INDEX idx_dispatch_events_entity
    ON dispatch_events(project_key, stream, entity_id, seq)
    WHERE entity_id IS NOT NULL;

CREATE TRIGGER trg_dispatch_events_no_update BEFORE UPDATE ON dispatch_events
BEGIN SELECT RAISE(ABORT, 'dispatch_events: append-only violation (update)'); END;

CREATE TRIGGER trg_dispatch_events_no_delete BEFORE DELETE ON dispatch_events
BEGIN SELECT RAISE(ABORT, 'dispatch_events: append-only violation (delete)'); END;
```

### 2.2 列与约束说明

| 列 | 类型与约束 | 说明 |
|---|---|---|
| `seq` | `INTEGER PRIMARY KEY` | SQLite 64 位单调 rowid 别名；配合禁删触发器永不复用且不生成隐藏 `sqlite_sequence` 表。确保固定时钟测试下同时间戳事件的全局确定性排序 |
| `id` | `TEXT NOT NULL UNIQUE` | UUID v4，对外事件唯一标识（SQLite 会为其建隐式 `sqlite_autoindex_dispatch_events_1`） |
| `project_key` | `TEXT NOT NULL` | 行级项目归属键（`名@哈希`），口径与 `task_tasks.project_key` 一致 |
| `slug` | `TEXT`（`ck_dispatch_events_slug`） | 容器 slug；仅 `stream = 'schedule'`（项目级编排链）恒为 `NULL`，其余五流恒为非空串 |
| `stream` | `TEXT NOT NULL`（CHECK 六值） | 封闭六条业务流：`run` / `attempt` / `triage` / `schedule` / `progress` / `escalation` |
| `event_type` | `TEXT NOT NULL` | 流内事件类型，Rust 枚举封闭校验（DDL 不锁死枚举以便未来只追加新事件类型而免表重建） |
| `entity_id` | `TEXT`（可空） | 流内主实体锚：`run`→`run_id`、`attempt`→`attempt_id`、`triage`→`task_id`、`schedule`→`chain_id`、`progress`→`task_id?`、`escalation`→`"{kind}:{task_id}"` |
| `session_id` | `TEXT`（可空） | 带 agent 前缀的会话号（`claude-code:<id>` 或 `agy:<id>`）；无会话写入路径（编排链工具、飞轮指标、人工解除）置 `NULL` |
| `payload_json` | `TEXT NOT NULL DEFAULT '{}'`（`json_valid`） | 结构化事件载荷，按 `event_type` 强类型反序列化 |
| `created_at` | `TEXT NOT NULL` | UTC RFC3339 毫秒时间戳（`YYYY-MM-DDTHH:MM:SS.sssZ`），与 `forge-task` 同格式 |

### 2.3 六条流的 `event_type` 与 `payload_json` 契约

#### 流 1：`run`（调度运行 · 会话↔task-loop 绑定 · 驱动历史 · 无进展计数 · 飞轮指标）

`slug` = 容器 slug，`entity_id` = `run_id`（每次开启/重开生成新 UUID），`session_id` = 触发会话号（`run.flywheel_recorded` 可空）。

| `event_type` | 写入点 | `payload_json` 字段 | 说明 |
|---|---|---|---|
| `run.opened` | 首次 `claim_task` 或已结束运行重开，且成功进入调度（`claimed` / `triage_required`） | `{"agent":"claude-code\|agy","reopen":bool,"base_wave_seq":u32}` | 开启运行并**绑定 `session_id ↔ (project_key, slug)`**；`base_wave_seq` 为写入瞬间 `task_checkpoints` 中本容器已有最大 `review-wave-N` 波次号（无则 0），作整数修正波去重基准 |
| `run.driver_attached` | 运行未结束，新会话调 `claim_task` 成功进入调度（`claimed` / `triage_required`） | `{"agent":"claude-code\|agy"}` | 切换容器的活跃驱动会话（原会话 `Stop` 不再命中本容器）；驱动历史只追加 |
| `run.driver_detached` | 主会话调 `stop_task_loop`（裁决 53） | `{"agent":"claude-code\|agy","reason":"..."}` | 只解绑，不结束运行、不动任务与并发名额 |
| `run.ended` | 容器存在未结束运行且 `claim_step` 判定 `no_claimable_tasks` | `{"reason":"no_claimable_tasks"}` | 结束本次运行并**解除活跃会话绑定**；从未开启运行的容器不写本事件 |
| `run.non_progress_stop` | `hook_stop` 在无新任务/新处置推进时触发拦停（新触发的 `awaiting_human` / `schedule_blocked`） | `{"agent":"claude-code\|agy","reason_kind":"awaiting_human\|schedule_blocked"}` | 记录无进展连续拦停，作同运行连续 8 次自兜底计数与单次通报去重锚 |
| `run.flywheel_recorded` | `record_impl_checkpoint(retro-done)` 路由后处理 | `{"first_pass_rate":f64,"rework_ratio":f64,"review_waves":u32,"fix_density":f64}` | 持久化容器收尾四项飞轮指标 |

#### 流 2：`attempt`（尝试记录生命周期与异常标记）

`slug` = 容器 slug，`entity_id` = `attempt_id`（UUID），`session_id` = 主会话带前缀标识。

| `event_type` | 写入点 | `payload_json` 字段 | 说明 |
|---|---|---|---|
| `attempt.claimed` | `forge-task::claim` 成功后 | `{"run_id":"...","task_id":"...","local_id":"...","attempt_seq":u32,"expert":"..."}` | 开启尝试（不写简报文件） |
| `attempt.expected_type` | Antigravity `PreToolUse` 拦到 `invoke_subagent`，按结构化占位 `slug`/`local_id` + 内置 `cwd` + `session_id` 对账命中执行中尝试时 | `{"task_id":"...","expected_types":["..."]}` | 记录期望派发子代理类型（`Subagents[].TypeName`）；结构化占位缺失或对账未命中时不落本事件 |
| `attempt.worker_started` | `hook_worker_start` 命中活跃容器内匹配类型的在途尝试，且该类型未启动在途尝试恰有 1 条时 | `{"task_id":"...","worker_agent_id":"...","agent_type":"...","matched_generic":bool}` | 绑定子代理标识与启动时间；同尝试重复触发（如压缩后）幂等返回相同恒定系统提示纪律，折叠取最早启动时间；多条同类型未启动尝试并发竞争时不猜测写入 |
| `attempt.agent_type_mismatch` | 容器恰有 1 条在途尝试，且 `hook_worker_start` 收到的子代理类型既不匹配该尝试的专家/通用 worker，也不是处置待提交时的 `triage-analyst`（多条在途尝试并存时不猜测归属，仅写 stderr 诊断） | `{"task_id":"...","worker_agent_id":"...","actual_agent_type":"..."}` | 记子代理类型不匹配/偏差，不注入纪律 |
| `attempt.submit_reminded` | `hook_worker_stop`（或 Agy worker `Stop`）首次拦停未结算 worker（直接查 `attempt` 流，不依赖活跃绑定；按 `agent_id` 定位，Claude Code 多尝试未绑定时扫描 `agent_transcript_path` 前若干条 user 消息中的 `TASK_ID`） | `{"task_id":"...","worker_agent_id":"..."}` | 标「已拦停一次」 |
| `attempt.worker_stopped` | worker 结束（已结算放行，或第二次未结算停止放行；定位规则同 `attempt.submit_reminded`） | `{"task_id":"...","worker_agent_id":"...","settled":bool,"exited_without_submit":bool}` | 记 worker 结束时间；`exited_without_submit=true` 标未结算退出 |
| `attempt.settled` | `submit_task` 的 `SettleHook` | `{"task_id":"...","local_id":"...","terminal_status":"completed\|blocked"}` | 封口该次尝试终态 |
| `attempt.stalled` | 执行超时 / 领取后超时未启动超阈值巡检（同 `attempt_id` + `kind` 去重仅记一次） | `{"task_id":"...","kind":"dispatch_timeout\|execution_timeout","elapsed_secs":u64}` | 标记超时告警，不改任务状态 |
| `attempt.released` | 当前执行尝试超时未启动，下一次步进经内核认领退回（裁决 54）；或任务离开进行中态后重领时封口同任务旧未封口尝试 | `{"task_id":"...","local_id":"...","reason":"dispatch_timeout\|task_left_in_progress"}` | 任务回到领取前状态，并发名额释放 |

#### 流 3：`triage`（阻塞处置簿）

`slug` = 容器 slug，`entity_id` = `task_id`（受阻任务 UUID），`session_id` = 调用会话号。

| `event_type` | 写入点 | `payload_json` 字段 | 说明 |
|---|---|---|---|
| `triage.requested` | `claim_step` 命中受阻且无活后继、无缓存、未发起处置 | `{"run_id":"...","local_id":"...","blocked_at":"..."}` | 锚定内核 `last_blocked_at`，进入待提交（不写提示词文件；`run_id` 供跨流进展归并） |
| `triage.analyst_dispatched` | `hook_pre_tool_use` 的 `triage` 支路改写 `triage-analyst` 首条 prompt 时（幂等，同 `run_id` 内只落一行） | `{"run_id":"...","local_id":"...","session_id":"..."}` | 标记处置子代理已派发；`triage_in_progress` 回执据此区分「等待」与「重派」 |
| `triage.submitted` | 每次 `submit_triage` 调用（成功、报告不合格、执行失败、超限均落行） | `{"local_id":"...","action":"add-fix\|split-remainder\|wait-external\|escalate\|null","decision":{...},"report_digest":"...","outcome":"applied\|report_invalid\|exec_failed\|over_limit","counted":bool,"cached":bool,"since_settlement_id":"...\|null","error_code":"...\|null","escalation_note":"...\|null"}` | 终结处置待提交状态；`counted=true` 计入自 `since_settlement_id` 起最多 3 次上限；`cached=true` 留待下次步进重放 |
| `triage.cache_replayed` | `claim_step` 重放缓存决策 | `{"local_id":"...","action":"...","outcome":"applied\|escalated","error_code":"...\|null"}` | 记录重放结果；再败则紧接落 `escalation.opened` 升级待裁决 |

#### 流 4：`schedule`（项目级编排链）

`slug` = `NULL`，`entity_id` = `chain_id`（UUID），`session_id` = `NULL`。

| `event_type` | 写入点 | `payload_json` 字段 | 说明 |
|---|---|---|---|
| `schedule.created` | `create_schedule` | `{"slugs":["a","b","c"]}` | 建开链，替换同项目既有开链 |
| `schedule.updated` | `update_schedule` | `{"append":["d"],"remove":["b"]}` | 增删节点，已完成节点清单自动收敛到新清单内 |
| `schedule.node_done` | `record_impl_checkpoint(retro-done)` 路由后处理 | `{"slug":"a"}` | 节点完成（幂等） |
| `schedule.stopped` | `stop_schedule` 或末节点完成自动关链 | `{"reason":"...","auto_completed":bool}` | 关闭当前开链 |

#### 流 5：`progress`（迁入场景码进度时间线）

`slug` = 容器 slug，`entity_id` = `task_id`（容器级事件置 `NULL`），`session_id` = 触发会话号（可空）。

| `event_type` | 写入点 | `payload_json` 字段 | 说明 |
|---|---|---|---|
| 迁入场景码（封闭词表，见 [spec.md 3.2](../spec.md)） | 领取、worker 启停、结算、处置、收口 | `{"verb":"...","status":"...","local_id":"...\|null","counts":{"pending":u32,"in_progress":u32,"completed":u32,"blocked":u32}}` | 子代理类型不匹配、超时告警、被拦三类标记不进本流（裁决 37） |

#### 流 6：`escalation`（按任务待裁决出现与按 kind 解除）

`slug` = 容器 slug，`entity_id` = `"{kind}:{task_id}"`（去重主键），`session_id` = 可空。

| `event_type` | 写入点 | `payload_json` 字段 | 说明 |
|---|---|---|---|
| `escalation.opened` | 处置超限、escalate、缓存重放再败、提交分支校验且状态转移失败 | `{"kind":"triage_over_limit\|escalated\|triage_replay_failed\|branch_check_rollback_failed","task_id":"...","local_id":"...","detail":"..."}` | 写前在 `BEGIN IMMEDIATE` 事务内走 `idx_dispatch_events_entity` 查同 `entity_id` 最新行（`ORDER BY seq DESC LIMIT 1`），已为 `escalation.opened` 则幂等跳过 |
| `escalation.resolved` | 路由后处理或读侧对账（按 kind 区分解除谓词，见 2.4 第 5 条） | `{"kind":"...","task_id":"...","local_id":"...","reason":"..."}` | 解除待裁决，保留完整出现与解除时间 |

### 2.4 热路径索引与读侧折叠规则

单流查询全部命中三个复合索引（无 `SCAN dispatch_events`）；涉及多流联合计算（如无进展连续拦停计数）一律**按流各自走索引查出后在 Rust 层按全局 `seq` 归并**，禁止跨流单条无索引扫描：

1. **三类 hook 的精确寻址与反查规则**：
   - **`PreToolUse`（派发工具支路，主会话发起 + 严格模式四重校验）**：先校验主会话发起（Claude 无 `agent_id`、Agy `rootConversationId == conversationId`），再从 `prompt` / `Subagents[].Prompt` 严格解析结构化占位 `forge-dispatch: kind=(task|triage); slug=<slug>; local_id=<local_id>`，以事件内置 `cwd` 解析 `project_key`，直接走 `idx_dispatch_events_scope` 折叠 `(project_key, slug)` 的 `run` 流完成 `session_id` 对账（未 `run.ended` 且活跃驱动 == 本带前缀 `session_id`），再按 `local_id` 精确查 `attempt` 流（要求 `attempt.session_id == 本 session_id` 且 `task_status == 'in_progress'`）或 `triage` 流（要求处于处置待提交，以容器当前活跃驱动对账；命中时落 `triage.analyst_dispatched`），最后核对子代理类型。不带 `forge-dispatch:` 前缀的调用一律原样放行；带前缀但任一步对账或类型核验失败时**拒绝本次工具调用并把原因给模型**（Claude `permissionDecision: "deny"` + `permissionDecisionReason`，Agy `decision: "deny"` + `reason`），同时向 stderr 写结构化诊断行——带前缀的调用只可能是冲调度来的，放行只会让 worker 拿着占位原文空转。
   - **`worker-start`（会话活跃绑定反查，失败时回落 `attempt` 流）**：先走 `idx_dispatch_events_session` 查 `WHERE session_id = ?1 AND stream = 'run' AND event_type IN ('run.opened', 'run.driver_attached')` 按 `seq DESC` 去重得候选 `(project_key, slug)` 列表；对首个候选走 `idx_dispatch_events_scope` 折叠 `run` 流验证未 `run.ended` 且活跃驱动仍等于 `?1`，命中即取该容器在途尝试集合。无活跃绑定（含主会话已 `stop_task_loop` 解绑）时回落 `attempt` 流：按 `(session_id, agent_id)` 找已绑定且未结束的尝试，找到就照常注入恒定纪律（压缩重注不丢）；两处都无命中则放行 `{}`。
   - **`stop`（会话活跃绑定反查）**：同上反查；无活跃绑定或无会话号时放行 `{}`。输入 `terminationReason == "MAX_FORCED_INVOCATIONS"`（Antigravity 宿主强制结束）时向 stderr 写结构化诊断行，不改变放行判定、不落事件。
   - **`worker-stop`（直接走 `attempt` 流，不依赖 `run` 流活跃绑定）**：确保主会话调 `stop_task_loop` 解绑后，已在运行的 worker 结束时仍会被正常拦停未结算并记 `attempt.worker_stopped`。优先走 `idx_dispatch_events_session`（`stream = 'attempt' AND session_id = ?1`）按 `worker_agent_id == agent_id` 精确匹配未结束尝试；Claude Code 多尝试未在 `worker-start` 绑定时，扫描 `agent_transcript_path` 前若干条 user 消息（兼容块数组与 `- ` 前缀）匹配 `TASK_ID: <slug>/<local_id>`，再结合 `cwd` 算出的 `project_key` 走 `idx_dispatch_events_scope` 精确定位对应尝试。
2. **当前执行尝试折叠与 `attempt_seq` 推导（`attempts.rs`）**：
   - 走 `idx_dispatch_events_scope` 顺序折叠容器 `attempt` 流，按 `entity_id` 聚合为 `AttemptRecord`；同一 `task_id` 的历史尝试数直接从该容器折叠切片计数 `+ 1` 得 `attempt_seq`。
   - **交叉核对内核现态**：仅当 `attempt.terminal_status.is_none()` 且对应 `task_tasks.task_status = 'in_progress'` 时判为当前执行尝试，避免人工 `transition_task` 转中断后产生陈旧执行中误判。
3. **处置待提交与计次折叠（`triage.rs`）**：
   - 单任务走 `idx_dispatch_events_entity` 顺序读该 `task_id` 的 `triage` 流（容器级查处置待提交任务走 `idx_dispatch_events_scope`）。
   - 处置待提交 ⟺ 最新事件为 `triage.requested` 且 `payload.blocked_at == last_blocked_at` 且任务仍处 `blocked`（无关字段改动不改 `last_blocked_at`，固定时钟同时间戳也无歧义）。
   - 计次 = `since_settlement_id == latest_success_settlement_id` 且 `counted == true` 的 `triage.submitted` 条数。
4. **编排链折叠（`schedule.rs`）**：
   - 走 `idx_dispatch_events_scope` 读 `WHERE project_key = ?1 AND stream = 'schedule' AND slug IS NULL ORDER BY seq ASC`，按 dsh `projection.ts` 同构折叠；编排门判定是纯函数。
5. **待裁决按 `kind` 精确解除与写前查重（`escalations.rs`）**：
   - 写前查重走 `idx_dispatch_events_entity`：`WHERE project_key = ?1 AND stream = 'escalation' AND entity_id = ?2 ORDER BY seq DESC LIMIT 1`。
   - 读侧折叠走 `idx_dispatch_events_scope`，按 `kind` 分两组解除谓词（核对自 `crates/forge-task/src/machines.rs:153,208`：`tool` 面对 `Completed` 无出边，仅 `program` 面的 `review_task_ac` 与 `human` 面支持 `Completed → Interrupted`）：
     - **受阻三类**（`triage_over_limit`、`escalated`、`triage_replay_failed`）：解除条件 = `task_tasks.task_status != 'blocked'`；`transition_task` 转离受阻态的路由后处理立即写 `escalation.resolved`，读侧同样按此条件自动对账（防 dsh 侧人工解阻遗留陈旧待裁决）。
     - **提交分支校验转移失败**（`branch_check_rollback_failed`）：**显式排除出受阻态自动对账**；解除条件 = `task_tasks.task_status != 'completed'`（`review_task_ac` 未达成转已中断的路由后处理立即写 `escalation.resolved`，人工面在看板/dsh 转离 `completed` 后读侧同样按此条件自动对账）。
6. **无新进展连续拦停计数（跨流归并）**：
   - 分别走 `idx_dispatch_events_scope` 读取当前容器最新 `run.opened`（记其 `seq_open`）、最新 `attempt.claimed`（记 `seq_claim`）、最新 `triage.requested`（记 `seq_triage`），取 `last_progress_seq = max(seq_open, seq_claim, seq_triage)`；再在已读出的 `run` 流切片中统计 `seq > last_progress_seq` 的 `run.non_progress_stop` 行数。全程仅走单流索引，零跨流扫描。

---

## 3. 整体派发流程、步进内核与双通道注入

`claim_task` MCP 工具与 `forge hook stop` 不经 MCP 互调：两者在进程内共享同一个领域入口 `DispatchService::claim_step` 与同一个回执渲染函数 `render_claim_receipt`。

### 3.0 全链路九节点流程与职责边界

```mermaid
flowchart TB
    subgraph Entry["两条入口共享同一个 claim_step 内核（不经 MCP 互调）"]
        M_FIRST["② MCP claim_task(slug)<br/>主 agent 首次发起 / 返工重开<br/>携带 slug → 建立会话绑定"]
        H_STOP["⑨ forge hook stop (Stop)<br/>主 agent 结束本轮自动触发<br/>按 session_id 反查绑定容器"]
        UNB["中途暂离：MCP stop_task_loop<br/>写 run.driver_detached 解绑<br/>（不动运行与并发名额）"]
        KERNEL["共享核心：DispatchService::claim_step<br/>+ render_claim_receipt<br/>（先退回超时未启动尝试 → 判定 → 原子抢占任务 → 记 dispatch_events → 渲染极简回执）"]
        M_FIRST --> KERNEL
        H_STOP -->|"有活跃绑定"| KERNEL
        H_STOP -->|"无绑定 / 已 stop_task_loop / 并发已满 / 待提交"| ALLOW["放行（正常结束）"]
        UNB -.->|"此后 Stop 不再触发"| ALLOW
    end

    KERNEL -->|"claimed / triage_required<br/>（极简回执：taskId + 伪代码 Agent(type, prompt)，零简报正文）"| MAIN["③ 主 agent<br/>按技能映射调用本宿主派发工具<br/>prompt = forge-dispatch: kind=task|triage; slug=&lt;slug&gt;; local_id=&lt;local_id&gt;"]
    KERNEL -->|"no_claimable_tasks<br/>（写 run.ended 解绑 · 拦停一次）"| CLOSE["收尾流程<br/>review_task_ac → 有修复卡回 ② → retro-done"]

    MAIN --> H_PRE_DISP["④ forge hook pre-tool-use (PreToolUse)<br/>严格解析 slug/local_id + 内置 cwd + session_id 对账<br/>现拼任务专属首条 prompt（简报 + TASK_DIR + 本档门禁 / 处置提示词）"]
    H_PRE_DISP --> H_START["⑤ forge hook worker-start<br/>(SubagentStart / SessionStart)<br/>向系统提示注入纯任务无关恒定纪律：<br/>核心段八节（零占位变量）+ submit-task 指引"]
    H_START --> WORKER["⑥ worker 原生 subagent<br/>按首条 prompt 简报/目录/门禁编码、核查 AC<br/>按需加载 submit-task 技能"]

    WORKER -->|"正常收尾"| SUBMIT["⑦ MCP submit_task<br/>内核四道门 → 终态释放并发名额<br/>→ SettleHook 后处理五步"]
    WORKER -.->|"忘结算欲结束"| H_WSTOP["⑧ forge hook worker-stop<br/>(SubagentStop / Agy worker Stop)<br/>按 agent_id（或 agent_transcript_path 首条 TASK_ID）定位<br/>首次拦停指名任务键要求结算；二次放行标 exited_without_submit"]
    H_WSTOP -.->|"补交"| SUBMIT
    SUBMIT -->|"回执：汇报摘要并立即结束"| M_END["主 agent 记摘要并结束本轮响应"]
    M_END --> H_STOP

    H_PRE_MCP["① forge hook pre-tool-use (PreToolUse)<br/>拦全部 Studio MCP 工具：仅并入 session_id / cwd / agent_id<br/>（服务于 ② ⑦ 及 review_task_ac，不绑定循环）"] -.-> M_FIRST
    H_PRE_MCP -.-> SUBMIT
```

| # | 节点 | 触发方式 | 唯一职责（做什么） | 写入哪些数据 | 明确红线（不做什么） |
|---|---|---|---|---|---|
| **①** | `forge hook pre-tool-use`（MCP 支路） | 宿主 `PreToolUse` 自动触发（每次调 Studio MCP 工具前） | 把宿主的 `session_id`、`cwd`（子代理另带 `agent_id`、`agent_type`）并入工具参数并覆盖自填值 | 零写入 | 不绑定 task-loop、不做业务判定 |
| **②** | MCP `claim_task(slug)` | 主 agent 主动调用（会话中途首次调度、返工重开或手动续领） | 调 `claim_step` 完成六步判定与原子领取；首次/重开成功进入调度时绑定 `session_id ↔ (project_key, slug)`；返回极简回执（含 `taskId`、`slug`、`localId` 与结构化占位指令） | `task_tasks`（`in_progress`）+ 内核 `task_records` + `dispatch_events`（`run` / `attempt` / `triage` / `progress`） | 不起子代理进程、不写简报文件、不把简报正文塞进主 agent 上下文 |
| **③** | 主 agent | 收到 ② 或 ⑨ 的回执 | 按回执指名的专家名（或 `triage-analyst`）调宿主原生派发工具，提示必须用结构化占位（`forge-dispatch: kind=task\|triage; slug=<slug>; local_id=<local_id>`）；worker 返回后只记摘要；遇待裁决转达用户；收到 `no_claimable_tasks` 执行收尾三步 | 不直接改库 | 不抄写简报、不改业务代码、绝不代 worker 调 `submit_task` |
| **④** | `forge hook pre-tool-use`（派发工具支路） | 宿主 `PreToolUse` 自动触发（主 agent 调 `Agent`/`Task` 或 `invoke_subagent` 前） | 严格解析结构化占位中的 `kind`/`slug`/`local_id`、用内置 `cwd` 解析项目并完成 `session_id` 与子代理类型对账，命中后现拼全部任务专属内容（简报 + `TASK_DIR`/`RESUME_FILE`/`SPEC_FILE`/`DESIGN_DIR` 绝对路径 + 按复杂度选的质量门禁，或处置提示词）改写为首条 prompt；未携带占位的调用透传不改；带占位但对账或类型失败则拒绝本次调用并把原因给模型 | 仅 Antigravity 对账命中执行中尝试时写 `attempt.expected_type`；triage 支路命中时写 `triage.analyst_dispatched` | 不注入恒定系统纪律、不写磁盘文件、绝不对无占位调用猜任务、绝不把带占位的失败调用静默放行 |
| **⑤** | `forge hook worker-start` | 宿主 `SubagentStart` / 子代理 `SessionStart` 自动触发（早于首条 prompt） | 匹配活跃容器任一在途尝试的专家或通用 worker（无活跃绑定时按 `(session_id, agent_id)` 回落 `attempt` 流找已绑定未结束的尝试，压缩重注不丢）→ 向系统提示注入**任务无关**的恒定纪律（dsh 核心段八节消除 `{...}` 占位变量，直指首条消息 `TASK_DIR`/`RESUME_FILE` 绝对路径 + `submit-task` 指引）；同类型未启动在途尝试恰有 1 条时记 `attempt.worker_started`；处置待提交遇到 `triage-analyst` 直接放行；不匹配任一尝试记偏差 | `dispatch_events`（唯一未启动尝试时写 `attempt.worker_started`，或写 `attempt.agent_type_mismatch`） | 不注入任务专属内容（简报/任务键/目录实值/复杂度门禁）、不含任何 `{...}` 占位变量、不猜测多尝试绑定、不改首条 prompt |
| **⑥** | worker 原生 subagent | 主 agent 派发启动 | 读首条 prompt 简报/目录/门禁、遵系统提示恒定纪律执行并过质量门、逐条核查 AC；需要字段细则时按需加载 `submit-task` 技能；调用 `submit_task` 后向主 agent 汇报简洁摘要并结束 | 代码改动与 git 提交；可选写 `resume.md` / 报告 | 不调 `claim_task`、不自建修复卡、不调 `review_task_ac` |
| **⑦** | MCP `submit_task`（内核 + `SettleHook`） | worker 主动调用 | 内核四道门校验并原子落账终态（释放并发名额）；提交后回调五步（提交分支校验 → `base_wave_seq` 修正波 → 报告回收 → 欠账派生 → 规格联动）；回执明确要求 worker 汇报即停 | `task_tasks` + `task_settlements` + `task_records` + `task_checkpoints` + `dispatch_events`（`attempt.settled` / `progress` / 必要时 `escalation.opened`） | 回调失败绝不回滚已落账结算；`blocked` 时不自动建修复卡（归处置流程） |
| **⑧** | `forge hook worker-stop`（Agy 经 `stop` 分流） | 宿主 `SubagentStop` / worker `Stop` 自动触发 | 优先按 `agent_id` 定位尝试（Claude Code 多尝试未绑定时读 `agent_transcript_path` 首条消息的 `TASK_ID` 反查），核查是否已结算：已结算记结束放行；未结算首次拦停一次并指名 `<slug>/<local_id>` 要求调 `submit_task`；二次仍未结算放行并标 `exited_without_submit` | `dispatch_events`（`attempt.submit_reminded` 或 `attempt.worker_stopped`） | 不代 worker 结算、不修改 `task_tasks` 状态 |
| **⑨** | `forge hook stop` | 宿主主会话 `Stop` 自动触发 | 查本 `session_id` 有无活跃绑定（无绑定直接放行）；命中后进程内直接调同一个 `claim_step` + `render_claim_receipt`：`claimed`/`triage_required` 原样回执拦停；`no_claimable_tasks` 写 `run.ended` 解绑并拦停一次送内联收尾指引；并发已满/处置待提交放行；`awaiting_human`/`schedule_blocked` 仅新触发拦一次（无进展连续 8 次兜底） | 同 ② 的 `claim_step` 写入，加必要时的 `run.non_progress_stop` | 不走 MCP、不对未绑定会话输出任何内容、绝不绕过并发上限与编排门 |

### 3.1 `claim_step` 内部事务边界

```mermaid
flowchart TB
    mcp["MCP claim_task(slug, session_id)"] --> step["DispatchService::claim_step<br/>(project_key, slug, session_id)"]
    stop["forge hook stop(session_id, cwd)"] --> bind{"查 dispatch_events (run 流)<br/>本会话有无活跃绑定？"}
    bind -->|"无绑定 / 无 session_id"| allow0["放行 {}"]
    bind -->|"命中 (project_key, slug)"| step

    step --> rel["0. 超时未启动回收（裁决 54）<br/>存在超阈值未启动尝试 → 调 release_claim<br/>并写 attempt.released 释放并发名额"]
    rel --> ro["1. 只读判定段<br/>待裁决 · 编排门 · 并发预检"]
    ro -->|"待裁决 / 编排门拒 / 达到并发上限"| r_ro["返回对应 ClaimReceipt<br/>（零写入，不建也不抢绑定）"]
    ro -->|"受阻且无活后继"| tri["2. 处置分支<br/>缓存重放 / 或短事务落 run绑定 + triage.requested<br/>（零提示词文件写入）"]
    ro -->|"可领取"| k["3. forge-task::claim<br/>BEGIN IMMEDIATE + 带连接并发上限谓词<br/>条件更新 task_tasks + 写内核 claim 行"]
    k -->|"NoClaimableTask"| empty["5. 无任务收尾<br/>仅在存在未结束运行时写 run.ended 解绑<br/>有任务时幂等记 first-pass-complete<br/>内联收尾指引进 no_claimable_tasks 回执"]
    k -->|"ConcurrencyLimitReached"| r_busy["返回 concurrency_limit_reached"]
    k -->|"领到任务"| book["4. 状态记录（短事务）<br/>run.opened(base_wave_seq) / run.driver_attached<br/>+ attempt.claimed + progress"]
    book --> link["首次领取联动 spec → in_progress<br/>（失败落诊断不回滚）"]
    link --> r_ok["返回 ClaimReceipt::Claimed（极简，零简报正文）"]
```

### 3.2 首次 `claim_task` 绑定与多容器 / 多会话语义（裁决 50、53）

- **会话前半段零干扰**：主 agent 在同一会话里做访谈、写规格、建卡期间从未进入 `claim_step` 的写入点，`dispatch_events` 无该会话的 `run` 事件，`hook_stop` 恒放行。
- **首次绑定时机**：主 agent 中途首次调用 `claim_task(slug)` 且成功进入调度（回执为 `claimed` 或 `triage_required`）时，在短事务里追加 `run.opened`（容器无运行或已结束）或 `run.driver_attached`（容器已有其他会话的未结束运行），把 `(agent, session_id)` 绑定为该容器的活跃驱动会话。
- **不窃取绑定与解绑重连**：命中 `schedule_blocked`、他人占满并发名额的 `concurrency_limit_reached`、他会话活跃驱动下的 `triage_in_progress` 或既成 `awaiting_human` 时零写 `run` 事件，不会把无关会话绑进循环，也不会抢走原驱动会话的绑定。**例外（解绑重连）**：当容器因 `stop_task_loop`（`run.driver_detached`）当前处于**无活跃驱动**状态时，原会话调 `claim_task` 命中自己尚未启动的 `in_progress` 尝试（`concurrency_limit_reached`），或任意会话命中已解绑容器的 `triage_in_progress`，允许写入 `run.driver_attached` 重新建立绑定（不窃取任何活跃会话），避免未派发任务干等超时或待提交处置永久卡死。
- **空容器 / 从未开启容器的 `no_claimable_tasks`**：若容器从未写过 `run.opened`（或已处于 `run.ended`），命中 `no_claimable_tasks` 时**不写孤立 `run.ended`**；仅当容器内存在任务时才幂等记 `first-pass-complete`。
- **同会话多容器切换**：同一会话中途对容器 B 调 `claim_task(B)` 且成功进入时，B 的 `run.opened` / `run.driver_attached` 拥有更大的 `seq`，`hook_stop` 反查自动落到最新容器 B。
- **跨会话接管**：会话 2 对容器 A 调 `claim_task(A)` 成功进入时，写入 `run.driver_attached(session_id = 会话 2)`，容器 A 当前活跃驱动变为会话 2，会话 1 的 `hook_stop` 反查因活跃驱动不匹配而自动放行。
- **解绑时机**：在存在未结束运行且 `no_claimable_tasks` 写入 `run.ended`、被他会话接管、或主会话主动调 `stop_task_loop` 写入 `run.driver_detached`（裁决 53：不结束容器运行、不动任务与并发名额、不硬中断执行中子代理，下次 `claim_task` 可按上述规则重新绑定；已在运行的 worker 结束时仍由 `worker-stop` 按 `attempt` 流独立守护）时解除。

### 3.3 `hook_stop` 按七种回执的决策表（裁决 49）

当 `hook_stop` 命中活跃绑定并执行 `claim_step` 后，**复用 `forge-mcp` 的单源 `render_claim_receipt(&receipt)` 生成正文**，按回执种类决定拦停或放行。防风暴不变量：每次 `Stop` 至多拦停一次，两次拦停之间必有新进展或新触发，主 agent 不行动则后续 `Stop` 全部放行（完整预算表见 spec 2.5）：

| `ClaimReceipt` 种类 | `hook_stop` 动作 | 内核输出 | 防死循环保证 |
|---|---|---|---|
| `claimed` | **拦停** | `{"stop_reason": render_claim_receipt(&r)}` | 新任务已占满并发名额；主 agent 若未派发即再次停，下一次命 `concurrency_limit_reached` 放行 |
| `triage_required` | **拦停** | `{"stop_reason": render_claim_receipt(&r)}` | 已落 `triage.requested` 进入待提交；未提交即再次停，下一次命 `triage_in_progress` 放行 |
| `no_claimable_tasks` | **拦停一次** | `{"stop_reason": render_claim_receipt(&r)}`（内联收尾指引） | 本次步进已写 `run.ended` 解绑；主 agent 收口后再停因无活跃绑定直接放行 |
| `concurrency_limit_reached` | **放行** | `{}` | 已达并发上限，不重复催促；同时覆盖「主 agent 已派发 subagent、worker 结算前就结束响应」——内核不看回合语义只看并发名额，worker 在途不拦停不领取 |
| `triage_in_progress` | **放行** | `{}` | 处置已待提交，等待提交 |
| `awaiting_human` | 仅本次新触发且无进展连续拦停 `< 8` 时**拦停一次**；否则**放行** | 拦停同上，同时追加 `run.non_progress_stop(awaiting_human)` | 以 `escalation.opened` 与上次 `run.non_progress_stop(awaiting_human)` 的 `seq` 判是否新触发；单次通报后即放行，并受连续 8 次上限兜底 |
| `schedule_blocked` | 仅本次新触发且无进展连续拦停 `< 8` 时**拦停一次**；否则**放行** | 拦停同上，同时追加 `run.non_progress_stop(schedule_blocked)` | 以最新 `schedule.*` 与上次 `run.non_progress_stop(schedule_blocked)` 的 `seq` 判是否新触发；单次通报后即放行 |

**无新进展连续拦停 8 次自兜底**：按 2.4 第 6 条跨流归并计数，达到 8 次即强制放行。Antigravity 的 `continuationActive == true` **不**一刀切截断正常自动继续——有新任务或新处置推进时允许跨任意数量任务持续推进。

### 3.4 双通道零文件注入与 worker 提交三层防线（裁决 51、55）

整体九节点衔接见 3.0；本节给出三个注入与兜底通道按「任务专属 / 任务无关」解耦后的具体规则：

1. **首条 prompt 通道——全部任务专属内容（`PreToolUse` `forge hook pre-tool-use`）**：
   - Claude Code 匹配 `mcp__forge__|^Agent$|^Task$`；Antigravity 匹配 `call_mcp_tool|mcp_forge_.*|invoke_subagent`。
   - 命中 Studio MCP 工具：仅并入 `session_id`、`cwd`、`agent_id`、`agent_type`（零查库）。
   - 命中原生派发工具（Claude `Agent`/`Task` 取 `tool_input.prompt` 与 `tool_input.subagent_type`；Antigravity `invoke_subagent` 遍历 `tool_input.Subagents[]` 取每项 `Prompt` 与 `TypeName`），先执行**主会话发起守卫**（Claude 要求无 `agent_id`，Agy 要求 `rootConversationId == conversationId`；子代理嵌套派发直接放行），再执行**严格模式四重校验**：
     1. 严格解析结构化占位：`forge-dispatch: kind=task; slug=<slug>; local_id=<local_id>` 或 `forge-dispatch: kind=triage; slug=<slug>; local_id=<local_id>`；未命中结构化格式（含 `Explore` / `Plan` 等普通子代理或漏写占位）一律原样放行、不改 `prompt` 也不落 `attempt.expected_type`；
     2. 由 hook 输入自带的 `cwd` 解析 `project_key`；
     3. 用带 agent 前缀（由 `--agent` 映射为 `claude-code:` / `agy:`）的 `session_id` 对账 `(project_key, slug)` 的 `run` 流（未 `run.ended` 且活跃驱动 == 本 `session_id`），并按支路定位尝试/处置记录：`task` 支路在 `attempt` 流按 `local_id` 精确匹配当前执行尝试（`terminal_status.is_none()` 且 `task_status == 'in_progress'` 且 `attempt.session_id == 本 session_id`）；`triage` 支路核对 `(project_key, slug, local_id)` 处于处置待提交（`triage.requested` 锚定 `last_blocked_at` 且 `task_status == 'blocked'`，以容器当前活跃驱动对账支持解绑重绑后换会话接管）；
     4. 核对子代理类型：`task` 支路要求等于该尝试的 `expert` 或通用 worker 名；`triage` 支路要求等于 `triage-analyst`。
     - 四重校验全部通过后：`task` 支路调用 `brief.rs` 从库内现拼全部任务专属内容（含 `TASK_ID` / `PROJECT_ROOT` 绝对路径 / `TASK_DIR` 绝对路径 / `RESUME_FILE` 绝对路径 / `SPEC_FILE`（`.forge/specs/<slug>/spec.md` 绝对路径）/ `DESIGN_DIR`（`.forge/specs/<slug>/design/` 绝对路径）/ `TIERS` / `FLAGS` / `PREREQUISITES` / `CONTEXT` / 目标 / 逐字验收条件 / 范围 / 按任务复杂度选的 `## 质量门禁` / 可选只读历史 `resume.md` 且路径直接展开为绝对路径的 `<resume>` 段，不含恒定核心纪律、零 `{...}` 占位变量），改写为该子代理的 `prompt` / `Prompt`（保留全部未改字段；Claude 返回 `permissionDecision: "allow"` + 完整 `updatedInput`；Antigravity 另落 `attempt.expected_type` 并返回 `decision: "allow"` + 完整 `overwrite.Subagents`）；`triage` 支路调用 `brief.rs` 现拼完整处置提示词改写首条 `prompt` / `Prompt`，并落 `triage.analyst_dispatched`（同 `run_id` 幂等）。
     - 凡命中 `forge-dispatch:` 前缀但任一步对账或类型核验未通过：拒绝本次工具调用并把原因给模型——Claude 回 `permissionDecision: "deny"` + `permissionDecisionReason`（如「占位命中 task-dispatch/1.2 但缺少 subagent_type，按调度技能的映射填入子代理类型」），Agy 回 `decision: "deny"` + `reason`；不修改 prompt、不落 `attempt.expected_type`，同时向 stderr 输出结构化诊断行（退出码恒 0）。带前缀的调用只可能是冲调度来的，放行会让 worker 拿着占位原文空转。
2. **系统提示通道——纯任务无关恒定纪律（`SubagentStart` / `SessionStart` `forge hook worker-start`）**：
   - 查本会话活跃绑定容器的当前在途尝试集合；无活跃绑定（含主会话已 `stop_task_loop` 解绑）时回落 `attempt` 流，按 `(session_id, agent_id)` 找已绑定且未结束的尝试所在容器：
     - 子代理类型匹配其中**任一**在途尝试的 `expert` 或通用 worker 名：仅当该类型尚未收到 `attempt.worker_started` 的在途尝试恰有 1 条时写 `attempt.worker_started(worker_agent_id)`（并发多尝试竞争时不猜测绑定），并返回纯恒定的宿主无关注入体（不含简报正文、任务键/目录实值、按复杂度选的门禁或任何 `{...}` 占位变量，远低于 10,000 字符上限），由宿主注入子代理**系统提示**（先于首条 prompt）：
       - dsh `worker-core` 恒定核心段八节（1 执行骨架、2 反搅动锚、3 失败处理、4 产物落盘、5 如实上报、6 提交纪律、7 歧义处置、8 代码自说明 + AC 逐项核查不变量——其中第 1/5/6 节直接规定回合结束前必调 `submit_task` 及 `blocked` 三步；第 4/5 节消除所有 `{...}` 占位变量，直指首条消息的 `TASK_DIR` 与 `RESUME_FILE` 绝对路径）；
       - 尾部固定一行：`结算字段指南（summary / ac_results / 六档证据 / blocked 三步）：按需加载 submit-task 技能`。
     - 容器存在处置待提交且类型为 `triage-analyst`：放行 `{}`（不注编码 worker 纪律、不记 `attempt.agent_type_mismatch`）。
     - 容器存在在途尝试但类型不匹配任一尝试：返回 `{}`；若容器恰有 1 条在途尝试则在 `attempt` 流记 `attempt.agent_type_mismatch`，多条在途尝试时不猜测归属仅写 stderr 诊断。
3. **提交兜底通道（`forge hook worker-stop` + 内核结算四道门 + `submit_task` 回执）**：
   - worker 未结算欲停：`forge hook worker-stop` 直接走 `attempt` 流、**不依赖 `run` 流活跃绑定**（解绑后在途 worker 仍受守护），优先按 `(session_id, agent_id)` 定位已绑定尝试，Claude Code 多尝试未绑定时扫描 `agent_transcript_path` 前若干条 user 消息（兼容块数组与 `- ` 前缀）匹配 `TASK_ID: <slug>/<local_id>` 精确反查，拦停一次并指名具体 `slug`/`local_id` 要求先调 `submit_task`（附 `submit-task` 技能提示）。
   - worker 调 `submit_task` 未过四道门：返回 typed `code` + `message` + `hint`，就地修正重交。
   - worker 调 `submit_task` 成功（`success` 或 `blocked`）：回执末尾 `下一步：` 明确指示 worker 向主 agent 汇报简洁摘要并立即结束回合，绝不继续领取下一张卡或自行建卡。

---

## 4. 结算后处理与收口

`settle.rs` 实现内核的 `SettleHook`，在结算事务提交之后被调用一次，失败折叠进诊断、不回滚结算。回调不带连接：提交分支校验要的提交哈希与改动文件、欠账派生要的欠账申报，由 `settle.rs` 捕获本次结算入参或按结算号重读结算行；写库用独立短事务；回调内不 panic。回调入口先写 `attempt.settled` 与 `progress`（`task/complete` 或 `blocked/*`），再顺序执行五步：

| 步 | 做什么 | 事务外的事 |
|---|---|---|
| 1 提交分支校验 | 提交所在分支须包含检出的分支 | 起子进程 git；失败经内核流转把已完成转已中断，转移也失败则在 `dispatch_events` 写 `escalation.opened(branch_check_rollback_failed)`（仅在任务离开 `completed` 时解除） |
| 2 修正波 | 受阻结算、修复成功、判据复核未达成 | 判据复核那一次在 `review_task_ac` 的路由后处理里记；去重判定式是 `task_checkpoints` 中本容器当前最大 `review-wave-N` 波次号 `>` 本次 `run.opened` 的 `base_wave_seq` 即去重（纯整数比较，固定时钟零歧义，收尾期天然归刚结束开启） |
| 3 报告回收 | 任务目录顶层报告移入规格问题目录 | 文件移动（按 `forge_dirs` 的 `task_loop.task_dir` 与 `spec.dossier_dir` 解析） |
| 4 欠账派生 | 成功且申报欠账，经内核建欠账卡 | |
| 5 规格联动 | 推进目标，目标全完成转复核，全部完成转待验收 | 直接调规格域 |

收尾流程由内联在 `no_claimable_tasks` 回执中的收尾指引驱动主 agent（可由 `Stop` 在最后一张任务完成后自动送达，也可由手动 `claim_task` 送达）：逐张 `review_task_ac` → 有修复卡再 `claim_task`（写入新的 `run.opened(reopen=true, base_wave_seq=当前最大波次)` 重开并重新绑定本会话）→ 记 `retro-done`。`retro-done` 的路由后处理做链节点完成（`schedule.node_done`）、末节点关链（`schedule.stopped`）、四项飞轮指标落库（`run.flywheel_recorded`）、待确认且复核通过的目标自动完成。

---

## 5. 会话身份与两宿主渲染

没有 MCP 连接绑定，身份与连接、进程的生命周期无关。

- agent 标识来自 hook 条目的 `--agent` 参数（`claude` / `agy`，复用 `install --agent` 的 `args::Agent` 枚举），由 `install --agent` 写入，内部映射为会话号前缀 `claude-code:` / `agy:`。
- `PreToolUse` 的 `hook_pre_tool_use` 在 Studio 工具上仅并入会话参数、在派发工具上改写子代理首条 prompt，**不建立 task-loop 绑定**。
- `forge-mcp` 从工具参数取出会话身份交给调度域，调度域再把调用者类别作为 `CallerKind` 传给内核。依赖身份的五个写工具——`claim_task`、`stop_task_loop`、`submit_triage`、`submit_task`、`review_task_ac`——在未带会话参数时拒绝（`ERR_SESSION_CONTEXT_MISSING`）并提示安装 hook；只读与编排链工具不受影响。
- 两个宿主的差异只在配置、输入归一与输出渲染：

| 宿主 | 会话参数与首条 prompt 改写 | 系统提示纪律注入 | 拦停（含 `stop` 原样回执） |
|---|---|---|---|
| Claude Code | `PreToolUse` 回 `permissionDecision: allow` + 完整 `updatedInput` | `SubagentStart` 回 `additionalContext` | `Stop` / `SubagentStop` 回 `{"decision":"block","reason":"<正文>"}`；放行输出空 |
| Antigravity | `PreToolUse` 回 `{"decision":"allow","overwrite":{…}}` | 子代理 `SessionStart` 回 `{"injectSteps":[{"systemMessage":{"systemMessage":"<正文>"}}]}` | `Stop` 回 `{"decision":"continue","reason":"<正文>"}`；放行回 `{"decision":"stop"}`（必填 `decision`，渲染层单点常量） |

- Antigravity 没有子代理启停事件：`SessionStart` 凭 `rootConversationId ≠ conversationId` 认出 worker；`Stop` 上只挂 `stop`，按同一条件分流到 worker 结束语义或主会话自动步进。

---

## 6. 工具面与回执契约

- **统一回执形制**（沿用 `crates/forge-mcp/src/render.rs` 的既有形制）：全部写工具及 `forge hook stop` 的成功回执只用纯文本，三段结构——首行状态标题（`✓` / `⚠` / `⏳` / `✗`）+ `- 关键事实行`（「标签：值」，要被原样抄写的值各占一行）+ `下一步：<明确角色、动作与红线禁令>`（结构化占位在这一行给全文，照抄即可）。`下一步：` 只写调用方现在要做的动作和程序拦不住的禁令；并发上限、编排门、处置待提交、自动步进这些程序已保证的事不在回执里复述。不夹 JSON：回执只有模型一个读者，混排只会让同一值出现多次。失败走纯 JSON 错误信封（`code` / `message` / `hint`），因为错误要由程序按 `code` 分支。回执自足，不假设模型已加载技能。
- 七种领取回执是结构化枚举 `ClaimReceipt`，`forge-mcp` 提供单源 `render_claim_receipt`（宿主无关），`claim_task` 工具与 `forge hook stop` 共用；回执的 `下一步：` 直接给出宿主无关的派发伪代码 `Agent(type=…, prompt=…)`，`prompt` 是结构化占位 `forge-dispatch: kind=task|triage; slug=<slug>; local_id=<local_id>`，到本宿主真实派发工具的映射写在 `run-tasks` 技能里；回执不解释 hook 行为；回执不含 `briefPath`/`promptPath`/`closingGuidePath`，`no_claimable_tasks` 直接内联收尾指引。
- `submit_task`（面向 worker）的回执末尾明确指示 worker 向主 agent 汇报简洁摘要并立即结束回合（不要继续领卡或自行建卡）；`review_task_ac` 与 `record_impl_checkpoint(retro-done)` 回执则明确指引主 agent 推进返工或编排链下一节点。
- 四个 hook 入口不是 MCP 工具，是 `forge hook <入口> --agent <claude|agy>` 子命令，入口名 `pre-tool-use`、`worker-start`、`worker-stop`、`stop`；退出码恒为 0，失败原因写标准错误。
- `submit_triage`：调度域做解析与预校验，执行经内核的建卡与阻塞，链深上限与外部容器存在性由内核错误码判定；每次提交均在 `triage` 流落行并按规则计次。
- `task_stats` 在内核统计之上追加运行状态（含活跃驱动会话）、尝试记录、待裁决、编排链四个键，由可选参数 `include_loop_status`（缺省 `false`）控制：不传时入参与输出同内核版。
- `query_task` 新增可选参数 `include_brief`（缺省 `false`，不传时输出不变）；传 `true` 时补齐完整 `brief`、`scope`、`context` 输出，供 3.6 第 7 项降级兜底与 worker 随时查阅。
- 逐工具的参数、全部回执原文示例（主 agent 侧、worker 侧与错误信封）、错误码，以及每个入口在两个宿主上的输入输出见 [api-usage.md](api-usage.md)。

---

## 7. 受保护文件改动

`lints/src/lib.rs` 四笔，须经用户批准：

1. `internal_allowed()` 登记 `forge-dispatch` 允许 `forge-task`、`forge-spec`、`forge-infra`、`forge-db`。
2. `internal_allowed()` 给 `forge-mcp` 追加 `forge-dispatch`。
3. `internal_allowed()` 给 `forge-cli` 追加 `forge-dispatch`，供 hook 子命令在进程内装配调度域。
4. `external_exclusive()` 的 `rusqlite` 归属集追加 `forge-dispatch`（承接 `dispatch_events` 单表读写与带连接的并发上限谓词，口径同 `forge-spec` / `forge-task`）。

---

## 8. 待核实项与降级

| 待核实 | 在哪取证 | 核实不到时 |
|---|---|---|
| Claude Code 的 command 型 `PreToolUse` 返回的 `updatedInput` 对 MCP 工具生效，子代理发起的调用也触发 | 已核实，成立（`.forge/spikes/claude-hook-updated-input/README.md`） | 超时后模型自填的值原样到达，见 spec 3.7 |
| Claude Code 的 command 型 `PreToolUse` 对内置 `Agent` / `Task` 返回 `permissionDecision: allow` + `updatedInput.prompt` 生效且不被 auto 模式拒收 | 已核实，成立（`.forge/spikes/claude-hook-agent-prompt/README.md`） | 四种权限模式全过、14.8k 无截断、与 `SubagentStart` 双通道并存；改写时须同返 `permissionDecision: allow` 并保留 `run_in_background` 等未改字段；极端降级仍留 `query_task` 完整简报 |
| Antigravity 的 `overwrite` 对 eager 注册的 Studio 工具与 `invoke_subagent.Subagents[].Prompt` 生效 | Antigravity，本期不取证 | Studio 工具改回懒加载拦 `call_mcp_tool`；`Prompt` 改写受限时回落 `SessionStart` 或 `query_task` |
| Antigravity 子代理会话触发 `SessionStart` 与 `Stop`，压缩后再触发 | Antigravity，本期不取证 | 核心纪律前缀并入 `invoke_subagent` 首条 `Prompt`（无独立纪律文件），裁决 13 在该宿主上随之改写 |
| 定义文件 `tools` 能否写 MCP 工具名 | 两宿主均已真机核实成立（Claude Code 见 3.5 R11；Antigravity 由用户在 agy 上核实 `mcp_forge_*` 生效） | 专家 `tools` 在两宿主均映射为 MCP 实名（`mcp__forge__*` / `mcp_forge_*`） |
| Antigravity hook 进程的退出码语义、工作目录、`Stop` 放行的取值 | Antigravity，本期不取证 | 退出码恒为 0 与绝对路径两条照做；放行取值只改渲染层单点常量 |
| Antigravity 的 `Stop` 自动继续上限与 `reason` 长度上限 | Antigravity，本期不取证 | 以无新进展连续拦停 8 次自兜底；回执仅含指令与路径键不含简报正文 |

Antigravity 本期只到契约：按官方文档实现、渲染层用单测核对；须真机的四项由能力管理节点补验。

---

## 9. 逐目标对齐

| 目标 | 设计落点 | 验证层 |
|---|---|---|
| 1 步进领取 | 第 3 节 | 判定序与内联收尾指引单元；领取与孤立 `run.ended` 防护集成；并发真机 |
| 2 调度状态、会话绑定与尝试 | 第 2 节（单表 `dispatch_events` + 折叠）、3.2 | 折叠纯函数单元；单表 DDL/索引/触发器与绑定切换集成 |
| 3 会话身份与项目寻址 | 第 5 节：`forge hook pre-tool-use` 并入参数，forge-mcp 取身份 | 缺席拒绝集成；参数到达已真机核实 |
| 4 hook 入口集 | 第 1、3.0、3.3、3.4、5 节，[api-usage.md](api-usage.md) | 归一与两组渲染单元；`PreToolUse` 首条 prompt 改写与 `stop` 共享步进集成；每宿主每入口冒烟；真机 |
| 5 结算后处理与跨域联动 | 第 4 节 | 编排集成，git 走命令执行器缝；`base_wave_seq` 去重单元；`branch_check_rollback_failed` 解除集成；提交分支校验真机 |
| 6 编排链 | `schedule.rs`（`schedule` 流） | 门判定与折叠单元；事件持久与收口集成 |
| 7 阻塞处置 | `triage.rs`（`triage` 流） | 待提交矩阵与计次单元；决策执行、重放与 `triage-analyst` 首条 prompt 改写集成 |
| 8 进度、待裁决与查询 | 第 2 节（`progress`/`escalation`/`run` 流） | 场景码与按 kind 解除单元；飞轮落库与查询集成 |
| 9 纪律分发 | `forge` 安装资产，3.4，[api-usage.md](api-usage.md) | 文本人核；系统提示纪律与首条简报合成单元；注入生效真机 |
| 10 Claude Code 真机走通 | 第 8 节 | 会话中途首次绑定 + 系统纪律/首条简报双通道注入 + `Stop` 直接派发下一张 + 收尾解绑全链真机；Antigravity 契约单测与冒烟 |

判据到测试层的逐条映射、可红性反例、真机清单与预算见 [test-strategy.md](test-strategy.md)。
