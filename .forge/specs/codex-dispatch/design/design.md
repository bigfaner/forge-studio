# codex-dispatch 设计

> Spec：[../spec.md](../spec.md)。本文汇总三份子代理设计产出，按目标对齐全部 40 条原子判据；细节以各产出为准。
> 架构：[architecture.md](architecture.md) · 接口与信封契约：[api-usage.md](api-usage.md) · 测试：[test-strategy.md](test-strategy.md)

## 1. 结构

```mermaid
flowchart TB
    inst["install/mod.rs<br/>前置 hooks::validate → MCP → 资产 → hooks::install"] --> host["install/host.rs<br/>Layout.hooks_file"]
    inst --> hooks_inst["install/hooks.rs<br/>特征匹配 · 保留 {hooks:{}} · /hooks 提示"]

    hook_cli["hook/mod.rs<br/>移除 Codex 短路 · 入口壳层"] --> norm["hook/normalize.rs<br/>NormalizeError · 四入口必填校验"]
    hook_cli --> rend["hook/render.rs<br/>复用 Claude 信封"]
    hook_cli --> disp["forge-dispatch<br/>worker_start_merged（8,000 溢出落盘）<br/>worker_stop 单尝试回落 · stop"]
    hook_cli --> probe["forge-mcp<br/>HostAgentDirProbe（ProbeHost + ProbeContext）"]
    mcp["forge-mcp claim_tools/server"] --> probe
```

- **严格守住分层**：`crates/forge-cli/src/hook/` 只做 JSON 归一与信封渲染；合并注入、8,000 UTF-8 字符防截断溢出原子落盘、解绑回落、`cwd` 对账、幂等去重与 `worker-stop` 单尝试回落全部收口在 `crates/forge-dispatch`。
- **零测试后门**：`hook::Kernel` 通过构造参数注入临时库、`forge_home` 与 `ExpertProbe`，`HostAgentDirProbe::with_home_root` 供测试注入临时目录；生产 `hook::assemble()` 与 `ServerCtx::new()` 零测试开关与测试环境变量。

各模块职责与改动摘要（完整签名见 [architecture.md](architecture.md)）：

| 模块 | 处置 |
|---|---|
| `forge-dispatch/src/{hooks,stop,errors}.rs` | 新增 `worker_start_merged`（处置支路优先于 `in_flight.is_empty()` 判定、`cwd` `project_key` 对账、`MERGED_CONTEXT_INLINE_LIMIT = 8_000` UTF-8 字符阈值、超长原子落盘 `TASK_DIR/dispatch-brief.md` / `triage-prompt.md`、`attempt.worker_started` 与 `triage.analyst_dispatched` 幂等去重、解绑按 `(session_id, agent_id)` 回落）；`worker_stop` 补第 3 级单尝试未绑定回落与 `Diagnostics`；`DispatchError` 增 `Io` |
| `forge-mcp/src/{tools/claim_tools,render,server}.rs` | 新增 `ProbeHost`（从 `session_id` 前缀解析）与 `ProbeContext { session_id, project_root }`；`ExpertProbe::is_installed` 按上下文动态探测三宿主项目级/用户级目录（`.md` / `<name>/agent.md` / `<name>.toml`）；`ERR_SESSION_CONTEXT_MISSING` 补 `codex` |
| `forge-cli/src/install/{host,hooks,mod}.rs` | `Layout` 增 `hooks_file`（`~/.codex/hooks.json` / `.codex/hooks.json`）；`hooks::validate` 前置到任何写盘前保证非法 JSON 整条安装零落盘；按命令特征 `hook <entry> --agent codex` 幂等替换/卸载；无余项保留 `{"hooks":{}}`；输出 `/hooks` 信任提示 |
| `forge-cli/src/hook/{normalize,render,mod}.rs` | 移除 `codex-install` 期 Codex 短路；`NormalizeError` typed 错误；`PreToolUse` 保留原字段 + 覆盖伪造身份（`hooks.json` `matcher: "mcp__forge__.*"` 不拦截 `collaborationspawn_agent`，非 Forge 工具在 `normalize` 仅作防御性 `PassThrough`）；`render` 复用 Claude 信封；移除冗余 `HookExpertProbe` 复用 `HostAgentDirProbe` |
| `forge-cli/assets/skills/run-tasks/SKILL.md` | 补齐 Codex `spawn_agent(agent_type=<type>, message=<prompt>)` + `wait_agent` 映射 |

## 2. 对外配置与 Hook 契约

- **`hooks.json`**：`PreToolUse`（`matcher: "mcp__forge__.*"`）、`SubagentStart`、`SubagentStop`、`Stop` 四条命令型 hook，指向 `"<forge 绝对路径>" hook <entry> --agent codex`。
- **四入口信封**：
  - `pre-tool-use`：`hooks.json` 的 `matcher` 仅限 `"mcp__forge__.*"`，运行期不拦截 `collaborationspawn_agent`；命中 Forge 工具输出 `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"allow","updatedInput":{...}}}`，防御性收到非 Forge 工具时空输出放行。
  - `worker-start`：`{"hookSpecificOutput":{"hookEventName":"SubagentStart","additionalContext":"..."}}`；无注入时空输出。
  - `worker-stop` / `stop`：拦停输出 `{"decision":"block","reason":"..."}`；放行空输出。
  - 任意非法输入或运行期失败退出码恒为 `0`、原因写 stderr、stdout 严格为空。
- 完整 JSON 示例与边界矩阵见 [api-usage.md](api-usage.md)。

## 3. 测试策略

| 层 | 承担 AC 数 | 承担 |
|---|---:|---|
| `function` 单元 | 23 | `hooks.json` 读写/特征匹配/卸载落态/前置校验零写入、四入口 `NormalizeError` 与渲染、动态 `ExpertProbe` 三宿主探测、`run-tasks` 与提示文案 |
| `internal-api` 进程内集成 | 10 | 真实临时 SQLite 文件库 + `hook::Kernel`：8,000 UTF-8 字符内联 vs 原子溢出落盘、幂等去重、解绑回落、`cwd` 对账、`triage`/`mismatch`、`worker-stop` 单尝试回落与二次放行、`stop` 步进与防风暴放行 |
| `public-api` CLI 契约 + 真机 | 6 | 真实子进程 `forge hook <entry> --agent codex` 非法 stdin（1 条）+ 本机 `codex-cli 0.177.4` 人工 `/hooks` 信任后的完整闭环与卸载基线复原（5 条） |
| `chore` | 1 | `cargo gate` |

完整 10 项核心守卫断言（G1–G10）与 6 步真机取证清单见 [test-strategy.md](test-strategy.md)。

## 4. 逐目标对齐（40 条原子 AC）

| 目标 | 判据数 | 设计承接 |
|---|---:|---|
| 1 Codex `hooks.json` 安装与卸载 | 11 | `install/{host,hooks,mod}.rs`（前置 `validate`、特征匹配、`{"hooks":{}}`、`/hooks` 提示） |
| 2 四入口归一、渲染与 CLI 契约 | 12 | `hook/{normalize,render,mod}.rs`、`run-tasks/SKILL.md`、`claim_tools.rs` 提示 |
| 3 合并注入、跨宿主探针与调度闭环 | 11 | `forge-dispatch` `worker_start_merged` / `worker_stop` / `stop`、`HostAgentDirProbe` |
| 4 真机调度走通与工程质量门 | 6 | 真机 6 步取证清单（5 条）、`cargo gate`（1 条） |

## 5. 未决事项

- **无未决产品取舍或跨 Spec 冲突**，已可直接进入任务拆解（`to-tasks`）。
