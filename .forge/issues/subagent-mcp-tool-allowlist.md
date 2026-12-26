# Issue：跨宿主子代理的单 MCP 工具级白名单限制

> 发现日期：2026-12-15
> 状态：已临时止血（`crates/forge-agents/src/agents/antigravity.rs` + `crates/forge-agents/src/render.rs` 省略 MCP 工具），待跨宿主 Hook/服务端统一拦截根治

## 1. 背景与现象

- **Antigravity 真机实测**：`agent.md` frontmatter 的 `tools:` 只解析内置工具组件注册表（`read_file`、`edit_file`、`write_file`、`run_command`、`manage_task`）。此前（原 `crates/forge-cli/src/install/render.rs`，现已迁入 `crates/forge-agents/src/render.rs` 与 `crates/forge-agents/src/agents/antigravity.rs`）将 12 个 Forge MCP 工具映射为 `mcp_forge_*` 写入 `tools:` 后，Antigravity 启动任何包含这些工具的自定义子代理（如 `architect`、`task-reviewer`、`feature-builder`）均直接报错失败：
  ```text
  failed to construct executor: failed to resolve components:
  unknown component: tool "mcp_forge_submit_task" not found in registry
  ```
- **Codex 现状**：`agents/<name>.toml` 原生不支持 `tools` 白名单字段，仅支持 `sandbox_mode`。
- **结果**：仅靠各宿主静态 agent 配置文件无法统一实现「按专家角色限制可用单条 Forge MCP 工具」。

## 2. 当前止血处置

- 已在 `crates/forge-agents/src/agents/antigravity.rs` 的 `ANTIGRAVITY.install.expert_tool_map` 中将 Forge MCP 工具映射为 `&[]`，并由 `crates/forge-agents/src/render.rs` 的 `render_expert_tools` 从 `agent.md` 的 `tools:` 白名单中省略，改由 Antigravity 默认继承父会话 MCP 工具。
- 代价：Antigravity 与 Codex 下，自定义子代理目前静态可见父会话继承的全部 Forge MCP 工具，尚未在单工具粒度做机械拦截。

## 3. 后续根治方向

```mermaid
flowchart LR
    sub["子代理调用 Forge MCP 工具"] --> hook["层 1：forge hook pre-tool-use<br/>按 agent_type 查专家正本白名单 → 越权返回 deny"]
    hook --> mcp["层 2：forge mcp 服务端权限闸<br/>按 Hook 注入的 agent_type / caller 拒收越权写操作"]
```

1. **跨宿主 `PreToolUse` Hook 白名单拦截**：在 `forge hook pre-tool-use` 中依据专家正本的 `tools` 白名单核对子代理调用的 Forge MCP 工具名，不在白名单内直接返回 `deny`（一套规则同时覆盖 Antigravity / Codex / Claude Code）。
2. **MCP 服务端权限闸兜底**：关键写工具（如 `review_task_ac`、`create_spec`、`add_tasks`）在 `forge-mcp` 服务端按 Hook 注入的身份直接拒收越权子代理调用。
