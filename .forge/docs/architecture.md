# 架构：原则、分层与模块边界

> 本文写长期不变的架构约定：原则、层级、每个模块的职责与边界。约束的执行方式（lint、评审）在仓库根 `AGENTS.md` 与 `lints/README.md`；各部分的详细设计在对应 spec 的 `design/` 下。

## 三条原则

1. **对话是一次性的，状态在应用里。** 应用不假设任何 agent 记得上一个对话。任何 agent 新开对话，调一次恢复现场就能接手。agent 的系统提示词里不放动态状态，状态走工具回执与恢复现场工具。
2. **应用是唯一权威。** 谁做的、做到哪、下一步是什么，都由应用回答。没有协调者，agent 之间不直接打交道，靠数据衔接。正确性靠工具，不靠技能：领取原子、结算门、修复链都在内核。
3. **项目是单位。** 库是所有项目共用的一个文件，每次工具调用按路径指明项目。

由原则推出的两条写入规则：

- **数据库只能经工具。** 目标与判据、任务、状态由应用守状态机，agent 与界面都走同一套工具。
- **文档可以直接写。** 规格正文、知识条目、圆桌纪要、探针以文件为准，agent 和编辑器都可写。

## 分层与依赖方向

```mermaid
flowchart LR
    cli["forge-cli<br/>二进制入口"] --> mcp["forge-mcp<br/>协议适配"]
    cli --> disp["forge-dispatch<br/>调度域"]
    mcp --> spec["forge-spec<br/>规格域"]
    mcp --> task["forge-task<br/>任务域"]
    cli --> agents["forge-agents<br/>agent 应用域内核"]
    cli --> agents
    disp --> task
    disp --> spec
    agents --> infra
    spec --> infra["forge-infra<br/>跨域机制"]
    task --> infra
    disp --> infra
    infra --> db["forge-db<br/>数据库"]
    spec --> db
    task --> db
    disp --> db
```

- 依赖单向，不回环。**下层不认识上层**：数据库不认识路径与状态机，机制层不认识业务，领域内核不认识 MCP，协议适配不认识命令行。
- **领域内核之间只在确有联动时依赖**，并且写进对应 spec：调度域依赖任务域与规格域，任务域不依赖规格域。
- 界面将来直接复用领域内核，不经过 MCP 层，所以领域内核保持同步、不依赖协议库。
- 边界由 `lints` 机械守住：每个 crate 允许依赖哪些内部 crate 登记在依赖白名单里，未登记即违规；新增 crate 先登记再写代码。安装解释器归 forge-agents（`cli --> agents` 这条边），命令行只装配参数与输出。
- **独立成包的判据**：有自己的状态或持久化，或有两个以上跨层消费者，才独立成 crate；否则先作消费者内部模块。

## 各层的职责与边界

| 层 | 职责 | 不做 |
|---|---|---|
| 数据库 | 开库、迁移、指纹校验、事务 | 不含任何路径、键、状态机、业务 |
| 跨域机制 | 换一个领域也成立的机制：forge 根发现、目录键注册表、项目键、通用状态机引擎、档位词表、外部世界的测试缝 | 不含任何领域的边表与业务规则 |
| 领域内核 | 各自的规则：边表、状态流转、守卫、结算、台账 | 不依赖协议库，不做输入输出的格式化 |
| 协议适配 | 把领域服务暴露成 MCP 工具：参数解析、回执渲染、错误码映射、项目寻址；连接级身份由 dispatch 的会话身份规则提供，MCP 层只调用 | 不写业务规则，规则一律下沉到领域内核 |
| 二进制入口 | 子命令装配、参数解析与输出装配 | 不写业务规则，不做安装与卸载编排（归 forge-agents） |

**引擎与边表分开放。** 通用状态机引擎在跨域机制层，不认业务；规格、目标、里程碑、路线图、任务的边表与隐含流转属于各自的领域内核。

**MCP 是协议适配，不是命令行。** 工具层独立成包，命令行入口只剩子命令装配与参数、输出的转换。

## 模块清单

### forge-db

开库与迁移：WAL、忙等待、外键断言、分域版本表、迁移指纹、备份。与 dsh 共库时迁移指纹与版本语义严格一致。

### forge-infra

内部按子模块分目录，用 feature 分成两组，将来要拆子包沿这条边界切：

| 模块 | 内容 |
|---|---|
| `forge_home` | 发现 forge 根 |
| `forge_dirs` | 目录键注册表：基座键、项目键、各域的键合并解析 |
| `project_key` | 路径归一与项目键派生，worktree 归拢到主检出 |
| `status_machine` | 通用状态机引擎：声明式边表、非法边报错 |
| `tiers` | 六档交付档位词表与旧值换算 |
| `ports` | 外部世界的测试缝：环境探针、路径规范化、命令执行器、时钟 |

