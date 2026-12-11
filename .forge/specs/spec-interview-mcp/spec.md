# 规格 MCP 与访谈能力：让其它 agent 也能访谈并生成 spec

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。本 spec 是总纲的垂直切片，把「访谈成文」提前交付；终态仍以总纲为准。
> 参照实现：dsh-forge 的 `plugins` 分支 worktree，钉在提交 `91a4736d`；功能地图在 `.forge/spikes/dsh-forge-function-map/`（`spec.md`、`lib-base.md`、`lib-api.md`、`project.md`）。

## 1. 使用场景

用户在其它 agent 的对话里探索规格。Forge Studio 提供方法文本与数据工具，spec 落进与 dsh 同一份存储，dsh 打开就能接着拆解执行。

```mermaid
flowchart LR
    human["人<br/>在其它 agent 的对话里被访谈、做裁决"]
    agent["其它 agent<br/>首批：Claude Code"]
    dev["开发者的终端"]
    dsh["dsh"]
    subgraph fs["Forge Studio 切片"]
        install["install<br/>装技能 · 专家 · 托管块 · MCP 登记"]
        mcp["mcp<br/>20 个工具"]
        kernel["规格内核<br/>状态机 · 台账 · 文档落盘"]
    end
    dev -->|"forge-studio install"| install
    human -->|"说出想法、回答追问"| agent
    agent -->|"读取 SKILL.md、信条，按名委派专家"| install
    agent -->|"MCP 调用，按路径指明项目"| mcp
    mcp --> kernel
    kernel --> store[("同一份存储<br/>forge.db 与 .forge/specs/")]
    dsh -->|"自带 forge 插件"| store
```

## 2. 根本需求界定

**需求**：把最核心的能力「访谈并生成 spec」从总纲里抽出来先做，让其它 agent 在自己的对话里也能用，产物与 dsh 共享同一份存储。

**意图**：new-feature。总纲的节点 6（MCP 工具面）与节点 9（能力管理）各切出规格相关的部分，与节点 1、2 一起提前；三个节点的余下部分仍按总纲推进。

**不做的事**：

- 不做评审、`spec-reviewer`、`to-design`、`to-tasks`。
- 不分发访谈与方案评审之外的专家：执行阶段的 16 份随任务卡与执行器节点补，依赖本切片没有的工具的 7 份随对应工具补。
- 不做任务卡、bug、派发循环、看板。
- 不提供协作态：没有 `enter_spec`、`exit_spec`、会话锚与状态段注入。
- 不做能力包的版本号、校验和与对账。
- 不用 MCP 的 prompts、resources 与 Skills over MCP 承载方法文本。
- 不做用户级与项目级之外的安装范围，不接入 Claude Code 之外的 agent。
- 不改动 dsh-forge 仓库的任何代码。

## 3. 方案

### 3.1 组成

```text
crates/
  forge-db      开库、迁移指纹、事务、forge 根发现、项目键、状态机、档位词表
  forge-spec    规格域：仓储、服务、流转、路线图与里程碑、文档落盘
  forge-cli     二进制入口：mcp 与 install 两个子命令，内嵌方法文本与专家档案
```

### 3.2 两个子命令

```text
forge-studio mcp                                   stdio 方式提供 MCP 服务
forge-studio install --agent claude [--scope user|project]
forge-studio install --agent claude --uninstall
```

没有交互式命令行。总纲「不做命令行入口」一条相应改为「只提供 `mcp` 与 `install` 两个子命令」。

### 3.3 工具面

共 20 个，名字与参数同 dsh 的内置工具，新增一个：

| 类 | 工具 |
|---|---|
| 规格 | `create_spec`、`update_spec`、`replace_spec_goals`、`query_spec`、`list_specs`、`transition_spec` |
| 路线图 | `create_roadmap`、`update_roadmap`、`transition_roadmap`、`query_roadmap`、`list_roadmaps` |
| 里程碑 | `create_milestone`、`update_milestone`、`move_milestone`、`transition_milestone`、`query_milestone`、`list_milestones` |
| 目录 | `forge_dirs`、`forge_resolve_path` |
| 新增 | `restore_context` |

- **人专边不开放**：转入已废弃、转入已完成、从已废弃恢复，经 MCP 调用一律拒绝。从待评审退回草稿放行，须附理由。
- **恢复现场收窄**：任务与评审不在本切片，`restore_context` 只取文档正文、目标与判据、最近流转、所属路线图位置。
- **操作者**：经 MCP 写入的台账恒记 `plugin-tool`。
- **状态走回执**：写工具回执末尾带当前阶段与下一步指引，替代 dsh 的状态段注入。

### 3.4 项目寻址

