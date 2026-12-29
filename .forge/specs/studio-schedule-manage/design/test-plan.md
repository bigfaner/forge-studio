# 测试方案：`studio-schedule-manage`

> 对应规格：[spec.md](../spec.md)（共 5 个 Goal、26 条 AC：4 条 `function` + 5 条 `internal-api` + 2 条 `public-api` + 14 条 `ui` + 1 条 `docs`）。
> 判别锚：**装配位置**（进程内白盒 → 单元；进程内真实 SQLite 模块组装 → 集成；进程外真实 `forge mcp` stdio 黑盒 → `public-api` e2e 取证；进程内 GPUI 窗口 + 注入替身 → UI 契约；真实 GPUI 窗口 + 真实 SQLite 库 → `--profile walkthrough` 走查）。

---

## 1. AC 全量分层映射表（26 条）

每条 AC 仅落到能覆盖它的**最低充分层**；高层只补低层覆盖不到的真实装配链与真机取证。

| AC 编号 | 交付档位 | 验收摘要 | 主验证层 | 补充验证层（理由） | 归属测试位置 |
|---|---|---|---|---|---|
| **G1-AC1** | `internal-api` | 同项目多条独立活跃队列（按 `chain_id`）；`create_chain` 新增不覆盖；跨链 slug 冲突 fail-closed 返回 `ERR_SCHEDULE_SLUG_CONFLICT` 且零落库 | 集成 | 单元（多链折叠纯逻辑） | `crates/forge-dispatch/tests/schedule.rs` + `src/schedule.rs` |
| **G1-AC2** | `function` | 多并行队列门禁仅约束已入队规格（每链放行各自首未完成节点，其余指名对应链头拒绝），链外自由规格直接放行 | 单元 | 集成（经 `claim_step` 真库验证） | `crates/forge-dispatch/src/schedule.rs` + `tests/claim.rs` |
| **G1-AC3** | `function` | `reorder_chain(chain_id)` 仅调整指定活跃链顺序并保留 `done`，新首未完成节点即时成为链头并被 `check_gate` 放行 | 单元 | 集成（事务落盘与重开库持久） | `crates/forge-dispatch/src/schedule.rs` + `tests/schedule.rs` |
| **G1-AC4** | `internal-api` | `reorder_chain(chain_id)` 对已关链 / 空清单 / 与目标链集合不一致 fail-closed 拒绝（含 `ERR_SCHEDULE_REORDER_MISMATCH`）且 `dispatch_events` 零落库 | 集成 | 单元（校验纯分支） | `crates/forge-dispatch/tests/schedule.rs` |
| **G1-AC5** | `internal-api` | `update_chain(chain_id)` 移出后若该链剩余全在 `done` 则同事务 `schedule.stopped(auto_completed=true)` 自动关链，不影响其他并行队列 | 集成 | — | `crates/forge-dispatch/tests/schedule.rs` |
| **G1-AC6** | `function` | `ScheduleUpdatedPayload` 与 `AttemptClaimedPayload` 向后兼容缺 `order` / `worktree` 的历史事件，旧事件重放结果不变 | 单元 | — | `crates/forge-dispatch/src/schedule.rs` + `src/attempts.rs` |
| **G1-AC7** | `internal-api` | `claim_task` 将 `workspace_root` 写入 `attempt.claimed.worktree`；`StudioReader::project_schedule` 只读池单次返回全部活跃队列（含 `worktree` 投影、`worktree_conflict` 标记与 Spec 标题/状态/进度） | 集成 | `public-api`（`handle_claim_task` 传入 `address.workspace_root`） | `crates/forge-dispatch/tests/{claim.rs,studio_read.rs}` + `crates/forge-mcp/tests/` |
| **G1-AC8** | `internal-api` | `StudioReader::project_schedule` 经只读连接池返回倒序历史队列清单（顺序/完成数/结束类型/停止原因） | 集成 | 单元（历史折叠纯函数） | `crates/forge-dispatch/tests/studio_read.rs` + `src/schedule.rs` |
| **G2-AC1** | `public-api` | MCP `create_schedule` 新增独立活跃队列并返回 `chain_id`，跨链重复 slug 返回 `ERR_SCHEDULE_SLUG_CONFLICT` | MCP 契约 + stdio e2e | — | `crates/forge-mcp/tests/` + `tests/real_stdio_evidence.rs` |
| **G2-AC2** | `public-api` | MCP `update_schedule` / `stop_schedule` 支持可选 `chain_id`：单链省略自动命中；多链省略 fail-closed 返回 `ERR_SCHEDULE_AMBIGUOUS` 并列出活跃 `chain_id` | MCP 契约 + stdio e2e | — | `crates/forge-mcp/tests/` + `tests/real_stdio_evidence.rs` |
| **G3-AC1** | `ui` | 无活跃队列时概览页「执行队列」区块折叠为单行紧凑空态并给出「创建队列」按钮 | UI `TestAppContext` | 走查（空态紧凑视觉核验） | `crates/forge-ui/src/pages/project/overview.rs`（`#[gpui_kit::test]`）+ 走查 |
| **G3-AC2** | `ui` | 有 1..N 条并行活跃队列时按队列分别展示全部规格、三态、标题与任务进度，并提供「新建队列」入口 | UI `TestAppContext` | 走查（多并行队列卡片布局截屏） | `overview.rs`（`#[gpui_kit::test]`）+ 走查 |
| **G3-AC3** | `ui` | 每条活跃队列头部展示投影 Worktree（无领取显示未绑定提示）；多链同 Worktree 显示琥珀冲突提醒而不阻断操作 | UI `TestAppContext` | 走查（Worktree 标签与琥珀提醒配色截屏） | `overview.rs`（`#[gpui_kit::test]`）+ 走查 |
| **G3-AC4** | `ui` | 点击执行队列中 Spec 项发出 `OverviewEvent::OpenSpec` 跳转规格详情页 | UI `TestAppContext` | 走查（真实页切换链路） | `overview.rs`（`#[gpui_kit::test]`）+ 走查 |
| **G3-AC5** | `function` | `format_schedule_copy_text` 将指定活跃队列格式化为含队列标识、Worktree（若有）、当前执行、按序三态与进度及 Spec 路径的 Markdown | 单元 | — | `crates/forge-ui/src/pages/project/overview_data.rs`（`#[cfg(test)]`） |
| **G3-AC6** | `ui` | 每条活跃队列头部提供一键复制按钮，点击后将该队列 Markdown 写入剪贴板 | UI `TestAppContext` | —（内存剪贴板为权威，规避 OS 剪贴板环境漂移） | `overview.rs`（`#[gpui_kit::test]`） |
| **G3-AC7** | `ui` | 存在历史队列时底部提供默认收起的「历史队列」折叠区，展开后倒序展示顺序、完成数、结束类型与停止原因 | UI `TestAppContext` | 走查（折叠区展开视觉核验） | `overview.rs`（`#[gpui_kit::test]`）+ 走查 |
| **G3-AC8** | `ui` | 执行队列读面失败时显示错误态与重试按钮，与空态可区分且不阻塞概览页其余区块渲染 | UI `TestAppContext` | — | `overview.rs`（`#[gpui_kit::test]`） |
| **G4-AC1** | `ui` | 「创建队列 / 新建队列」弹窗无需指定 Worktree，列 `in_progress` + `approved` 并自动忽略已完成 Spec 与被编入其他活跃队列的未完成（`!done`）Spec，勾选调序提交后新增活跃队列并刷新 | UI `TestAppContext` | 单元（`schedulable_specs` 纯过滤排序）+ 走查 | `overview_data.rs` + `overview.rs` + 走查 |
| **G4-AC2** | `ui` | 指定队列「加入队列」弹窗列 `in_progress` + `approved`（忽略已完成 Spec、本队列已有项及他队列未完成 Spec），调序后追加至该队列队尾并刷新 | UI `TestAppContext` | 单元（跨多链排除未完成占用纯函数） | `overview_data.rs` + `overview.rs` |
| **G4-AC3** | `ui` | 拖拽或上移/下移在本队列未完成区间重排，经 `reorder_chain(chain_id)` 落库，已完成位不变且该队列「当前执行」更新（跨队列隔离） | UI `TestAppContext` | 单元（未完成区间重排纯函数）+ 走查 | `overview_data.rs` + `overview.rs` + 走查 |
| **G4-AC4** | `ui` | 移出指定队列非末项即时刷新；移出最后未完成项随内核自动关链归入历史，不影响其他并行队列 | UI `TestAppContext` | —（同事务关链已由 G1-AC5 集成层守卫） | `overview.rs`（`#[gpui_kit::test]`） |
| **G4-AC5** | `ui` | 指定队列仅剩最后 1 项时禁用其移出按钮并提示改用「停止队列」 | UI `TestAppContext` | — | `overview.rs`（`#[gpui_kit::test]`） |
| **G4-AC6** | `ui` | 指定队列「停止队列」弹窗要求非空原因（空白禁确认），提交后仅关该队列并归入历史（无剩余活跃队列时回空态） | UI `TestAppContext` | 走查（停止单链不影响另一并行链 + 末链停止回空态） | `overview.rs`（`#[gpui_kit::test]`）+ 走查 |
| **G4-AC7** | `ui` | 任一写操作失败弹出非自动隐藏错误提示并保持页面状态一致，不静默吞错 | UI `TestAppContext` | — | `overview.rs`（`#[gpui_kit::test]`） |
| **G5-AC1** | `docs` | `.forge/specs/forge-studio/design/ui-design.md` 同步登记多并行执行队列区块规范（含 Worktree 归属投影与冲突提醒） | 文档门禁 | — | 人工逐项核对（不设自动化测试层） |

