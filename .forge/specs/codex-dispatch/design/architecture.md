# codex-dispatch 架构与边界设计

> Spec：[../spec.md](../spec.md)。前置设计：[../../codex-install/design/architecture.md](../../codex-install/design/architecture.md)、[../../task-dispatch/design/api-usage.md](../../task-dispatch/design/api-usage.md)。
> 本文覆盖模块边界、内核接口签名、数据流与测试缝；对外 `hooks.json` 配置格式与 `forge hook --agent codex` 四入口 JSON 契约见 [api-usage.md](api-usage.md)。

## 0. 模块边界与依赖图

```mermaid
flowchart TB
    subgraph cli["forge-cli"]
        h_mod["hook/mod.rs\n移除 Codex 短路 + Kernel 构造缝"]
        h_norm["hook/normalize.rs\nCodex 四入口归一 + 必填字段校验"]
        h_rend["hook/render.rs\nCodex 复用 Claude 信封渲染"]
        i_mod["install/mod.rs\n前置 hooks::validate + /hooks 提示"]
        i_host["install/host.rs\nLayout.hooks_file 单源落点"]
        i_hooks["install/hooks.rs\nCodex hooks.json 幂等读写与卸载"]
        skill["assets/skills/run-tasks/SKILL.md\nCodex spawn_agent 映射"]
    end

    subgraph mcp["forge-mcp"]
        claim_t["tools/claim_tools.rs\nProbeHost + ProbeContext\nHostAgentDirProbe 动态探测\nERR_SESSION_CONTEXT_MISSING 补 codex"]
        srv["server.rs\nServerCtx 持动态 HostAgentDirProbe"]
    end

    subgraph disp["forge-dispatch"]
        d_hooks["hooks.rs\nworker_start_merged（8000 字符防截断）\nworker_stop 单尝试未绑定回落"]
        d_brief["brief.rs（复用）\ncompose_dispatch_brief / compose_triage_prompt"]
        d_stop["stop.rs\n透传 WorkerStopOutcome 诊断"]
        d_err["errors.rs\nDispatchError::Io"]
    end

    h_mod --> h_norm
    h_mod --> h_rend
    h_mod --> d_hooks
    h_mod --> d_stop
    h_mod --> claim_t
    h_rend --> claim_t
    i_mod --> i_host
    i_mod --> i_hooks
    srv --> claim_t
    d_hooks --> d_brief
    d_hooks --> d_err
    d_stop --> d_hooks
```

- **依赖方向合规**：严格维持 `forge-cli -> forge-mcp -> forge-dispatch -> forge-task / forge-spec -> forge-infra -> forge-db`，不新增 crate 级依赖边，不改动 `lints/` 与 `Cargo.toml`。
- **职责单点**：
  - `forge-cli/src/hook/` 只做输入 JSON 归一、装配 `Kernel` 与输出 JSON 信封渲染，不含业务判定。
  - `forge-dispatch/src/hooks.rs` 承载合并注入判定、8,000 字符溢出原子落盘、解绑回落、`cwd` 对账、幂等事件去重与 `worker-stop` 单尝试回落。
  - `forge-mcp/src/tools/claim_tools.rs` 承载跨宿主动态 `ExpertProbe`，`forge-cli` 的 `stop` 入口直接复用，消除重复探测实现。
  - `forge-cli/src/install/host.rs` 成为三宿主 `hooks_file` 的单一事实源，`install/hooks.rs` 不再硬编码宿主路径。

---

## 1. `forge-dispatch`：Codex `SubagentStart` 合并注入与 `worker-stop` 回落

### 1.1 新增内核入口与类型签名（`crates/forge-dispatch/src/hooks.rs`）

保持既有 `worker_start` 签名不变（服务 Claude Code / Antigravity 零回归），新增 Codex 合并注入入口：

