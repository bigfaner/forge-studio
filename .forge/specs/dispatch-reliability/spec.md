# 调度核心链路缺陷清偿与可靠性加固（dispatch-reliability）

## 用户旅程

```mermaid
flowchart LR
  S(("主会话 / 编排链")) --> C["claim_task & Stop hook<br/>跨容器随链头自动续跑 · 旧裁决不复活"]
  C --> P["PreToolUse 单点白名单<br/>三宿主子代理按专家正本拦截越权 MCP 调用"]
  P --> W["Worker 执行与目录隔离<br/>task_dir 按 slug+localId 隔离 · 在飞不可被误 requeue"]
  W --> T["结算与异常处置<br/>封闭取证欠账载体 · Triage 30min 超时计次防死锁"]
```

**根本需求界定**：清偿当前 Forge 调度核心链路已登记的 6 条 bug（`f5822446`、`f6aaa625`、`6874f3b1`、`c4670ed1`、`fda10455`、`694d4785`）与 1 条子代理权限 issue（`subagent-mcp-tool-allowlist.md`），补齐收尾交叉评审缺失的 `code-reviewer` 专家正本，并同步堵住排查与评审发现的全部核心链路潜在缺陷（离态全路径漏解待裁决、`pending.rs` 读面与 UI 动作错位、Stop 切链头空容器/旧 run/去重问题、`requeue_task` 在飞占用谓词缺失、`TriageInProgress` 无超时死锁与 `suspended` 后继漏判、Studio/MCP/Hook 三端 `forge_home` 根定位分裂），确保「根定位统一 → 领取 → 派发 → 权限隔离 → 执行 → 结算 → 处置 → 交叉评审 → 跨容器续跑 → 待裁决展示」闭环畅通。

**意图**：`fix` + `refactor`。所有条目均经源码核实并完成架构与可测试性双评审修订；实现提交后逐条回填台账（`resolve_bug`）。

## 方案

### 1. 待裁决生命周期、全写路径闭环与读面口径修正（`f5822446` + 潜在缺口）

- **内核回传与全写路径闭环（`f5822446` + 潜在缺口）**：
  - `forge-task` 不依赖 `forge-dispatch`：`RestoredTaskRef` 增补 `task_id` 字段，且 `SubmitOutcome` 与 `TransitionOutcome` 回传本次被 `run_restore_hook` 自动恢复的任务列表 `restored: Vec<RestoredTaskRef>`。
  - 将「离开 `blocked` 解除 `BLOCKED_KINDS`、离开 `completed` 解除 `BRANCH_CHECK_KIND`」收敛为统一后处理入口，覆盖全部 5 条离态/恢复写路径：
    1. `mcp_forge_transition_task`（离 `blocked`/`completed` 及 `outcome.restored`）；
    2. UI `studio_read::transition_task_status`（离 `blocked`/`completed` 及 `outcome.restored`）；
    3. UI 独立闭包 `studio_read::DecisionWrite::interrupt_task`（离 `blocked`/`completed`）；
    4. `submit_task` 触发的 `run_restore_hook` 自动恢复（按 `outcome.restored` 逐条解除 `BLOCKED_KINDS`）；
    5. `update_task` 触发的 `restore_blocked_waiter` 自动恢复（解除 `BLOCKED_KINDS`）。
- **待裁决读面与 UI 动作语义定型（潜在 Bug）**：
  - **读面分工与去重**：正常自动派生修复卡**不需人工批准**。`pending.rs` 中 `awaiting_answer()` 继续仅投影 `escalated`（`PendingKind::AwaitingAnswer`）；`blocked_failed()` 完全移除全量 `tasks.blocked()`，仅投影未解除的 `triage_over_limit`、`triage_replay_failed`、`branch_check_rollback_failed`（与 `awaiting_answer()` 互斥，不重复出项）。所有任务型待裁决行的 `key` 统一为真实 `task_id`（不再写 `entity_id` 前缀），同 `task_id` 多 kind 按最高优先级去重，且 `pending_decision_counts` 与 `pending_decisions` 保持同源一致。
  - **UI 动作集与防重定型**：
    - `blocked` 异常行（`triage_over_limit` / `triage_replay_failed`）：主按钮定为「**手动派生修复卡**」，次按钮为「**转中断**」。执行「手动派生修复卡」时，写缝先调用 `has_live_successor` 检查是否已有活修复卡——**已有活修复卡时拒绝重复派生并返回明确提示**；无活修复卡时创建修复卡并同步写入 `escalation.resolved`。
    - `completed` 回滚失败行（`branch_check_rollback_failed`）：仅提供「**转中断**」按钮，不提供派生修复卡或恢复待办。

