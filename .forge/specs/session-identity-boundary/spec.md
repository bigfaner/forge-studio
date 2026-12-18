# 会话身份规则归 dispatch：前缀表单一来源，forge-mcp 不再依赖 forge-agents

```yaml
spec: session-identity-boundary
created: 2026-12
status: 待评审（两轮设计评审通过）
前置: install-kernel（Identity 的改动排在它之后，避免与搬运冲突）
影响: host-descriptions（待验收，只改 spec.md 正文）、.forge/docs/architecture.md
参照: .forge/docs/architecture.md（分层与依赖方向）、lints/rules/forge-agent-single-source.yml
```

## 用例图

```mermaid
flowchart TB
    H["forge hook --agent X<br/>（装配层）"] --> N["forge-agents normalize<br/>只做字段映射，输出原始会话号与根会话号"]
    H --> Q["dispatch qualify(executor, raw)<br/>两个字段都换规范会话号"]
    N --> Q
    Q --> HD["dispatch hooks / claim / runs"]
    C["worker 经 MCP 领取"] --> CT["forge-mcp claim_tools"]
    CT --> E["dispatch executor_of(session)"]
    CT --> P["ExpertProbe（trait，经 ServerDeps 注入）"]
    P --> A["装配层 forge-cli 组合<br/>agents_dir + is_expert_file_installed"]
```

## 方案

- **边界裁决（用户）**：会话前缀是任务调度的业务规则，不归 forge-agents / forge-mcp；forge-agents 只管理 Agent 的能力；forge-mcp 经 MCP 协议把 forge 的工具暴露给各 Agent，工具实现由各业务域承载。
- **dispatch 持有前缀表**（`crates/forge-dispatch/src/session_identity.rs`）：
  - 执行器枚举命名 `Agent`（2026-12-19 用户裁决由 `Executor` 改名，全仓对「哪个 agent 应用在跑」只用一个词）；调度域不依赖 forge-agents，自持同名轻量枚举，子规则 a 对该文件按路径豁免。
  - `executor_of(session) -> Option<Agent>`：严格反查，未匹配为 `None`；由装配层探针内部调用，来历不明的会话探测即为未装。
  - `executor_label(session) -> &str`：永不失败，匹配返回执行器名，未匹配返回冒号前段——与现状 `runs::agent_of` 逐字一致；runs 的四处调用改用它，`runs::agent_of` 保留为它的委托，既有 runs 测试不改。
  - `qualify(executor, raw)`：拼规范会话号。
  - 表内字面量带冒号（`"claude-code:"` 等），命中规则 c，按路径豁免并在 note 登记；不以「不带冒号再拼」规避守卫。
- **forge-agents 去前缀**：`Identity` 删 `session_prefix`，删 `from_session_prefix`、`agent_index`；`normalize::session_of` 对 `session_id` 与 `root_session_id` 都不再拼接前缀。
- **hook 装配层换号**：`forge hook --agent X` 被调用时已知执行器——装配层把 clap 的 `AgentArg` 映射为 `Agent`，映射只此一处，不另起查询；然后把 `SessionCtx` 的两个字段都经 `qualify` 换成规范会话号后再进调度域（`worker_session_id` 优先取根会话号的逻辑不变）。
- **forge-mcp 收窄**：
  - 执行器反查由装配层探针内部经 `dispatch::executor_of` 完成，`claim_tools` 只透传 `ProbeContext`；`ProbeHost` 删除。
  - `ExpertProbe` trait 与 `ProbeContext` 留在 forge-mcp；`forge_mcp::render` 的再导出只删 `ProbeHost`、`HostAgentDirProbe`，`forge-cli/src/hook/render.rs` 的消费面不动。
  - 生产探针 `HostAgentDirProbe` 搬到 `forge-cli`，由装配层直接组合既有的 `agents_dir` 与 `is_expert_file_installed` 实现，**forge-agents 零改动**；`ServerCtx::new` 不再自建探针，探针经 `ServerDeps` 必注入，`forge-cli/src/main.rs` 完成注入；`forge-mcp/tests/expert_probe_dirs.rs` 随探针搬到 forge-cli 测试。
