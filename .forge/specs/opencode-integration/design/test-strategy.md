# OpenCode v2 接入与原生优先 Plugin 调度集成 — 分层测试策略

> 依据已批准 Spec：`.forge/specs/opencode-integration/spec.md`（3 Goals / 20 AC，交付档位：`function` / `internal-api` / `public-api` / `ui` / `docs`）。
> 本方案严格遵守**装配位置判别锚**与**正式路径零测试开关铁律**：单元/集成替身全部落测试进程内或进程外契约边界，正式装配代码不接受任何测试配置分支。

---

## 1. 分层模型与预算配比

```mermaid
flowchart TB
    subgraph L4["慢层：E2E 黑盒真机（public-api / ui）"]
        E2E_OC["全隔离真机 OpenCode E2E 剧本<br/>G2.1 / G3.1 / G3.2 / G3.6（4 条 AC）"]
        E2E_UI["GPUI 桌面端视觉走查<br/>G3.5：2 个精准场景（1 条 AC）"]
    end

    subgraph L3["中层：进程外协议集成（internal-api · bun test）"]
        TS_INT["assets/hooks/opencode-forge.test.ts<br/>受管头 exe 注入 fake forge + 可控异步队列 ctx<br/>G2.2–G2.6（5 条 AC）"]
    end

    subgraph L2["中层：进程内灰盒集成（internal-api · cargo test）"]
        RS_INT["forge-agents / forge-cli 集成测试<br/>TempDir + InstallRequest / Kernel 注入<br/>G1.2 / G1.3 / G1.5 / G3.3（4 条 AC）"]
    end

    subgraph L1["快层：白盒单测与静态守卫（function / docs）"]
        UNIT["纯函数单测 + ast-grep 规则测试 + 文档核验<br/>G1.1 / G1.4 / G1.6 / G1.7 / G3.4 / G3.7（6 条 AC）"]
    end

    L1 --> L2 --> L3 --> L4
```

### 1.1 档位与验证层对齐

| 交付档位 | 对应验证层 | 装配位置判据 | 覆盖 AC 数 | 执行速度 |
|---|---|---|---|---|
| `function` | 单元测试 / 静态守卫 | 测试进程内直接调用纯函数与常量定义；`ast-grep test` 验证规则 | 5（G1.1/G1.4/G1.6/G1.7/G3.4） | 毫秒–秒级 |
| `internal-api`（Rust） | 进程内灰盒集成 | 测试进程内组装真实 `forge-agents` / `forge-dispatch` / `forge-cli::hook::Kernel` | 4（G1.2/G1.3/G1.5/G3.3） | 秒级 |
| `internal-api`（TS） | 进程外协议集成（`bun test`） | 加载真实 `assets/hooks/opencode-forge.ts`，经配置头 `exe` 接进程外 fake `forge` + 内存可控异步 `ctx` | 5（G2.2–G2.6） | 秒级 |
| `public-api` | 黑盒真机 E2E | 进程外执行真实 `forge`（`--release`）与真实 `opencode --standalone`，全隔离 `HOME`/`XDG_*`/`FORGE_HOME` | 4（G2.1/G3.1/G3.2/G3.6） | 分钟级 |
| `ui` | 真实窗口视觉走查 | `--profile walkthrough` / `--release` 起真实 GPUI 窗口、真实侧栏导航与盘面文件内容断言 | 1（G3.5） | 十秒–分钟级 |
| `docs` | 逐条判据与文档审查 | 不设测试层，由门禁与逐条内容清单核验 | 1（G3.7） | 静态 |

### 1.2 预算配比与三条执行策略判据

- **配比倾角**：20 条 AC 中，**14 条（70%）落在秒级快层/中层**（Rust 单测/集成 + `bun test` 协议集成），**5 条（25%）落在慢层真机/UI**，1 条为文档核验。高频回归面全部锚定快层；慢层只收口低层覆盖不了的真实装配链（真实 `opencode v2.7.0+` 加载插件与原生 `subagent`、真实 `forge.db` 事件闭环、真实 GPUI 窗口与跨页联动）。
- **判据一（精确执行）**：日常开发改动面 = 执行面——改 `forge-agents` 跑 `cargo test -p forge-agents`；改 `opencode-forge.ts` 跑 `bun test assets/hooks/opencode-forge.test.ts`；改 UI 先跑 `catalog`/`mcp_page` 单测，再跑 `FORGE_VISUAL_ONLY=<场景名>` 单场景走查。
- **判据二（全量仅属回归面）**：全量 `cargo gate`、全量 `visual_walkthrough` 与真机 OpenCode E2E 仅在**收口任务、跨包重构收口、发布验收**三处触发。
- **判据三（CI 门禁分层）**：
  - 提交门禁（快层）：`cargo gate --changed`（含 `ast-grep` 单源规则测试与 `forge-agents`/`forge-dispatch`/`forge-cli` 单测集成）+ `bun test assets/hooks/opencode-forge.test.ts`。
  - 收口/发布轮（慢层）：`visual_walkthrough`（`--release`）+ 全隔离真机 OpenCode E2E 剧本取证。

---

## 2. 20 条 AC 逐条测试矩阵

### Goal 1：Agent 内核、OpenCode MCP（JSONC 兼容）与只读专家渲染扩展（7 条）