```rust
pub const MERGED_CONTEXT_INLINE_LIMIT: usize = 8_000;
pub const DISPATCH_BRIEF_FILE_NAME: &str = "dispatch-brief.md";
pub const TRIAGE_PROMPT_FILE_NAME: &str = "triage-prompt.md";

#[derive(Debug, Clone)]
pub struct MergedWorkerStartInput<'a> {
    pub session_id: &'a str,
    pub agent_id: &'a str,
    pub agent_type: Option<&'a str>,
    pub worker_core: &'a str,
    pub paths: Option<&'a DispatchPaths>,
    pub validity_domain: &'a str,
}

pub fn worker_start_merged(
    conn: &Connection,
    clock: &dyn Clock,
    input: &MergedWorkerStartInput<'_>,
) -> Result<WorkerStartOutcome, DispatchError>;
```

- `DispatchError`（`crates/forge-dispatch/src/errors.rs`）新增 `Io(#[from] std::io::Error)`，错误码映射为 `ERR_DISPATCH_INTERNAL`，用于承载溢出落盘 IO 失败。
- 将 `hooks.rs` 内部辅助函数 `compose_task_brief`、`compose_triage_prompt_text`、`record_analyst_dispatched` 抽离为不依赖 `PreToolUseDispatch` 的内部函数，供 `pre_tool_use_dispatch` 与 `worker_start_merged` 共用。

### 1.2 `worker_start_merged` 决策流

```mermaid
flowchart TD
    S["worker_start_merged(input)"] --> B{"active_binding(session_id)?"}
    B -->|"命中"| C["(project_key, slug)"]
    B -->|"无活跃绑定"| FB{"fallback_attempt_container\n(session_id, agent_id)?"}
    FB -->|"命中未结束尝试"| C
    FB -->|"未命中"| PASS0["放行 Pass"]

    C --> CW{"paths 存在且\npaths.project_key == project_key?"}
    CW -->|"否"| DIAG_CWD["放行 + diagnostics\n（不注入、不落事件）"]
    CW -->|"是"| SW["sweep_stalled"]

    SW --> TR{"agent_type == triage-analyst\n且容器存在待提交处置?"}
    TR -->|"是"| TR_EV["幂等记 triage.analyst_dispatched\n（最新 triage.requested 后仅一次）"]
    TR_EV --> TR_LEN{"处置提示词\nchars().count() <= 8000?"}
    TR_LEN -->|"是"| TR_IN["Inject(处置提示词全文)"]
    TR_LEN -->|"否"| TR_FILE["原子写 TASK_DIR/triage-prompt.md\nInject(必读绝对路径指令)"]

    TR -->|"否"| IF{"容器存在 in_flight 尝试?"}
    IF -->|"空"| PASS1["放行 Pass"]
    IF -->|"非空"| MT{"存在匹配 agent_type\n或 forge-worker 的尝试?"}

    MT -->|"否"| MM{"in_flight.len() == 1?"}
    MM -->|"是"| MM_EV["记 attempt.agent_type_mismatch\n放行 Pass"]
    MM -->|"否"| MM_D["放行 + diagnostics\n（不猜测）"]

    MT -->|"是"| PICK["定位目标尝试 + 幂等记\nattempt.worker_started"]
    PICK -->|"多尝试竞争无法归属"| PICK_D["放行 + diagnostics"]
    PICK -->|"唯一命中 attempt"| COMP["拼装 worker_core + --- + brief"]
    COMP --> LEN{"合并文本\nchars().count() <= 8000?"}
    LEN -->|"是"| INJ["Inject(合并正文)"]
    LEN -->|"否"| OVF["原子写 TASK_DIR/dispatch-brief.md\nInject(worker_core + 必读路径指令)"]
```

关键边界与不变量：