### 2. Stop Hook 随编排链头切换、在飞占用护栏与 Triage 防死锁（`f6aaa625` + 潜在缺口）

- **跨容器链头切换（`f6aaa625` 面 1）**：
  - `hook_stop` 发现当前绑定容器已 `node_done` 且存在开链新链头（`chain_head_of(&schedule)`）时，先对旧容器写入 `run.driver_detached` 解除旧绑定（避免旧 `run` 永久滞留 `Running`）。
  - 检查新链头容器任务总数：若为 0（尚未拆解），不调用 `claim_step`（避免 `NoClaimableTasks` 误触发 `StopDecision::Block`），直接返回 `StopDecision::Allow` 并将「链头 <slug> 未拆解」输出至 hook stderr 诊断。
  - 若新链头已有任务卡，对新链头调用 `claim_step`；当新链头尚未 `run.opened` 而返回 `AwaitingHuman` 等非进展回执时，`notify()` 按新链头 `slug` 查询 `Stream::Escalation` 做首次通报去重，不沿用旧容器 `binding.slug`。
- **回合外完成断链（`f6aaa625` 面 2）**：在 `assets/skills/run-tasks/SKILL.md` 中固化「回合内等待或唤醒后主动 `claim_task`」的续跑口径。
- **在飞占用真实护栏（潜在 Bug）**：移除 `task_transition_tools.rs` 中恒返回 `Ok(false)` 的 `no_in_flight_occupancy`，改为在 `forge-mcp` 组合 `forge-dispatch` 事件流实现真实 `OccupancyPredicate`：仅当存在 `terminal_status.is_none() && !released && status == "in_progress"` **且未收到 `AttemptWorkerStopped`** 的尝试时判定为在飞并返回 `ERR_TASK_IN_FLIGHT`（worker 异常退出未结算时放行重排）。
- **Triage 确定性超时回收与后继口径（潜在 Bug）**：
  - 引入独立超时常量 `TRIAGE_TIMEOUT_SECS: i64 = 1800`（30 分钟），`triage::classify()` 与 `triage::pending_of()` 共用同一 `Clock` 超时判定（`elapsed > TRIAGE_TIMEOUT_SECS`）。
  - 超时触发时，由 `triage_branch` 写入一条计次的 `triage.submitted(outcome="timeout", counted=true)` 事件：若累计次数 `< TRIAGE_ATTEMPTS_LIMIT`（3）则回退 `Fresh` 重新下发 `ClaimReceipt::TriageRequired`；若累计次数 `>= TRIAGE_ATTEMPTS_LIMIT` 则同事务写 `escalation.opened(triage_over_limit)` 并返回 `ClaimReceipt::AwaitingHuman`。超时后迟到的 `submit_triage` 因 `pending_of()` 已失效被拒绝。
  - `triage::has_live_successor` 将 `suspended` 纳入活后继集合，避免修复卡挂起时重复触发源卡 triage。

### 3. 任务目录隔离、欠账申报封闭载体与 `update_task` 档位修复（`6874f3b1`、`c4670ed1`、`fda10455`）