| AC | 档位 | 验证层 | 落点测试文件 | 替身 / 注入缝 | 核心可红断言 |
|---|---|---|---|---|---|
| **G1.1** | `function` | 单元 | `crates/forge-agents/src/agents/opencode.rs`（`#[cfg(test)]`）& `crates/forge-agents/src/definition.rs` | 无替身（纯数据常量） | `AGENTS` 含 `Agent::OpenCode`；`cli_name == "opencode"`、`display_name == "OpenCode"`；`user` 落点为 `.config/opencode/{opencode.json,AGENTS.md,skills,agents,plugins/forge.ts}`，`project` 落点为 `.opencode/{opencode.json,skills,agents,plugins/forge.ts}` 且 `agents_md.is_none()` |
| **G1.2** | `internal-api` | 集成 | `crates/forge-agents/tests/mcp_read.rs`、`crates/forge-agents/tests/install_run.rs`、`crates/forge-agents/tests/views.rs` | `TempDir` + `InstallRequest`（`RefuseRunner` / `exe` / `now_utc`） | 写入顶层 `mcp.forge`：`type == "local"`、`command == ["<exe>", "mcp"]`、无 `environment.FORGE_HOME`；覆盖自身（含 `DuplicatePolicy::Skip` 兼容判定）并保留 `provider` 与第三方 `mcp.*`；`mcp_read` 解析数组 `command`/`environment` 准确区分 `Registered`/`Stale`/`Absent`/`Invalid` 与 `external_mcps` |
| **G1.3** | `internal-api` | 集成 | `crates/forge-agents/src/install/mcpjson.rs`（`#[cfg(test)]`）、`crates/forge-agents/tests/mcp_read.rs`、`crates/forge-agents/tests/install_run.rs` | `TempDir` 预置 `opencode.jsonc` / `opencode.json` | 同目录存在 `opencode.jsonc` 时读写优先就地走 `.jsonc`（不新建 `.json`）；剥离 `//`、`/* */` 注释与尾逗号时保留字符串内 `https://...` 与 `/*`；卸载移除 `mcp.forge` 后 `provider` 与第三方 `mcp.*` 完整保留 |
| **G1.4** | `function` | 单元 | `crates/forge-agents/src/render.rs`（`#[cfg(test)]`）& `crates/forge-agents/tests/views.rs` | 无替身（纯渲染与反解析函数） | OpenCode 专家（`expert_tool_map` 置空）渲染为 Markdown + YAML frontmatter 含 `mode: subagent`、不输出 `tools:`；只读专家写入 `permissions` 4 条 `effect: deny`（`edit`/`write`/`patch`/`shell`，`resource: "*"`）；可写专家无拒绝规则；`normalize_markdown_expert` 解析带 `permissions` 的外部 OpenCode 专家时不报 `MalformedFrontmatter`，按是否含 `effect: deny` 推导只读/可写工具集 |
| **G1.5** | `internal-api` | 集成 | `crates/forge-agents/tests/hooks_config_read.rs`、`crates/forge-agents/tests/install_run.rs`、`crates/forge-agents/tests/views.rs` | `TempDir`（无外部命令执行器） | `plugins/forge.ts` 复用 `HooksShape::ManagedScript`：4 条 Hook 独立 `install_entry`/`uninstall_entry`、无标记同名文件拒覆写、损坏配置头 fail-closed 零写盘、全关物理删除文件、`external_hooks` 返回 `Ok(vec![])`、`entry_preview` 4 条非空预览 |
| **G1.6** | `function` | 单元 | `crates/forge-dispatch/src/session_identity.rs`（`#[cfg(test)]`） | 无替身（纯函数） | `Agent::OpenCode.prefix() == "opencode:"`、`cli_name() == "opencode"`；`qualify(Agent::OpenCode, "s1") == "opencode:s1"`；`executor_of("opencode:s1") == Some(Agent::OpenCode)`；前缀唯一性覆盖全部变体 |
| **G1.7** | `function` | 单元 + 静态守卫 | `crates/forge-agents/src/lib.rs`（`#[cfg(test)]`）、`lints/rule-tests/forge-agent-single-source-test.yml` | 无替身（源码扫描 + `ast-grep test`） | 解释器源码守卫单测纳入 `"OpenCode"`；`ast-grep test` 对 `lints/rules/forge-agent-single-source.yml`（含 `enum-redefine`）的 `OpenCode`、`opencode:`、`\.opencode` 正负例全绿 |

### Goal 2：极简原生优先 OpenCode v2 Plugin（6 条）

| AC | 档位 | 验证层 | 落点测试文件 | 替身 / 注入缝 | 核心可红断言 |
|---|---|---|---|---|---|
| **G2.1** | `public-api` | 真机 E2E | 全隔离真机 E2E 剧本（见 §5 Phase 2） | 无替身（真实 `forge install` 落盘 + 真实 `opencode --standalone`） | 真实 `opencode v2.7.0+` 无报错加载 `plugins/forge.ts`（零外部依赖缺失）；解析受管配置头并正向触发至少 1 次 `execute.before` 调用 `forge hook` |
| **G2.2** | `internal-api` | TS 协议集成 | `assets/hooks/opencode-forge.test.ts` | 受管头 `exe` 注入进程外 fake `forge` + 内存可控 `ctx` | `pre-tool-use: true` 拦截 `forge_*`（映射 `mcp__forge__*`，含 Codemode 形式）与原生 `subagent`（`agent` → `subagent_type`）；子会话经 `ctx.session.get` 传 `session_id = parentID` + `agent_id = sessionID` + `agent_type = meta.agent`；普通工具将 `updatedInput` 原地合并写回 `input.input`；原生 `subagent` **仅回写 `updatedInput.prompt`** 且 `input.input` 不含 `subagent_type`；开关为 `false` 或非目标工具零调用 |
| **G2.3** | `internal-api` | TS 协议集成 | `assets/hooks/opencode-forge.test.ts` | 受管头 fake `forge`（`pre-tool-use` 返 `permissionDecision: "deny"`）+ 内存 `ctx` | `execute.before` 立即 `throw` 含 `reason` 的错误；`forge-calls.jsonl` 零 `worker-start` 记录；随后即使触发同 `callID` 的 `execute.after`，亦零 `worker-stop` 记录 |
| **G2.4** | `internal-api` | TS 协议集成 | `assets/hooks/opencode-forge.test.ts` | 受管头 fake `forge`（`worker-start` 返 `additionalContext`）+ 内存 `ctx` | 原生 `subagent` 未被 `deny` 且 `worker-start: true` 时以 `input.id`（`callID`）作为 `agent_id` 调 `forge hook worker-start --agent opencode`，并将 `additionalContext` 前置拼接到 `input.input.prompt`；`worker-start: false` 时跳过调用且 prompt 不变 |
| **G2.5** | `internal-api` | TS 协议集成 | `assets/hooks/opencode-forge.test.ts` | 受管头 fake `forge`（队列式响应：`worker-stop` 第 1 次返 `decision: "block"`、第 2 次返空）+ 内存 `ctx` | 已启动 `callID` 在 `execute.after` 且 `worker-stop: true` 时用同一 `callID` 调 `forge hook worker-stop --agent opencode`；首次收 `block` 时立即二次调用同参数 `worker-stop` 完成 `exited_without_submit` 落账（断言精确 2 次调用）；首次放行仅调 1 次；未启动 `callID` 或 `worker-stop: false` 时零调用 |
| **G2.6** | `internal-api` | TS 协议集成 | `assets/hooks/opencode-forge.test.ts` | 受管头 fake `forge`（`stop` 返 `block` / 空）+ 可控异步队列 `ctx.event.subscribe` | `setup()` 立即 resolve（后台消费不阻塞初始化）；收到 `session.execution.succeeded` 且 `!meta?.parentID` 且 `stop: true` 时调 `forge hook stop --agent opencode`；收 `block` 后调 `ctx.session.prompt({ sessionID, text: reason })`；子会话事件、非目标事件类型、或 `stop: false` 时零 `stop` 调用且零 `session.prompt` |

