# Codex 接入：安装、资产适配与 codex 启动器

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。本 spec 承接「多宿主接入」在 OpenAI Codex（CLI / App）上的安装、资产渲染适配与交互启动器部分，参照 [agy-install/spec.md](../agy-install/spec.md)。
> 前置：[spec-interview-mcp/spec.md](../spec-interview-mcp/spec.md) 与 [agy-install/spec.md](../agy-install/spec.md) 交付的 `install` 落点表与占位符渲染器。
> 调度相关（`hooks.json` 写入、hook 入口归一/渲染）归 [codex-dispatch/spec.md](../codex-dispatch/spec.md)；无头执行器归路线图节点 13，本 spec 均不涉及。
> Codex 官方与本机实测事实依据见 [../../docs/codex.md](../../docs/codex.md)（取数日期 2026-12-15，基于本机 `codex-cli 0.177.4`）。

## 1. 用户旅程与使用场景

```mermaid
flowchart LR
    dev(("开发者")) -->|"forge install --agent codex<br/>[--scope user|project]"| inst["install / uninstall"]
    dev -->|"forge codex [--dir] [-- ...]"| launcher["codex 启动器"]

    subgraph codex["Codex（CLI / App 共享 ~/.codex）"]
        main["主 agent"]
        experts["18 份自定义子代理<br/>agents/*.toml"]
        skills["6 项技能<br/>SKILL.md + agents/openai.yaml"]
    end

    inst -->|"config.toml [mcp_servers.forge]<br/>~/.codex/AGENTS.md 托管块（仅 user）<br/>skills · agents/*.toml"| codex
    inst -->|"项目级 skill 内容冲突时先备份<br/>.forge/backup/<agent>/<UTC>/skills/"| backup[("本地备份目录")]
    launcher -->|"PATH 定位 · 参数与退出码透传"| codex

    human(("人")) -->|"发起对话 / $grilling"| main
    main -->|"读信条与技能，经 spawn_agent 委派"| experts
    main & experts -->|"mcp__forge__<tool>（自动放行）"| mcp["forge mcp"]
    mcp --> store[("共享存储<br/>forge.db 与 .forge/specs/")]
```

**根本需求界定**：让 Codex（CLI / App）装上并可用 Forge 的全量工具（MCP）、信条、六项技能与全部十八份专家档案（17 位领域专家 + `forge-worker`），与 Forge Studio / dsh 读写同一份存储；补齐三宿主统一的项目级 skill 冲突先备份再覆盖机制；并给 `codex` 一个与 `forge agy` 对等的交互启动器。不含 hooks 安装与无头调度运行器。

**意图**：`enhancement`。在既有 `install` 落点表、占位符渲染器与启动器骨架上新增第三个宿主 `Agent::Codex`，并将项目级技能写入从直接覆盖增强为「目录树内容存在差异时先备份再覆盖」。

**不做的事**：

- 不写入 `~/.codex/hooks.json` 或 `.codex/hooks.json`，不做 Codex 调度 hook 入口归一与渲染。
- 不做无头执行器（`codex exec` / `codex app-server`）、事件流解析与调度运行器。
- 不打包 Codex 插件（`plugins`），不上架市场。
- 不修改项目的 `AGENTS.md`。
- 不修改 MCP 服务的工具面：全部工具的名字、参数与回执不变。
- 不改动 dsh-forge 仓库的任何代码。

## 2. 方案

### 2.1 宿主落点

`forge install --agent codex [--scope user|project]`，卸载为独立子命令 `forge uninstall --agent codex [--scope user|project]`。Codex CLI 与 App 共享 `~/.codex/`，装一次两边生效。

| 资产 | 用户级（`--scope user`） | 项目级（`--scope project`） |
|---|---|---|
| MCP 服务 | `~/.codex/config.toml` 的 `[mcp_servers.forge]` | `<项目>/.codex/config.toml` 的 `[mcp_servers.forge]` |
| 信条托管块 | `~/.codex/AGENTS.md` | 不写 |
| 技能（6 项） | `~/.codex/skills/<name>/SKILL.md` | `<项目>/.agents/skills/<name>/SKILL.md` |
| 禁止隐式触发 | 技能 frontmatter 含 `disable-model-invocation: true` 时额外生成 `agents/openai.yaml` | 同左 |
| 专家（18 份） | `~/.codex/agents/<name>.toml` | `<项目>/.codex/agents/<name>.toml` |