- **任务目录按 `(slug, localId)` 隔离（`6874f3b1`）**：`forge_dirs` 注册表中 `task_loop.task_dir` 的 `params` 由 `&["localId"]` 改为 `&["slug", "localId"]`，路径解析为 `task-dispatch/<slug>/<localId>`；同步更新 `hooks.rs`、`task_settle_tools.rs`、`dir_tools.rs`（`ForgeResolvePathArgs.dest` 描述）及全部调用点（历史旧目录 `task-dispatch/<localId>` 不自动迁移）。
- **欠账申报封闭载体规则（`c4670ed1`）**：`forge-task/src/submit.rs` 的 `enforce_debt_gate` 收敛为封闭合法载体集合（其余路径一律返回 `ERR_EVIDENCE_DEBT_SPEC_NOT_E2E`）：
  1. e2e journey spec：`*.spec.ts`（保留 `slug-segment-miss`、盘面文件存在性与 `E2E_TIERS` 校验）；
  2. Rust UI 走查场景：`**/tests/visual/scenarios/*.rs`（豁免 `slug-segment-miss`，保留盘面文件存在性与 `E2E_TIERS` 校验）；
  3. 规格走查/使用设计文档：`.forge/specs/<slug>/design/ui-usage.md`（保留 `slug` 段匹配、盘面文件存在性与 `E2E_TIERS` 校验）。
- **`update_task` 档位列名与子集校验（`fda10455` + 潜在缺口）**：修正 `crates/forge-task/src/update.rs` 中误写的 SQL 列名 `tiers_json` → `tiers`；遵守 `forge-task` 不依赖 `forge-spec` 红线，由 `handle_update_task` 传入 `UpdateTaskInput.spec_tiers: Option<&[Tier]>`，在开事务前 `collect_field_sets` 中校验新档位为所属 Spec `tiers` 的子集，越界时整条更新零落库。

### 4. 跨宿主子代理 MCP 工具白名单单点拦截（`subagent-mcp-tool-allowlist.md`）

- **架构决策（单点落地，不扩散到 MCP 服务端）**：权限校验**只在 `forge hook pre-tool-use` 一处实现**，不在 `forge-mcp` 服务端重复实现（`forge-mcp` 依赖 `pre-tool-use` 注入 `agent_type`，两者同源，双层不构成独立信任边界）。
- **判定与反查规则**：
  - 仅在 `session.is_worker` 为真时触发；主会话不受限。比对前统一剥离三宿主工具名前缀（`mcp__forge__` / `mcp_forge_` / 裸名）归一为裸工具名。
  - **通用子代理身份登记与反查**：`worker_start` 除原有 `in_flight` 任务尝试登记外，对非任务循环子代理（如交叉评审、`triage-analyst`、设计/任务评审）也记录轻量会话身份映射（以 `agent_id` 或 Antigravity 子代理 `session_id` 为键映射 `agent_type`）。当 `PreToolUse` 事件自带 `agent_type` 时保持零查库；仅在 `is_worker && agent_type.is_none()` 时按 `agent_id`（Claude/Codex）或子代理 `session_id`（Antigravity）反查。
  - **白名单来源与正本对齐**：白名单查找同时覆盖内嵌专家清单（`crates/forge-agents/src/assets.rs`）与自定义专家目录（`$FORGE_HOME/capabilities/experts/`）；上线硬拦截前先盘点并对齐全部内置专家正本 `tools:` 与正文所需 Forge MCP 工具（如 `assets/experts/ac-auditor.md` 补齐 `query_spec`、`forge_resolve_path`）。
  - **fail-closed 边界**：未知专家或反查无 `agent_type` 时遵循 fail-closed，拒绝所有写工具，仅放行封闭只读工具集（`list_*`、`query_*`、`get_bug`、`task_stats`、`forge_dirs`、`forge_resolve_path`、`restore_context`）；已知专家调用白名单外任意 Forge MCP 工具一律返回 `HookOutcome::Deny` 并附越权说明。

### 5. 补齐 `code-reviewer` 专家正本并接入交叉评审