### Goal 3：CLI、Forge Studio 桌面端接入、全隔离真机闭环与文档（7 条）

| AC | 档位 | 验证层 | 落点测试文件 | 替身 / 注入缝 | 核心可红断言 |
|---|---|---|---|---|---|
| **G3.1** | `public-api` | 真机 E2E（+ 快层集成兜底） | 真机 E2E 剧本（§5 Phase 1）& `crates/forge-cli/tests/install_opencode.rs` | 真机层：无替身，全隔离 `HOME`/`XDG_*`/`FORGE_HOME`；快层：`TempDir` + `RefuseRunner` | `forge install --agent opencode --scope user` 落盘 `opencode.json(c)` 中的 `mcp.forge`、`AGENTS.md` 托管块、Skills、Experts、`plugins/forge.ts`；`uninstall` 清场全部托管产物（仅含托管块的 `AGENTS.md` 与 `plugins/forge.ts` 删除），第三方配置与项目目录零污染 |
| **G3.2** | `public-api` | 真机 E2E（+ 快层集成兜底） | 真机 E2E 剧本（§5 Phase 1）& `crates/forge-cli/tests/install_opencode.rs` | 同 G3.1 | `forge install --agent opencode --scope project` 落盘 `.opencode/{opencode.json(c),skills,agents,plugins/forge.ts}`、**不创建** `.opencode/AGENTS.md`；`uninstall` 清场 `.opencode/` 下全部托管产物 |
| **G3.3** | `internal-api` | 集成 | `crates/forge-cli/tests/hook_opencode.rs`（参照 `hook_pi.rs`）& `crates/forge-agents/tests/envelope_matrix.rs` | 进程内 `Kernel` 注入 `FixedClock` / `SetExpertProbe` + `TempDir` 隔离 `FORGE_HOME` + 真实 `forge mcp` 子进程 | `forge hook <pre-tool-use\|worker-start\|worker-stop\|stop> --agent opencode` 归一输入、绑定 `opencode:` 前缀、经 `ToolCallShape::Flat { dispatch_tools: &["subagent"] }` 复用 `DispatchTool::Claude` 完成简报覆写与槽位管理；`worker-stop` 首次未提交返 `block`、二次调用写 `AttemptWorkerStopped { exited_without_submit: true }`；非法 stdin 退出码恒 0、stdout 空、stderr 带诊断 |
| **G3.4** | `function` | 单元 | `crates/forge-cli/src/expert_probe.rs`（`#[cfg(test)]`） | 进程内内存 `EnvProbe` + `TempDir` | `SessionAgent::OpenCode` 映射至 `Agent::OpenCode`；`HostAgentDirProbe::is_installed` 对 `opencode:<sid>` 优先命中 `.opencode/agents/<name>.md`，缺席时回退 `~/.config/opencode/agents/<name>.md`，均缺席返回 `false` |
| **G3.5** | `ui` | 慢层 UI 走查（+ 快层单测） | `crates/forge-ui/src/{catalog,mcp_page}.rs` 单测 + `crates/forge-ui/tests/visual/scenarios/{integration,hooks}.rs` | 快层：内存状态与 `TempDir`；走查层：隔离 `FORGE_HOME` 真实 GPUI 窗口（无业务 mock） | `AGENT_PICKER_ORDER` 第 5 位为 `Agent::OpenCode`；`mcp_page::format_label(McpFormat::OpenCodeJson)` 返回 OpenCode JSON 文案；2 个慢层 UI 走查场景（`integration-opencode-dual-scope`、`hooks-opencode-single-toggle`）绿灯且 `index.md` 产出新截图（详见 §6） |
| **G3.6** | `public-api` | 真机 E2E | 全隔离真机 E2E 剧本（见 §5 Phase 3） | 无替身（全隔离 `HOME`/`XDG_*`/`FORGE_HOME` + `opencode --standalone`） | 真实 `forge install` → MCP 42 工具直连 → 原生 `subagent` 派发与 `forge.db` 实录 `attempt.worker_started` / `attempt.worker_stopped` → `session.execution.succeeded` 触发 `stop` 拦截续跑 |
| **G3.7** | `docs` | 文档核验 | `.forge/docs/opencode.md` | 无 | 核验文档存在且完整覆盖：OpenCode v2.7.0+ 安装、双作用域路径、`opencode.json(c)` 兼容与写回不保留手写注释说明、Plugin 4 条钩子与原生 `subagent` 调度用法 |