- **不碰用户其他内容**：`config.toml` 用 `toml_edit` 无损保格式编辑，只增删 `[mcp_servers.forge]` 表；`AGENTS.md` 只动托管块标记之间；专家文件沿用归属标记规则。
- **卸载按标记与键撤回**：移除 `[mcp_servers.forge]`（`config.toml` 不存在时返回 Absent 且不建文件）、移除 `AGENTS.md` 托管块、仅移除本应用写入的 `SKILL.md` 与 `agents/openai.yaml` 并逐级清理变空的 `agents/` → `<name>/` → `skills/` 目录（不误删用户自放文件）、仅移除带本应用归属标记的专家 `.toml` 文件。
- **用户级技能隔离**：用户级写 `~/.codex/skills/` 而不写 `~/.agents/skills/`，避免污染其他读取 `~/.agents/skills/` 的宿主；项目级遵循 Codex 官方发现路径 `<项目>/.agents/skills/`。
- **与后续调度的衔接**：本 spec 先交付 `Agent::Codex` 落点表；`codex-dispatch` 在同一张落点表上追加 `hooks_file` 条目，不另开子命令或枚举值。

### 2.2 MCP 条目（`config.toml`）

```toml
[mcp_servers.forge]
command = "<forge 绝对路径>"
args = ["mcp"]
default_tools_approval_mode = "approve"
```

- **直接无损读写 `config.toml`**（借助 `toml_edit`），不调 `codex mcp add`；同时支持用户级与项目级，且不依赖 `codex` 二进制在线。
- **自动放行**：写入 `default_tools_approval_mode = "approve"`，对等 Antigravity 的 `mcp(forge/*)` 放行策略，避免每次调用 Forge 工具弹窗确认。
- **重复安装**：已有 `[mcp_servers.forge]` 表时覆盖该表，其余表与注释保持不变。
- **空文件与非法输入**：空文件或纯空白文件视同空文档；非空的非法 TOML 或语法合法但 `mcp_servers` 非 Table（如字符串/数组）时均 fail-closed 报错且零写入。
- **卸载空表语义**：移除 `[mcp_servers.forge]` 后若 `[mcp_servers]` 为空表则连带清理空表头，其余表与注释原样保留。
- **安装提示**：
  - 提示用户级与项目级同时定义 `forge` 时的同名服务冲突风险；
  - 项目级安装额外提示 `.codex/config.toml` 仅在 Codex 受信任项目中生效；
  - 项目级安装额外提示 `.agents/skills/` 与 Antigravity 项目级技能路径重合的冲突风险。

### 2.3 占位符适配表与技能附加文件

复用既有宿主无关正本（1 份信条 + 6 份技能），新增 `Host::Codex` 渲染规则：

| 正本写法 | 含义 | Claude Code | Antigravity | Codex |
|---|---|---|---|---|
| `{{tool:<name>}}` | Forge MCP 工具 | `mcp__forge__<name>` | `mcp_forge_<name>` | `mcp__forge__<name>` |
| `{{ask}}` | 向人提问 | `AskUserQuestion` | `ask_question` | `request_user_input` |
| `{{subagent}}` | 派子代理 | `Task` | `invoke_subagent` | `spawn_agent` |

- **技能禁止自动触发**：Codex 原生通过 `<skill-dir>/agents/openai.yaml` 机械禁用隐式触发。凡正本 `SKILL.md` frontmatter 含 `disable-model-invocation: true` 的技能（当前为 `grilling`），Codex 安装除写入渲染后的 `SKILL.md` 外，额外生成：
  ```yaml
  policy:
    allow_implicit_invocation: false
  ```
  不含该字段的技能不生成 `agents/openai.yaml`。

### 2.4 专家 TOML 渲染与 `sandbox_mode`

Codex 自定义子代理以独立 `.toml` 文件定义，不支持细粒度 `tools` 白名单，改以 `sandbox_mode` 表达只读护栏。渲染时通过 `toml_edit` 合法序列化（禁止手拼裸 `"""` 字符串模板，确保反斜杠、三引号与换行转义绝对安全）：