---

## 2. 分层覆盖策略

### 2.1 单元层（`function`，进程内白盒）

**验证什么**：

1. **多并行链事件折叠与向后兼容**（`crates/forge-dispatch/src/schedule.rs`）：
   - `fold_schedules` 连续遇到两个 `ScheduleCreated(c1, ["a","b"])`、`ScheduleCreated(c2, ["c","d"])` → `open` 同时包含 `c1` 与 `c2`（新增不覆盖）。
   - `ScheduleNodeDone` / `ScheduleUpdated` / `ScheduleStopped` 严格按 `entity_id == chain_id` 路由，修改 `c1` 绝不影响 `c2`；未知或已关闭 `chain_id` 的事件被忽略。
   - `ScheduleUpdatedPayload` 向后兼容：缺 `order` 字段的历史 JSON `{"append":["d"],"remove":["b"]}` 正常反序列化且折叠结果不变；仅含 `order: Some(["a","c","b"])`（缺 `append`/`remove` 或为空数组）时原位更新 `slugs` 并完整保留 `done`。
   - 历史队列纯折叠：分别覆盖自动完成（`auto_completed == true`）、手动停止（`auto_completed == false`，保留 `reason`），多条历史按结束时间**倒序**输出，仍在开的并行链不进 `history`；脏载荷跳过不 panic。
