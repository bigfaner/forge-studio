# Pi 接入与一体化 Extension 调度集成 — 分层测试策略

> 依据已批准 Spec：`.forge/specs/pi-integration/spec.md`（3 Goals / 29 AC，交付档位：`function` / `internal-api` / `public-api` / `ui` / `docs`）。
> 本方案严格遵守**装配位置判别锚**与**正式路径零测试开关铁律**：单元/集成替身全部落测试进程内或进程外契约边界，正式装配代码不接受任何测试配置分支。

---

## 1. 分层模型与预算配比

```mermaid
flowchart TB
    subgraph L4["慢层：E2E 黑盒真机（public-api / ui）"]
        E2E_PI["全隔离真机 Pi E2E 剧本<br/>G2.1 / G3.1 / G3.2 / G3.6（4 条 AC）"]
        E2E_UI["GPUI 桌面端视觉走查<br/>G3.5：2 个精准场景（1 条 AC）"]
    end

    subgraph L3["中层：进程外协议集成（internal-api · bun test）"]
        TS_INT["assets/hooks/pi-forge.test.ts<br/>配置头 exe + 隔离 PATH 注入 fake forge / fake pi<br/>G2.2–G2.13（12 条 AC）"]
    end

    subgraph L2["中层：进程内灰盒集成（internal-api · cargo test）"]
        RS_INT["forge-agents / forge-cli 集成测试<br/>TempDir + InstallRequest / Kernel 注入<br/>G1.2–G1.6 / G3.3（6 条 AC）"]
    end

    subgraph L1["快层：白盒单测与结构守卫（function / docs）"]
        UNIT["纯函数单测 + ast-grep 规则测试 + 文档核验<br/>G1.1 / G1.7 / G1.8 / G1.9 / G3.4 / G3.7（6 条 AC）"]
    end

    L1 --> L2 --> L3 --> L4
```

### 1.1 档位与验证层对齐

| 交付档位 | 对应验证层 | 装配位置判据 | 覆盖 AC 数 | 执行速度 |
|---|---|---|---|---|
| `function` | 单元测试 / 静态守卫 | 测试进程内直接调用纯函数与类型定义；`ast-grep test` 验证规则 | 5（G1.1/G1.7/G1.8/G1.9/G3.4） | 毫秒–秒级 |
| `internal-api`（Rust） | 进程内灰盒集成 | 测试进程内组装真实 `forge-agents` / `forge-dispatch` / `forge-cli::hook::Kernel` | 6（G1.2–G1.6、G3.3） | 秒级 |
| `internal-api`（TS） | 进程外协议集成（`bun test`） | 加载真实 `assets/hooks/pi-forge.ts`，通过配置头 `exe` 与隔离 `PATH` 接进程外 fake `forge` / fake `pi` | 12（G2.2–G2.13） | 数秒级 |
| `public-api` | 黑盒真机 E2E | 进程外执行真实 `forge`（`--release`）与真实 `pi`，全隔离 `HOME`/`PI_CODING_AGENT_DIR`/`FORGE_HOME` | 4（G2.1/G3.1/G3.2/G3.6） | 分钟级 |
| `ui` | 真实窗口视觉走查 | `--profile walkthrough` / `--release` 起真实 GPUI 窗口、真实侧栏导航与落盘断言 | 1（G3.5） | 十秒–分钟级 |
| `docs` | 逐条判据与文档审查 | 不设测试层，由门禁与逐条内容清单核验 | 1（G3.7） | 静态 |

### 1.2 预算配比与三条执行策略判据

- **配比倾角**：29 条 AC 中，**23 条（79%）落在秒级快层/中层**（Rust 单测/集成 + `bun test` 协议集成），仅 **5 条（17%）落在慢层真机/UI**，1 条为文档核验。高频回归面全部锚定快层；慢层只收口真实装配链（真实 Pi 加载 TS Extension、真实 `--session-dir` 续跑、真实 GPUI 渲染与跨页联动）。
- **判据一（精确执行）**：日常开发改动面 = 执行面——改 `forge-agents` 跑 `cargo test -p forge-agents`；改 `pi-forge.ts` 跑 `bun test assets/hooks/pi-forge.test.ts`；改 UI 先跑 `TestAppContext` 秒级单测，再跑 `FORGE_VISUAL_ONLY=<场景名>` 单场景走查。
- **判据二（全量仅属回归面）**：全量 `cargo gate`、全量 `visual_walkthrough` 与真机 Pi E2E 仅在**收口任务、跨包重构收口、发布验收**三处触发，不在单卡迭代中反复全量跑。
- **判据三（CI 门禁分层）**：
  - 提交门禁（快层）：`cargo gate --changed`（含 `ast-grep` 单源规则测试与 `forge-agents`/`forge-dispatch`/`forge-cli` 单测集成）+ `bun test assets/hooks/pi-forge.test.ts`。
  - 收口/发布轮（慢层）：`visual_walkthrough`（`--release`）+ 全隔离真机 Pi E2E 剧本取证。

---

## 2. 29 条 AC 逐条测试矩阵

### Goal 1：Agent 内核与脚本型 Hook 底座扩展（9 条）