- **字段**：`name`、`description`、可选 `sandbox_mode = "read-only"`、`developer_instructions`。
- **剥离正本尾部 HTML 标记**：正本正文末尾自带的 `<!-- forge-studio:expert -->` 在 Codex 渲染写入 `developer_instructions` 前剥离，文件尾以独立 TOML 注释行 `# forge-studio:expert` 作为 Codex 归属标记；`expert.rs` 按宿主分别校验各自归属标记（Claude/Agy 校验 `<!-- forge-studio:expert -->`，Codex 校验 `# forge-studio:expert`）。
- **只读判定**：正本 `tools` 不含 `write`、`edit`、`pwsh`（含省略 `tools` 的方案层专家）时输出 `sandbox_mode = "read-only"`，当前覆盖 `task-reviewer`、`triage-analyst`、`test-master` 三位；其余 15 份省略 `sandbox_mode`，继承父会话沙箱策略。
- **冲突与卸载口径（与 Claude/Agy 一致）**：目标目录已有同名 `.toml` 且不含 `# forge-studio:expert` 时，安装跳过该文件、向标准错误报出冲突路径并继续安装其余专家；卸载亦不删除该文件。
- **内置名冲突**：Codex 内置子代理为 `default`、`worker`、`explorer`，全部 18 份专家均无重名。

### 2.5 项目级 Skill 冲突备份（三宿主统一）

- **适用范围**：`--scope project` 下 `claude`、`agy`、`codex` 三个宿主统一启用。
- **整树差异检测**：准备写入 `<skill_dir>/<name>/` 时，将目标目录的**递归文件集合**（含 `agents/openai.yaml` 等子目录文件）与本次待写入文件集合逐文件比对：
  - 内容与文件集合完全一致（同宿主幂等重装）时不建备份；
  - 任一文件内容不同、或存在多余/缺失文件（如 `codex` ↔ `agy` 跨宿主共用 `.agents/skills/`）时触发备份。
- **备份路径与碰撞保护**：`<项目>/.forge/backup/<agent>/<utc-timestamp>/skills/<skill-name>/`，其中：
  - `<agent>` 为当前执行安装的宿主名（`agy`、`codex` 或 `claude`）；
  - `<utc-timestamp>` 为人类可读 UTC 格式 `YYYY-MM-DDTHH-MM-SSZ`（不含 `:`，兼容 Windows / macOS / Linux 三平台），同一次安装批次共用同一时间戳目录；同秒碰撞时追加序号后缀（`-1`、`-2`…）。
- **备份失败保护（fail-closed）与旧残留清理**：递归拷贝旧目录到备份目录全部成功后，再清理旧技能目录（消除跨宿主残留如 `agents/openai.yaml`）并原子写入本次文件集合；若备份中途失败则报错中止覆盖，旧技能目录原样保留。
- **输出与 git 忽略**：触发备份时在安装输出中打印备份目录路径；`.gitignore` 新增 `/.forge/backup/` 确保本地备份不污染 git 工作区。

### 2.6 `forge codex` 启动器与 `hook` 枚举闭环

```text
forge codex [--dir <path>] [--] [codex 参数...]
```

- **与 `forge agy` 完全同构**：`--dir` 先校验路径存在且为目录，尾随及 `--` 之后的参数原样透传，退出码 `0..=255` 原样返回。
- **不注入权限跳过标志**：不注入 `--dangerously-bypass-approvals-and-sandbox`，沿用 `codex` 默认安全策略。
- **定位策略**：只按 `PATH` 与 `PATHEXT` 定位 `codex`；找不到时报错并提示安装 Codex CLI，不启动任何进程；找到但启动失败时以非零退出码退出并写明原因。
- **`hook` 枚举闭环**：`crates/forge-cli/src/hook/` 复用 `install::args::Agent`，同步补齐 `Agent::Codex` 会话前缀 `"codex:"`；在 `codex-dispatch` 接入前，在 `hook::run()` 最前端对 `Agent::Codex` 提前短路（不开库、不读 stdin），按既有 hook 失败约定（退出码 0 + 标准错误写明不支持诊断 + 标准输出为空）显式拒绝。

## 3. 改动范围（事实）

### 3.1 触点清单