2. **多并行链门禁纯函数**（`crates/forge-dispatch/src/schedule.rs`）：
   - 双链并行 `c1=["a","b"]`（head=`a`）、`c2=["c","d"]`（head=`c`）：
     - `check_gate(multi, "a") == Ok(())`、`check_gate(multi, "c") == Ok(())`（各自链头放行）；
     - `check_gate(multi, "x") == Ok(())`（**链外自由 Spec 直接放行**，不再返回 `NotInSchedule`）；
     - `check_gate(multi, "b")` 返回 `PrevNotCompleted` 且指名 `head="a"`（含 `chain_id="c1"`）；`check_gate(multi, "d")` 返回 `PrevNotCompleted` 且指名 `head="c"`（含 `chain_id="c2"`）；更靠后节点返回 `NotHead`。
   - `c1` 重排 `["a","c","b"]`（`a` 已完成）后 `chain_head_of(c1) == Some("c")`、`check_gate` 放行 `"c"` 并拒绝 `"b"`。
3. **`AttemptClaimedPayload.worktree` 向后兼容**（`crates/forge-dispatch/src/attempts.rs`）：
   - 反序列化不含 `worktree` 字段的历史 `attempt.claimed` JSON → `worktree == None`，既有 `attempts::fold` 投影零变化。
   - 反序列化含 `"worktree": "/repo/wt-a"` 的新事件 → `worktree == Some("/repo/wt-a")`，且序列化时 `None` 省略字段。
4. **`worktree_conflict` 与 `worktree` 投影优先级纯逻辑**（`crates/forge-dispatch/src/studio_read/schedule.rs`）：
   - 单条队列内：优先取 `head` 最近一次 `attempt.claimed` 的 `worktree`；若 `head` 无记录则回退取本队列其他节点中最近一次领取的 `worktree`；均无则为 `None`。
   - 跨链冲突判定：2 条活跃链均投影到同一非空 `worktree`（规范路径比较）→ 两者 `worktree_conflict == true`；2 条链均为 `None` → 均 `false`（未绑定不算冲突）；2 条链投影到不同 `worktree` → 均 `false`。
5. **UI 纯函数**（`crates/forge-ui/src/pages/project/overview_data.rs`）：
   - `format_schedule_copy_text`：输出含项目标识、`chain_id`、归属 Worktree（有则展示、无则展示未绑定/省略约定）、当前执行规格与 `.forge/specs/{head}/spec.md`、整体进度、按序 `[已完成]`/`[当前执行]`/`[排队中]` 与任务进度及推进指引。
   - `schedulable_specs`：覆盖 7 种 `SpecStatus`，仅留 `in_progress`（前）+ `approved`（后），并剔除**所有活跃队列**已包含的 slug 集合。
   - 未完成区间重排纯函数：锁定 `done` 位不变，首未完成项上移 / 末项下移 / 同位或落入 `done` 区均返回 `None`。

**放过什么及理由**：
- 放过 SQLite 事务原子性、锁与索引核验 → 归集成层。
- 放过 MCP JSON-RPC 编解码与工具参数 schema → 归 `public-api` MCP 契约与 stdio e2e 层。
- 放过 GPUI 组件渲染与点击/拖放交互 → 归 UI 层。

### 2.2 集成层（`internal-api`，真实临时 SQLite 库）

**验证什么**（全部真实临时文件库，经 service / `ScheduleLog` / `claim_step` / `SqliteStudioReader` 读写）：

1. **多并行链写入与跨链互斥**（`crates/forge-dispatch/tests/schedule.rs`）：
   - 同项目先后 `create_chain(["a","b"])` 与 `create_chain(["c","d"])` → 生成两条不同 `chain_id` 的活跃链并存，关闭连接重开后仍同时活跃。
   - 跨链 slug 互斥：对其他活跃队列中处于未完成态（`!done`）的 slug，`create_chain(["b","e"])` 与 `update_chain(c2, append: ["a"])` 均 fail-closed 返回 `DispatchError::ScheduleSlugConflict`（`.code() == "ERR_SCHEDULE_SLUG_CONFLICT"`），且调用前后 `dispatch_events` 行数零变化；已在其他活跃队列标为 `done` 或已关闭历史链的 slug 不被误拦。
   - `mark_node_done` 按 `slug` 路由到对应链：完成 `c1` 末节点仅自动关 `c1`，`c2` 保持开链且 `chain_head_of(c2)` 不受影响。
2. **`reorder_chain(chain_id)` 成功与全部 fail-closed 分支**（`crates/forge-dispatch/tests/schedule.rs`）：
   - 成功：在 `c1` 上重排未完成节点，保留 `done`、即时切换 `chain_head_of(c1)` 与 `check_gate`、仅追加 1 条带 `entity_id = c1` 的 `schedule.updated(order=Some(...))`，不影响 `c2`；关库重开状态一致。
   - 失败（每分支断言精确 `.code()` + `dispatch_events` 行数零变化）：未知或已关 `chain_id` → `ERR_SCHEDULE_CLOSED`；空清单 `[]` → `ERR_SCHEDULE_EMPTY`；空白 slug → `ERR_CONTAINER_SLUG_INVALID`；缺项 / 多项 / 替换项 / 混入另一条链的 slug → `ERR_SCHEDULE_REORDER_MISMATCH`。