| AC | 档位 | 验证层 | 落点测试文件 | 替身 / 注入缝 | 核心可红断言 |
|---|---|---|---|---|---|
| **G1.1** | `function` | 单元 | `crates/forge-agents/src/agents/pi.rs`（`#[cfg(test)]`）& `crates/forge-agents/src/definition.rs` | 无替身（纯数据常量） | `AGENTS` 含 `Agent::Pi`；`cli_name == "pi"`、`display_name == "Pi"`；`user` 路径全落 `.pi/agent/{mcp.json,AGENTS.md,skills,agents,extensions/forge.ts}`，`project` 路径落 `.pi/{mcp.json,skills,agents,extensions/forge.ts}` 且 `agents_md.is_none()` |
| **G1.2** | `internal-api` | 集成 | `crates/forge-agents/tests/install_run.rs` & `crates/forge-agents/tests/views.rs` | `TempDir` + `InstallRequest` 注入 `FakeRunner`/`exe`/`now_utc` | `mcp.json` 写入 `mcpServers.forge` 含 `"exposure": "direct"`、`"command"`、`"args": ["mcp"]`；同文件已有第三方 `mcpServers.other` 原样保留；二次安装按 `Overwrite` 更新旧 `forge` 条目；`mcp_view` 读取状态与条目文本逐值一致 |
| **G1.3** | `internal-api` | 集成 | `crates/forge-agents/tests/hooks_config_read.rs` & `crates/forge-agents/tests/views.rs` | `TempDir` + 无外部命令执行器 | `install_entry` / `uninstall_entry` 独立开关 4 条 Hook 并幂等同步顶部受管 JSON 配置头；`installed_entries` / `validate` / `hook_view` 逐条回读一致；配置头 JSON 语法损坏或缺 `exe`/任一开关字段时 fail-closed 返回 `InvalidData`（带文件名前缀）且 `hook_view.status == ViewStatus::Unavailable(_)`，全程零写盘 |
| **G1.4** | `internal-api` | 集成 | `crates/forge-agents/tests/hooks_config_read.rs` & `crates/forge-agents/tests/views.rs` | `TempDir` | `external_hooks(Agent::Pi, ...)` 遇已安装 `extensions/forge.ts` 返回 `Ok(vec![])`（不按 JSON 解析报错）；`entry_preview` 为 4 条 Hook 各自输出含对应开关的脚本配置头预览片段且非空 |
| **G1.5** | `internal-api` | 集成 | `crates/forge-agents/tests/hooks_config_read.rs` & `crates/forge-agents/tests/install_run.rs` | `TempDir` 预置手写无标记 `forge.ts` | `install` / `install_entry` 遇到同名但无托管标记的文件时拒绝覆写并返回错误，且原文件字节一字未改 |
| **G1.6** | `internal-api` | 集成 | `crates/forge-agents/tests/hooks_config_read.rs` & `crates/forge-agents/tests/install_run.rs` | `TempDir` | 依次 `uninstall_entry` 卸载前 3 条时 `forge.ts` 仍在且仅剩最后 1 条为 `true`；卸载第 4 条（或整包 `uninstall`）后 `!file.exists()` |
| **G1.7** | `function` | 单元 | `crates/forge-agents/src/render.rs`（`#[cfg(test)]`）& `crates/forge-agents/tests/views.rs` | 无替身（纯渲染函数） | `render_expert(Agent::Pi.definition(), canonical)` 输出 Markdown + YAML frontmatter 且 `tools` 为单行内联格式（`tools_inline: true`）；内部工具映射精确落入 Pi 内置集合 `{read, grep, find, ls, edit, write, bash}` 与 `mcp__forge__*`，不泄漏未映射内部名 |
| **G1.8** | `function` | 单元 | `crates/forge-dispatch/src/session_identity.rs`（`#[cfg(test)]`） | 无替身（纯函数） | `Agent::Pi.prefix() == "pi:"`、`cli_name() == "pi"`；`qualify(Agent::Pi, "s1") == "pi:s1"`；`executor_of("pi:s1") == Some(Agent::Pi)`；前缀唯一性断言含 `Agent::Pi` |
| **G1.9** | `function` | 单元 + 静态守卫 | `crates/forge-agents/src/lib.rs`（`#[cfg(test)]`）、`crates/forge-agents/src/normalize.rs`（`#[cfg(test)]`）、`lints/rule-tests/forge-agent-single-source-test.yml` | 无替身（源码扫描 + `ast-grep test`） | `interpreter_sources_are_app_variant_free` 使用词边界匹配（`Pi` 拦截、`Pipe`/`Pivot` 不误报）；`NormalizeError::MissingField` 显示文本不含 `"Codex"`；`ast-grep test` 覆盖 `.pi`、`pi:`、`Agent::Pi` 正负例 |

### Goal 2：一体化 Forge Pi Extension 与 `forge_subagent` 白盒工具（13 条）