| 路径 | 内容 |
|---|---|
| `Cargo.toml`、`crates/forge-cli/Cargo.toml`（改） | `[workspace.dependencies]` 引入 `toml_edit`，`forge-cli` 引入 `toml_edit` 与 workspace 既有的 `chrono` |
| `.gitignore`（改） | 增 `/.forge/backup/` |
| `crates/forge-cli/src/install/args.rs`（改） | `Agent` 新增 `Codex`，更新 clap help 文案 |
| `crates/forge-cli/src/install/host.rs`（改） | `McpChannel` 新增 `TomlFile`，落点表增 `(Agent::Codex, User\|Project)`，`duplicate_policy` 为 `Overwrite` |
| `crates/forge-cli/src/install/mcptoml.rs`（新） | 基于 `toml_edit` 的 `[mcp_servers.forge]` 读写、覆盖、空表清理与卸载 |
| `crates/forge-cli/src/install/render.rs`（改） | `Host::Codex` 占位符渲染、经 `toml_edit` 合法序列化的专家 TOML 渲染（剥离尾部 HTML 标记）与 `agents/openai.yaml` 判定/生成 |
| `crates/forge-cli/src/install/skill.rs`（改） | 支持多文件写入与逐级空目录卸载清理，新增项目级整树差异检测、fail-closed 备份与旧残留清理 |
| `crates/forge-cli/src/install/expert.rs`（改） | 支持 Codex `<name>.toml` 落点与按宿主分派归属标记（`# forge-studio:expert`） |
| `crates/forge-cli/src/install/mod.rs`（改） | 编排 `TomlFile` 通道、项目级备份上下文（带可注入 UTC 时钟参数）与 Codex 安装提示 |
| `crates/forge-cli/src/codex.rs`（新）、`src/main.rs`（改） | `forge codex` 启动器与子命令注册 |
| `crates/forge-cli/src/hook/{agent.rs,mod.rs,normalize.rs,render.rs}`（改） | `Agent::Codex` 会话前缀 `"codex:"`、clap help 文案更新及 `run()` 入口前置显式拒绝 |
| `crates/forge-cli/tests/install_codex.rs`、`install_skill_backup.rs`、`cli_codex_passthrough.rs`、`cli_codex_flags_exit.rs`（新） | Codex 安装卸载、项目级备份与启动器测试 |
| `crates/forge-cli/tests/{method_text.rs,experts.rs,skills.rs}`（改） | 补齐 Codex 渲染与既有宿主零回归断言 |
| `.forge/docs/codex.md`（新） | Codex `0.177.4` 官方与实测事实依据（含与 `0.156.1` 的版本说明） |

lint 文件不动。

### 3.2 复用核销与官方机制核销

- **复用核销**：启动器复用 `claude::{validate_dir, exit_code_from_status}` 与 `resolve::locate`；原子写盘复用 `block::write_atomic`；UTC 时间戳复用 workspace 已有 `chrono`；保格式 TOML 编辑与专家 TOML 序列化引入成熟通用库 `toml_edit`。
- **官方与本机机制核销（2026-12-15，本机 `/opt/homebrew/bin/codex` → `codex-cli 0.177.4`）**：
  - MCP 配置位于 `~/.codex/config.toml`（用户级）与 `<项目>/.codex/config.toml`（受信任项目级）的 `[mcp_servers.<name>]`，支持 `default_tools_approval_mode = "approve"`；`non_prefixed_mcp_tool_names = false`，MCP 工具默认前缀 `mcp__<server>__<tool>`。
  - 全局指令位于 `~/.codex/AGENTS.md`。
  - 技能发现：用户级支持 `~/.codex/skills/<name>/SKILL.md`，项目级为 `<项目>/.agents/skills/<name>/SKILL.md`；显式调用限制通过 `<skill-dir>/agents/openai.yaml` 的 `policy.allow_implicit_invocation: false` 生效。
  - 自定义子代理：`multi_agent = true`（stable），定义在 `~/.codex/agents/<name>.toml` 与 `<项目>/.codex/agents/<name>.toml`，支持 `name`、`description`、`developer_instructions`、`sandbox_mode`，无细粒度 `tools` 白名单；内置子代理为 `default`、`worker`、`explorer`，与全部 18 份专家不重名。
  - 内置协调工具：`spawn_agent`（多代理派发）、`request_user_input`（结构化提问，非 Plan 模式下可能受宿主模式限制而退回文字追问）。

### 3.3 测试缝、替身声明与真机取证方式

- **测试缝与替身声明（正式路径零测试后门）**：
  - 安装编排沿用 HOME 根、项目根、`CommandRunner` 参数缝；校验「安装不调用 `codex` 命令」时测试侧必须注入**断言零调用**的 `CommandRunner` 替身（不用 `NoopRunner`）。
  - UTC 时间戳仅通过内部纯函数/参数传入时间点（正式 `install::run` 固定读取系统 UTC 时钟，禁止任何测试环境变量或开关）。
  - `forge codex` 启动器契约测试使用进程外假 `codex` / `codex.cmd` 脚本 + 隔离 `PATH`/`PATHEXT`（与 `cli_agy_*` 同构），在黑盒透传测试中同步断言假脚本实收参数不含 `--dangerously-bypass-approvals-and-sandbox`。