3. **`update_chain(chain_id)` 无头开链自动关链兜底**（`crates/forge-dispatch/tests/schedule.rs`）：
   - 双链并行下，对 `c1=["a","b"]`（`a` 已完成）执行 `update_chain(c1, remove: ["b"])` → 同事务追加 `schedule.updated` + `schedule.stopped(auto_completed=true, reason=CHAIN_COMPLETED_REASON)`，`c1` 关链而 `c2` 保持开链不变。
4. **`claim_step` 写入 `worktree` 与多链门禁联动**（`crates/forge-dispatch/tests/claim.rs`）：
   - 传入 `ClaimStepInput { worktree: Some("/tmp/wt-1"), .. }` 领取成功 → 读取 `dispatch_events` 中 `attempt.claimed` 的 `payload_json`，断言含 `"worktree":"/tmp/wt-1"`。
   - 同项目存在活跃链 `c1=["a","b"]` 时，对链外自由容器 `"free-spec"` 调 `claim_step` → 直接放行领取（不被 `ScheduleBlocked` 拦截）；对 `"b"` 调 `claim_step` → 返回 `ClaimReceipt::ScheduleBlocked` 且 `current_head == "a"`。
5. **`StudioReader::project_schedule` 只读池投影与索引核验**（`crates/forge-dispatch/tests/studio_read.rs`）：
   - 空项目 → `open: []`, `history: []`。
   - 多链 + Worktree 投影：
     - 链 `c1` 的 `head` 已在 `wt-1` 领取过任务 → `c1.worktree == Some("wt-1")`；
     - 链 `c2` 的 `head` 尚未领取，但前序已完成节点曾在 `wt-2` 领取 → `c2.worktree == Some("wt-2")`（回退生效）；
     - 链 `c3` 尚无任何节点领取 → `c3.worktree == None`；
     - 当 `c2` 的 `head` 也在 `wt-1` 领取后 → `c1.worktree_conflict == true` 且 `c2.worktree_conflict == true`，`c3.worktree_conflict == false`；
     - 核对各节点 `title` / `spec_status` / `task_done` / `task_total` / `done` / `is_head` 及项目隔离性（`OTHER_KEY` 不串入）。
   - 历史队列投影：自动完成链 + 手动停止链按结束时间倒序返回。
   - **索引核验**：对 `project_schedule` 查询 `dispatch_events` 的 SQL 执行 `EXPLAIN QUERY PLAN`，断言命中 `idx_dispatch_events_scope`，禁止全表 `SCAN dispatch_events`。

> **存量测试同步说明**：升级为多并行链与链外放行后，`crates/forge-dispatch/src/schedule.rs` 与 `crates/forge-dispatch/tests/schedule.rs` 中断言旧单链覆盖（`created_overrides_any_prior_chain`、`create_chain_persists_and_replaces_the_open_chain`）与旧链外拒绝（`NotInSchedule`）的用例需同步更新为多并行链与自由 Spec 放行语义。

### 2.3 MCP 契约与真机 stdio 层（`public-api`）

**验证什么**：

1. **进程内 MCP 工具契约测试**（`crates/forge-mcp/tests/`）：
   - `create_schedule`：连续两次为不同 slug 创建队列 → 均成功且回执包含各自不同的 `chain_id`、顺序与当前链头；第三次传入与任一活跃链重叠的 slug → 返回 `ERR_SCHEDULE_SLUG_CONFLICT` 且不落库。
   - `update_schedule` / `stop_schedule` 的 `chain_id` 兼容矩阵：
     - 0 条活跃链（省略或指定 `chain_id`）→ `ERR_SCHEDULE_CLOSED`；
     - 1 条活跃链 + **省略 `chain_id`** → 自动命中该链，体验与单链期零变化；
     - ≥2 条活跃链 + **省略 `chain_id`** → fail-closed 返回 `ERR_SCHEDULE_AMBIGUOUS`，错误信息列出全部活跃 `chain_id` 与各自链头，零落库；
     - ≥2 条活跃链 + **显式指定 `chain_id`** → 仅修改/停止指定链，另一条活跃链毫发无损。
   - `claim_task`：经 hook 注入 `cwd` 解析出 `address.workspace_root` 并写入 `attempt.claimed.worktree`。
2. **进程外真机 stdio 黑盒取证**（`crates/forge-mcp/tests/real_stdio_evidence.rs`，新增 `#[ignore]` 测试复用 `StdioEvidenceHost`）：
   - 起真实 `forge mcp` 二进制（隔离 `FORGE_HOME` + 临时 git 沙箱），按 JSON-RPC 实跑：`create_schedule(链1)` → `create_schedule(链2)` → `create_schedule(冲突 slug → ERR_SCHEDULE_SLUG_CONFLICT)` → `stop_schedule(省略 chain_id → ERR_SCHEDULE_AMBIGUOUS)` → `update_schedule(指定 chain_id_1)` → `claim_task(带 cwd)` 核对回执与落盘 `worktree` → `stop_schedule(指定 chain_id_1)` → 剩余单链下 `stop_schedule(省略 chain_id → 自动命中成功)`。
   - 产物落 `FORGE_EVIDENCE_OUT`（`requests.jsonl` / `responses.jsonl` / `stderr.txt` / `state.json`），作为 `public-api` 档位真机取证交付物。

