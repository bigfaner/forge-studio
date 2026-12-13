# Antigravity 接入：安装、资产适配与 agy 启动器

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。本 spec 承接总纲目标 10 里「在 Antigravity 上走通」的安装与工具部分。
> 前置：[spec-interview-mcp/spec.md](../spec-interview-mcp/spec.md) 交付的 `install` 与资产。
> 调度相关（会话参数、hook 入口、纪律注入）归 [task-dispatch/spec.md](../task-dispatch/spec.md)，本 spec 不涉及。
> Antigravity 的事实依据见 [../../docs/agy.md](../../docs/agy.md)，取数日期 2026-12-13。

## 1. 使用场景

```mermaid
flowchart LR
    dev(("开发者")) -->|"forge-cli install --agent agy"| inst["install"]
    dev -->|"forge-cli agy"| launcher["agy 启动器"]
    subgraph ag["Antigravity App 与 agy CLI"]
        agent["主 agent"]
        experts["六位专家子代理"]
    end
    inst -->|"mcp_config.json · AGENTS.md 托管块<br/>skills · agents · settings.json 放行"| ag
    launcher --> ag
    human(("人")) -->|"说出想法、回答追问"| agent
    agent -->|"读技能与信条，按名委派"| experts
    agent & experts -->|"eager 注册的 mcp_forge_<tool>"| mcp["forge-cli mcp"]
    mcp --> store[("同一份存储<br/>forge.db 与 .forge/specs/")]
```

**根本需求界定**：让 Antigravity 的 App 与 CLI 装上并可用 Forge 的工具、信条、技能与专家，访谈产出的 spec 落在与 dsh 同一份存储；并给 `agy` 一个与 `forge-cli claude` 对等的交互启动器。不含 hook、调度、无头执行器。

**意图**：enhancement。在既有 `install` 上增一个宿主，把三份资产从「写死 Claude Code」改为宿主无关正本加适配表。

**不做的事**：

- 不写 hook 配置，不做会话参数并入与纪律注入。
- 不做无头执行器、ACP 客户端、事件流解析。
- 不打 Antigravity 插件包，不上架 Marketplace。
- 不做 MCP Apps 界面。
- 不做能力包的版本号、校验和与对账。
- 不安装访谈与方案评审之外的专家，不安装 grilling 之外的技能。
- 不改项目的 `AGENTS.md`。
- 不改 MCP 服务的工具面：全部工具的名字、参数与回执不变。
- 不改动 dsh-forge 仓库的任何代码。

## 2. 方案

### 2.1 宿主落点

`install --agent agy [--scope user|project] [--uninstall]`。App 与 CLI 读同一套目录，装一次两边生效。

| 资产 | 用户级 | 项目级 |
|---|---|---|
| MCP 条目 | `~/.gemini/config/mcp_config.json` 的 `forge` 键 | `<项目>/.agents/mcp_config.json` 的 `forge` 键 |
| 信条托管块 | `~/.gemini/config/AGENTS.md` | 不写 |
| grilling 技能 | `~/.gemini/config/skills/grilling/SKILL.md` | `<项目>/.agents/skills/grilling/SKILL.md` |
| 专家 | `~/.gemini/config/agents/<name>/agent.md` | `<项目>/.agents/agents/<name>/agent.md` |
| MCP 放行 | `~/.gemini/antigravity-cli/settings.json` 的 `permissions.allow` 增 `mcp(forge/*)` | 不写 |

- **不碰别人的内容**：`mcp_config.json` 只增改 `forge` 键；`AGENTS.md` 只动托管块标记之间；`settings.json` 只增一条放行规则，其余键不动；专家文件沿用归属标记规则。
- **卸载按标记与键撤回**，`settings.json` 只移除那一条规则。
- **落点不在 Antigravity 专属目录之外**：不写 `~/.gemini/AGENTS.md`，不写 `~/.gemini/skills/` 与 `~/.gemini/antigravity-cli/skills/`（App 不读）。
- **`settings.json` 卸载后保留空的 `permissions.allow` 数组**：宿主启动时会自行归一化重写该文件。判据里「其余内容不变」指 JSON 语义等价，不比键序与空白。

**与 task-dispatch 的衔接**：`install --agent agy` 只有一个语义：装 MCP 条目、信条、技能、专家与 MCP 放行。本 spec 先交付 `Agent::Antigravity` 与落点表；task-dispatch 后交付时在同一张落点表上加 `hooks.json` 条目，由同一条命令一并写入，不另开子命令或枚举值。