| AC | 档位 | 验证层 | 落点测试文件 | 替身 / 注入缝 | 核心可红断言 |
|---|---|---|---|---|---|
| **G2.1** | `public-api` | 真机 E2E | 真机 E2E 剧本（见 §5 Phase 2） | 无替身（真实 `forge install` 落盘 + 真实 `pi` 加载） | 真实 `pi` 加载落盘 `extensions/forge.ts` 零模块缺失错误；日志/钩子回显证实成功解析顶部受管配置头中的 `exe` 与 4 条布尔开关 |
| **G2.2** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 配置头 `exe` 注入进程外 fake `forge`；内存构造最小 Pi Extension API 宿主桩 | 主会话拦截 `mcp__forge__*` 与 `forge_subagent` 调 `forge hook pre-tool-use --agent pi` 传 `session_id = ctx.sessionManager.getSessionId()`；子进程态（设 `FORGE_ROOT_SESSION_ID`/`FORGE_AGENT_ID`/`FORGE_AGENT_TYPE`）传 `session_id = FORGE_ROOT_SESSION_ID` 并附 `agent_id`/`agent_type`；`updatedInput` 原地写回 `event.input`；`pre-tool-use: false` 或非目标工具（如 `read`）不调 `forge` |
| **G2.3** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 配置头 `exe` 注入 fake `forge`（剧本返回 `permissionDecision: "deny"` + `reason`） | `tool_call` 返回 `{ block: true, reason }` 且 `reason` 与 fake `forge` 返回值一致 |
| **G2.4** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 配置头 `exe` 注入 fake `forge`（剧本返回 `decision: "block"` + `reason` / 空 stdout） | 非 worker + `stop: true` 调 `forge hook stop --agent pi`，收到 `block` 返回 `{ entries: [custom_message], continue: true }` 且消息含 `reason`；放行返回 `undefined`；worker 会话或 `stop: false` 不调 `forge` |
| **G2.5** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 内存宿主桩记录 `registerTool` 调用 | 非 worker 会话注册 `forge_subagent`，入参 schema 含必填 `subagent_type`/`prompt` 与可选 `cwd`/`resume_session_id`；worker 子进程态（设 `FORGE_AGENT_ID`）不注册 `forge_subagent` |
| **G2.6** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 临时项目目录 + `PI_CODING_AGENT_DIR` + `HOME` + 隔离 `PATH` fake `pi` + 配置头 fake `forge` | 同名专家 Project（`.pi/agents/`）优先于 User（`$PI_CODING_AGENT_DIR/agents/` 优先于 `~/.pi/agent/agents/`）；frontmatter 剥离后正文与 `worker-start` 返回的 `additionalContext` 经两次 `--append-system-prompt <tmpFile>` 传入 fake `pi` 且文件内容精确匹配；`worker-start: false` 时跳过调用且仅传专家正文一次 |
| **G2.7** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 隔离 `PATH` fake `pi` 记录实收 `argv` | 专家 frontmatter 含混合工具（如 `read, grep, mcp__forge__submit_task, unknown`）时，`--tools` 仅透传 Pi 内置子集（`read,grep`），不含 `mcp__*`；专家未指定 `model` 时从主会话上下文读取并显式传 `--model` 与 `--thinking`；专家指定 `model` 时以专家为准 |
| **G2.8** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 隔离 `PATH` fake `pi` 记录实收 `argv`、`process.cwd()` 与 `@<tmpFile>` 内容 | `prompt` > 16KB 时末参为 `@<tmpFile>` 且文件字节与原 `prompt` 全等；≤ 16KB 时直接命令行传参；传入 `cwd` 时 fake `pi` 实收工作目录与 `cwd` 规范路径一致 |
| **G2.9** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 隔离 `PATH` fake `pi` 记录 `process.env` | fake `pi` 实收 `FORGE_AGENT_ID`（非空且与 `worker-start`/`worker-stop` 一致）、`FORGE_AGENT_TYPE == subagent_type`、`FORGE_ROOT_SESSION_ID == 主会话 session_id` |
| **G2.10** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 隔离 `PATH` fake `pi`（`multi-turn-stream` 模式输出多轮 `--mode json` NDJSON） | `onUpdate` 回调按序收到 ≥ 2 次更新，包含递增轮次、最近工具名、累计 input/output token 与累计 cost |
| **G2.11** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 隔离 `PATH` fake `pi` + `PI_CODING_AGENT_DIR` | fake `pi` 实收 `--session-dir ${PI_CODING_AGENT_DIR}/sessions/forge-subagents`（未设时回退 `~/.pi/agent/sessions/forge-subagents`），返回值含 `session_id`；传合法 `resume_session_id` 时实收 `--session <id>`；传非法字符（`../x`、`a/b`、含空格/分号）时 fail-closed 拒绝且不启动 fake `pi` |
| **G2.12** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 隔离 `PATH` fake `pi`（`normal` / `nonzero-exit` / `ignore-sigterm` 3 模式）+ fake `forge` | 三种退出路径下 `finally` 均无条件调用 `forge hook worker-stop --agent pi`（携带同一次 `FORGE_AGENT_ID`）；`ignore-sigterm` 场景下父 `AbortSignal` 触发后进程在宽限期内被 `SIGKILL` 终止（进程确实退出、不僵尸）；全部临时文件（system-prompt 与 `@<tmpFile>`）均已清理；`worker-stop: false` 时不调 `worker-stop` 但仍清理临时文件 |
| **G2.13** | `internal-api` | TS 协议集成 | `assets/hooks/pi-forge.test.ts` | 隔离 `PATH` fake `pi`（`nonzero-exit` 模式，输出多行 stderr 并以退出码 42 退出） | `forge_subagent` 返回结构化诊断结果（含退出码 `42` 与 stderr 尾部关键行，不静默吞错或返回空文本） |

### Goal 3：CLI、Forge Studio 桌面端接入、真机验证与文档（7 条）