- **处置支路先于 `in_flight` 判空**：任务处于 `blocked` 态等待处置时，容器通常没有 `in_progress` 尝试；处置判定必须在 `in_flight.is_empty()` 之前执行。处置支路绝不注入编码纪律，也绝不记 `attempt.agent_type_mismatch`。
- **目标尝试定位与 `attempt.worker_started` 幂等去重**：
  1. 先在容器 `Stream::Attempt` 事件中查是否存在与 `(input.session_id, input.agent_id)` 已绑定的 `AttemptWorkerStarted` 且对应尝试仍在 `in_flight`：命中则直接复用该尝试且**不重复写** `attempt.worker_started`。
  2. 否则从匹配 `agent_type` 的 `in_flight` 尝试中筛出尚未收到 `AttemptWorkerStarted` 的集合 `unstarted`：恰 1 条时写入 `attempt.worker_started(worker_agent_id = input.agent_id, ...)`；0 条且 `matched_attempts.len() == 1` 时复用该尝试不重写事件；其余多条竞争场景不猜测，返回 `diagnostics`。
- **8,000 UTF-8 字符防截断与原子落盘**：
  - 阈值按 `str::chars().count() <= 8_000` 判定（非字节数）。
  - 超限时仅将**任务简报**或**处置提示词**落盘至运行时卷宗目录 `TASK_DIR/dispatch-brief.md` 或 `TASK_DIR/triage-prompt.md`（由 `DispatchPaths::task_dir(local_id)` 解析，位于 `forge_home` 下，不在项目仓库内）。
  - 落盘走同目录临时文件 `.{name}.tmp-{pid}-{uuid}` → `fs::rename` 原子替换；失败时清理临时文件并返回 `DispatchError::Io`。
  - 编码溢出态 `additionalContext` 为 `worker_core`（约 2.6k 字符）+ 必读 `DISPATCH_BRIEF_FILE` 绝对路径指令（约 200 字符），总长远低于 8,000 字符，零截断风险。
- **`cwd` 与 `active_binding` 对账**：`paths` 缺失或 `paths.project_key != project_key` 时 fail-closed 放行并返回 `diagnostics`（不注入、不落盘、不写事件）；对账通过后 `BriefPaths` 的 `project_root`、`task_dir`、`spec_file`、`design_dir` 全部取自 `paths`。

### 1.3 `worker-stop` 单尝试未绑定回落

在 `crates/forge-dispatch/src/hooks.rs` 中扩展 `WorkerStopOutcome` 与 `locate_attempt`：

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerStopOutcome {
    Block(String),
    Diagnostics(Vec<String>),
    Pass,
}
```

`locate_attempt` 三级查找顺序：

1. **精确流匹配（不依赖活跃绑定）**：按 `(input.session_id, input.agent_id)` 扫描 `EventLog::list_by_session(session_id, Stream::Attempt)` 中的 `AttemptWorkerStarted`，取最近匹配尝试。
2. **Transcript 反查（Claude Code 专属）**：若提供了 `(paths, transcript_path)`，扫描前 200 行 `TASK_ID: <slug>/<local_id>` 反查尝试。
3. **单尝试未绑定回落（新增）**：若前两级未命中，查 `active_binding(conn, clock, input.session_id)` 取得活跃绑定容器 `(project_key, slug)`，折叠该容器 `Stream::Attempt` 并筛选 `executing` 且未结算、未释放的尝试集合 `unsettled`：
   - `unsettled.len() == 1` → 命中该唯一在途尝试，进入正常的首次拦停（写 `attempt.submit_reminded`）/ 二次放行（写 `attempt.worker_stopped(settled=false, exited_without_submit=true)`）逻辑。
   - `unsettled.len() > 1` → **不猜测**，返回 `WorkerStopOutcome::Diagnostics(vec![...])`，由入口层写 stderr 并放行。
   - `unsettled.is_empty()` 或无活跃绑定 → 返回 `WorkerStopOutcome::Pass`。

`crates/forge-dispatch/src/stop.rs` 中分流调用 `worker_stop` 处同步匹配 `WorkerStopOutcome::Diagnostics(_)` 映射为 `StopDecision::Allow`。

---

## 2. `forge-mcp`：跨宿主动态 `ExpertProbe` 与错误文案补齐

### 2.1 接口签名升级（`crates/forge-mcp/src/tools/claim_tools.rs`）

`forge mcp` 为宿主无关常驻进程，启动时无 `--agent` 上下文。将 `ExpertProbe` 从无参升级为按调用上下文动态探测：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeHost {
    ClaudeCode,
    Antigravity,
    Codex,
}

impl ProbeHost {
    #[must_use]
    pub fn from_session_id(session_id: &str) -> Option<Self>;
}

#[derive(Debug, Clone, Copy)]
pub struct ProbeContext<'a> {
    pub session_id: &'a str,
    pub project_root: Option<&'a Path>,
}

pub trait ExpertProbe: Send + Sync {
    fn is_installed(&self, expert: &str, ctx: &ProbeContext<'_>) -> bool;
}

#[derive(Debug, Clone)]
pub struct HostAgentDirProbe {
    home_root: Option<PathBuf>,
}

impl HostAgentDirProbe {
    #[must_use]
    pub fn from_env(probe: &dyn EnvProbe) -> Self;

    #[must_use]
    pub fn with_home_root(home_root: Option<PathBuf>) -> Self;
}

#[must_use]
pub fn render_claim_receipt(
    receipt: &ClaimReceipt,
    experts: &dyn ExpertProbe,
    ctx: &ProbeContext<'_>,
) -> String;
```