### 2.2 MCP 条目

```json
{
  "mcpServers": {
    "forge": {
      "command": "<forge-cli 绝对路径>",
      "args": ["mcp"],
      "tools": { "<tool>": { "eager": true }, "...": { "eager": true } }
    }
  }
}
```

- **直接写文件**，不调 `agy mcp add`；只装 App 的机器也能装。
- **全部工具 eager**：注册名 `mcp_forge_<tool>`，模型直接调用，不经 `call_mcp_tool`。工具清单取自 forge-mcp 的工具注册表，不硬编码数量与名单；后续新增工具自动带上。
- **重复安装**：Antigravity 侧已有 `forge` 键时覆盖该键（要补上 `tools.eager`）；Claude Code 侧保持既有的跳过并报告。
- **专家 `tools` 的写法**：YAML 块风格，每项一行，与官方示例一致。
- **放行**：未配置的 MCP 工具默认每次询问。CLI 侧由 `install` 写入放行规则；App 侧的权限配置落点官方文档未给出，安装输出提示人在界面上放行一次。
- **同名冲突**：全局与项目级同时定义 `forge` 时先运行的服务占住名字，`install` 两级都写会埋下这个冲突，安装输出提示。

### 2.3 适配表与资产正本

三份资产改为宿主无关正本，`install` 按宿主渲染：

| 正本里的写法 | 含义 | Claude Code | Antigravity |
|---|---|---|---|
| `{{tool:<name>}}` | Forge 的 MCP 工具 | `mcp__forge__<name>` | `mcp_forge_<name>` |
| `{{ask}}` | 向人提问 | `AskUserQuestion` | `ask_question` |
| `{{subagent}}` | 派子代理 | `Task` | `invoke_subagent` |
| 专家 frontmatter 的 `tools`（dsh 白名单名） | 工具白名单 | 现有的 Claude Code 名 | 下表的 Antigravity 名 |

- **信条与技能只改工具名与两个能力的写法**，正文其余不动。
- **Claude Code 侧装出的文件与现在逐字节相同**，唯一例外是 grilling 的 `description`：两个宿主共用这一句，改动对两边同时生效。既有测试里针对资产字面内容的断言改为针对 Claude Code 渲染产物，断言的期望值除 `description` 外不变。
- **技能只由用户显式触发**：grilling 禁止 agent 主动调用。`grilling.md` 正本的 frontmatter 写 `disable-model-invocation: true`；两个宿主的官方 Skills 文档支持同名同义的这个字段，装出的 `SKILL.md` 两侧都机械拦住自动触发。`description` 不写触发条件。
- **空配置文件**：`mcp_config.json` 是空文件或纯空白文件时视同空对象；非空的非法 JSON 仍报错且零写入。

### 2.4 专家文件

frontmatter 由渲染生成，正文照搬：

| 字段 | Antigravity 的值 |
|---|---|
| `name`、`description` | 不变 |
| `tools` | YAML 字符串数组，块风格，每项一行，按下表映射；`test-master` 省略字段 |
| `subagent` | `true` |
| `mainAgent` | `false` |
| `model` | `inherit` |
| `commandExecutionPolicy` | `sandbox` |

| dsh 白名单 | Antigravity |
|---|---|
| read、grep、glob | `read_file` |
| edit | `edit_file` |
| write | `write_file` |
| pwsh | `run_command`、`manage_task` |
| todo_write | 无对应，丢弃 |

- **工具名必须是 Antigravity 的原生名**：官方说明 `tools` 里出现未映射的名字会让子代理挂起。
- **不写 `inheritMcp`、`inheritCustomizations`**：默认即继承。

### 2.5 agy 启动器

```text
forge-cli agy [--dir <path>] [--] [agy 参数...]
```

- 与 `forge-cli claude` 同构：`--dir` 先校验是目录，`--` 之后的参数原样透传，退出码 `0..=255` 原样返回。
- **不注入权限标志**：沿用 `agy` 自身的默认执行模式。
- **只按 PATH 与 PATHEXT 定位 `agy`**；找不到时报错，并提示运行 `agy install` 把它加进 PATH。
- 不写数据库、不碰配置。

## 3. 改动范围（事实）

### 3.1 触点清单