> **受影响既有集成测试回归同步**：`crates/forge-cli/tests/{install_golden.rs,install_hooks.rs,install_skill_backup.rs}` 同步补齐 `AgentArg::OpenCode` 枚举臂或校验项，确保全仓 `--all-targets` 零编译漂移。

---

## 3. 替身位置与注入缝清单

严格遵守铁律：**单元/集成替身只落测试进程内或协议边界，正式装配代码零测试开关、零 `#[cfg(test)]` 业务分支**。

| 外部依赖面 | 被测模块 | 注入缝（由架构提供） | 替身形态与落点 | 适用层 |
|---|---|---|---|---|
| 外部命令执行器（`CommandRunner`） | `forge-agents::install::run` | `InstallRequest.runner: &dyn CommandRunner` | 测试进程内 `RefuseRunner`（断言 OpenCode 安装零外部命令调用） | `internal-api`（Rust） |
| 文件系统根（`HOME` / `project_root` / `forge_home`） | `forge-agents` / `forge-cli` | `InstallRequest` / `Kernel` 路径入参 + 进程环境变量 | 测试进程内 `TempDir`；真机 E2E 经进程外 `HOME`/`XDG_*`/`FORGE_HOME` | 全层 |
| 时钟（`Clock`）与专家探针（`ExpertProbe`） | `forge-cli::hook::Kernel` | `Kernel { clock, expert_probe, .. }` | 测试进程内 `FixedClock`、`SetExpertProbe` | `internal-api`（Rust） |
| 环境变量探针（`EnvProbe`） | `HostAgentDirProbe::from_env` | `probe: &dyn EnvProbe` | 测试进程内内存 `MapEnvProbe` | `function` |
| `forge` CLI 可执行文件 | `assets/hooks/opencode-forge.ts` | 落盘脚本顶部受管 JSON 配置头 `exe` 字段（正式契约字段，非测试开关） | 进程外 fake `forge` 剧本脚本（落测试 `TempDir`，支持队列式分次响应） | `internal-api`（TS） |
| OpenCode v2 Plugin 宿主上下文 `ctx` | `assets/hooks/opencode-forge.ts` 导出的 `{ id, setup }` | Plugin 官方导出入口 `setup(ctx)` | 测试进程内最小 `MockOpenCodeCtx`（工具钩子注册表 + `session.get` 映射 + 可控异步事件队列 + `session.prompt` 记录器） | `internal-api`（TS） |
| 真实 OpenCode + 真实 `forge` + 真实 GPUI | 端到端链路与桌面端 | 进程外环境变量隔离 + `--standalone` | **零替身**（真实二进制 + 真实窗口 + 隔离目录） | `public-api` / `ui` |

---

## 4. TS 快层协议集成方案（`assets/hooks/opencode-forge.test.ts`）

### 4.1 装配架构与零开关保证

```mermaid
flowchart LR
    Test["opencode-forge.test.ts (bun test)"] -->|"1. 替换受管头 exe & 4 开关写入 TempDir"| Mod["动态 import 临时 forge.ts"]
    Test -->|"2. 调用 plugin.setup(mockCtx)"| Mod
    Mod -->|"spawn(config.exe, ['hook', ...])"| FakeForge["进程外 fake forge 脚本<br/>支持静态或队列式分次响应<br/>追加写入 forge-calls.jsonl"]
    Test -->|"3. 触发 execute.before / execute.after<br/>或向可控异步队列 push 事件"| MockCtx["MockOpenCodeCtx<br/>tool.hook / session.get / event.subscribe / session.prompt"]
    MockCtx --> Mod
    FakeForge -->|"校验 argv / stdinJson / 调用次数"| Test
    MockCtx -->|"校验 input.input 变更 / session.prompt 载荷"| Test
```

- **动态加载真实落盘模板**：从仓库读取 `assets/hooks/opencode-forge.ts` 原文，仅替换顶部 `/* forge-studio:managed-hook:begin ... end */` JSON 块中的 `exe`（指向测试 `TempDir` 内的 fake `forge` 可执行脚本）与 4 条布尔开关，写入独立临时 `.ts` 文件并加唯一查询串/文件名动态 `import()`——直接验证真实模板与配置头解析，零测试分支。
- **跨平台进程外 fake `forge`**：Unix 写 `#!/usr/bin/env bun` + `chmod 0o755`；Windows 同步生成 `.cmd` 包装器，使正式脚本 `spawn(config.exe, ...)` 无需任何平台特判。
- **队列式分次响应能力**：`forge-responses.json` 支持每个入口（如 `worker-stop`）配置数组响应（`[resp1, resp2]`）并辅以计数器文件按次消费——精确支撑 G2.5「首次返 `block` → 插件立刻二次调 `worker-stop` → 第 2 次返空」的确定性验证。
- **可控异步队列模拟 `ctx.event.subscribe({})`**：
  - `MockOpenCodeCtx` 内建单生产者可控 `AsyncIterable`（`push(ev)` / `close()` / `waitDrained()`），使测试无需 `setTimeout` 盲等；
  - `setup(ctx)` 必须在事件队列尚未 `close()` 时即刻 resolve（证明后台非阻塞消费）；
  - 测试向队列 `push({ type: "session.execution.succeeded", sessionID })` 后等待 `waitDrained()` 或 `session.prompt` 信号，收尾调用 `close()` 让后台循环干净退出，避免跨用例泄漏未决 Promise。

### 4.2 用例覆盖矩阵（高确定性覆盖 G2.2–G2.6）