| AC | 档位 | 验证层 | 落点测试文件 | 替身 / 注入缝 | 核心可红断言 |
|---|---|---|---|---|---|
| **G3.1** | `public-api` | 真机 E2E（+ 快层集成兜底） | 真机 E2E 剧本（§5 Phase 1）& `crates/forge-agents/tests/install_run.rs` | 真机层：无替身，全隔离 `HOME`/`PI_CODING_AGENT_DIR`/`FORGE_HOME`；快层：`TempDir` + `InstallRequest` | `forge install --agent pi --scope user` 落盘 `mcp.json`（含 `exposure: direct`）、`AGENTS.md` 托管块、Skills、Experts、`extensions/forge.ts`；`uninstall` 移除全部托管产物，仅含托管块的 `AGENTS.md` 与 `forge.ts` 均被删除，不污染项目目录 |
| **G3.2** | `public-api` | 真机 E2E（+ 快层集成兜底） | 真机 E2E 剧本（§5 Phase 1）& `crates/forge-agents/tests/install_run.rs` | 同 G3.1 | `forge install --agent pi --scope project` 落盘 `.pi/{mcp.json,skills,agents,extensions/forge.ts}`、不创建 `.pi/AGENTS.md`、stdout 输出 Pi 项目信任提示；`uninstall` 清场 `.pi/` 下全部托管产物 |
| **G3.3** | `internal-api` | 集成 | `crates/forge-cli/tests/hook_pi.rs`（参照 `hook_codex.rs` 结构） | 进程内 `Kernel` 注入 `FixedClock` / `SetExpertProbe` + `TempDir` 隔离 `FORGE_HOME` + 真实 `forge mcp` 子进程 | `pre-tool-use` 对 `mcp__forge__*` 注参 `pi:<sid>`、`cwd`、`agent_id`/`agent_type`，对 `forge_subagent` 走 `DispatchTool::Claude` 校验 `forge:task:`/`forge:triage:` 占位符并覆写任务简报；`worker-start` 返回 `Plain` 格式 `additionalContext` 并记 `attempt.worker_started`；`worker-stop` 未结算拦停、已结算放行；`stop` 步进下一任务并在全部完成后解绑；非法 stdin 退出码恒 0、stdout 空、stderr 带诊断 |
| **G3.4** | `function` | 单元 | `crates/forge-cli/src/expert_probe.rs`（`#[cfg(test)]`） | 进程内注入内存 `EnvProbe` + `TempDir` | `SessionAgent::Pi` 映射至唯一 `Agent::Pi` 定义；`HostAgentDirProbe::is_installed` 对 `pi:<sid>` 优先命中 `.pi/agents/<name>.md`，缺席时回退 `~/.pi/agent/agents/<name>.md`，均缺席返回 `false` |
| **G3.5** | `ui` | 慢层 UI 走查（+ `TestAppContext` 快层单测） | `crates/forge-ui/src/{catalog,mcp_page}.rs` 单测 + `crates/forge-ui/tests/visual/scenarios/{integration,hooks}.rs` | 快层：内存状态与 `TempDir`；走查层：隔离 `FORGE_HOME` 真实 GPUI 窗口（无业务逻辑 mock） | `AGENT_PICKER_ORDER` 含 `Agent::Pi`；`mcp_page::format_label(McpFormat::JsonEntryWithDirectExposure)` 返回直连暴露文案；2 个 UI 走查场景全部绿灯且 `index.md` 产出新截图（详见 §6） |
| **G3.6** | `public-api` | 真机 E2E | 全隔离真机 E2E 剧本（见 §5 Phase 3） | 无替身（全隔离 `HOME` + `PI_CODING_AGENT_DIR` + `FORGE_HOME`） | 真实 `forge install` → `pi mcp list --json` 直连 → 主会话经 `forge_subagent` 派发真实子进程并闭合 `worker-start`/`worker-stop` → `stop` 拦截主会话续跑 → 真实 `resume_session_id` 经 `--session-dir` 续接上下文并复述首轮记忆 |
| **G3.7** | `docs` | 文档核验 | `.forge/docs/pi.md` | 无 | 核验文档存在且完整覆盖：双作用域安装/卸载命令、项目信任说明、Extension 配置头与 4 条 Hook 说明、`forge_subagent` 参数与续跑用法；符合文档风格约定 |

---

## 3. 替身位置与注入缝清单

严格遵守铁律：**单元/集成替身只落测试进程内或协议边界，正式装配代码零测试开关、零 `#[cfg(test)]` 业务分支**。

| 外部依赖面 | 被测模块 | 注入缝（由架构提供） | 替身形态与落点 | 适用层 |
|---|---|---|---|---|
| 外部命令执行器（`CommandRunner`） | `forge-agents::install::run` | `InstallRequest.runner: &dyn CommandRunner` | 测试进程内 `FakeRunner` / `RefuseRunner`（断言 Pi 安装零外部命令调用） | `internal-api`（Rust） |
| 文件系统根（`HOME` / `project_root` / `forge_home`） | `forge-agents` / `forge-cli` | `InstallRequest` / `AssetEnv` / `Kernel` 路径入参 + 进程环境变量 | 测试进程内 `TempDir`；真机 E2E 经进程外 `HOME`/`PI_CODING_AGENT_DIR`/`FORGE_HOME` | 全层 |
| 时钟（`Clock`）与专家探针（`ExpertProbe`） | `forge-cli::hook::Kernel` | `Kernel { clock, expert_probe, .. }` | 测试进程内 `FixedClock`、`SetExpertProbe` | `internal-api`（Rust） |
| 环境变量探针（`EnvProbe`） | `HostAgentDirProbe::from_env` | `probe: &dyn EnvProbe` | 测试进程内内存 `MapEnvProbe` | `function` |
| `forge` CLI 可执行文件 | `assets/hooks/pi-forge.ts` | 落盘脚本顶部受管 JSON 配置头 `exe` 字段（正式契约字段，非测试开关） | 进程外 fake `forge` 剧本脚本（落测试 `TempDir`） | `internal-api`（TS） |
| `pi` CLI 子进程 | `assets/hooks/pi-forge.ts`（`forge_subagent`） | 操作系统 `PATH` 寻址 `"pi"`（正式契约，非测试开关） | 进程外 fake `pi` 桩脚本置于测试隔离 `PATH` 最前 | `internal-api`（TS） |
| Pi Extension 宿主 API（`pi.on` / `pi.registerTool` / `ctx`） | `assets/hooks/pi-forge.ts` 导出的默认扩展函数 | Extension 默认导出 `(pi) => void`（Pi 官方协议入口） | 测试进程内最小 `MockPiApi`（仅收集注册的 handler/tool 并直接触发调用） | `internal-api`（TS） |
| 真实 Pi + 真实 `forge` + 真实 GPUI | 端到端链路与桌面端 | 进程外环境变量隔离 | **零替身**（真实二进制 + 真实窗口 + 隔离目录） | `public-api` / `ui` |

---

## 4. TS 快层协议集成方案（`assets/hooks/pi-forge.test.ts`）

### 4.1 装配架构与零开关保证

