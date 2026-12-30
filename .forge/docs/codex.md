# OpenAI Codex（codex-cli）事实依据与能力核销

> 依据 2026-12-15 本机实测与规格核销整理，基准版本为 `codex-cli 0.177.4`（`/opt/homebrew/bin/codex`，macOS，`multi_agent = true`、`hooks = true`）。
> 2026-12-29 增补「系统技能、插件缓存与内置子代理」节；该节取证版本为 `codex-cli 0.180.0`。
> 信息源：[codex-install/spec.md](../specs/codex-install/spec.md)、[codex-dispatch/spec.md](../specs/codex-dispatch/spec.md)、[codex-hook-dispatch/README.md](../spikes/codex-hook-dispatch/README.md)。

## 1. 定位与定制目录总览

- **宿主共享**：Codex CLI 与 Codex App 共享 `~/.codex/` 目录，用户级配置装一次两边生效。
- **两级作用域**：用户级落在 `~/.codex/`；项目级落在 `<项目>/.codex/`（配置、子代理、hooks）与 `<项目>/.agents/skills/`（技能）。
- **默认安全策略**：`forge codex` 启动器不注入 `--dangerously-bypass-approvals-and-sandbox` 或 `--dangerously-bypass-hook-trust`，沿用 `codex` 自身沙箱与信任闸。

```mermaid
flowchart TB
    codex["Codex CLI / App<br/>codex-cli 0.177.4"] --> user["用户级 ~/.codex/"]
    codex --> proj["项目级 <项目>/"]

    user --> u_cfg["config.toml<br/>[mcp_servers.<name>]"]
    user --> u_ag["AGENTS.md<br/>全局指令"]
    user --> u_sk["skills/<name>/SKILL.md<br/>+ agents/openai.yaml"]
    user --> u_sub["agents/<name>.toml<br/>自定义子代理"]
    user --> u_hk["hooks.json<br/>（需 /hooks 确认信任）"]

    proj --> p_cfg[".codex/config.toml<br/>仅受信任项目生效"]
    proj --> p_sk[".agents/skills/<name>/SKILL.md<br/>与 Antigravity 项目级路径重合"]
    proj --> p_sub[".codex/agents/<name>.toml"]
    proj --> p_hk[".codex/hooks.json<br/>（需 /hooks 确认信任）"]
```

## 2. 配置与 MCP（`config.toml`）

| 作用域 | 路径 | 生效条件 |
|---|---|---|
| 用户级 | `~/.codex/config.toml` | 全局生效 |
| 项目级 | `<项目>/.codex/config.toml` | 仅在 Codex 受信任项目中生效 |

- **MCP 服务定义**：在 `[mcp_servers.<name>]` 表下声明 `command`（可执行文件绝对路径）、`args`（如 `["mcp"]`）与批准模式。
- **自动放行**：`default_tools_approval_mode = "approve"`，放行该 MCP 服务下的工具调用，避免每次调用弹窗确认。
- **工具命名与前缀**：`non_prefixed_mcp_tool_names = false`，MCP 工具默认带双下划线前缀 `mcp__<server>__<tool>`（如 `mcp__forge__forge_dirs`）。
- **同名冲突风险**：用户级与项目级同时定义同名 MCP 服务时存在冲突风险，应避免两级同时配置同一服务名。

## 3. 指令与技能（`AGENTS.md` 与 `skills`）

- **全局指令**：用户级全局指令位于 `~/.codex/AGENTS.md`。
- **技能发现路径**：
  - 用户级：`~/.codex/skills/<name>/SKILL.md`（独立于 `~/.agents/skills/`，避免污染其他宿主）。
  - 项目级：`<项目>/.agents/skills/<name>/SKILL.md`（与 Antigravity 项目级技能路径重合）。
- **禁止隐式触发（`agents/openai.yaml`）**：
  - Codex 原生通过 `<skill-dir>/agents/openai.yaml` 机械禁用模型自动触发：
    ```yaml
    policy:
      allow_implicit_invocation: false
    ```
  - 仅需禁用隐式触发的技能（如正本 frontmatter 含 `disable-model-invocation: true`）生成该文件；允许自动触发的技能不生成。

## 4. 自定义子代理与沙箱（`agents/*.toml`）

- **特性状态**：`multi_agent = true`（stable）。
- **定义路径**：用户级 `~/.codex/agents/<name>.toml`；项目级 `<项目>/.codex/agents/<name>.toml`。
- **字段构成**：
  - `name`：子代理名称。
  - `description`：子代理职责说明。
  - `developer_instructions`：子代理指令正文（须按 TOML 1.0 合法转义）。
  - `sandbox_mode`：权限护栏字段；Codex 不支持细粒度 `tools` 白名单，改以 `sandbox_mode` 约束写权限。
- **只读与继承策略**：
  - 纯只读子代理显式设置 `sandbox_mode = "read-only"`。
  - 非只读子代理省略 `sandbox_mode`，继承父会话沙箱策略。
- **内置子代理名**：`default`、`worker`、`explorer`。自定义子代理不得与这三个内置名重名。

## 5. 内置协调工具（`spawn_agent` 与 `request_user_input`）

- **`spawn_agent`（多代理派发）**：
  - 主会话通过 `spawn_agent(agent_type=<name>, message=...)` 派发自定义子代理，配合 `wait_agent` 等待结果。
  - **Hook 拦截实测差异**：`PreToolUse` 实际收到的 `tool_name` 为 `"collaborationspawn_agent"`（而非 `"spawn_agent"`），且 `tool_input.message` 为 Fernet 密文（`gAAAAAB...`），无法读取明文。
  - 若在 `PreToolUse` 中强行以明文 `updatedInput` 覆写 `message`，子代理会停留在 `running` 状态、不执行工具且不触发 `SubagentStop`。