| 场景组 | 对应 AC | 注入配置与输入 | 核心可红断言 |
|---|---|---|---|
| **1. `forge_*` 拦截与普通工具 `updatedInput` 合并** | G2.2 | `pre-tool-use: true`；主会话调用 `forge_claim_task`（含 JS Codemode 形态）；fake `forge` 返 `allow` + `updatedInput: { slug: "s", session_id: "opencode:m1", cwd: "/w" }` | fake `forge` 实收 `argv = ["hook", "pre-tool-use", "--agent", "opencode"]`、`tool_name == "mcp__forge__claim_task"`、`session_id == "m1"`、`cwd == meta.location.directory`；`input.input` 原地合并后含 `session_id`/`cwd` 且保留原有未改字段 |
| **2. 子会话身份归属主会话** | G2.2 | `ctx.session.get("child-1")` 返 `{ id: "child-1", parentID: "main-1", agent: "coder", location: { directory: "/w" } }`；子会话调用 `forge_submit_task` | fake `forge` 实收 `session_id == "main-1"`、`agent_id == "child-1"`、`agent_type == "coder"`（绝不把 `child-1` 错填进 `session_id`） |
| **3. 原生 `subagent` 字段映射与零泄漏** | G2.2 | 主会话调用 `subagent`，入参 `{ agent: "coder", prompt: "forge:task:s/1.1", extra: 1 }`；fake `forge` 返 `allow` + `updatedInput: { subagent_type: "coder", prompt: "EXPANDED_BRIEF" }` | fake `forge` 实收 `tool_input.subagent_type == "coder"`；回写后 `input.input.prompt == "EXPANDED_BRIEF"`、`input.input.agent == "coder"`、`input.input.extra == 1`，且 **`"subagent_type" in input.input === false`**（零字段泄漏） |
| **4. `deny` 阻断并跳过启停** | G2.3 | `pre-tool-use`/`worker-start`/`worker-stop` 全 `true`；主会话调用 `subagent`（`callID = "c-deny"`）；fake `forge` 对 `pre-tool-use` 返 `deny` + `reason: "BLOCK_REASON"` | `execute.before` 抛出含 `"BLOCK_REASON"` 的异常；调用结束后再手动触发同 `callID` 的 `execute.after`；`forge-calls.jsonl` 仅 1 条 `pre-tool-use`，**零 `worker-start`、零 `worker-stop`** |
| **5. `worker-start` 槽位登记与 prompt 前置拼接** | G2.4 | `subagent`（`callID = "c-ok"`）未被 `deny` 且 `worker-start: true`；fake `forge` 对 `worker-start` 返 `additionalContext: "<WORKER_CORE>"` | fake `forge` 实收 `worker-start` 且 `agent_id == "c-ok"`、`agent_type == "coder"`；`input.input.prompt` 以 `"<WORKER_CORE>"` 前置且保留原有（或经 `pre-tool-use` 改写后的）任务简报正文 |
| **6. `worker-stop` 正常释放与 `Block` 二次落账** | G2.5 | 先走 `c-1`（正常：`worker-stop` 返空）与 `c-2`（未提交：`worker-stop` 队列返 `[block, ""]`）各跑 `execute.before` → `execute.after` | `c-1` 精确触发 1 次 `worker-stop`（`agent_id == "c-1"`）；`c-2` 精确触发 **2 次** `worker-stop`（均携 `agent_id == "c-2"` 且第 2 次在首次收 `block` 后立即发起）；未记录启动的未知 `callID = "c-ghost"` 触发 `execute.after` 时零 `worker-stop` |
| **7. `session.execution.succeeded` 过滤与主会话拉回** | G2.6 | `stop: true`；依次向异步队列 `push`：① 非目标事件 `session.updated`；② 子会话 `session.execution.succeeded`（`parentID` 非空）；③ 主会话 `session.execution.succeeded`（`stop` 返 `block` + `reason: "NEXT_TASK"`）；④ 主会话 `session.execution.succeeded`（`stop` 返空） | ①② 零 `stop` 调用、零 `session.prompt`；③ 调 1 次 `forge hook stop --agent opencode` 并精确调 1 次 `ctx.session.prompt({ sessionID: "main-1", text: "NEXT_TASK" })`；④ 调 1 次 `stop`、零 `session.prompt` |
| **8. 四开关负向与非目标工具短接** | G2.2–G2.6 | 分别生成仅单开关置 `false` 的 4 份配置头，以及主会话调用非目标工具（如 `read` / `shell`） | `pre-tool-use: false` 零 `pre-tool-use`；`worker-start: false` 零 `worker-start` 且不改写 prompt；`worker-stop: false` 零 `worker-stop`；`stop: false` 零 `stop` 且零 `session.prompt`；非目标工具零 `forge` 调用 |

---

## 5. 全隔离真机 E2E 剧本（G2.1 / G3.1 / G3.2 / G3.6）

> **硬红线守卫**：全程同时隔离 5 个环境变量并强制 `--standalone`，严禁触碰本机 `~/.config/opencode/`、`~/.local/share/opencode/` 与生产 `forge.db`。运行前记录本机上述目录清单/mtime，收尾核对零变化。

### 5.1 全隔离环境与凭据准备

- 构建 release 版 `forge`：`cargo build --release -p forge-cli`，记录绝对路径 `FORGE_BIN`。
- 准备隔离根 `.forge/tmp/opencode-e2e-run-<ts>/` 并统一导出：
  - `HOME="$RUN/home"`
  - `XDG_CONFIG_HOME="$HOME/.config"`
  - `XDG_DATA_HOME="$HOME/.local/share"`
  - `XDG_CACHE_HOME="$HOME/.cache"`
  - `FORGE_HOME="$RUN/forge-home"`