**放过什么及理由**：
- 放过 `forge-dispatch` 内部事件折叠与 `EXPLAIN QUERY PLAN` 细节 → 已在单元与集成层覆盖，stdio 仅跑主干契约闭环。

### 2.4 UI 契约层（`ui`，`gpui_kit::TestAppContext` 秒级交互测试）

**验证什么**（通过测试组合根注入假 `OverviewReadSource` + 假 `ScheduleWrite`，零真实 DB）：

| 用例组 | 覆盖 AC | 核心交互与断言 |
|---|---|---|
| 空态折叠 | G3-AC1 | `open: [], history: []` → 渲染单行紧凑空态「未设置执行队列」+「创建队列」按钮；不渲染「新建队列」与历史区 |
| 多并行队列展示与 Worktree 归属 | G3-AC2, G3-AC3 | `open: [c1(wt-a, conflict=true), c2(wt-a, conflict=true), c3(None, conflict=false)]` → 渲染 3 个独立队列区块 + 头部「新建队列」按钮；`c1`/`c2` 显示 Worktree 名称与琥珀「同 Worktree 并行」胶囊且动作按钮均可用（不阻断）；`c3` 显示「待执行 · 未绑定 Worktree」；各队列内三态徽标与标题/进度准确 |
| 跳转规格详情与单队列复制 | G3-AC4, G3-AC6 | 点击 `c2` 中某 Spec 项 → 收到对应 `OverviewEvent::OpenSpec { slug, view: SpecView::AcLink }`；点击 `c1` 与 `c2` 各自头部复制按钮 → `cx.read_from_clipboard()` 分别等于对应队列的 `format_schedule_copy_text` 输出（互不串链） |
| 历史折叠区 | G3-AC7 | `history` 含 2 条 → 默认收起；点击展开后倒序展示顺序、完成数、结束类型与停止原因 |
| 读失败错误态与隔离 | G3-AC8 | `schedule()` 返回 `Err(LoadFailure)`、其余读面 `Ok` → 显示错误态与重试按钮（不显空态），KPI 与规格进度正常渲染；切回 `Ok` 点重试恢复 |
| 创建 / 新建队列弹窗 | G4-AC1 | 已有活跃链 `c1=[spec-a]`、`c2=[spec-b]` 时点击「新建队列」→ 弹窗无 Worktree 选择器；候选列仅含未入 `c1`/`c2` 的 `in_progress`（前）+ `approved`（后），排除 `spec-a`/`spec-b` 及其他 5 态；未选禁确认；勾选调序提交 → 调 `ScheduleWrite::create_chain(project_key, slugs)` 并刷新新增第 3 条链 |
| 指定队列加入 | G4-AC2 | 点击 `c2` 的「加入队列」→ 弹窗排除 `c1` 与 `c2` 全部已入队 Spec；提交后调 `ScheduleWrite::update_chain(project_key, "c2", append, [])` 并刷新 |
| 按 `chain_id` 隔离重排 | G4-AC3 | 双链并行时对 `c1` 未完成项点上移或触发 `c1` 拖拽 drop 回调 → 调 `reorder_chain(project_key, "c1", new_slugs)`，`c1` 已完成项不动且头更新、`c2` 状态不变；模拟把 `c1` 拖拽载荷 drop 到 `c2` 行上 → 作用域不匹配被忽略，零写调用 |
| 按 `chain_id` 移出与末项禁删 | G4-AC4, G4-AC5 | (a) `c1` 多项移出非末项 → 调 `update_chain("c1", remove)`；(b) `c1=[done_a, head_b]` 移出 `head_b` → 替身模拟自动关 `c1` 进历史而 `c2` 保留活跃，页面仅 `c1` 消失进历史、`c2` 仍在场；(c) `c2` 仅剩 1 项时禁用 `c2` 移出按钮并提示改用「停止队列」 |
| 按 `chain_id` 停止队列 | G4-AC6 | 点击 `c1`「停止队列」→ 空/纯空白原因禁确认；填原因提交 → 调 `stop_chain(project_key, "c1", reason)`，仅 `c1` 归入历史而 `c2` 保持展示；再停 `c2` 后无活跃链，区块回到紧凑空态且历史区显示 2 条 |
| 写失败错误提示 | G4-AC7 | 任一 `ScheduleWrite` 方法返回 `Err(WriteFailure)` → 弹出非自动隐藏 `Notification`，各活跃队列保持写前快照 |

### 2.5 UI 真机走查层（`--profile walkthrough` / `--release` 取证）

在 `crates/forge-ui/tests/visual/scenarios/` 新增 `schedule.rs` 并在 `mod.rs` 注册，真实临时 `FORGE_HOME` + 真实 SQLite 库，规划 **2 个高价值场景**：