### 2.2 三宿主探测目录与布局映射

`HostAgentDirProbe::is_installed(expert, ctx)` 先探测项目级目录（`ctx.project_root` 存在时），未命中再探测用户级目录（`self.home_root` 存在时）；目标路径须为普通文件（`metadata.is_file()`）：

| `session_id` 前缀 | `ProbeHost` | 项目级目录 | 用户级目录 | 专家文件路径 |
|---|---|---|---|---|
| `claude-code:` | `ClaudeCode` | `<project_root>/.claude/agents` | `<home_root>/.claude/agents` | `<dir>/<expert>.md` |
| `agy:` | `Antigravity` | `<project_root>/.agents/agents` | `<home_root>/.gemini/config/agents` | `<dir>/<expert>/agent.md` |
| `codex:` | `Codex` | `<project_root>/.codex/agents` | `<home_root>/.codex/agents` | `<dir>/<expert>.toml` |
| 其余 / 缺前缀 | `None` | — | — | 直接返回 `false`（回落 `forge-worker`） |

- **`crates/forge-mcp/src/render.rs`**：同步 re-export `ProbeContext`、`ProbeHost`、`HostAgentDirProbe`。
- **`crates/forge-mcp/src/tools/claim_tools.rs`**：
  - `handle_claim_task` 构造 `ProbeContext { session_id: &session_id, project_root: Some(&address.project_root) }` 传入 `render_claim_receipt`。
  - `session_context_missing()` 的 `hint` 更新为：`"请先运行 forge install --agent claude（或 agy / codex）安装 hook 并重启会话；不要手填或猜测 session_id"`。
- **`crates/forge-mcp/src/server.rs`**：`ServerCtx::new` 继续用 `HostAgentDirProbe::from_env(deps.probe.as_ref())` 构造，无破坏性变动。
- **`crates/forge-cli/src/hook/mod.rs`**：移除冗余的私有 `HookExpertProbe`，`Kernel` 直接持有 `Arc<dyn ExpertProbe>`（生产 `assemble()` 装配 `HostAgentDirProbe::from_env(&SystemProbe)`，测试组合根可注入自定义替身）。

---

## 3. `forge-cli/src/install/`：Codex `hooks.json` 管理与前置校验

### 3.1 `install/host.rs` 落点表扩展

在 `Layout` 结构体追加 `pub hooks_file: PathBuf`（三宿主 × 两作用域全部收口于此）：

| Agent × Scope | `hooks_file` |
|---|---|
| `Claude × User` | `<home_root>/.claude/settings.json` |
| `Claude × Project` | `<project_root>/.claude/settings.json` |
| `Antigravity × User` | `<home_root>/.gemini/config/hooks.json` |
| `Antigravity × Project` | `<project_root>/.agents/hooks.json` |
| `Codex × User` | `<home_root>/.codex/hooks.json` |
| `Codex × Project` | `<project_root>/.codex/hooks.json` |