```mermaid
flowchart LR
    Test["pi-forge.test.ts (bun test)"] -->|"1. 渲染含临时 exe 的 forge.ts"| Mod["动态 import 临时 forge.ts"]
    Test -->|"2. 注入最小 MockPiApi"| Mod
    Mod -->|"spawn(config.exe, ['hook', ...])"| FakeForge["进程外 fake forge 脚本<br/>读 scenario.json / 写 calls.jsonl"]
    Mod -->|"spawn('pi', [...]) 经隔离 PATH"| FakePi["进程外 fake pi 脚本<br/>按模式输出 NDJSON / 退出 / 忽略 SIGTERM"]
    FakeForge -->|"校验 argv & stdin"| Test
    FakePi -->|"校验 argv / env / cwd / tmpFiles"| Test
```

- **动态加载落盘模板**：测试从仓库读取 `assets/hooks/pi-forge.ts` 原文，仅替换顶部受管 JSON 配置头（填入测试 `TempDir` 内的 fake `forge` 路径与各用例所需的 4 条布尔开关），写入临时 `.ts` 文件后动态 `import()`——直接验证真实模板代码与配置头解析逻辑，不绕过任何生产代码。
- **跨平台进程外可执行桩**：在 Unix 下生成 `#!/usr/bin/env bun`（或 `#!/bin/sh` + `exec bun ...`）并 `chmod +x`；在 Windows 下同步生成 `.cmd` 包装器，保证 `spawn(exe)` 与 `spawn("pi")` 在 macOS/Linux/Windows 均无需修改正式代码。

### 4.2 Fake `forge` 桩契约

通过测试目录中的 `forge-script.json` 驱动行为，每次调用将 `{ argv, stdinJson, cwd, ts }` 追加写入 `forge-calls.jsonl`：

| Hook 入口 | 剧本配置模式 | 桩 stdout 输出 | 退出码 | 验证目标 |
|---|---|---|---|---|
| `pre-tool-use` | `allow-rewrite` | `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"allow","updatedInput":{...}}}` | 0 | G2.2 原地改写 `event.input`、身份透传 |
| `pre-tool-use` | `deny` | `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"<reason>"}}` | 0 | G2.3 返回 `{ block: true, reason }` |
| `pre-tool-use` | `passthrough` | 空字符串 | 0 | G2.2 无改写放行 |
| `worker-start` | `inject` | `{"hookSpecificOutput":{"hookEventName":"SubagentStart","additionalContext":"<WORKER_CORE_STUB>"}}` | 0 | G2.6 注入第二次 `--append-system-prompt` |
| `worker-stop` | `record` | 空字符串（记录 `agent_id`、`session_id` 到 `calls.jsonl`） | 0 | G2.12 `finally` 无条件释放槽位 |
| `stop` | `block` / `allow` | `{"decision":"block","reason":"<next-task>"}` 或空字符串 | 0 | G2.4 `agent_before_settle` 退回续跑 / 放行 |

### 4.3 Fake `pi` 桩契约（4 种确定性模式）

通过环境变量 `FAKE_PI_MODE`（仅测试侧 fake `pi` 自身读取，**正式 `pi-forge.ts` 不感知也不读取**）切换行为；启动时立即将 `{ argv, cwd, envSubset, promptFilesContent }` 写入 `pi-invocation.json`（其中主动读取所有 `--append-system-prompt <f>` 与 `@<f>` 文件内容快照，确保后续即使 `finally` 清理临时文件仍可断言文件内容）：

1. **`normal`**：校验并落盘启动快照 → 输出标准 `--mode json` 事件流（含 `session_id` 与最终 assistant 文本）→ 退出码 `0`。覆盖 G2.6 / G2.7 / G2.8 / G2.9 / G2.11 / G2.12（正常退出清理）。
2. **`multi-turn-stream`**：按序分块向 stdout 发射多轮 NDJSON 事件（Turn 1 调 `read` 产 token/cost → Turn 2 调 `edit` 产 token/cost → 最终结果），每次 `flush` 确保流式增量到达 `onUpdate`。覆盖 G2.10。
3. **`nonzero-exit`**：向 stderr 写入 ≥ 50 行带行号标记的日志（含首行与末行哨兵），随后以退出码 `42` 退出。覆盖 G2.12（异常退出仍调 `worker-stop` + 删临时文件）与 G2.13（返回含退出码 `42` 与 stderr 尾部哨兵的结构化诊断）。
4. **`ignore-sigterm`**：注册 `SIGTERM` 忽略回调（Unix 下真正吞掉 `SIGTERM`），写入 `ready.flag` 文件后进入永不主动退出的定时器；测试检测到 `ready.flag` 后触发 `AbortController.abort()`，断言：
   - 子进程在宽限超时后被 `SIGKILL` 强制结束（不在 `ignore-sigterm` 下永久挂起）；
   - `forge-calls.jsonl` 精确记录了 1 次 `worker-stop` 调用；
   - `pi-invocation.json` 记录的全部临时文件路径在 `execute()` 返回后均 `!fs.existsSync(p)`。覆盖 G2.12。

### 4.4 必测反例与边界清单

- **开关关闭短接**：`pre-tool-use: false` / `stop: false` / `worker-start: false` / `worker-stop: false` 分别验证对应 `forge hook` 零调用（且 `worker-stop: false` 时临时文件仍被清理）。
- **Worker 身份隔离**：设置 `FORGE_AGENT_ID` + `FORGE_AGENT_TYPE` + `FORGE_ROOT_SESSION_ID` 加载扩展，断言不注册 `forge_subagent`、不触发 `agent_before_settle`、`tool_call` 传给 `forge` 的 `session_id` 必等于 `FORGE_ROOT_SESSION_ID` 而非子进程自身的 `getSessionId()`。
- **专家发现优先级与回退**：三级目录（Project `.pi/agents/` > `$PI_CODING_AGENT_DIR/agents/` > `~/.pi/agent/agents/`）逐级删除验证回退顺序；专家文件不存在时返回明确错误且不调用 `worker-start` / 不启动 `pi`。
- **`resume_session_id` 路径穿越防线**：传入 `../escape`、`dir/id`、`id;rm`、空串均在 `spawn` 前 fail-closed 拒绝，fake `pi` 零启动。
- **16KB 边界**：构造 `16384` 字节（内联）与 `16385` 字节（落 `@<tmpFile>`）两组边界输入，验证切换阈值精确且退出后 `@<tmpFile>` 已被清理。