| 路径 | 内容 |
|---|---|
| `crates/forge-cli/src/install/args.rs`（改） | `Agent` 增 `Antigravity` |
| `crates/forge-cli/src/install/mod.rs`（改） | 按宿主取落点与渲染，Antigravity 不经 `claude mcp add` |
| `crates/forge-cli/src/install/host.rs` | 两个宿主的落点表 |
| `crates/forge-cli/src/install/render.rs` | 适配表与占位符渲染、专家 frontmatter 生成 |
| `crates/forge-cli/src/install/{block,skill,expert}.rs`（改） | 目标路径由宿主落点给出，内容经渲染 |
| `crates/forge-cli/src/install/mcpjson.rs`（改） | 文件路径与文件名由落点给出；Antigravity 条目带 `tools.eager` 且重复安装覆盖，Claude Code 保持跳过；空文件与纯空白文件视同空对象 |
| `crates/forge-cli/src/install/permissions.rs` | `settings.json` 的放行规则增删 |
| `crates/forge-cli/src/install/registry.rs` | 只服务 Claude Code，不改 |
| `crates/forge-cli/src/agy.rs`、`src/main.rs`（改） | 启动器与子命令注册 |
| `crates/forge-cli/assets/{tenets,grilling}.md`（改） | 工具名与两个能力改占位符；grilling 的 description 按定稿改写并新增 `disable-model-invocation: true` |
| `crates/forge-mcp/src/tools/mod.rs`（改） | 增聚合常量 `TOOL_NAMES`，供 forge-cli 只读 |
| `crates/forge-cli/tests/fixture/agy-baseline/` | 改动前八份资产的逐字节基线，进 git |
| `crates/forge-cli/assets/experts/*.md`（改） | frontmatter 的 `tools` 改回 dsh 白名单名，Claude Code 专属字段移入渲染 |
| `crates/forge-cli/tests/method_text.rs`、`tests/experts.rs`、`tests/install_user.rs`（改） | 针对资产字面内容的断言改为针对 Claude Code 渲染产物 |
| `crates/forge-cli/tests/install_antigravity.rs` | 两个范围的安装与卸载 |
| `crates/forge-cli/tests/cli_agy_passthrough.rs`、`cli_agy_flags_exit.rs` | 启动器契约 |
| `.forge/specs/forge-studio/spec.md`（改） | 4.8 的本机现状更正 |

lint 文件不动。

### 3.2 官方机制核销

依据 Antigravity 官方文档，均于 2026-12-13 读取原文。

- **定制发现**：工作区 `.agents/` 与个人 `~/.gemini/config/` 同一布局；全局常驻规则文件有四个：`~/.gemini/AGENTS.md`、`~/.gemini/GEMINI.md`、`~/.gemini/config/AGENTS.md`、`~/.gemini/config/GEMINI.md`，都不需要 frontmatter；技能、子代理只扫一层深；每轮重读，改动下一条消息生效。
- **待核销**：eager 注册的 `mcp_forge_<tool>` 是否受子代理 `tools` 白名单约束，官方文档未说明。六位专家正文不直接调 Forge 工具，本期不受影响；真机委派判据承载这条边界。
- **CLI 专有目录**：`~/.gemini/antigravity-cli/skills/` 与 `~/.gemini/skills/` 只有 CLI 读，App 不读。
- **MCP 配置**：`mcp_config.json` 的 `mcpServers`；`tools.<name>.eager` 把工具注册为 `mcp_<server>_<tool>`；未配置的 MCP 工具默认 `Ask`；权限规则 `mcp(server/*)`；规则优先级 Deny > Ask > Allow。
- **子代理 frontmatter**：`tools` 为字符串数组；`subagent`、`mainAgent`、`model`、`commandExecutionPolicy` 四个字段的默认值分别是 `true`、`true`、`inherit`、`sandbox`；未映射的工具名会让子代理挂起（官方已知问题）。
- **Claude Code 工具映射**：官方迁移表把 Read、Glob、Grep 归 `read_file`，Edit 归 `edit_file`，Write 归 `write_file`，Bash 归 `run_command` 与 `manage_task`。
- **内置项**：斜杠命令 `/grill-me` 是内置命令，不是技能；内置子代理名有 `self`、`browser`、`research` 等，六位专家与之不重名。
- **CLI 设置文件**：`~/.gemini/antigravity-cli/settings.json` 只存与默认不同的值，未知键保留，文件有错时进错误屏而不改文件。
- **没有待办工具**：内置工具表里没有 TodoWrite 的对应项。
- **执行模式**：`agy` 自 v1.5.7 起在可用处默认 `auto`；`--dangerously-skip-permissions` 会覆盖它。