### 3.2 `install/hooks.rs` 前置校验、幂等读写与卸载落态

接口签名：

```rust
pub(crate) fn validate(agent: Agent, file: &Path) -> Result<(), io::Error>;
pub(crate) fn install(agent: Agent, file: &Path, exe: &Path) -> Result<Outcome, io::Error>;
pub(crate) fn uninstall(agent: Agent, file: &Path) -> Result<Outcome, io::Error>;
```

- **Codex 4 条目清单**：
  - `PreToolUse`：`matcher = Some("mcp__forge__.*")`，`cli = "pre-tool-use"`
  - `SubagentStart`：`matcher = None`，`cli = "worker-start"`
  - `SubagentStop`：`matcher = None`，`cli = "worker-stop"`
  - `Stop`：`matcher = None`，`cli = "stop"`
- **命令特征幂等识别**：`marker(entry, Agent::Codex)` = `"hook <entry.cli> --agent codex"`，不绑死 `forge` 绝对路径。安装先移除同事件下匹配该特征的旧组再追加新组；非 Forge 事件与同事件下非 Forge 组在 JSON 语义上完整保留。
- **前置校验 `validate(agent, file)`**：
  - `NotFound` 或空/纯空白文件 → `Ok(())`。
  - 非法 JSON 或顶层非 JSON 对象 → `Err(InvalidData)`。
  - `Claude | Codex`：若存在 `"hooks"` 键但非对象，或待写入事件键存在但非数组 → `Err(InvalidData)`。
- **Codex 卸载落态差异**：
  - 文件不存在 → 返回 `Ok(Outcome::Absent)`，不创建文件。
  - 文件存在但不含本应用 4 条 hook → 返回 `Ok(Outcome::Absent)`，不写盘。
  - 移除本应用条目后，若某事件数组为空则删除该事件键；若 `"hooks"` 对象变空，**仍将 `"hooks": {}` 写回顶层**（保留 `{"hooks":{}}`，不删用户文件，区别于 Claude `settings.json` 移除整个 `"hooks"` 键）。

### 3.3 `install/mod.rs` 编排与信任提示

1. **整条安装 fail-closed 前置校验**：在 `run_with_reporter_at` 进入任何文件写入（含 `mcptoml`/`mcpjson`/`permissions`/`block`/`skill`/`expert`）之前，执行 `if !args.uninstall { hooks::validate(args.agent, &layout.hooks_file)?; }`。若目标 `hooks.json` 非法，整条安装立即报错退出且零文件落盘。
2. **解除 `codex-install` 期跳过分支**：`install` 与 `uninstall` 均对全部三宿主统一调用 `hooks::install/uninstall(args.agent, &layout.hooks_file, ...)` 与 `report_hooks`。
3. **尾部 `/hooks` 信任提示**：`Agent::Codex` 安装成功后向 stdout 追加提示：
   `"提示：Codex 对本地/项目 hooks.json 按内容哈希做信任审查，请在 Codex 交互界面中执行一次 /hooks 确认信任。"`

---

## 4. `forge-cli/src/hook/`：四入口接入与资产补齐

### 4.1 `hook/normalize.rs`