---

## 5. 全隔离真机 E2E 剧本（G2.1 / G3.1 / G3.2 / G3.6）

> **硬红线守卫**：全程同时隔离 `HOME`、`PI_CODING_AGENT_DIR`、`FORGE_HOME` 三个根至临时目录（如 `.forge/tmp/pi-e2e-run-<ts>/`），严禁触碰本机 `~/.pi/agent/` 与生产 `forge.db`。运行前记录本机 `~/.pi/agent/` mtime/清单，收尾核对零变化。

### 5.1 环境准备

- 构建 release 版 `forge`：`cargo build --release -p forge-cli`，记录绝对路径 `FORGE_BIN`。
- 准备隔离目录：
  - `ISO_HOME=<run>/home`
  - `ISO_PI_DIR=<run>/pi-agent`
  - `ISO_FORGE_HOME=<run>/forge-home`
  - `ISO_PROJECT=<run>/sandbox-repo`（`git init` 含初始提交，验证 `.git/status` 全程不被子进程 session 污染）
- 将本机 Pi 鉴权凭据（若有）以**只读拷贝**方式复制到 `ISO_PI_DIR`（若使用环境变量 API Key 则直接透传），不修改源凭据。

### 5.2 三阶段执行剧本与断言

| 阶段 | 覆盖 AC | 执行动作 | 必过断言与取证产物 |
|---|---|---|---|
| **Phase 1：CLI 双作用域安装与卸载** | G3.1、G3.2 | 1. 在 `ISO_PROJECT` 执行 `forge install --agent pi --scope user` → 检查产物 → `forge uninstall --agent pi --scope user`；<br/>2. 执行 `forge install --agent pi --scope project` → 检查产物与 stdout → `forge uninstall --agent pi --scope project`；<br/>3. 重新执行 `forge install --agent pi --scope user` 供 Phase 2/3 使用 | User 落盘 5 类资产且 `mcp.json` 含 `"exposure": "direct"`、卸载全清且仅含托管块的 `AGENTS.md` 与 `forge.ts` 删除；Project 落盘 `.pi/` 4 类资产、**无** `.pi/AGENTS.md`、stdout 含项目信任提示、卸载全清。留存 `phase1-install.log` |
| **Phase 2：真实 Pi 加载与 MCP 直连** | G2.1 | 1. `pi mcp list --json` 核对 `forge` 连接状态；<br/>2. `pi --mode json -p "调用 mcp__forge__forge_dirs 查询全部目录"` | `pi mcp list --json` 返回 `forge` `state == "connected"`；无任何 Extension 加载报错；`forge mcp` 实收经 `tool_call` 注入 `pi:<sid>` 后的调用并返回目录清单。留存 `phase2-mcp-list.json` 与 `phase2-pi-stream.jsonl` |
| **Phase 3：完整调度闭环 + 真实 `resume_session_id` 续跑** | G3.6 | 1. 通过 `forge mcp` 为 `ISO_PROJECT` 预置 2 条测试任务卡（`1.1` / `1.2`）并 `claim_task`；<br/>2. 启动真实 Pi 主会话执行任务流：主会话调用 `forge_subagent` 派发真实子进程执行 `1.1`（并在提示中植入唯一记忆哨兵如 `TOKEN-ALPHA-9421`）→ 子进程在 `FORGE_ROOT_SESSION_ID` 下调 `mcp__forge__submit_task` → 子进程退出触发 `worker-stop` → 主会话首次尝试结束被 `agent_before_settle` 调 `forge hook stop --agent pi` 拦截并步进到 `1.2`；<br/>3. 从首轮 `forge_subagent` 返回值提取真实 `session_id`，二次调用 `forge_subagent` 传入 `resume_session_id: <session_id>`，prompt 仅问「复述上一轮收到的记忆哨兵」 | 1. `forge.db` 含 `attempt.worker_started`、`task.completed`（1.1）与 `stop` 步进事件；<br/>2. `${ISO_PI_DIR}/sessions/forge-subagents/` 下存在持久化 session 文件，且 `ISO_PROJECT` 的 `git status --porcelain` 为空（零污染项目工作区）；<br/>3. 续跑子进程准确复述 `TOKEN-ALPHA-9421`（证明真实 `--session <id>` 续接上下文，而非新开空白会话）。留存 `phase3-events.json` 与 `phase3-resume.jsonl` |

### 5.3 回收与留痕

- 所有子进程按 PID 记录并在测试收尾强制回收，防止残留 `forge mcp` 或 `pi` 进程。
- 证据文件落盘至 `.forge/tmp/pi-e2e-evidence/`（不入 git），并在任务结算的 `evidence.artifacts` 中登记对应路径。

---

## 6. 慢层 UI 走查方案（G3.5）

### 6.1 架构前置核实（避免误设控件）

经核实 `crates/forge-ui/src/{hooks_page,integration_page}.rs` 源码：
- **`HooksPage` 是只读详情与预览页**（含 `hooks-agent-picker` 与 4 张 `Collapsible` 卡片 `hooks-card-{key}`、`hooks-preview-{key}`、`hooks-kv-target`），**不承载单条启停按钮**；
- **单条 Hook 启停按钮位于 `IntegrationPage`**（表格行内 `integration-row-{ix}-user-act` / `integration-row-{ix}-project-act`，底层调 `install_hook_entry` / `uninstall_hook_entry`）。