### forge-agents

agent 应用域内核：单源声明式定义与读定义的解释器。定义承载 agent 应用集成词表与外部应用契约数据（身份、安装落点、hook 契约，每应用一条 `const`）；身份只剩 `cli_name`（`crates/forge-agents/src/definition.rs` 的 `Identity`），不含会话前缀——会话前缀由 forge-dispatch 的会话身份规则提供（见下文 forge-dispatch）。解释器按定义分派，产出 agent 应用无关的输入输出值，GUI、CLI、MCP 三方共用。模块划分见 `specs/host-descriptions/design/architecture.md`。

安装解释器的公开入口是 `forge_agents::install::run`：编排安装与卸载（MCP 登记、托管块、技能、专家档案、hook 配置），各落点写入收在 `install` 模块私有的子模块里；作用域、落点根、可执行文件路径、命令执行器、时钟等环境输入全部经 `InstallRequest` 由调用方注入。方法文本与专家档案的正本是仓库根 `assets/` 下的物理文件，经 `include_str!` 编译内嵌。

写径按所需根分两族，依赖方向只有 `capabilities → install`：

- `install::{install_hook_entry, uninstall_hook_entry, install_mcp, uninstall_mcp, remove_external_skill, remove_external_expert}`：只依赖 Agent 与落点根，首参 `Agent`，子进程处显式收 `&dyn CommandRunner`。
- `capabilities::{apply_custom_change, apply_builtin_update, install_custom_skill, install_custom_expert, uninstall_custom_skill, uninstall_custom_expert}`：要读写 `$FORGE_HOME` 下的安装记录，首参 `forge_home`；两条 `apply_*` 是带落盘前快照与撤销守卫的单项入口，前向写入复用 `install_custom_*` / `install_*`，不另起写径。
- `capabilities::run_with_enabled_custom`：在 `install::run` 之上追加已启用的自定义条目，是唯一需要 `forge_home` 的整体入口。
- 环境输入 `AssetEnv`（作用域、落点根、时钟）与 `McpEnv`（forge 根、可执行文件）由调用方注入。

### forge-spec

规格域：四台状态机（规格、目标、里程碑、路线图）与隐含流转、迁移语句、仓储、服务、文档落盘、恢复现场。

### forge-task

任务域：迁移、建卡、依赖、状态机三面、领取决词、结算门、判据复核、修复链、审计、读面、检查点。见 `specs/task-kernel/spec.md`。

### forge-dispatch

调度域：步进领取、工人槽、调度表与尝试记录、编排链、处置簿、进度与通知、简报合成、结算后处理与规格联动。见 `specs/task-dispatch/spec.md`。

**会话身份规则**（`crates/forge-dispatch/src/session_identity.rs`，全仓唯一的会话前缀表）：

- `Agent` 枚举与会话前缀表：`claude-code:`、`agy:`、`codex:` 各映射一个 agent 应用；调度域不依赖 forge-agents，自持这份同名轻量枚举，`cli_name` 给出对应的宿主 CLI 名。
- `executor_of`：从规范会话号严格反查执行器，未匹配已知前缀返回 `None`。
- `executor_label`：永不失败的宽松标签，匹配返回执行器名，未匹配返回冒号前段。
- `qualify`：拼规范会话号，如 `qualify(Agent::Agy, "conv-1")` → `"agy:conv-1"`。

### forge-mcp

MCP 服务：工具路由、项目寻址（显式路径优先，缺省取会话或进程的工作目录）、回执渲染、错误映射。受控的协议库只有这一层能直接依赖。不依赖 forge-agents：专家探测经 `ExpertProbe` trait 由装配层注入（`crates/forge-mcp/src/server.rs` 的 `ServerDeps::expert_probe`；生产实现在 forge-cli 的 `crates/forge-cli/src/expert_probe.rs`）；连接级身份调用 forge-dispatch 的 `session_identity`（`executor_of` / `executor_label`）。

### forge-cli

二进制入口（对外可执行文件名 `forge`）：`mcp`、`install`、`uninstall`、`hook`、`version`、`claude`、`agy`、`codex`、`worktree`、`completions` 子命令的装配。`install` / `uninstall` 子命令只做 clap 参数、`Scope` 转换与输出装配，编排归 forge-agents 的安装解释器；`hook` 子命令内嵌 `assets/prompts/worker-core.md` 作为 worker 核心段正本。

## 测试分层与模块的对应

替身在何处装配决定测试属于哪一层，也与模块边界对应：

- 纯逻辑（边表、合成、判别）写单元测试，在领域内核内。
- 事务、迁移、并发写在进程内组装真实模块与真实临时库的集成测试。
- 进程外的装配（子进程、stdio 传输、真实文件布局）写真机端到端取证，替身测试全绿不算交付。