- 移除 `codex-install` 期的 `Agent::Codex => Err("Codex 调度 hooks 尚未接入")` 短路。
- 引入结构化归一错误（实现 `Display` 供 `hook_stderr` 输出）：
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub(crate) enum NormalizeError {
      InvalidJson(String),
      RootNotObject,
      MissingField { entry: EntryKind, field: &'static str },
  }
  ```
- `Agent::Codex` 字段映射与必填校验：
  - `session_of`：读 `"session_id"` 并加 `"codex:"` 前缀；读 `"cwd"`、`"agent_id"`、`"agent_type"`；`is_worker = agent_id.is_some()`；`root_session_id = None`。
  - 必填字段校验（仅对 `Agent::Codex` 强制，保持既有 Claude/Agy 容错单测零回归）：
    - `PreToolUse`：`session_id`、`tool_name`
    - `WorkerStart`：`session_id`、`agent_id`、`agent_type`、`cwd`
    - `WorkerStop`：`session_id`、`agent_id`
    - `Stop`：`session_id`
  - `codex_tool_call`：仅 `tool_name.starts_with("mcp__forge__")` 归为 `ToolCall::StudioMcp { tool_name, input }`；`collaborationspawn_agent` 及全部非 Forge 工具一律归为 `ToolCall::PassThrough`（绝不解析或改写加密 `message`）。

### 4.2 `hook/render.rs`

- `render(Agent::Codex, entry, outcome)` 复用 `claude(entry, outcome)` 渲染函数：
  - `PreToolUse` + `RewriteInput` → `hookSpecificOutput.{hookEventName: "PreToolUse", permissionDecision: "allow", updatedInput}`
  - `WorkerStart` + `Inject` → `hookSpecificOutput.{hookEventName: "SubagentStart", additionalContext}`
  - `WorkerStop | Stop` + `StopReason` → `{decision: "block", reason}`
  - 四入口 `Pass` / `Diagnostics` → `None`（stdout 为空）。
- `stop_reason(receipt, experts, ctx)` 增加 `ctx: &ProbeContext<'_>` 参数透传给 `render_claim_receipt`。

### 4.3 `hook/mod.rs`

- **移除最前端 `Agent::Codex` 短路分支**。
- **`Kernel` 构造缝升级（正式路径零测试后门）**：
  ```rust
  pub(crate) struct Kernel {
      pub(crate) conn: forge_db::SharedConn,
      pub(crate) clock: Arc<dyn Clock>,
      pub(crate) forge_home: PathBuf,
      pub(crate) expert_probe: Arc<dyn ExpertProbe>,
  }
  ```
  - `assemble()` 使用 `discover_forge_home(&SystemProbe)` 与 `HostAgentDirProbe::from_env(&SystemProbe)` 构造，零测试开关/环境变量。
  - `dispatch_paths(cwd: Option<&str>, forge_home: &Path)` 接收 `kernel.forge_home`，使集成测试可将溢出文件完全隔离在临时目录内。
- **四入口路由**：
  - `PreToolUse` + `StudioMcp`：`Agent::Codex` 与 `Agent::Claude` 共享完整对象合并逻辑——保留原 `tool_input` 全部其余字段，强制覆盖 `session_id`、`cwd`（子代理另强制覆盖 `agent_id`、`agent_type`）。
  - `WorkerStart`：`Agent::Codex` 调用 `worker_start_codex_entry(kernel, &session)` → `forge_dispatch::hooks::worker_start_merged`；`Agent::Claude | Agent::Antigravity` 保持调用 `worker_start`。
  - `WorkerStop`：统一调用 `worker_stop`，将 `WorkerStopOutcome::Diagnostics(lines)` 转为 `HookOutcome::Diagnostics(lines)` 输出至 stderr。
  - `Stop`：`agent_label(Agent::Codex) => "codex"`，从 `session.cwd` 解析 `project_root` 构造 `ProbeContext`，调用 `render::stop_reason(&receipt, kernel.expert_probe.as_ref(), &probe_ctx)`。
- **退出码纪律**：`hook::run` 任何归一失败、JSON 失败或内核异常均写 stderr、stdout 为空、返回 `ExitCode::SUCCESS`（退出码恒 0）。

### 4.4 `run-tasks/SKILL.md`

在 `crates/forge-cli/assets/skills/run-tasks/SKILL.md` 的「派发：回执伪代码到本宿主派发工具的映射」节补充 Codex 映射行：

- `Codex：spawn_agent(agent_type=<type>, message=<prompt>)（派发后按需用 wait_agent 等待结果）`

---

## 5. 测试分层与取证结构

| 层级 | 载体 | 覆盖重点 |
|---|---|---|
| 单元测试（`function`） | `crates/forge-cli/tests/install_codex_hooks.rs`、`crates/forge-cli/src/install/{host,hooks}.rs` | User/Project `hooks.json` 落点、4 条目格式与 matcher、非 Forge 保留、二进制路径变更后幂等重装、空/空白文件、非法 JSON 前置拦截整条安装零落盘、卸载保留 `{"hooks":{}}`、缺失文件 `Absent`、`/hooks` 信任提示 |
| 单元测试（`function`） | `crates/forge-cli/src/hook/{normalize,render}.rs`、`crates/forge-cli/tests/skills.rs`、`crates/forge-mcp/src/tools/claim_tools.rs` | Codex 四入口归一、必填字段缺失报错、`PreToolUse` 保留原字段 + 覆盖伪造身份 + `collaborationspawn_agent` 原样放行、四入口信封渲染与放行空输出、`HostAgentDirProbe` 按三宿主前缀 + `project_root` 动态探测、`run-tasks` 渲染含 `spawn_agent`、`ERR_SESSION_CONTEXT_MISSING` 含 `codex` |
| 进程内集成测试（`internal-api`） | `crates/forge-cli/tests/hook_codex.rs`、`crates/forge-dispatch/src/hooks.rs` | 测试组合根构造 `Kernel`（真实临时 SQLite 文件库 + 隔离 `forge_home` + 注入 `ExpertProbe`），覆盖 ≤8,000 内联、>8,000 原子落盘 `TASK_DIR/dispatch-brief.md` 与 `triage-prompt.md`、`attempt.worker_started` 与 `triage.analyst_dispatched` 幂等去重、解绑后回落 `attempt` 流、`cwd` 不一致拒注与诊断、非匹配记 `agent_type_mismatch`、`worker-stop` 首次拦停/二次放行与单尝试回落、`stop` 自动步进与并发放行 |
| CLI 进程契约测试（`public-api`） | `crates/forge-cli/tests/hook_codex.rs` | 真实子进程调用 `forge hook <entry> --agent codex` 喂入非法 stdin，验证退出码 `0`、stderr 有诊断、stdout 为空 |
| 真机端到端取证（`public-api`） | 本机 `/opt/homebrew/bin/codex`（`0.177.4+`）+ 真实 `~/.codex` | 保留非 Forge 基线快照 → `forge install --agent codex --scope user` → 交互界面 `/hooks` 人工确认信任 → `.forge/tmp/` 临时项目实跑 ≤8,000 内联与 >8,000 落盘、`submit_task` 自动注入结算、`SubagentStop` 首次拦停、主会话 `Stop` 自动步进 → `forge uninstall` 核验零残留与基线完好 |

---

## 6. 跨 Spec 规则冲突核对

| 相关 Spec | 交集点 | 核对结论 |
|---|---|---|
| `codex-install` | `install/host.rs`、`install/hooks.rs`、`hook/mod.rs` | 无冲突。按 `codex-install/design/architecture.md` §6 既有约定追加 `Layout.hooks_file`、补齐 `hooks.json` 读写并替换 `hook/mod.rs` 的 Codex 占位短路分支。 |
| `task-dispatch` | `brief.rs` 零落盘约定 vs Codex 超长简报落盘 | 无冲突。`task-dispatch` 的 Claude/Agy 路径仍完全走 `PreToolUse` 内存改写、零文件落盘；Codex 溢出落盘仅在 `worker_start_merged` 且合并正文 >8,000 UTF-8 字符时触发，落于运行时 `TASK_DIR`，已由本 Spec Q3 裁决。 |
| `task-dispatch` | `ExpertProbe` 与 `render_claim_receipt` 签名升级 | 无冲突。属工作区内部 Rust API 演进，对外 MCP 工具契约与文本回执格式不变。 |
| `task-dispatch` | `ERR_SESSION_CONTEXT_MISSING` 的 `hint` 文案补入 `codex` | 无冲突。typed 错误码不变；实现时同步核对现有单测中对 `hint` 文案的断言。 |