1. **`overview_schedule_parallel_lifecycle`（宽屏 1600×1000）**：
   - 空队列进入概览页，断言单行紧凑空态 → `Snapshot(empty)`。
   - 经弹窗创建队列 1，再点「新建队列」创建队列 2（验证已入队 1 的 Spec 已排除）；预置任务领取使两链投影到同一 worktree → 断言双并行队列、Worktree 标签与「同 Worktree 并行」琥珀提醒均在场 → `Snapshot(parallel_conflict)`。
   - 在队列 1 上移/下移重排 → 断言队列 1 当前执行更新、队列 2 不变 → `Snapshot(reordered)`。
   - 点击队列 1 某 Spec 项 → 断言真实跳至规格详情页，再返回概览页。
   - 停止队列 1（填原因）→ 断言队列 2 仍活跃、历史折叠区出现「历史队列 (1)」并展开 → `Snapshot(one_stopped_with_history)`。
2. **`overview_schedule_narrow`（窄屏 1000×900）**：
   - 双并行队列 + Worktree 标签在 `<1120px` 窄屏下无溢出裁切 → `Snapshot(narrow)`。

### 2.6 文档门禁（`docs`）

- **G5-AC1**：人工核对 `.forge/specs/forge-studio/design/ui-design.md` 是否同步登记：落位、多并行队列分区布局、Worktree 归属标签与同 Worktree 琥珀提醒、空态折叠、去内部词三态词表、单队列一键复制、三类弹窗与历史折叠区口径。

---

## 3. 预算配比与执行策略

| 层级 | 预计用例占比 | 单次耗时量级 | 触发时机（三条执行策略判据） | 命令形态 |
|---|---:|---|---|---|
| 单元层（`function`） | ~35% | 毫秒级（< 0.5s） | **精确执行** + **CI 提交门禁** | `cargo test -p forge-dispatch schedule::tests attempts::tests` / `cargo test -p forge-ui overview_data::tests` |
| 集成层（`internal-api`） | ~25% | 秒级（1–3s） | **精确执行** + **CI 提交门禁** | `cargo test -p forge-dispatch --test schedule --test claim --test studio_read` |
| MCP 契约层（`public-api` 快层） | ~10% | 秒级（1–2s） | **精确执行**（改 `forge-mcp` 即跑）+ **CI 提交门禁** | `cargo test -p forge-mcp schedule` |
| UI 契约层（`TestAppContext`） | ~25% | 秒级（2–5s） | **精确执行**（改 `forge-ui` 即跑）+ **CI 提交门禁** | `cargo test -p forge-ui overview::tests` |
| 真机取证层（`walkthrough` + `real_stdio_evidence`） | ~5%（2 视觉场景 + 1 stdio 链） | 十秒级 | **收口 / 发布验收轮**；开发迭代用 `FORGE_VISUAL_ONLY`，最终取证加 `--release` | `FORGE_VISUAL_ONLY=... cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run`；`cargo test -p forge-mcp --release --test real_stdio_evidence -- --ignored --nocapture` |
| 全量质量门（`cargo gate`） | — | 分钟级 | **仅属回归面**：单卡内 `cargo gate --changed`，整批收口/合并点一次全量 `cargo gate` | `cargo gate --changed` → `cargo gate` |

---

## 4. 替身位置规划与测试注入缝要求

### 4.1 替身边界图

```mermaid
flowchart TB
    subgraph PROD["生产装配路径（零测试开关 / 零测试后门）"]
        MAIN["crates/forge-ui/src/studio_read.rs<br/>StudioReaderHandle + StudioDecisionFaces"]
        SR_PROD["SqliteStudioReader（独立只读池）"]
        SW_PROD["StudioDecisionFaces::ScheduleWrite<br/>按 chain_id 路由 → ScheduleLog"]
        OV_PROD["OverviewPage"]
        MAIN --> SR_PROD --> OV_PROD
        MAIN --> SW_PROD --> OV_PROD
    end

    subgraph TEST_UI["UI 测试组合根（TestAppContext，进程内）"]
        FAKE_R["FakeOverviewReadSource<br/>(返回多链 ProjectScheduleView 或失败)"]
        FAKE_W["FakeScheduleWrite<br/>(记录 chain_id 与参数 / 注入失败)"]
        CLIP_MEM["GPUI 原生测试内存剪贴板<br/>cx.read_from_clipboard()"]
        OV_TEST["OverviewPage"]
        FAKE_R --> OV_TEST
        FAKE_W --> OV_TEST
        OV_TEST --> CLIP_MEM
    end

    subgraph TEST_INT["内核集成测试（真实临时 SQLite）"]
        TMP_DB[("tempfile forge.db")]
        CLK["FixedClock（进程内）"]
        SL["ScheduleLog + claim_step"]
        SR_INT["SqliteStudioReader"]
        CLK --> SL --> TMP_DB
        TMP_DB --> SR_INT
    end

    subgraph TEST_E2E["MCP 真机 e2e（应用进程外黑盒）"]
        HOST["StdioEvidenceHost"]
        BIN["forge mcp（真实二进制 + 隔离 FORGE_HOME）"]
        HOST <-->|"stdio JSON-RPC"| BIN
    end
```

### 4.2 外部依赖与替身位置清单