### 3.3 本机现状

- Antigravity App 已装。
- `agy` 1.5.30 装在 `%LOCALAPPDATA%\agy\bin\agy.exe`，不在 PATH 上；其 `settings.json` 已存在，只含 `trustedWorkspaces`。
- `~/.gemini/config/mcp_config.json` 存在且为空；`AGENTS.md`、`hooks.json`、`skills/`、`agents/` 均不存在。
- 网络不通：`agy` 的登录与模型调用无法完成，CLI 一侧本期取不到真机证据。

### 3.4 测试缝

沿用既有安装面的缝：HOME 根参数、项目根参数、命令执行器。新增的渲染与落点表是纯函数，不经缝。

### 3.5 真机取证方式

- **App**：本机 Antigravity App，真实的 `~/.gemini`。在 `.forge/tmp/` 下的一次性目录里开项目，对话中走 `mcp_forge_forge_dirs` → 访谈 → `mcp_forge_create_spec` → `mcp_forge_transition_spec` 送审；按名委派 `design-reviewer`。断言落在落盘文件、`forge.db` 与工具调用上，对话质量不设判据。安装前 `~/.gemini/config` 下无本应用文件，卸载后恢复原状。
- **agy CLI**：安装、启动器、专家委派三项申报欠账，网络恢复后按同一链路补证。启动器的参数解析、定位、退出码映射用进程外的假 `agy` 脚本验证，与 `claude` 启动器同一做法。

「含××」一类针对方法文本的判据，由人对照 `crates/forge-cli/assets/` 与安装产物逐条核对。

## 4. 裁决记录

| # | 事项 | 结论 |
|---|---|---|
| 1 | 范围 | 安装、资产适配、`agy` 启动器；不含 hook 与无头执行器 |
| 2 | 组织 | 独立 spec |
| 3 | 分发形态 | 散装直写，不打插件包 |
| 4 | 验收面 | App 真机走通；`agy` 真机走通申报欠账 |
| 5 | 资产形态 | 宿主无关正本加适配表；Claude Code 侧产物除 grilling 的 frontmatter 外逐字节不变 |
| 6 | 托管块落点 | `~/.gemini/config/AGENTS.md`，常驻 |
| 7 | MCP 登记 | 直接写 `mcp_config.json` |
| 8 | 工具加载 | 注册表里的全部工具 eager（当前 20 个） |
| 9 | MCP 放行 | CLI 写 `mcp(forge/*)`；App 提示人放行 |
| 10 | 技能名 | 保留 `grilling`；正本写 `disable-model-invocation: true`，两个宿主同时机械拦截 |
| 19 | 逐字节基线 | 改动前资产固化为测试夹具进 git |
| 20 | 映射的验证 | 测试调生产渲染函数，不另维护测试侧映射表 |
| 11 | 启动器权限 | 不注入权限标志 |
| 12 | `agy` 定位 | 只查 PATH 与 PATHEXT |
| 13 | 安装范围 | 用户级与项目级 |
| 14 | 欠账 | 安装与启动器的 `agy` 真机走通合并一张欠账卡 |
| 15 | todo_write | 无对应工具，丢弃 |
| 16 | 与调度的衔接 | 同一个 `install --agent agy`；本 spec 先交付落点表，task-dispatch 在其上加 hooks.json 条目 |
| 17 | 重复安装 | Antigravity 覆盖 `forge` 键，Claude Code 保持跳过 |
| 18 | 工具清单 | 取自 forge-mcp 的工具注册表，不硬编码 |
| 21 | 专家落点 | 真机核对 App 与 CLI 均为 `agents/<name>/agent.md`（目录形态），更正 2.1 的平铺写法 |

## 5. 交付档位

`public-api`（App 真机走通、安装与启动器的命令行契约）、`function`（适配表渲染、专家 frontmatter 生成、文件操作、启动器参数构造）、`chore`（构建）。

## 6. 目标与验收判据

各判据所属档位见方括号。

### 目标 1：安装与卸载