- **真机取证**：使用本机真实 `/opt/homebrew/bin/codex`（`0.177.4`）与真实 `~/.codex`：
  1. 执行 `forge install --agent codex --scope user`，运行 `codex mcp list` 确认列出 `forge`；
  2. 在 `.forge/tmp/` 临时目录经 `forge codex --dir <tmp>` 启动会话，验证进程工作目录为 `<tmp>`，并在对话中调用 `mcp__forge__forge_dirs`、`mcp__forge__create_spec`、`mcp__forge__transition_spec`，核对共享 `forge.db` / dsh 侧可见；
  3. 按名委派 `design-reviewer` 验证子代理唤起与评审产出；
  4. 执行 `forge uninstall --agent codex --scope user`，确认 `~/.codex` 零残留且原有 `config.toml`、`hooks.json` 与其他技能完好无损。

## 4. 裁决记录

| # | 事项 | 结论 |
|---|---|---|
| Q1 | 资产与功能范围 | 全量资产对齐（1 信条 + 6 技能 + 18 专家 + MCP），不含 hooks 安装与无头调度 |
| Q2 | 启动器 | 包含 `forge codex`，与 `forge agy` 同构 |
| Q3 | 作用域 | 同时支持 `user` 与 `project`，项目级不改项目 `AGENTS.md` |
| Q4 | 分发形态 | 散装直写配置与目录，不打 Codex 插件包 |
| Q5 | 真机验收面 | 本机 `codex-cli 0.177.4` 端到端走通，卸载后干净还原 |
| Q6 | MCP 登记与放行 | `toml_edit` 直写 `config.toml`，`default_tools_approval_mode = "approve"` |
| Q7 | Skills 落点 | 用户级 `~/.codex/skills/`，项目级 `.agents/skills/`（提示与 `agy` 冲突） |
| Q8 | 禁止自动触发 | 含 `disable-model-invocation: true` 的技能额外生成 `agents/openai.yaml` |
| Q9 | 专家 TOML 与权限 | `agents/<name>.toml`（经 `toml_edit` 转义，剥离正本 HTML 标记）+ `# forge-studio:expert`，3 位纯只读设 `sandbox_mode = "read-only"`，其余省略 |
| Q10 | 占位符适配 | `mcp__forge__<name>`、`spawn_agent`、`request_user_input` |
| Q11 | 重复安装与启动器权限 | 覆盖 `[mcp_servers.forge]`；`forge codex` 不注入权限跳过标志 |
| Q12 | 项目级 skill 备份触发 | 仅当旧目录已存在且递归目录树内容有差异时先备份再覆盖；备份失败则 fail-closed 零覆盖 |
| Q13 | 备份路径与适用范围 | `.forge/backup/<agent>/<UTC>/skills/<skill>/`，`<agent>` 取当前安装宿主，三宿主统一启用并进 `.gitignore` |
| Q14 | UTC 时间戳格式 | `YYYY-MM-DDTHH-MM-SSZ`（无冒号，跨平台合法；同秒碰撞追加序号后缀） |

## 5. 交付档位

`public-api`（`install`/`uninstall`/`forge codex`/`forge hook --agent codex` 命令行契约与 `codex` CLI 真机走通）、`function`（TOML 无损读写、占位符与专家 TOML 渲染、`agents/openai.yaml` 生成、项目级整树差异备份、启动器参数构造与 `hook` 前缀映射）、`docs`（`.forge/docs/codex.md`）、`chore`（`cargo gate`）。

## 6. 目标与验收判据

各判据所属档位见方括号。