| 外部依赖 | 生产实现 | 单元层替身 | 集成层替身 | MCP 契约 / e2e | UI `TestAppContext` | 走查层 |
|---|---|---|---|---|---|---|
| SQLite 读面 | `SqliteStudioReader` | 无 | 真实临时库 | 真实临时库 | `FakeOverviewReadSource` | 真实临时 `FORGE_HOME` |
| SQLite 写面（队列） | `StudioDecisionFaces` → `ScheduleLog` | 无 | 真实临时库 | 真实临时库 | `FakeScheduleWrite`（`Arc<dyn ScheduleWrite>`） | 真实临时 `FORGE_HOME` |
| 系统时钟 `Clock` | `SystemClock` | 夹具固定时间串 | 进程内 `FixedClock` | 进程内 `TestClock` / 真实时钟（stdio） | 夹具固定时间串 | `SystemClock` |
| Worktree / `cwd` | hook 注入 `cwd` → `address.workspace_root` | 纯参数 `Option<&str>` | `ClaimStepInput.worktree` 参数 | MCP args `cwd` / 真实沙箱路径（stdio） | 读面夹具 `OpenScheduleView.worktree` | 真实沙箱路径 |
| 剪贴板 | GPUI `Clipboard` | 无（测纯格式化函数） | 无 | 无 | GPUI 内存剪贴板 `cx.read_from_clipboard()` | OS 剪贴板（`FORGE_VISUAL_CLIPBOARD_DEGRADE=1` 降级） |

### 4.3 对实现方案的注入缝要求（提交给 architect 对齐）

1. **`OverviewReadSource` 读缝**：新增 `fn schedule(&self, project_key: &str) -> Result<ProjectScheduleView, LoadFailure>`，`KernelOverview` 委托 `StudioReader::project_schedule`；页面沿用 `settle_result(&mut page.schedule_failure, loaded)`，实现读失败与空态严格互斥且零测试分支。
2. **`ScheduleWrite` 写缝（按 `chain_id` 路由）**：在 `crates/forge-ui/src/studio_read.rs` 定义 `pub trait ScheduleWrite: Send + Sync`：
   - `create_chain(&self, project_key: &str, slugs: &[String]) -> Result<(), WriteFailure>`
   - `update_chain(&self, project_key: &str, chain_id: &str, append: &[String], remove: &[String]) -> Result<(), WriteFailure>`
   - `reorder_chain(&self, project_key: &str, chain_id: &str, slugs: &[String]) -> Result<(), WriteFailure>`
   - `stop_chain(&self, project_key: &str, chain_id: &str, reason: &str) -> Result<(), WriteFailure>`
   - 生产实现挂入 `StudioDecisionFaces` 并由 `overview::build` 注入 `OverviewPage`，渲染与测试路径零 `open_forge_db` / `SharedConn`。
3. **剪贴板零后门复用**：每条队列头部复制按钮复用 `widgets::copy_button_with_tooltip`，确保 `TestAppContext` 原生 `cx.read_from_clipboard()` 可断言且按 `chain_id` 独立绑定 `ElementId`。
4. **拖拽作用域与回调可测缝**：
   - 拖拽载荷结构须携带 `(chain_id, slug)`，`on_drop` 先校验目标行 `chain_id` 一致再调用纯函数计算新顺序；
   - 按钮上移/下移与拖拽 `on_drop` 共用同一提交入口（如 `OverviewPage::submit_reorder(chain_id, new_slugs, cx)`）；
   - 队列卡片、队列内行、按钮与弹窗控件均带含 `chain_id` 的稳定 `ElementId` + `.test_support()`。
5. **候选 Spec 全量数据源缝**：创建/加入弹窗不得消费分页且可能带里程碑筛选的 `self.spec_cards`（`SPEC_PAGE_SIZE = 10`），须消费全量未分页 Spec 源再经 `schedulable_specs` 过滤 `in_progress` + `approved` 并排除所有活跃队列已含 slug。

---

## 5. 核心守卫断言清单（评审波抽样权威母体）