因此两个走查场景按真实页面职责精确切分，既覆盖全部 UI 交互，又不强造页面控件。

### 6.2 两个精准走查场景与可红断言

| 场景名 | 落点模块 | 步骤链路 | 核心可红断言 | 稳态截图 |
|---|---|---|---|---|
| **`integration-pi-dual-scope`** | `crates/forge-ui/tests/visual/scenarios/integration.rs` | 经侧栏点击 `PageId::Integration` → 打开 `integration-agent-picker` 选 `Pi` → 点击 `install-to-agent` 打开整体确认框（默认 User）→ 断言确认框含 `AGENTS.md` 托管块说明 → 切换 `scope-choice-project` 断言文案更新为「不涉及指令托管块」→ 确认项目级安装并等 `settle_run_done` + `settle_toasts` → 断言盘上 `.pi/{mcp.json,extensions/forge.ts}` 已落盘且无 `.pi/AGENTS.md` → 经侧栏点击 `PageId::Mcp` 选 `Pi` 验证 `format_label` 直连暴露文案可见 | 1. `AGENT_PICKER_ORDER` 含 `Pi` 且可经真实下拉选中；<br/>2. User / Project 双作用域确认框托管块文案切换可红；<br/>3. 项目级安装落盘 `.pi/mcp.json`（含 `"exposure": "direct"`）与 `.pi/extensions/forge.ts`，零 `.pi/AGENTS.md`；<br/>4. MCP 页 `Pi` 卡片显示直连暴露格式文案 | `pi-user-dialog`、`pi-project-installed`、`pi-mcp-direct-label` |
| **`hooks-pi-single-toggle`** | `crates/forge-ui/tests/visual/scenarios/hooks.rs`（联动集成页执行单条启停后切 `HooksPage` 核验） | 场景内先以生产写径预装 `Pi`（User 或 Project 作用域，4 条 Hook 全开）→ 经侧栏进入 `PageId::Integration` 选 `Pi` 搜索 Hook 行 → 点击关闭 `stop` 行的单条卸载 → 断言盘上 `extensions/forge.ts` 顶部 JSON 头 `"stop": false` 且其余 3 条仍 `true` → 经侧栏点击 `PageId::Hooks` 打开 `hooks-agent-picker` 选 `Pi` → 断言 4 张卡片均受支持（零 `hooks-card-unsupported-*`）→ 展开 `hooks-card-header-pre-tool-use` 断言 `hooks-kv-target` 结尾为 `extensions/forge.ts` 且 `hooks-preview-pre-tool-use` 可见 → 切回 `PageId::Integration` 将剩余 3 条 Hook 全部卸载 → 断言 `!forge_ts.exists()` | 1. 关闭单条 `stop` 后 `forge.ts` 仍在且仅 `"stop": false`（盘面精确 JSON 断言）；<br/>2. `HooksPage` 选 `Pi` 后 4 张卡片零 `unsupported` 胶囊；<br/>3. 展开卡片后 `hooks-kv-target` 含 `extensions/forge.ts` 且预览可见；<br/>4. 全部 4 条卸载后 `extensions/forge.ts` 从磁盘彻底移除 | `pi-hooks-page-expanded`、`pi-hooks-partial-off`、`pi-hooks-all-removed` |

> **快层配合**：`AGENT_PICKER_ORDER` 顺序、`mcp_page::format_label(McpFormat::JsonEntryWithDirectExposure)` 文案与 `HooksState` 合并逻辑先在 `crates/forge-ui/src/{catalog,mcp_page,hooks_page}.rs` 补秒级单元/`TestAppContext` 测试迭代至绿，再跑慢层走查出图。

### 6.3 稳定性与防假绿守卫（对齐 `crates/forge-ui/tests/AGENTS.md`）

1. **真实入口导航**：到达集成页、Hooks 页、MCP 页一律经 `click_sidebar(...)` 真实点击，严禁 `goto_page` 绕过侧栏。
2. **禁止空等与同帧**：所有 `settle_when` 必须读真实业务状态（`!integration_state(studio, cx).busy`、目标元素 `.visible()`、盘上文件状态）；`Snapshot` 前必收敛至稳态，触发 harness 同场景重复帧检测即判红。
3. **场景自包含**：两场景均在自身前置步骤预置/清理所需 Pi 落点，不依赖前序场景磁盘残留，保证单跑（`FORGE_VISUAL_ONLY`）与全量跑结果一致。
4. **后台断言安全**：若涉及 `cx.spawn` 后台断言，一律用 `harness::probe!` / `harness::probe_eq!`，禁止 `assert!` 穿透窗口过程导致整套 abort。
5. **构建与取证档位**：迭代用 `cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run` + `FORGE_VISUAL_ONLY=<场景名>`；最终取证切 `--release`，核对 `FORGE_VISUAL_OUT/index.md` 出现两场景名与本轮新时间戳 PNG，且无 `failures.md`。

---

## 7. 覆盖声明（验证什么、放过什么）

- **全守卫面**：
  - `forge-agents` 的 `HooksShape::ManagedScript` 读写/单条启停/防覆写/全关删除/fail-closed 损坏头、`McpFormat::JsonEntryWithDirectExposure` 与单源守卫规则；
  - `assets/hooks/pi-forge.ts` 全部 4 条 Hook 与 `forge_subagent` 12 项协议契约（含 `FORGE_ROOT_SESSION_ID` 透传、16KB `@<tmpFile>`、`--tools` 过滤、`onUpdate` 流、路径穿越拦截、`SIGTERM`→`SIGKILL` 级联清理与非零退出诊断）；
  - `forge-cli` 的 `hook --agent pi` 完整状态机闭环与 `HostAgentDirProbe`；
  - 真实 `forge` + 真实 `pi` 全隔离端到端与桌面端 2 个核心走查场景。