- 准备沙箱项目 `ISO_PROJECT="$RUN/sandbox-repo"`（`git init` 含初始提交）。
- **只读注入隔离 provider 凭据**：从本机既有配置中仅提取 provider 鉴权凭据（如 `auth.json` 或 API Key 环境变量）以只读拷贝写入隔离目录，不回写、不修改本机任何文件；所有 `opencode` 调用均带 `--standalone` 防止附着到宿主机运行中的全局 server。

### 5.2 三阶段执行剧本与 `forge.db` 可红断言

| 阶段 | 覆盖 AC | 执行动作 | 核心可红断言与取证产物 |
|---|---|---|---|
| **Phase 1：CLI 双作用域安装与卸载** | G3.1、G3.2 | 1. 在 `ISO_PROJECT` 执行 `forge install --agent opencode --scope user` → 核验 5 类资产 → `forge uninstall --agent opencode --scope user`；<br/>2. 预置含注释与第三方项的 `.opencode/opencode.jsonc`，执行 `forge install --agent opencode --scope project` → 核验就地更新 `.jsonc` 且不新建 `.json`、无 `.opencode/AGENTS.md` → `forge uninstall --agent opencode --scope project`；<br/>3. 重新执行 `forge install --agent opencode --scope user` 供 Phase 2/3 使用 | User 落盘 `opencode.json`（`mcp.forge.type == "local"`、`command: [FORGE_BIN, "mcp"]`、无 `environment.FORGE_HOME`）、`AGENTS.md` 托管块、Skills、Experts（只读专家含 `permissions` 4 条 `deny`）、`plugins/forge.ts`；卸载全清且仅含托管块的 `AGENTS.md` 与 `plugins/forge.ts` 物理删除；Project 落盘 `.opencode/` 4 类资产、无 `.opencode/AGENTS.md`、保留第三方 `mcp.*` 与 `provider`。留存 `phase1-install.log` |
| **Phase 2：真实 `opencode --standalone` 加载、MCP 42 工具直连与 `execute.before` 正向触发** | G2.1、G3.6（前半） | 1. 运行 `opencode --standalone debug agents` 核验只读专家 `permissions` 被原生解析；<br/>2. 运行 `opencode --standalone` 检查已加载 MCP 工具列表与插件无报错；<br/>3. 在 `ISO_PROJECT` 发起一次真实单轮调用，触发 `forge_forge_dirs`（经 `execute.before` 拦截并调 `forge hook pre-tool-use --agent opencode`） | 1. 插件零模块缺失/语法加载报错；<br/>2. 顶层 `mcp.forge` 直连返回完整 42 个 forge 工具；<br/>3. 真实正向触发至少 1 次 `execute.before` → `forge hook pre-tool-use --agent opencode` 并成功返回目录清单。留存 `phase2-agents.log` 与 `phase2-mcp-trigger.log` |
| **Phase 3：真实 `forge.db` 调度闭环（原生 `subagent` + `stop` 续跑）** | G3.6 | 1. 通过 `forge mcp` 在隔离 `FORGE_HOME` 为 `ISO_PROJECT` 创建容器与 2 条最小任务卡（`1.1` / `1.2`），并预置 active loop（`claim_task` 绑定或由主会话首步 `claim_task` 绑定 `opencode:<sid>`）；<br/>2. 启动真实 `opencode --standalone` 主会话执行 `1.1`：主会话调用原生 `subagent` 派发子代理 → 触发 `execute.before`（简报覆写 + `worker-start`）→ 子代理内调 `forge_submit_task` 结算 `1.1` → `subagent` 返回触发 `execute.after`（`worker-stop`）；<br/>3. 主会话完成 `1.1` 后尝试结束回合 → `session.execution.succeeded` 触发 `forge hook stop --agent opencode` 返回 `block` → 插件调 `ctx.session.prompt` 拉回主会话续跑 `1.2` | **以隔离 `FORGE_HOME` 下 `forge.db` 真实落库记录作为硬可红断言**：<br/>1. `dispatch_events` 实录 `attempt.worker_started`（含 `opencode:` 主会话前缀与真实 `callID`）与配对 `attempt.worker_stopped`（槽位闭合、无悬空）；<br/>2. `1.1` 任务状态落为 `completed`（证实子会话经 `parentID` 归属主会话成功 `submit_task`）；<br/>3. `dispatch_events` / 会话输出实录 `stop` 钩子拦停并触发 `session.prompt` 续跑下一任务（非直接结束）；<br/>4. 宿主机真实 `~/.config/opencode/` 与 `~/.local/share/opencode/` 零变更。留存 `phase3-forge-db-events.json` 与 `phase3-opencode-run.log` |

### 5.3 回收与留痕

- 所有子进程按 PID 记录并在收尾强制回收，防止残留 `opencode` 或 `forge mcp` 进程。
- 证据产物落盘至 `.forge/tmp/opencode-e2e-evidence/`（不入 git），并在任务结算的 `evidence.artifacts` 中登记对应路径。

---

## 6. 慢层 UI 走查方案（G3.5）

### 6.1 页面职责与隔离前置

- **真实页面分工**（与既有 Pi 走查同口径）：单条 Hook 启停按钮在 `IntegrationPage`（`integration-row-{ix}-project-act`），`HooksPage` 为只读详情与预览页（`hooks-agent-picker`、`hooks-card-{key}`、`hooks-kv-target`、`hooks-preview-{key}`）；`McpPage` 展示 `format_label` 与双作用域登记状态。
- **首尾隔离辅助 `clear_opencode_dirs()`**：在两场景**开场第一步与收尾最后一步**均清理隔离 `catalog::forge_home()` 下的 `.config/opencode` 与 `project/.opencode`，保证单跑（`FORGE_VISUAL_ONLY`）与全量跑完全幂等、不污染其他场景。

### 6.2 两个精准走查场景与可红断言