- forge-cli install --agent agy 接受 --scope user 与 --scope project 两个取值。〔public-api〕
- 用户级安装把 MCP 服务条目写进 HOME 根下 .gemini/config/mcp_config.json 的 forge 键。〔function〕
- 项目级安装把 MCP 服务条目写进项目的 .agents/mcp_config.json 的 forge 键。〔function〕
- 用户级安装把信条以托管块写进 HOME 根下 .gemini/config/AGENTS.md。〔function〕
- 写入托管块时，标记之外已有的内容逐字节不变。〔function〕
- 重复安装时托管块被替换为当前内容。〔function〕
- 托管块标记不成对时安装报错且不动文件。〔function〕
- 用户级安装把 grilling 技能写入 HOME 根下 .gemini/config/skills/grilling/SKILL.md。〔function〕
- 项目级安装把 grilling 技能写入项目的 .agents/skills/grilling/SKILL.md。〔function〕
- 用户级安装把六份专家文件写入 HOME 根下 .gemini/config/agents/。〔function〕
- 项目级安装把六份专家文件写入项目的 .agents/agents/。〔function〕
- mcp_config.json 已有其它服务条目时只增改 forge 键。〔function〕
- mcp_config.json 是空文件或纯空白文件时按空对象处理。〔function〕
- mcp_config.json 已有 forge 键时重复安装覆盖该键。〔function〕
- 项目级安装不修改项目的 AGENTS.md。〔function〕
- 安装不写 HOME 根下 .gemini/AGENTS.md。〔function〕
- 安装不写 HOME 根下 .gemini/skills/ 与 .gemini/antigravity-cli/skills/。〔function〕
- 安装不调用 agy 命令。〔function〕
- 卸载移除 mcp_config.json 里的 forge 键，其余条目不动。〔function〕
- 卸载移除 AGENTS.md 里的托管块，标记之外的内容不变。〔function〕
- 卸载移除技能目录。〔function〕
- 卸载移除带本应用标记的专家文件。〔function〕
- 卸载不移除不带本应用标记的同名专家文件。〔function〕
- 目标目录里已有同名专家文件且不含本应用标记时，安装不覆盖并报出该文件。〔function〕

### 目标 2：MCP 条目与放行