- **显式放过与豁免理由**：
  - **OpenCode 实现测试**：Spec §1 明确本次仅抽象 `HooksShape::ManagedScript` 底座、不含 OpenCode 实现，不在本次测试范围。
  - **Pi TUI 视觉像素渲染**：`onUpdate` 进度展示由 Pi 自身 TUI 承载（Spec §2.3 明确不改 Forge Studio UI），由 `pi-forge.test.ts` 断言 `onUpdate` 结构化回调载荷替代像素级 TUI 截屏。
  - **Windows `SIGKILL` 差异化真机验证**：Unix 下在 `pi-forge.test.ts` 实测 `SIGTERM` 忽略升级 `SIGKILL`；Windows 无 POSIX `SIGTERM` 语义，仅验证进程终止兜底与 `finally` 清理，不在 macOS 开发机模拟 Windows 进程句柄 API。
  - **UI 走查全量排列组合**：Skills/Experts 页对 `AGENTS` 为数据驱动遍历，已在 `forge-agents/tests/views.rs` 集成层覆盖 Pi 的 Skill/Expert 渲染视图，UI 走查不再重复铺设 Skills/Experts 的 Pi 专属场景，避免慢层用例膨胀。

---

## 8. 核心守卫断言清单（评审波抽样权威母体）

评审波对交付物做可红性抽样检查时，直接按本清单核对在场性与可红反例：

| 编号 | 守卫断言内容 | 落层 | 落点文件 | 可红反例（破坏即红） |
|---|---|---|---|---|
| **G-01** | `HooksShape::ManagedScript` 遇无托管标记同名文件拒绝覆写且字节不变；配置头 JSON 损坏/缺字段 fail-closed 返回带文件名前缀 `InvalidData` | `internal-api`（Rust） | `crates/forge-agents/tests/hooks_config_read.rs` | 去掉托管标记校验直接覆写，或将损坏配置头静默当作空列表返回 `Ok(vec![])` |
| **G-02** | 4 条脚本 Hook 全部卸载后 `extensions/forge.ts` 文件被物理删除；仅卸载部分时文件保留且仅对应键翻为 `false` | `internal-api`（Rust） | `crates/forge-agents/tests/hooks_config_read.rs` | 全部卸载后遗留全 `false` 空壳 `forge.ts` 文件 |
| **G-03** | `forge-agent-single-source` 词边界单测与 `ast-grep` 规则同时拦截 `Agent::Pi` / `pi:` / `.pi`，且不误报 `Pipe` 等前缀碰撞词 | `function` | `crates/forge-agents/src/lib.rs`、`lints/rule-tests/forge-agent-single-source-test.yml` | 源码中手写 `agent == Agent::Pi` 或 `".pi/mcp.json"` 未报错 |
| **G-04** | 子进程态 `tool_call` 传给 `forge hook pre-tool-use --agent pi` 的 `session_id` 必为 `FORGE_ROOT_SESSION_ID`（非子进程 `getSessionId()`）且附 `agent_id`/`agent_type`，`updatedInput` 原地写回 `event.input` | `internal-api`（TS） | `assets/hooks/pi-forge.test.ts` | 将子进程 `session_id` 错传为 `ctx.sessionManager.getSessionId()` 或只拷贝未原地改 `event.input` |
| **G-05** | `forge_subagent` 的 `--tools` 仅含 Pi 内置工具子集（剔除 `mcp__*`），且 `resume_session_id` 含 `../` 等非法字符时在 `spawn` 前 fail-closed 拒绝 | `internal-api`（TS） | `assets/hooks/pi-forge.test.ts` | 将 `mcp__forge__*` 透传进 `--tools` 导致 Pi 拒绝或跳过 `resume_session_id` 字符集校验 |
| **G-06** | `ignore-sigterm` 桩在父 `AbortSignal` 触发后经宽限期被 `SIGKILL` 强杀，`finally` 无条件调用 `forge hook worker-stop --agent pi` 并清理所有临时文件 | `internal-api`（TS） | `assets/hooks/pi-forge.test.ts` | 仅发 `SIGTERM` 不升级 `SIGKILL` 导致用例超时，或异常分支漏调 `worker-stop` / 遗留临时文件 |
| **G-07** | `forge hook pre-tool-use --agent pi` 拦截 `forge_subagent` 走 `DispatchTool::Claude` 覆写任务简报并绑定 `pi:` 前缀；非法 stdin 退出码恒 0 且 stdout 为空 | `internal-api`（Rust） | `crates/forge-cli/tests/hook_pi.rs` | `forge_subagent` 被当 `PassThrough` 放行未覆写简报，或非法 stdin 返回非零退出码 |
| **G-08** | 全隔离真机 E2E 中 `resume_session_id` 经 `--session-dir` 续跑成功复述首轮记忆哨兵，且隔离项目 `git status` 为空、本机 `~/.pi/agent/` 零修改 | `public-api`（真机 E2E） | 真机 E2E 剧本（§5） | 未传 `--session <id>` 导致新开空白会话无法复述哨兵，或 session 落入项目目录污染 git |
| **G-09** | UI 走查 `integration-pi-dual-scope` 与 `hooks-pi-single-toggle` 经真实侧栏点击完成，断言盘上 `forge.ts` 单条开关同步与全关删除、`HooksPage` 4 卡零不支持胶囊，且 `index.md` 产出非重复帧新截图 | `ui` | `crates/forge-ui/tests/visual/scenarios/{integration,hooks}.rs` | `AGENT_PICKER_ORDER` 漏 `Agent::Pi`、单条卸载未改 `forge.ts`、或走查场景无断言仅截图 |