```mermaid
flowchart LR
    a["agent 知道自己的工作目录"] -->|"技能第一步：显式传 project_path"| mcp["MCP 工具"]
    b["MCP 进程的工作目录"] --> mcp
    mcp --> r{"调用带 project_path 吗"}
    r -->|"带"| p1["用它"]
    r -->|"不带"| p2["用进程工作目录"]
```

- 不读任何 agent 专属的环境变量。
- 项目键算法同 dsh：真实路径规范化 → 落在 `.forge\worktrees\` 下才查 git 归拢到主检出 → `扁平化路径@sha256 前 8 位`。dsh 那条「先查项目注册表」的分支不在本切片，由验收判据「对存量行算出相同键」兜住。

### 3.5 forge 根发现

MCP 进程自己找 forge 根，不要求调用方传：

1. 环境变量 `FORGE_HOME`
2. 环境变量 `DSH_HOME` 下的 `forge`
3. `%APPDATA%\dsh-desktop\harness\forge`
4. `~/.dsh/forge`

前三者以库文件已在为命中条件，都不命中则落到第 4 级并新建库。本机核实：`%APPDATA%\dsh-desktop` 是指向 `Z:\dsh_desktop_data` 的目录联接，第 3 级与 dsh 用的是同一个库文件。

### 3.6 存储兼容

- 原样携带 spec 域 v1 到 v3 的迁移语句文本，按 JS `JSON.stringify` 的序列化规则对每版语句集算 SHA-256，与 dsh 落库的指纹一致。
- 版本门只判本域；本域指纹不一致即拒绝打开。
- 不给其它域加版本；共库只靠 WAL、5 秒忙等待与短事务共存，不做占用锁。

### 3.7 安装

| 范围 | 写什么 |
|---|---|
| 用户级 | `~/.claude/skills/grilling/SKILL.md`；`~/.claude/CLAUDE.md` 的一段托管块；`~/.claude/agents/` 下六份专家文件；经 `claude mcp add --scope user` 登记 MCP 服务 |
| 项目级 | `<项目>/.claude/skills/grilling/SKILL.md`；`<项目>/.claude/agents/` 下六份专家文件；`<项目>/.mcp.json` |

- **SKILL.md 是完整全文**：grilling 五步流程、六档位与判别图、无锚与草稿成文规则、流转授权规则。工具名按 Claude Code 改写，不引用 `enter_spec`、`exit_spec`、知识检索与设计技能。
- **托管块放常驻规则**：交流方式、代码与注释、文档风格、ADR 四部分。标记之间由应用生成，标记之外不碰。
- **用户级 MCP 登记走官方命令**，不直接改写 `~/.claude.json`；`claude` 不在 PATH 上时报错并打印可复制的登记命令。
- **卸载原样撤回**四样，托管块按标记删除。

### 3.8 专家分发

访谈与方案评审会用到的六位专家，随 `install` 写成 Claude Code 的子代理文件：

| 专家 | dsh 的工具白名单 | Claude Code 的工具字段 |
|---|---|---|
| `architect` | read、write、edit、grep、glob、pwsh、todo_write、job_* | Read、Write、Edit、Grep、Glob、Bash、TodoWrite |
| `design-reviewer` | read、grep、glob、write | Read、Grep、Glob、Write |
| `formal-verifier` | 同 `architect` | 同 `architect` |
| `ui-designer` | 同 `design-reviewer` | 同 `design-reviewer` |
| `test-master` | 空，继承全部 | 省略字段，语义相同 |
| `security-auditor` | read、grep、glob、pwsh | Read、Grep、Glob、Bash |

- **正文照搬**：职责、边界、信条三节与 dsh 档案逐字相同，只换工具名。
- **丢弃的**：`job_*`（Claude Code 的子代理不能再起后台任务）、`title`、`provider`；不写 `model`，继承对话的模型。
- **不覆盖别人的文件**：目标目录里已有同名文件且不含本应用标记时，报出该文件并跳过；带标记的才覆盖。
- **放哪**：用户级 `~/.claude/agents/<name>.md`，项目级 `<项目>/.claude/agents/<name>.md`，随 `--scope` 走。Claude Code 监视这两个目录，写入后几秒内生效。

### 3.9 交付档位

`public-api`（MCP 契约、安装命令契约、Claude Code 真机走通与专家委派）、`internal-api`（共库兼容与规格内核）、`function`（状态机、词表、forge 根发现、方法文本、专家档案映射）、`chore`（构建）。

## 4. 改动范围（事实）

### 4.1 触点清单

仓库里目前只有文档与一个界面 spike，没有 Rust 工作区。本切片新建：

| 路径 | 内容 |
|---|---|
| `Cargo.toml`、`Cargo.lock` | 工作区根 |
| `crates/forge-db/Cargo.toml`、`crates/forge-db/src/{lib,open,migrations,digest,forge_home,project_key,status_machine,tiers}.rs` | 基座 |
| `crates/forge-spec/Cargo.toml`、`crates/forge-spec/src/{lib,repos,specs,roadmap,milestone,doc_writer,errors}.rs` | 规格域 |
| `crates/forge-cli/Cargo.toml`、`crates/forge-cli/src/{main,mcp,tools/*,install/*}.rs`、`crates/forge-cli/assets/{grilling,tenets}.md`、`crates/forge-cli/assets/experts/*.md` | 二进制、工具、安装、方法文本、六份专家档案 |
| 各 crate 的 `tests/` | 契约测试与进程内测试 |

修改：`.forge/specs/forge-studio/spec.md`（命令行口径与路线图）、`AGENTS.md`（节点数）。

### 4.2 复用核销

- **参照源**：规格域规则取自 `plugins/spec/host/domain/specs/service.ts`、`status-machines.ts`、`objective-lifecycle.ts`、`completed-derivation.ts`；迁移语句取自 `plugins/spec/host/db/migrations/version-{1,2,3}.ts`；开库与指纹取自 `lib/db/src/open.ts`；项目键取自 `lib/path/src/{project-key,derive-dir}.ts`；目录键取自 `plugins/spec/host/forge-dir-entries.ts` 与 `plugins/project/host/dirs/`。
- **测试当规格**：dsh 的现有测试先把源码注释转写成契约测试，再写实现。
- **依赖**：SQLite 用 `rusqlite`（内置捆绑），MCP 用官方 Rust SDK `rmcp`。两者成熟通用，不做额外核实。
- **MCP 原语**：prompts、resources 与 Skills over MCP 不采用。Skills over MCP 处于公测，需 Claude Code 2.1.331 以上，且无头模式不支持；本机为 2.1.278。
- **专家档案**：六份取自 dsh 的 `plugins/spec/experts/`（architect、design-reviewer、formal-verifier、ui-designer、test-master）与 `plugins/forge/experts/security-auditor.md`。Claude Code 的子代理文件格式见其文档：只有 `name` 与 `description` 必填，`tools` 省略即继承全部。
- **安装命令**：`claude mcp add`、`claude mcp remove` 已在本机 `claude mcp --help` 核实。用户级指令文件是 `~/.claude/CLAUDE.md`，本机尚不存在。

### 4.3 真机取证方式

- **环境**：本机 Claude Code 2.1.278，交互式终端会话；真实的共库 `forge.db`。
- **测试项目**：`.forge/tmp/` 下的一个一次性目录，项目键独立，不混入 forge-studio 项目。
- **链路**：访谈 → `create_spec` → `transition_spec` 送审；随后在 dsh 侧用 `list_specs`、`query_spec` 读同一行。
- **专家委派**：在同一会话里按名委派 `design-reviewer` 评审一段方案，确认子代理能完成且只用到白名单内的工具。
- **收尾**：测试规格由人在 dsh 里废弃。

Claude Code 起 stdio 子进程时给的工作目录是什么，实现时记入证据，不作为验收面。

## 5. 裁决记录

| # | 事项 | 结论 |
|---|---|---|
| 1 | spec 落点 | 同一份库 |
| 2 | 路径 | Rust 路线图内提前顺序 |
| 3 | 范围 | 到送审与批准 |
| 4 | 协作态 | 不提供 |
| 5 | 组织 | 切片 Spec；路线图节点 2 后插入新节点 |
| 6 | 首批 agent | Claude Code |
| 7 | 工具集 | 规格、恢复现场、路线图与里程碑、目录查询 |
| 8 | 方法文本 | install 写完整 SKILL.md |
| 9 | Skills over MCP | 不纳入 |
| 10 | 命令行 | 只提供 mcp 与 install |
| 11 | 安装范围 | 用户级与项目级 |
| 12 | 交流信条 | 用户级指令文件的托管块 |
| 13 | 仓库 | 三个 crate |
| 14 | forge 根 | MCP 进程自主发现 |
| 15 | MCP 登记 | 用户级走 claude mcp add，项目级写 .mcp.json |
| 16 | 项目级内容 | 技能与 MCP 配置，不碰项目指令文件 |
| 17 | 卸载 | 提供 |
| 18 | 总纲 | 只改文档与路线图，AC 不动 |
| 19 | 项目寻址 | 显式 project_path，缺省取进程工作目录 |
| 20 | 专家范围 | 只装访谈与方案评审会用的六份，其余随对应节点补 |
| 21 | 专家验收 | Claude Code 真机按名委派一次 |