### 目标 1：Codex 安装与卸载
- forge install --agent codex 接受 --scope user 与 --scope project 两个取值。〔public-api〕
- forge uninstall --agent codex 接受 --scope user 与 --scope project 两个取值。〔public-api〕
- 用户级安装把信条以托管块写入 HOME 根下 .codex/AGENTS.md。〔function〕
- 写入托管块时，标记之外已有的内容逐字节不变。〔function〕
- 重复安装时托管块被替换为当前内容。〔function〕
- 托管块标记不成对时安装报错且不动 AGENTS.md。〔function〕
- 项目级安装不修改项目的 AGENTS.md。〔function〕
- 用户级安装把全部六项技能写入 HOME 根下 .codex/skills/<name>/SKILL.md。〔function〕
- 项目级安装把全部六项技能写入项目的 .agents/skills/<name>/SKILL.md。〔function〕
- 正本 frontmatter 含 disable-model-invocation: true 的技能，Codex 安装额外生成 agents/openai.yaml 且含 allow_implicit_invocation: false。〔function〕
- 正本 frontmatter 不含 disable-model-invocation: true 的技能，Codex 安装不生成 agents/openai.yaml。〔function〕
- 用户级安装把全部十八份专家（EXPERTS 全集）写入 HOME 根下 .codex/agents/<name>.toml。〔function〕
- 项目级安装把全部十八份专家（EXPERTS 全集）写入项目的 .codex/agents/<name>.toml。〔function〕
- 目标目录已有同名专家文件且不含 # forge-studio:expert 标记时，安装跳过该文件、向标准错误报出并继续安装其余专家。〔function〕
- 安装不调用 codex 命令（由断言零调用的 CommandRunner 替身验证）。〔function〕
- 卸载移除 AGENTS.md 中的托管块，标记之外的内容逐字节不变。〔function〕
- 卸载移除本应用写入的 SKILL.md 与 agents/openai.yaml 并逐级清理变空的 agents/ 与技能目录，不误删用户自放文件。〔function〕
- 卸载移除含 # forge-studio:expert 标记的专家 .toml 文件。〔function〕
- 卸载不移除不含 # forge-studio:expert 标记的同名专家 .toml 文件。〔function〕

### 目标 2：MCP 配置（config.toml）与安装提示
- 用户级安装把 [mcp_servers.forge] 写入 HOME 根下 .codex/config.toml。〔function〕
- 项目级安装把 [mcp_servers.forge] 写入项目的 .codex/config.toml。〔function〕
- [mcp_servers.forge] 的 command 是当前 forge 可执行文件的绝对路径。〔function〕
- [mcp_servers.forge] 的 args 是 ["mcp"]。〔function〕
- [mcp_servers.forge] 的 default_tools_approval_mode 是 "approve"。〔function〕
- config.toml 已有其他配置表与注释时，增改 [mcp_servers.forge] 后其余内容与注释保持不变。〔function〕
- config.toml 是空文件或纯空白文件时按空文档处理。〔function〕
- config.toml 不是合法 TOML 或 mcp_servers 非 Table 时，安装报错且不写入任何文件。〔function〕
- config.toml 已有 [mcp_servers.forge] 时重复安装覆盖该表。〔function〕
- 卸载仅移除 config.toml 中的 [mcp_servers.forge] 表（空 mcp_servers 表头一并清理），其余表与注释保持不变。〔function〕
- config.toml 不存在时卸载返回 Absent 且不创建文件。〔function〕
- 安装输出提示用户级与项目级同名 forge 服务的冲突风险。〔function〕
- 项目级安装输出提示 .codex/config.toml 仅在受信任项目中生效。〔function〕
- 项目级安装输出提示 .agents/skills/ 与 Antigravity 项目级技能路径重合的冲突风险。〔function〕

### 目标 3：Codex 占位符适配与专家 TOML 渲染
- 按 Codex 渲染方法文本时，{{tool:<name>}} 输出为 mcp__forge__<name>。〔function〕
- 按 Codex 渲染方法文本时，{{subagent}} 输出为 spawn_agent。〔function〕
- 按 Codex 渲染方法文本时，{{ask}} 输出为 request_user_input。〔function〕
- 按 Codex 渲染后的信条与全部技能文本不含未替换占位符。〔function〕
- 按 Codex 渲染出的专家文件是合法 TOML，且正文含反斜杠或三引号时经合法转义无损还原。〔function〕
- 专家 TOML 的 name 与正本一致。〔function〕
- 专家 TOML 的 description 与正本一致。〔function〕
- 专家 TOML 的 developer_instructions 完整保留正本正文且已剥离正本尾部的 HTML 归属标记。〔function〕
- 专家 TOML 文件尾带归属标记注释 # forge-studio:expert。〔function〕
- 正本不含 write、edit、pwsh 的只读专家（task-reviewer、triage-analyst、test-master），其 TOML 含 sandbox_mode = "read-only"。〔function〕
- 正本含 write、edit 或 pwsh 的其余十五份专家，其 TOML 省略 sandbox_mode 字段。〔function〕
- 十八份专家的 name 与 Codex 内置子代理名 default、worker、explorer 均不重名。〔function〕
- 既有 Claude Code 与 Antigravity 的安装与渲染测试全部保持通过。〔function〕