| 场景名 | 落点文件 | 步骤链路（1280×820 档） | 核心可红断言（含落盘文件内容校验） | 稳态截图 |
|---|---|---|---|---|
| **`integration-opencode-dual-scope`** | `crates/forge-ui/tests/visual/scenarios/integration.rs` | `clear_opencode_dirs()` → 经 `badge_fixture_steps(PageId::Integration)` 进入集成页 → 打开 `integration-agent-picker` 选 `OpenCode`（第 5 位）→ 点击 `install-to-agent` 打开整体安装对话框（默认 User）→ 断言 `overall-blocks` 含 `"AGENTS.md"` → 截图 → 切换 `scope-choice-project` 等 `overall-blocks` 更新为 `"不涉及指令托管块"` → 确认安装并等 `settle_toasts` → 盘面文件内容断言 → 截图 → 经 `click_sidebar(PageId::Mcp)` 打开 `mcp-agent-picker` 选 `OpenCode` → 断言格式文案与状态标签 → 截图 → `clear_opencode_dirs()` | 1. `AGENT_PICKER_ORDER` 第 5 位为 `Agent::OpenCode` 且下拉可选；<br/>2. 双作用域托管块说明切换可红（User 含 `AGENTS.md`，Project 含 `不涉及指令托管块`）；<br/>3. 盘面文件断言：`.opencode/opencode.json` 与 `.opencode/plugins/forge.ts` 均存在，**无** `.opencode/AGENTS.md`，**无**用户级 `.config/opencode/plugins/forge.ts`；解析 `.opencode/opencode.json` 断言 `mcp.forge.type == "local"`、`mcp.forge.command` 为 2 元数组且末项 `"mcp"`、不含 `environment.FORGE_HOME`；<br/>4. `McpPage` 选中 `OpenCode` 后 `format_label` 为 OpenCode JSON 文案，且 `tag-用户级 · 未登记`、`tag-项目级 · 已登记`、`mcp-copy-snippet` 同时可见 | `opencode-user-dialog`、`opencode-project-installed`、`opencode-mcp-json-label` |
| **`hooks-opencode-single-toggle`** | `crates/forge-ui/tests/visual/scenarios/hooks.rs` | `clear_opencode_dirs()` → 经生产写径 `install_run(Agent::OpenCode, Scope::Project)` 预装 4 条 Hook 全开 → 进入 `PageId::Integration` 选 `OpenCode` 搜索 `"h o o k"` → 点击卸载项目级 `Stop\|` 行 → 盘面 JSON 头断言 → 截图 → 经 `click_sidebar(PageId::Hooks)` 打开 `hooks-agent-picker` 选 `OpenCode` → 断言 4 张卡片均可见且零 `hooks-card-unsupported-*` → 展开 `hooks-card-header-pre-tool-use` 断言 `hooks-kv-target`、`hooks-preview-pre-tool-use`、`hooks-copy-preview-pre-tool-use` 可见且落点后缀为 `plugins/forge.ts` → 截图 → 经 `click_sidebar(PageId::Integration)` 选 `OpenCode` 筛选 Hook 行依次卸载剩余 3 条（`PreToolUse`、`SubagentStart`、`SubagentStop`）→ 盘面物理删除断言与 4 行按钮恢复 `"安装"` → 截图 → `clear_opencode_dirs()` | 1. 卸载单条 `stop` 后 `.opencode/plugins/forge.ts` 仍在，解析受管 JSON 头断言 `hooks.stop == false` 且 `pre-tool-use`/`worker-start`/`worker-stop` 均为 `true`；<br/>2. `HooksPage` 选 `OpenCode` 后 4 张卡片零 `unsupported` 胶囊，展开后目标路径指向 `plugins/forge.ts` 且预览可见；<br/>3. 剩余 3 条全卸后 `!project/.opencode/plugins/forge.ts.exists()` 且 4 行项目级按钮标签全部恢复 `"安装"` | `opencode-hooks-partial-off`、`opencode-hooks-page-expanded`、`opencode-hooks-all-removed` |

### 6.3 稳定性与防假绿守卫（对齐 `crates/forge-ui/tests/AGENTS.md`）

- **真实入口导航**：跨页一律 `click_sidebar(...)`，禁止 `goto_page` 绕过侧栏。
- **稳态收敛与防同帧**：所有 `settle_when` 读真实业务状态（`!integration_state(studio, cx).busy`、目标元素 `.visible()`），`Snapshot` 前必收敛，杜绝同场景重复帧。
- **构建档位**：迭代用 `cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run` + `FORGE_VISUAL_ONLY=<场景名>`；最终取证切 `--release`，核对 `FORGE_VISUAL_OUT/index.md` 出现两场景名与本轮新时间戳 PNG，且无 `failures.md`。

---

## 7. 覆盖声明（验证什么、放过什么）

- **全守卫面**：
  - `forge-agents`：`Agent::OpenCode` 双作用域 Layout、`McpFormat::OpenCodeJson`（含 `.jsonc` 优先、注释/尾逗号剥离、字符串内 `https://` 保护、`mcp_read` 数组命令与 `external_mcps`）、只读专家 `permissions` YAML 渲染与 `normalize_markdown_expert` 反解析、`HooksShape::ManagedScript` 4 条开关与 fail-closed、单源 `ast-grep` 规则；
  - `assets/hooks/opencode-forge.ts`：全部 4 条 Hook 与 4 开关负向、`forge_*`/`subagent` 字段映射与零泄漏、`deny` 阻断跳过启停、`worker-stop` `Block` 二次落账、`session.execution.succeeded` 异步过滤与拉回；
  - `forge-cli`：`hook --agent opencode` 完整状态机、`install --agent opencode` 双作用域、`HostAgentDirProbe`；
  - 全隔离真机 `opencode --standalone` 端到端 `forge.db` 事件闭环与桌面端 2 个核心走查场景。