- 在 `assets/experts/` 新增 `code-reviewer.md`（只读工具白名单：`read, grep, glob, submit_task, query_task, task_stats, list_tasks`，保留 Codex `read-only` 沙箱，正本注明通过读文件评审改动与测试），并注册进 `crates/forge-agents/src/assets.rs` 内嵌清单。
- 将收尾交叉评审指引（`crates/forge-dispatch/src/brief.rs`、`crates/forge-mcp/src/tools/claim_tools.rs`、`assets/skills/run-tasks/SKILL.md`）统一调整为 `architect`、`code-reviewer` 与 `ac-auditor`，让 `design-reviewer` 回归实现前的设计评审职责。
- 同步更新 `assets/experts/ac-auditor.md` 与 `assets/experts/security-auditor.md` 的职责边界描述指向 `code-reviewer`，并刷新对应单测与 golden 夹具。

### 6. `forge_home` 统一根定位与消除多处硬编码（`694d4785`）

- **现状**：`discover_forge_home` 将历史 `dsh-desktop` 的 `AppData` 路径排在 `~/.dsh/forge` 之前；同时安装器在 `mcp_config.json` / `config.toml` 硬编码写入 `env.FORGE_HOME` 而 `hooks.json` 未写、`studio-settings.json` 又存在 `forge_home` 内部，导致 Finder 启动的 Studio.app、MCP 与 Hook 在多库机器上静默分叉。
- **目标形态**：
  - **统一根定位序与全局根指针（`forge-infra`）**：`discover_forge_home` 优先级收敛为 `FORGE_HOME` 环境变量（仅作测试/临时隔离覆盖） → 固定位置全局根指针文件（`~/.dsh/forge-home`，由 Studio 设置页切换，Finder App / CLI / MCP / Hook 四端共享） → `~/.dsh/forge`（用户默认根） → `AppData`（仅当 `~/.dsh/forge` 不存在时的历史兼容回退，不再抢占默认根）；提供多库冲突探测接口列出本机存在的全部 `forge.db` 候选。
  - **去硬编码与旧配置对齐（`forge-agents` + `forge-ui`）**：安装器登记三宿主 MCP 与 Hook 时不再硬编码 `FORGE_HOME`（也不新增 `--forge-home` 参数），统一由运行期 `discover_forge_home` 读全局根指针，切换根时三端自动同步、零配置漂移；`mcp_read` 兼容检测既有配置中残留的硬编码 `env.FORGE_HOME`，若与当前活跃根不一致则标「过期」，一键重装即清理旧硬编码对齐单一事实源。
  - **Studio 设置页可见性与冲突告警（`forge-ui`）**：设置页展示当前活跃 `forge_home` 路径并支持切换写入全局根指针；检测到本机存在多个 `forge.db` 候选时显式提示冲突与当前所读库路径，不再静默分叉。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-task/src/{fixchain,submit,transition}.rs`、`crates/forge-dispatch/src/{escalations,pending,settle}.rs`、`crates/forge-mcp/src/tools/{task_transition_tools,task_cards_tools}.rs`、`crates/forge-ui/src/studio_read.rs`、`crates/forge-ui/src/pages/project/overview.rs` | 改 | `RestoredTaskRef` 补 `task_id` 并由 `SubmitOutcome`/`TransitionOutcome` 回传；5 条写路径（含 `interrupt_task` 与 `transition` 自动恢复）统一写 `escalation.resolved`；`pending.rs` 互斥分工、去全量 `blocked`、统一 `key = task_id` 去重；UI 区分 `blocked`/`completed` 异常动作并防重 |
| `crates/forge-dispatch/src/{stop,runs,attempts,triage}.rs`、`crates/forge-mcp/src/tools/task_transition_tools.rs`、`assets/skills/run-tasks/SKILL.md` | 改 | `hook_stop` 切链头前解绑旧 run、空链头零任务直接放行并写 stderr、按新链头做 `notify` 去重；`requeue_task` 接入排除 `AttemptWorkerStopped` 的真实在飞谓词；`triage` 引入 1800s 超时计次与 `pending_of` 同步判定；`has_live_successor` 纳入 `suspended` |
| `crates/forge-infra/src/forge_dirs/mod.rs`、`crates/forge-dispatch/src/hooks.rs`、`crates/forge-mcp/src/tools/{task_settle_tools,dir_tools}.rs`、`crates/forge-task/src/{submit,update}.rs`、`crates/forge-mcp/src/tools/task_cards_tools.rs` | 改 | `task_loop.task_dir` 增补 `slug`；`submit.rs` 封闭欠账载体集合与 `slug-segment-miss` 豁免口径；`update.rs` 修正 `tiers_json` → `tiers` 并接 `UpdateTaskInput.spec_tiers` 事务前校验 |
| `crates/forge-cli/src/hook/mod.rs`、`crates/forge-dispatch/src/hooks.rs`、`crates/forge-agents/src/{lib,render}.rs`、`assets/experts/*.md`、`.forge/issues/subagent-mcp-tool-allowlist.md` | 改 | `worker_start` 补充非循环子代理身份映射；`pre_tool_use` 单点白名单核验（前缀归一、支持自定义专家、fail-closed 封闭只读放行集）；对齐内置专家 `tools:`；更新 issue 结案 |
| `assets/experts/code-reviewer.md`（新）、`crates/forge-agents/src/assets.rs`、`crates/forge-dispatch/src/brief.rs`、`crates/forge-mcp/src/tools/claim_tools.rs`、`assets/skills/run-tasks/SKILL.md`、`assets/experts/{ac-auditor,security-auditor}.md` 及单测/golden 夹具 | 新建/改 | 新增 `code-reviewer` 专家并注册；交叉评审指引切为 `architect` + `code-reviewer` + `ac-auditor`；对齐边界文案与测试夹具 |
| `crates/forge-infra/src/forge_home/mod.rs`、`crates/forge-agents/src/install/{mcpjson,mcptoml,registry,mcp_read,mod}.rs`、`crates/forge-ui/src/{mcp_page,pages/settings}.rs`、`crates/forge-ui/tests/visual/scenarios/settings.rs` | 改 | 调整 `discover_forge_home` 定位序并引入固定全局根指针与多库探测；安装器去除 MCP 硬编码 `env.FORGE_HOME`（Hook 亦不硬编码），`mcp_read` 检测旧硬编码漂移并支持重装清理；设置页展示/切换 `forge_home` 与多库冲突告警 |

## tiers 交付档位

- `internal-api`：调度内核（待裁决离态闭环与读面投影、Stop 链头切换、真实在飞占用谓词、Triage 1800s 超时计次与后继判定、通用子代理身份反查）、任务内核（`RestoredTaskRef` 回传、`update_task` 列名与子集校验、`evidence_debt` 封闭载体校验）、目录解析与 UI 写缝。
- `public-api`：`forge hook pre-tool-use` 跨三宿主子代理 MCP 工具白名单单点拦截；`forge install` 将新增 `code-reviewer` 安装至三家宿主。
- `ui`：待裁决列表受阻/异常行文案定型、按态区分按钮集与执行后刷新移除。
- `function`：交叉评审指引文案与名册单测/golden 夹具更新。
- `docs`：`run-tasks` 技能回合外续跑口径、`.forge/issues/subagent-mcp-tool-allowlist.md` 结案更新与相邻专家边界文案更新。

## Goals 与 AC

### Goal 1 待裁决生命周期、全写路径闭环与读面口径修正

- 修复 `f5822446`：`RestoredTaskRef` 包含 `task_id` 且 `SubmitOutcome` 回传自动恢复列表，经 `submit_task` 完成前置卡触发 `run_restore_hook` 自动恢复 `blocked → pending` 时，联动写入 `escalation.resolved` 解除 `BLOCKED_KINDS`，后续同卡再次进入 `blocked` 不再复活旧待裁决。〔internal-api〕
- 经 `update_task` 修改依赖触发 `restore_blocked_waiter` 自动恢复 `blocked → pending` 时，联动写入 `escalation.resolved` 解除 `BLOCKED_KINDS`。〔internal-api〕
- `TransitionOutcome` 回传自动恢复列表，经 `mcp_forge_transition_task`、UI `studio_read::transition_task_status` 或 UI `DecisionWrite::interrupt_task` 将任务移离 `blocked`（解 `BLOCKED_KINDS`）或 `completed`（解 `BRANCH_CHECK_KIND`）以及触发 `run_restore_hook` 自动恢复时，均写入 `escalation.resolved`。〔internal-api〕
- `pending_decisions` 与 `pending_decision_counts` 中 `awaiting_answer` 仅投影 `escalated`、`blocked_failed` 仅投影未解除的 `triage_over_limit` / `triage_replay_failed` / `branch_check_rollback_failed`（移除全量 `tasks.blocked()`），统一以真实 `task_id` 作为 `key` 并按 `task_id` 去重，且计数与列表同源一致。〔internal-api〕
- UI 待裁决写缝执行「手动派生修复卡」前校验是否存在活修复卡：已有活修复卡时拒绝重复派生并返回明确提示；无活修复卡时创建修复卡并同步写入 `escalation.resolved`。〔internal-api〕
- Forge Studio 概览页待裁决列表中，`blocked` 异常行按钮定型为「手动派生修复卡 / 转中断」（不再出现「批准派生修复卡」），`completed` 回滚失败行仅显示「转中断」，点击执行成功后列表刷新移除该待裁决行。〔ui〕

### Goal 2 Stop Hook 跨容器续跑、在飞占用护栏与 Triage 防死锁

- 修复 `f6aaa625`（面 1）：当前绑定容器 `node_done` 且存在开链新链头时，`hook_stop` 对旧容器写入 `run.driver_detached` 解除旧绑定并切至新链头调用 `claim_step`；若新链头未开 `run` 而返回 `AwaitingHuman`，`notify` 按新链头 `slug` 查询 `Stream::Escalation` 做首次通报去重。〔internal-api〕
- 切换至开链新链头时，若新链头任务数为 0（尚未拆解），`hook_stop` 不调用 `claim_step`，直接返回 `StopDecision::Allow` 并将「链头 <slug> 未拆解」写入 stderr 诊断。〔internal-api〕
- 修复 `f6aaa625`（面 2）：`assets/skills/run-tasks/SKILL.md` 补充 worker 回合外完成唤醒后的续跑指引，避免循环静默停滞。〔docs〕
- `handle_requeue_task` 接入 dispatch 层真实在飞占用谓词：对存在未结算、未释放且未收到 `AttemptWorkerStopped` 尝试的 `in_progress` 任务返回 `ERR_TASK_IN_FLIGHT` 拒绝重排；对已收到 `AttemptWorkerStopped` 的异常退出任务放行重排。〔internal-api〕
- `triage.requested` 超过 `TRIAGE_TIMEOUT_SECS = 1800` 秒未收到 `submit_triage` 时，`classify` 与 `pending_of` 同步判定超时失效：写入计次 `triage.submitted(outcome="timeout", counted=true)`，累计 `< 3` 次回退 `Fresh` 重新下发 `TriageRequired`，累计 `>= 3` 次写入 `escalation.opened(triage_over_limit)` 并返回 `AwaitingHuman`，且超时后迟到的 `submit_triage` 被拒绝。〔internal-api〕
- `triage::has_live_successor` 将 `suspended` 后继纳入活后继集合，不因修复卡挂起而对源卡重复发起 triage。〔internal-api〕

### Goal 3 任务目录隔离、欠账申报封闭载体与 `update_task` 档位修复

- 修复 `6874f3b1`：`task_loop.task_dir` 参数表包含 `slug` 与 `localId` 并解析至 `task-dispatch/<slug>/<localId>`，同步更新全部调用点与 `dir_tools` 参数描述，不同容器同 `localId` 任务互不覆盖 `resume.md` 与证据目录。〔internal-api〕
- 修复 `c4670ed1`：`submit_task` 的 `evidence_debt.specs` 接受封闭合法载体集合（`*.spec.ts`、`**/tests/visual/scenarios/*.rs`、`.forge/specs/<slug>/design/ui-usage.md`）并拒绝集合外路径（`ERR_EVIDENCE_DEBT_SPEC_NOT_E2E`）；走查场景 `.rs` 豁免 `slug-segment-miss`，三类载体均保留盘面文件存在性与 `E2E_TIERS` 档位校验。〔internal-api〕
- 修复 `fda10455`：`update_task` 更新 `tiers` 时写入真实列 `tiers` 不再触发 `no such column: tiers_json`，且其余字段同事务生效。〔internal-api〕
- `update_task` 由调用方传入 `UpdateTaskInput.spec_tiers` 在事务前校验新档位为所属 Spec `tiers` 的子集，越界时整条更新拒绝且同请求中的其他字段零落库。〔internal-api〕

### Goal 4 跨宿主子代理 MCP 工具白名单单点拦截

- `forge hook pre-tool-use` 对 `session.is_worker == true` 的 `StudioMcp` 调用，统一剥离三宿主前缀（`mcp__forge__` / `mcp_forge_` / 裸名）后对照内嵌与自定义专家正本 `tools:` 白名单核验，越权调用当场返回 `HookOutcome::Deny`（主会话不受拦截）；未知或未登记 `agent_type` 遵循 fail-closed 仅放行封闭只读工具集，拒绝全部写工具。〔public-api〕
- `worker_start` 为非任务循环子代理（含评审类与 `triage-analyst`）同步记录会话身份映射，当 `PreToolUse` 未直带 `agent_type` 时，`pre-tool-use` 按 `agent_id`（Claude/Codex）或子代理 `session_id`（Antigravity）反查完成白名单核验；同步补齐内置专家正本（如 `ac-auditor.md`）缺失的合法只读 Forge MCP 工具声明。〔internal-api〕
- 更新 `.forge/issues/subagent-mcp-tool-allowlist.md` 记录单点 Hook 根治方案与结案状态。〔docs〕

### Goal 5 补齐 `code-reviewer` 专家并接入交叉评审

- 新增 `assets/experts/code-reviewer.md`（只读代码评审工具白名单）并注册进 `crates/forge-agents/src/assets.rs`，经 `forge install` CLI 命令可正常安装至 Claude Code、Antigravity、Codex 三家宿主。〔public-api〕
- 收尾交叉评审指引（`brief.rs`、`claim_tools.rs`、`assets/skills/run-tasks/SKILL.md`）统一指向 `architect`、`code-reviewer` 与 `ac-auditor`，且名册校验单测与 golden 夹具全部通过。〔function〕
- `assets/experts/ac-auditor.md` 与 `assets/experts/security-auditor.md` 的职责边界描述统一指向 `code-reviewer`。〔docs〕

### Goal 6 `forge_home` 统一根定位与消除多处硬编码

- 修复 `694d4785`：`discover_forge_home` 定位序调整为 `FORGE_HOME` 环境变量 → 固定全局根指针文件（`~/.dsh/forge-home`） → `~/.dsh/forge` → `AppData` 兼容回退（`~/.dsh/forge` 存在时不再静默优先命中 `AppData` 旧库），并提供多库冲突探测接口列出本机存在的全部 `forge.db` 候选。〔internal-api〕
- `forge install` 登记三宿主 MCP（`mcp_config.json` / `config.toml` / `claude mcp add`）与 Hook（`hooks.json`）时不再硬编码写入 `FORGE_HOME`（统一依赖 `discover_forge_home` 全局根指针）；`mcp_read` 兼容检测既有配置残留的硬编码 `env.FORGE_HOME`，若与当前活跃根不一致则标「过期」，一键重装即清掉旧硬编码对齐单一事实源。〔internal-api〕
- Forge Studio 设置页展示当前活跃 `forge_home` 路径并支持切换写入全局根指针；检测到本机存在多个 `forge.db` 候选时显式提示冲突与当前所读库路径，经 UI 走查取证核验。〔ui〕
