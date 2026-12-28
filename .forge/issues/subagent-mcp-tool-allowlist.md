# Issue：跨宿主子代理的单 MCP 工具级白名单限制

> 发现日期：2026-12-15
> 状态：已根治（已在 `forge hook pre-tool-use` 单点落地跨三宿主白名单拦截；保留 Antigravity 静态配置省略 MCP 工具的兼容处理）

## 1. 背景与现象

- **Antigravity 限制**：`agent.md` frontmatter 的 `tools:` 只解析内置工具组件注册表（`read_file`、`edit_file`、`write_file`、`run_command`、`manage_task`）。将 Forge MCP 工具映射为 `mcp_forge_*` 写入 `tools:` 后，Antigravity 启动包含这些工具的自定义子代理（如 `architect`、`task-reviewer`、`feature-builder`）会直接报错：
  ```text
  failed to construct executor: failed to resolve components:
  unknown component: tool "mcp_forge_submit_task" not found in registry
  ```
- **Codex 限制**：`agents/<name>.toml` 原生不支持 `tools` 白名单字段，仅支持 `sandbox_mode`。
- **结论**：仅靠各宿主静态 agent 配置文件无法统一实现「按专家角色限制单条 Forge MCP 工具」。

## 2. 宿主静态配置兼容处理

- `crates/forge-agents/src/agents/antigravity.rs` 的 `ANTIGRAVITY.install.expert_tool_map` 将 Forge MCP 工具映射为 `&[]`，由 `crates/forge-agents/src/render.rs` 的 `render_expert_tools` 从 `agent.md` 的 `tools:` 中省略，子代理默认继承父会话 MCP 工具。
- 运行期单工具粒度权限控制统一交由 `forge hook pre-tool-use` 执行。

## 3. 根治方案与架构结论

```mermaid
flowchart LR
    sub["子代理调用 Forge MCP 工具"] --> norm["forge hook pre-tool-use<br/>仅拦截 is_worker · 剥离三宿主前缀"]
    norm --> id["确定 agent_type<br/>直带零查库 / 缺失时按 agent_id 或 session_id 反查"]
    id --> check{"查专家白名单<br/>内嵌正本 + 自定义专家"}
    check -->|"已登记 · 命中"| allow["放行"]
    check -->|"已登记 · 未命中"| deny["返回 HookOutcome::Deny"]
    check -->|"未知或未识别"| fc{"fail-closed<br/>是否属封闭只读工具集"}
    fc -->|"是"| allow
    fc -->|"否"| deny
```

- **单点跨宿主拦截**：`crates/forge-cli/src/hook/mod.rs` 对 `session.is_worker == true` 的 `StudioMcp` 调用执行白名单核验（主会话不受拦截）；比对前统一剥离 Claude Code（`mcp__forge__`）、Antigravity（`mcp_forge_`）与 Codex（裸名）前缀，一套规则覆盖三家宿主。
- **通用子代理身份登记与反查**：`crates/forge-dispatch/src/hooks.rs` 的 `worker_start` 除任务循环尝试外，同时为非任务循环子代理（评审类、`triage-analyst` 等）写入会话身份映射；`pre-tool-use` 在载荷直带 `agent_type` 时零查库，缺失时按 `agent_id`（Claude Code / Codex）或子代理 `session_id`（Antigravity）反查。
- **内嵌与自定义专家白名单**：`forge_agents::expert_mcp_allowlist` 统一加载内嵌专家正本与 `$FORGE_HOME/capabilities/experts/` 下的自定义专家白名单，并已对齐内置专家正本的合法只读 Forge MCP 工具声明。
- **fail-closed 封闭只读集**：未知专家或无法识别身份的子代理拒绝全部写操作，仅放行封闭只读工具集（`list_*`、`query_*`、`get_bug`、`task_stats`、`forge_dirs`、`forge_resolve_path`、`restore_context`）。
- **架构结论（不在 `forge-mcp` 服务端重复实现）**：权限校验收敛在 `forge hook pre-tool-use` 单点落地，不在 `forge-mcp` 服务端重复实现第二层权限闸——`forge-mcp` 感知子代理身份同样依赖 `pre-tool-use` 注入，两者同源，双层校验不构成独立信任边界。
- **验证覆盖**：已通过进程内集成测试与 `crates/forge-cli/tests/hook_cli.rs` 跨三宿主进程外黑盒契约测试。