- **`request_user_input`（结构化提问）**：
  - Codex 内置结构化向人提问工具。
  - 非 Plan 模式下可能受宿主模式限制而退回纯文字追问。

## 6. Hooks 核销引用

- **位置与信任闸**：
  - 配置文件：`~/.codex/hooks.json`（用户级）与 `<项目>/.codex/hooks.json`（项目级），顶层 `"hooks"` 键下配置命令型 hook。
  - **Hook Trust**：非托管本地/项目 `hooks.json` 按内容 hash 校验信任，默认需用户在 Codex 中经 `/hooks` 审查确认后生效（或显式启动参数 `--dangerously-bypass-hook-trust`）。
  - **执行 shell**：命令型 hook 经会话 shell 执行（codex 0.180 `hooks/src/engine/command_runner.rs::build_command`，shell 取自 `core/src/session/mod.rs::build_hooks_config`）。macOS 为登录 shell `-lc`；Windows 默认 PowerShell `-NoProfile -Command`（`shell-command/src/shell_detect.rs::default_user_shell_from_path`）。因此 Windows 写入的 command 须用调用运算符：`& "<forge 绝对路径>" hook <cli> --agent codex`；引号可执行路径 `"…" hook …` 在 PowerShell 下报 `Unexpected token 'hook'`，hook 恒 exit 1、`updatedInput` 不注入。
  - **执行 shell**：命令型 hook 经会话 shell 执行（codex 0.180 `hooks/src/engine/command_runner.rs::build_command`，shell 取自 `core/src/session/mod.rs::build_hooks_config`）。macOS 为登录 shell `-lc`；Windows 默认 PowerShell `-NoProfile -Command`（`shell-command/src/shell_detect.rs::default_user_shell_from_path`）。因此 Windows 写入的 command 须用调用运算符：`& "<forge 绝对路径>" hook <cli> --agent codex`；引号可执行路径 `"…" hook …` 在 PowerShell 下报 `Unexpected token 'hook'`，hook 恒 exit 1、`updatedInput` 不注入。

| 事件 | 实测触发与入参 | 实测返回与限制 | 核销结论 |
|---|---|---|---|
| `PreToolUse` | 主会话与子代理调用 `mcp__*` 均触发；子代理带父 `session_id`、`agent_id`、`agent_type`、`cwd` | 支持 `hookSpecificOutput.permissionDecision = "allow"` 与 `updatedInput` 改写入参；对 `collaborationspawn_agent` 不可解析/改写密文 `message` | MCP 工具可用；派发工具不可用 |
| `SubagentStart` | 携带父 `session_id`、`agent_id`、`agent_type`、`cwd` | 支持 `hookSpecificOutput.additionalContext` 注入上下文；**13,602 字符（36,258 字节）长文本出现中段截断**（首尾保留、中段丢失） | 可用（需设 8,000 字符阈值 + 溢出落盘兜底） |
| `SubagentStop` | 子代理结束前触发，含 `stop_hook_active` | 首次（`false`）支持 `{"decision":"block","reason":"..."}` 拦停并续接；二次（`true`）放行 | 可用 |
| `Stop` | 主会话回合结束触发，含 `stop_hook_active` | 首次（`false`）支持 `{"decision":"block","reason":"..."}` 拦停并续接；二次（`true`）放行 | 可用 |
| `UserPromptSubmit` | — | 不在子代理上触发 | 不用于子代理注入 |

- **详尽实验记录**：[codex-hook-dispatch/README.md](../spikes/codex-hook-dispatch/README.md)
- **接入规格**：[codex-install/spec.md](../specs/codex-install/spec.md)、[codex-dispatch/spec.md](../specs/codex-dispatch/spec.md)

## 7. 系统技能、插件缓存与内置子代理（2026-12-29）

- **系统技能更新机制**：系统技能经 `include_dir!` 内嵌，`install_system_skills()` 按 `.system/.codex-system-skills.marker` 指纹整目录重写（`codex-rs/skills/src/lib.rs`）；落盘位置是 `~/.codex/skills/.system/<name>/SKILL.md`，frontmatter 含 `description`。本机取证到 7 个系统技能。
- **插件缓存布局**：`~/.codex/plugins/cache/<marketplace>/<plugin>/<version>`（`core-plugin-common/src/installed.rs`）。
- **插件清单字段**：清单为 `.codex-plugin/plugin.json`；`skills` 可为字符串或字符串数组（`plugin-materialization/src/manifest.rs`）；无 `agents` 字段，插件不带子代理。
- **插件启停位置**：`~/.codex/config.toml` 的 `[plugins."<plugin>@<marketplace>"]` 下以 `enabled` 控制。
- **内置子代理全集**：`default`、`explorer`、`worker`（`core/src/agent/role.rs`）；app-server 无 agent types 读面。
- **假设**：同一 `<marketplace>/<plugin>` 下多个版本目录时取最高 SemVer 是本仓规格假设，非官方口径。

信息源：[studio-integration-builtin-probe/spec.md §3](../specs/studio-integration-builtin-probe/spec.md)。

## 8. 版本基线说明（`0.177.4` 与 `0.156.1`）

- **当前核销基线**：`codex-cli 0.177.4`（2026-12-15 实测，`multi_agent = true` 为 stable，`hooks = true`，上述配置路径、TOML 字段、MCP 前缀与 Hook 协议均在此版本核销通过）。
- **关于 `0.156.1` 的版本口径**：`0.156.1` 为本机升级至 `0.177.4` 前的早期版本，当前仓库与 2026-12-15 实测记录未留存 `0.156.1` 的逐项兼容矩阵；涉及 `multi_agent`、`agents/*.toml` 与 `hooks.json` 调度能力的接入均以 `0.177.4+` 为最低核销版本。