| 编号 | 对应 AC | 落层 | 核心守卫断言 | 可红方式（反例触发） |
|---|---|---|---|---|
| **G-01** | G1-AC1 | 集成 | 同项目连建两链并存；第三链或追加操作携带已入任一活跃链的 slug 返回 `ERR_SCHEDULE_SLUG_CONFLICT` 且 `dispatch_events` 行数零增量 | 若仍覆盖旧链或未拦截跨链重复 slug，链数或错误码/行数断言即红 |
| **G-02** | G1-AC2 | 单元 + 集成 | 双链并行下两链头均放行、链外自由 Spec 直接 `Ok(())` 放行、非头节点被拒并指名所属链 `head` 与 `chain_id` | 若链外 Spec 仍返回 `NotInSchedule` 或串链指名错误链头，断言即红 |
| **G-03** | G1-AC3, G1-AC4 | 单元 + 集成 | `reorder_chain(c1)` 保留 `done` 并切换 `c1` 链头（不影响 `c2`）；已关链/空清单/集合不一致返回 `ERR_SCHEDULE_CLOSED` / `ERR_SCHEDULE_EMPTY` / `ERR_SCHEDULE_REORDER_MISMATCH` 且零落库 | 若清空 `done`、误改 `c2` 或错误入参仍写库，断言即红 |
| **G-04** | G1-AC5 | 集成 | 双链并行下 `update_chain(c1)` 移出最后未完成项同事务追加 `schedule.stopped(auto_completed=true)`，同时 `c2` 保持 `open == true` | 若未自动关 `c1` 或误关 `c2`，断言即红 |
| **G-05** | G1-AC6 | 单元 | 缺 `order` 的历史 `ScheduleUpdatedPayload` 与缺 `worktree` 的历史 `AttemptClaimedPayload` 均反序列化成功且重放结果与旧版一致 | 若新增字段漏 `#[serde(default)]`，反序列化直接报错变红 |
| **G-06** | G1-AC7, G1-AC8 | 集成 | `claim_step` 写入 `attempt.claimed.worktree`；`project_schedule` 准确投影多链 `worktree`（head 优先、队列最近回退、无则 `None`）、`worktree_conflict`（同非空冲突 / 双 `None` 不冲突）、倒序 `history`，且 `EXPLAIN QUERY PLAN` 命中 `idx_dispatch_events_scope` | 若未写 `worktree`、回退逻辑失效、`None` 误判冲突或退化全表 `SCAN`，断言即红 |
| **G-07** | G2-AC1, G2-AC2 | MCP 契约 + stdio e2e | `create_schedule` 返回 `chain_id` 且冲突报 `ERR_SCHEDULE_SLUG_CONFLICT`；单链省略 `chain_id` 自动命中；多链省略 `chain_id` 返回 `ERR_SCHEDULE_AMBIGUOUS` 并列出活跃 `chain_id`；指定 `chain_id` 精确操作 | 若多链省略时静默操作第一条链或漏出 `chain_id`，断言即红 |
| **G-08** | G3-AC1, G3-AC8 | UI `TestAppContext` | 无队列时紧凑空态在场且无错误条；读失败时错误态+重试在场且无空态、KPI 正常渲染 | 若读失败被静默收敛为空态，互斥断言即红 |
| **G-09** | G3-AC2, G3-AC3, G3-AC4 | UI `TestAppContext` | 多并行队列各自呈现三态与「新建队列」入口；Worktree 标签、未绑定提示与「同 Worktree 并行」琥珀胶囊准确且不禁用操作；点击 Spec 项发出对应 `OverviewEvent::OpenSpec` | 若合并成单链、未渲染冲突提醒或误禁用按钮，断言即红 |
| **G-10** | G3-AC5, G3-AC6, G3-AC7 | 单元 + UI `TestAppContext` | `format_schedule_copy_text` 含 `chain_id`、Worktree（若有）、`.forge/specs/{head}/spec.md` 与三态进度；点击某队列复制按钮写入剪贴板与该队列输出逐字一致；历史折叠区默认收起、展开倒序 | 若复制串链、漏路径/Worktree 或历史默认展开，断言即红 |
| **G-11** | G4-AC1, G4-AC2 | 单元 + UI `TestAppContext` | 创建/加入弹窗无 Worktree 选择器，仅列 `in_progress`（前）+ `approved`（后），自动忽略已完成 Spec 与其他活跃队列中的未完成（`!done`）Spec，提交调用对应 `ScheduleWrite` 并刷新 | 若已入其他活跃队列的未完成 Spec 仍可选或混入 `draft`/`completed`，断言即红 |
| **G-12** | G4-AC3, G4-AC4, G4-AC5, G4-AC6, G4-AC7 | UI `TestAppContext` | 重排/移出/停止均按 `chain_id` 隔离（跨链 drop 无效、停/自动关单链不影响并行链、末项禁移出、空白原因禁停）；写失败弹非自动隐藏 `Notification` 且队列快照不变 | 若跨链串扰、空白可停、吞错或状态漂移，断言即红 |
| **G-13** | G3-AC1/2/3/4/7, G4-AC1/3/6 | 走查（`walkthrough`） | `overview_schedule_parallel_lifecycle` 真实库跑通「空态 → 建双并行链+同 Worktree 提醒 → 重排链1 → 跳规格详情 → 停链1留链2+展开历史」，每步有状态断言且截图字节互异 | 若真实组合根未接线、多链渲染错位或同帧静默，断言或同字节检测即红 |

---

## 6. 可测试性评审结论与待对齐事项

1. **注入缝**：**PASS（附 2 项对齐提醒）**——读面 `OverviewReadSource::schedule`、写面按 `chain_id` 路由的 `ScheduleWrite`、剪贴板原生 `Clipboard`、`ClaimStepInput.worktree` 均无缝泄漏，生产路径零测试后门。
   - **对齐项 1**：创建/加入弹窗的候选 Spec 源须取全量未分页数据，不复用分页后的 `self.spec_cards`。
   - **对齐项 2**：`worktree_conflict` 路径比较口径需在架构设计中明确（规范化大小写/尾斜杠后再比对，确保 Windows/macOS 路径格式差异不导致漏判冲突）。
2. **替身声明**：**PASS**——单元/集成/UI 替身全部落测试进程内组合根；`public-api`（`real_stdio_evidence`）与 `ui` 走查层零替身，跑真实进程与真实 SQLite。
3. **层间分配**：**PASS**——全部 26 条 AC 严格按交付档位与装配位置分层，新增 `public-api` 档位已对齐 `StdioEvidenceHost` 真机取证链。
4. **验收可测性**：**PASS**——26 条 AC 全部可观察、可断言、可红；三个新 typed 错误码（`ERR_SCHEDULE_SLUG_CONFLICT` / `ERR_SCHEDULE_REORDER_MISMATCH` / `ERR_SCHEDULE_AMBIGUOUS`）均按 `.code()` 断言，禁按文案子串分支。