- forge 条目的 command 是 forge-cli 的绝对路径。〔function〕
- forge 条目的 args 是 mcp。〔function〕
- forge 条目的 tools 为 forge-mcp 工具注册表里的每个工具各写一条 eager 为 true。〔function〕
- 用户级安装把 mcp(forge/*) 加进 HOME 根下 .gemini/antigravity-cli/settings.json 的 permissions.allow。〔function〕
- settings.json 里该规则之外的内容在 JSON 语义上不变。〔function〕
- settings.json 已有该规则时重复安装不产生重复条目。〔function〕
- settings.json 不是合法 JSON 时安装报错且不动文件。〔function〕
- 项目级安装不写 settings.json。〔function〕
- 卸载从 settings.json 移除 mcp(forge/*) 这一条规则。〔function〕
- 卸载后 settings.json 保留空的 permissions.allow 数组。〔function〕
- 安装输出提示人在 App 里放行 forge 的 MCP 工具。〔function〕
- 安装输出提示全局与项目级同名服务的冲突。〔function〕

### 目标 3：适配表与资产正本

- tenets.md 与 grilling.md 里不出现 Claude Code 专有的工具名。〔function〕
- tenets.md 与 grilling.md 里不出现 agy 专有的工具名。〔function〕
- tenets.md 与 grilling.md 里不出现 AskUserQuestion、Task、ask_question、invoke_subagent 的字面名。〔function〕
- 按 Claude Code 渲染出的 tenets.md 与改动前的文件逐字节相同。〔function〕
- 按 Claude Code 渲染出的 grilling.md，除 frontmatter 外与改动前的文件逐字节相同。〔function〕
- 按 agy 渲染时，占位的 Forge 工具名输出为 mcp_forge_<tool>。〔function〕
- 按 agy 渲染时，提问能力输出为 ask_question。〔function〕
- 按 agy 渲染时，派子代理能力输出为 invoke_subagent。〔function〕
- 渲染后的文本不含未替换的占位符。〔function〕
- grilling 的 description 写明产出落 Forge 的 spec 库。〔function〕
- grilling 的 description 不含触发条件的描述。〔function〕
- 按 Claude Code 与 agy 渲染出的 SKILL.md，frontmatter 都含 disable-model-invocation: true。〔function〕
- Claude Code 的安装与资产测试在改动后全部通过，针对资产字面内容的断言改为针对渲染产物。〔function〕

### 目标 4：专家文件

- 专家正本的 frontmatter 里 tools 用 dsh 白名单的工具名。〔function〕
- 按 Claude Code 渲染出的六份专家文件与改动前的文件逐字节相同。〔function〕
- 按 agy 渲染时，tools 是 YAML 字符串数组。〔function〕
- 按 agy 渲染时，tools 的每一项各占一行。〔function〕
- 按 agy 渲染时，read、grep、glob 映射为 read_file。〔function〕
- 按 agy 渲染时，edit 映射为 edit_file。〔function〕
- 按 agy 渲染时，write 映射为 write_file。〔function〕
- 按 agy 渲染时，pwsh 映射为 run_command 与 manage_task。〔function〕
- 按 agy 渲染时，todo_write 不出现在 tools 里。〔function〕
- 按 agy 渲染时，test-master 省略 tools 字段。〔function〕
- 按 agy 渲染时，subagent 为 true。〔function〕
- 按 agy 渲染时，mainAgent 为 false。〔function〕
- 按 agy 渲染时，model 为 inherit。〔function〕
- 按 agy 渲染时，commandExecutionPolicy 为 sandbox。〔function〕
- 按 agy 渲染后，专家正文的职责、边界、信条三节不变。〔function〕
- 按 agy 渲染后，文件尾保留本应用的归属标记。〔function〕
- 六位专家的 name 与 self、browser、research 三个内置子代理名不重名。〔function〕

### 目标 5：agy 启动器

- forge-cli agy --help 输出自身用法并以退出码 0 退出，不启动 agy。〔public-api〕
- 不带 -- 时，尾随参数按原顺序透传给 agy。〔public-api〕
- -- 之后的参数按原顺序透传给 agy。〔public-api〕
- 构造出的 agy 参数向量不含 --dangerously-skip-permissions。〔function〕
- 传入 --dir 且路径是已存在的目录时，agy 以该目录为工作目录启动。〔public-api〕
- 未传 --dir 时，agy 在当前工作目录启动。〔public-api〕
- --dir 指向的路径不存在时，forge-cli agy 向标准错误写明原因并以非零退出码退出，不启动 agy。〔public-api〕
- --dir 指向的路径不是目录时，forge-cli agy 向标准错误写明原因并以非零退出码退出，不启动 agy。〔public-api〕
- agy 在 PATH 与 PATHEXT 上都找不到时，forge-cli agy 以非零退出码退出，不启动任何进程。〔public-api〕
- agy 缺失时的错误输出提示运行 agy install。〔public-api〕
- agy 退出码在 0 到 255 之间时原样返回。〔public-api〕
- agy 启动失败时 forge-cli agy 以非零退出码退出并写明原因。〔public-api〕

### 目标 6：Antigravity App 真机走通

- 在 Antigravity App 对话里调 mcp_forge_forge_dirs 成功返回。〔public-api〕
- Antigravity App 对话调 mcp_forge_create_spec 并成功返回。〔public-api〕
- dsh 侧 list_specs 能列出该规格。〔public-api〕
- dsh 侧读到该规格的阶段为草稿。〔public-api〕
- 该规格经 MCP 送审后，dsh 侧 query_spec 读到待评审。〔public-api〕
- 在 Antigravity App 对话里按名委派 design-reviewer，子代理被唤起并返回评审产出。〔public-api〕
- 委派过程中对话里未出现工具不可用类错误。〔public-api〕
- 在真实的 ~/.gemini/config 安装后，App 的定制列表能看到 grilling 技能与六位专家。〔public-api〕
- 卸载后 ~/.gemini/config 下不再有本应用写入的文件与托管块。〔public-api〕
- 在 agy CLI 上安装后 agy mcp list 列出 forge 服务。〔public-api〕
- 在 agy CLI 对话里调 mcp_forge_create_spec 并成功返回。〔public-api〕
- 经 forge-cli agy 启动后 agy 进程的工作目录是发起目录。〔public-api〕
- 在 agy CLI 对话里按名委派 design-reviewer，子代理被唤起并返回评审产出。〔public-api〕
- cargo gate 通过。〔chore〕