### 目标 4：项目级 Skill 冲突备份
- --scope project 下旧技能目录已存在且递归目录树内容或文件集合与本次待写入有差异时，先将旧技能整树备份到项目的 .forge/backup/<agent>/<utc-timestamp>/skills/<skill-name>/ 再覆盖写入。〔function〕
- 跨宿主覆盖后目标技能目录不残留旧宿主多余附加文件（如从 codex 切到 agy 时不残留 agents/openai.yaml）。〔function〕
- 备份过程失败时安装报错中止覆盖，旧技能目录原样保留。〔function〕
- --scope project 下旧技能目录已存在且递归目录树内容与本次待写入完全一致时，不创建备份目录。〔function〕
- 备份路径中的 <agent> 为当前执行安装的宿主名（agy、codex 或 claude），三宿主项目级安装统一启用。〔function〕
- 同一次安装批次中触发多个技能备份时共用同一个 <utc-timestamp> 目录，同秒碰撞时追加序号后缀。〔function〕
- <utc-timestamp> 采用人类可读 UTC 格式 YYYY-MM-DDTHH-MM-SSZ 且不含冒号。〔function〕
- 触发备份时安装输出打印备份目录路径。〔function〕
- 仓库 .gitignore 忽略 /.forge/backup/。〔chore〕

### 目标 5：forge codex 启动器与 hook 枚举闭环
- forge codex --help 输出自身用法并以退出码 0 退出，不启动 codex。〔public-api〕
- 不带 -- 时，尾随参数按原顺序透传给 codex。〔public-api〕
- -- 之后的参数按原顺序透传给 codex。〔public-api〕
- 构造出的 codex 参数向量与假 codex 脚本实收参数均不含 --dangerously-bypass-approvals-and-sandbox。〔public-api〕
- 传入 --dir 且路径是已存在目录时，codex 以该目录为工作目录启动。〔public-api〕
- 未传 --dir 时，codex 在当前工作目录启动。〔public-api〕
- --dir 指向路径不存在时，forge codex 向标准错误写明原因并以非零退出码退出，不启动 codex。〔public-api〕
- --dir 指向路径不是目录时，forge codex 向标准错误写明原因并以非零退出码退出，不启动 codex。〔public-api〕
- codex 在 PATH 与 PATHEXT 上都找不到时，forge codex 以非零退出码退出并提示安装 Codex CLI，不启动任何进程。〔public-api〕
- codex 存在但启动失败时，forge codex 以非零退出码退出并写明原因。〔public-api〕
- codex 退出码在 0 到 255 之间时原样返回。〔public-api〕
- hook 模块的 Agent::Codex 会话前缀映射为 codex:。〔function〕
- 未接入 Codex hooks 前，forge hook <entry> --agent codex 以退出码 0 退出、标准错误输出不支持诊断且标准输出为空。〔public-api〕

### 目标 6：Codex 真机走通与工程质量门
- 在真实 ~/.codex 执行用户级安装后，codex mcp list 列出 forge 服务。〔public-api〕
- 经 forge codex --dir <tmp> 启动后，codex 进程的工作目录为指定目录。〔public-api〕
- 在 codex CLI 对话中调 mcp__forge__forge_dirs 成功返回。〔public-api〕
- 在 codex CLI 对话中调 mcp__forge__create_spec 成功创建草稿规格，dsh / Forge Studio 侧可查到该草稿。〔public-api〕
- 在 codex CLI 对话中调 mcp__forge__transition_spec 送审该规格，dsh / Forge Studio 侧读到待评审状态。〔public-api〕
- 在 codex CLI 对话中按名委派 design-reviewer，子代理被唤起并返回评审产出。〔public-api〕
- 卸载后真实 ~/.codex 下不再残留本应用写入的文件与托管块。〔public-api〕
- 卸载后真实 ~/.codex 原有的 config.toml、hooks.json 与其他技能完好无损。〔public-api〕
- 新增 .forge/docs/codex.md 记录 Codex 0.177.4 官方与实测事实依据。〔docs〕
- cargo gate 通过。〔chore〕