- **显式放过与豁免理由**：
  - **OpenCode v1 插件格式**：Spec §1 明确仅支持 OpenCode v2（`v2.7.0+`），不兼容已淘汰的 v1 格式，不设回归用例。
  - **JSONC 写回保留手写注释**：Spec §2.1 明确写回以标准格式化 JSON 覆盖且文档明示不保留手写注释，只守卫读取解析与非注释字段完整保留，不测注释保真。
  - **Skills / Experts 页面 OpenCode 专属 UI 走查场景**：Skills/Experts 页对 `AGENTS` 为数据驱动遍历，已在 `forge-agents/tests/views.rs` 与 `render.rs` 集成/单测层全覆盖 OpenCode 渲染与视图，不在慢层 UI 走查重复铺设。

---

## 8. 核心守卫断言清单（评审波抽样权威母体）

评审波对交付物做可红性抽样检查时，按本清单核对代表性守卫断言在场性与可红反例：

| 编号 | 守卫断言内容 | 落层 | 落点文件 | 可红反例（破坏即红） |
|---|---|---|---|---|
| **G-01** | `McpFormat::OpenCodeJson` 在同目录存在 `opencode.jsonc` 时就地读写 `.jsonc`，剥离注释/尾逗号时保留字符串内 `https://...`，写入 `mcp.forge` 数组 `command` 无 `environment.FORGE_HOME` 且 `mcp_read` 准确区分 4 种状态与 `external_mcps` | `internal-api`（Rust） | `crates/forge-agents/tests/mcp_read.rs`、`crates/forge-agents/src/install/mcpjson.rs` | 误切 URL 中 `//` 导致 JSON 损坏、忽略 `.jsonc` 新建 `.json`、或 `mcp_read` 把数组 `command` 判成 `Invalid` |
| **G-02** | OpenCode 只读专家渲染含 `mode: subagent` 与 4 条 `permissions`（`edit`/`write`/`patch`/`shell` `effect: deny`）、无 `tools:`，可写专家无拒绝块，且 `normalize_markdown_expert` 正确反解析推导工具集 | `function` | `crates/forge-agents/src/render.rs` | 只读专家漏写 `permissions` 或误输出 `tools:`，或导入外部 OpenCode 专家报 `MalformedFrontmatter` |
| **G-03** | `forge-agent-single-source` 源码单测与 `ast-grep` 规则（含 `enum-redefine`）同步拦截 `OpenCode` / `opencode:` / `\.opencode` | `function` | `crates/forge-agents/src/lib.rs`、`lints/rule-tests/forge-agent-single-source-test.yml` | 业务代码硬编码 `Agent::OpenCode` 或 `".opencode/"` 未被门禁拦截 |
| **G-04** | `opencode-forge.ts` 对原生 `subagent` 映射 `agent` → `subagent_type` 调 `pre-tool-use`，回写时**仅覆写 `input.input.prompt`** 且零泄漏 `subagent_type`；子会话传 `session_id = parentID` + `agent_id` + `agent_type` | `internal-api`（TS） | `assets/hooks/opencode-forge.test.ts` | 把 `updatedInput` 整包合并进 `subagent` 导致 `subagent_type` 泄漏，或子会话 `session_id` 误传自身 `sessionID` |
| **G-05** | `execute.before` 收到 `deny` 立即抛错透传原因，跳过 `worker-start` 且后续同 `callID` 的 `execute.after` 不调 `worker-stop` | `internal-api`（TS） | `assets/hooks/opencode-forge.test.ts` | `deny` 后仍继续调 `worker-start` 登记僵尸槽位，或未启动的 `callID` 误调 `worker-stop` |
| **G-06** | `execute.after` 调用 `worker-stop` 首次收到 `decision: "block"` 时立即二次调用同 `callID` 的 `worker-stop` 完成 `exited_without_submit` 落账 | `internal-api`（TS） | `assets/hooks/opencode-forge.test.ts` | 首次 `block` 后未二次调用导致槽位永久悬空 |
| **G-07** | `ctx.event.subscribe({})` 后台非阻塞消费，仅对主会话（`!meta?.parentID`）的 `session.execution.succeeded` 调 `stop`，收到 `block` 调 `ctx.session.prompt({ sessionID, text: reason })` | `internal-api`（TS） | `assets/hooks/opencode-forge.test.ts` | `setup()` 阻塞等待事件流、子会话结束误触发 `stop`、或未传 `reason` 拉回主会话 |
| **G-08** | `forge hook --agent opencode` 绑定 `opencode:` 前缀、经 `DispatchTool::Claude` 覆写 `subagent` 简报并管理槽位；非法 stdin 退出码恒 0、stdout 空 | `internal-api`（Rust） | `crates/forge-cli/tests/hook_opencode.rs` | `subagent` 被当 `PassThrough` 未覆写简报，或 `worker-stop` 二次落账未写 `exited_without_submit` |
| **G-09** | 全隔离（`HOME`/`XDG_*`/`FORGE_HOME` + `opencode --standalone`）真机 E2E 中 `forge.db` 实录 `attempt.worker_started`、`attempt.worker_stopped` 与 `stop` 续跑记录，且宿主机 `~/.config/opencode/` 零修改 | `public-api`（真机 E2E） | 真机 E2E 剧本（§5） | 插件未被真实 `opencode` 加载、槽位未落 `forge.db`、或未隔离 `XDG_CONFIG_HOME` 污染本机配置 |
| **G-10** | UI 走查 `integration-opencode-dual-scope` 与 `hooks-opencode-single-toggle` 首尾执行 `clear_opencode_dirs()`，经真实侧栏点击断言 `.opencode/opencode.json` 与 `plugins/forge.ts` 单条同步及全关物理删除，`index.md` 产出非重复帧新截图 | `ui` | `crates/forge-ui/tests/visual/scenarios/{integration,hooks}.rs` | `AGENT_PICKER_ORDER` 漏第 5 位 `OpenCode`、单条卸载未改 `plugins/forge.ts`、或全关后文件未删 |