- **lint（用户已批准）**：`internal_allowed()` 里 forge-mcp 去掉 forge-agents；规则文件删除 `claim_tools.rs` 的路径豁免、删除已死的 `fn from_session_prefix` 豁免与子规则 g 白名单里的 `from_session_prefix|agent_index`，为 dispatch 前缀表加路径豁免；`lints/rule-tests/*-test.yml`、`lints/tests/self_test.rs`、`lints/README.md` 的相关登记同步。
- **文档**：architecture.md 把「连接级身份」改为「由 dispatch 的会话身份规则提供，MCP 层只调用」，分层表与三个模块清单同步；host-descriptions 只改 spec.md 正文，design/ 下的已验收文档加后记不改写。
- **不受影响**：MCP 落地形态（`McpFormat` 与 `install/mcpjson|mcptoml|registry`）留在 forge-agents；`TOOL_NAMES` 仍由调用方注入 `install::run`；forge-ui 各 spec 只用 `display_name`。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-dispatch/src/session_identity.rs`（新增）| `Agent`（原 `Executor`）、前缀表、`executor_of`、`executor_label`、`qualify`；`runs::agent_of` 保留为 `executor_label` 的委托 |
| `crates/forge-agents/src/{definition.rs,normalize.rs,lib.rs}` 与 `agents/*.rs` | 删 `session_prefix`、`from_session_prefix`、`agent_index`；`normalize` 两字段不加前缀；门面与签名钉测试同步 |
| `crates/forge-mcp/src/tools/claim_tools.rs`、`render.rs`、`server.rs`、`Cargo.toml` | 删 `ProbeHost`，改用 dispatch；删 forge-agents 依赖；探针改必注入 |
| `crates/forge-mcp/tests/expert_probe_dirs.rs` → `crates/forge-cli/tests/` | 随探针搬家 |
| `crates/forge-cli/src/main.rs`、`hook/{mod.rs,render.rs}` | 探针装配与注入；`AgentArg → Agent` 映射；hook 装配层两字段换号 |
| `lints/rules/forge-agent-single-source.yml`、`lints/rule-tests/*-test.yml`、`lints/src/lib.rs`、`lints/tests/self_test.rs`、`lints/README.md` | 豁免增删与白名单（用户已批准） |
| `.forge/specs/host-descriptions/spec.md`、`.forge/docs/architecture.md` | 同步新边界 |

## tiers 交付档位

- `internal-api`：forge-mcp 与装配层的接缝，进程内组装验证。
- `public-api`：`forge hook` 对外输出与会话号不变，黑盒测试守住。
- `function`：dispatch 会话身份规则与 forge-agents 去前缀，单元测试。
- `chore`：lint 豁免与白名单、全仓回扫、质量门。
- `docs`：spec 与架构文档同步。

## Goals

1. G1 会话身份规则归 dispatch
   - AC: forge-dispatch 新增执行器清单与会话身份规则：执行器枚举命名为 Agent（原命名 Executor 以避开子规则 a，后经裁决改名并按路径豁免），每个执行器的会话前缀表是全仓唯一一处；executor_of(session) -> Option<Agent> 严格反查，未匹配为 None；executor_label(session) -> &str 永不失败，匹配时返回执行器名，未匹配时返回冒号前段（与现状 agent_of 逐字一致）；qualify(executor, raw) 拼规范会话号；runs 的四处调用改用 executor_label，runs::agent_of 保留为 executor_label 的委托，既有 runs 测试不改（function）
   - AC: forge-agents 的 Identity 删除 session_prefix，删除 from_session_prefix 与 agent_index；normalize 只做字段映射，SessionCtx 的 session_id 与 root_session_id 都输出原始值，不再加前缀（function）
   - AC: forge hook 的装配层把 clap 的 AgentArg 映射为 Agent（映射只此一处），将 SessionCtx 的 session_id 与 root_session_id 两个字段均经 dispatch qualify 换成规范会话号后再进调度域；hook 子命令的对外输出（envelope 的 updatedInput）与落库的会话号与现状逐字一致（public-api）
2. G2 forge-mcp 边界
   - AC: forge-mcp 不再依赖 forge-agents：执行器反查由装配层探针内部经 dispatch 完成，claim_tools 只透传 ProbeContext，ProbeHost 枚举删除；ExpertProbe trait 与 ProbeContext 留在 forge-mcp，forge_mcp::render 的再导出只删 ProbeHost 与 HostAgentDirProbe（internal-api）
   - AC: 生产探针 HostAgentDirProbe 搬到装配层 forge-cli，由装配层直接组合 forge-agents 既有的 agents_dir 与 is_expert_file_installed 实现（forge-agents 零改动）；ServerCtx::new 不再自建探针，探针经 ServerDeps 必注入，forge-cli 的 main.rs 完成注入；forge-mcp/tests/expert_probe_dirs.rs 随探针搬到 forge-cli 测试（internal-api）
   - AC: lints：forge-mcp 的依赖白名单去掉 forge-agents；规则文件删除 claim_tools.rs 的路径豁免、删除已死的 fn from_session_prefix 豁免与子规则 g 白名单里的 from_session_prefix|agent_index，为 dispatch 的前缀表文件加按路径豁免（覆盖规则 c），rule-tests 与 lints/README 的相关登记同步（chore）
3. G3 行为不变与质量门
   - AC: dispatch、mcp、cli 的既有测试：黑盒与 golden 断言不改全绿（含 hook_cli、hook_codex 对 envelope 与落库会话号的钉子、runs 对 agent_of 的钉子）；进程内装配类只改装配，不改断言（public-api）
   - AC: 回扫 crates/ 下的 session_prefix 与三种前缀字面量：forge-agents 零命中，其余只允许出现在 dispatch 的前缀表文件及其测试（chore）
   - AC: cargo gate 全绿（chore）
   - AC: .forge/docs/architecture.md 同步：连接级身份改为「由 dispatch 的会话身份规则提供，MCP 层只调用」，分层表与 forge-agents / forge-mcp / forge-dispatch 模块清单同步；host-descriptions 只改 spec.md 正文（身份字段不含会话前缀），design/ 下的已验收文档加后记不改写（docs）
