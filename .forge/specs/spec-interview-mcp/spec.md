# 规格 MCP 与访谈能力：让其它 agent 也能访谈并生成 spec

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。本 spec 是总纲的垂直切片，把「访谈成文」提前交付；终态仍以总纲为准。
> 参照实现：dsh-forge 的 `plugins` 分支 worktree，钉在提交 `91a4736d`；功能地图在 `.forge/spikes/dsh-forge-function-map/`（`spec.md`、`lib-base.md`、`lib-api.md`、`project.md`）。

## 1. 使用场景

用户在其它 agent 的对话里探索规格。Forge Studio 提供方法文本、专家与数据工具，spec 落进与 dsh 同一份存储，dsh 打开就能接着拆解执行。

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

**意图**：new-feature。总纲的节点 1（基座）、2（规格内核）、6（MCP 工具面）、9（能力管理）各切出规格相关的部分提前交付；各节点的余下部分仍按总纲推进。

**不做的事**：

- 不做评审、`spec-reviewer`、`to-design`、`to-tasks`。
- 不做任务卡、bug、派发循环、看板。
- 不提供协作态：没有 `enter_spec`、`exit_spec`、会话锚与状态段注入。
- 不做占用锁；总纲目标 2 里「已有另一个 Forge Studio 实例打开该项目时给出提示且不写入」一条随占用机制整体归后续节点，本切片不承接。
- 不写 project 域的项目行，不读写 `project_projects`、`project_workspaces`。
- 不做能力包的版本号、校验和与对账。
- 不用 MCP 的 prompts、resources 与 Skills over MCP 承载方法文本。
- 不做成 Claude Code 或 Antigravity 的插件包。
- 不分发访谈与方案评审之外的专家：执行阶段的 16 份随任务卡与执行器节点补，依赖本切片没有的工具的 7 份随对应工具补。
- 不接入 Claude Code 之外的 agent，不做用户级与项目级之外的安装范围。
- 不改动 dsh-forge 仓库的任何代码。

## 3. 方案

### 3.1 组成

```text
crates/
  forge-db      数据库：开库、迁移、指纹、事务
  forge-infra   基础设施：forge 根发现、目录键注册表、项目键、通用状态机引擎、档位词表、测试缝
  forge-spec    规格域：四台状态机边表与隐含流转、迁移语句、仓储、服务、路线图与里程碑、文档落盘
  forge-mcp     MCP 服务：20 个工具、回执、错误映射
  forge-cli     二进制入口：mcp 与 install 两个子命令的装配，内嵌方法文本与专家档案
```

- **forge-db 只有数据库**，不含任何路径、键、状态机。后续的任务、bug 域同样只用它的开库与事务。
- **forge-infra 是跨域的机制**，后续的任务、bug 域也要用项目键、目录键与状态机引擎。内部按子模块分目录：`forge_home`、`forge_dirs`、`project_key`、`status_machine`、`tiers`、`ports`；用 Cargo feature 分成 `paths`（三个路径相关模块）与 `machine`（引擎与词表）两组，将来要拆子包沿这条边界切。
- **引擎与边表分开放**：forge-infra 只放不认业务的通用状态机引擎；规格、目标、里程碑、路线图四台机器的边表与隐含流转属于规格域，放 forge-spec。
- **MCP 是协议适配，不是命令行**：工具层独立成 forge-mcp，节点 6 在这里扩任务与 bug 的工具；forge-cli 只剩子命令装配与 install。
- **依赖方向单向**：forge-cli → forge-mcp → forge-spec → forge-infra → forge-db，forge-spec 另直接依赖 forge-db。forge-spec 同步、不依赖 MCP 库，界面节点可直接复用。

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

- **人专边不开放**：规格的转入已废弃、转入已完成、从已废弃恢复，里程碑与路线图的转入已完成，经 MCP 调用一律拒绝。这是参照边表里全部 `humanOnly` 边；里程碑与路线图没有废弃态，不存在另两类边。
- **须附理由的放行边**：规格从待评审退回草稿；规格、里程碑、路线图各自从待验收退回进行中。缺理由即拒。
- **流转不止边表**：另有三条隐含联动同 dsh——挂链的规格被废弃时同事务摘链；规格被批准时目标已全部完成则同事务连跳到待验收；首个里程碑创建即开工并带动路线图开工。回执里的当前阶段按连跳后的终态回报，不按入参。
- **恢复现场收窄**：任务与评审不在本切片，`restore_context` 只取文档正文、目标与判据、最近流转、所属路线图位置。
- **操作者**：经 MCP 写入的台账恒记 `plugin-tool`。参照的台账约束是 `actor IN ('plugin-tool', 'ui')`（`plugins/spec/host/db/migrations/version-2.ts:190`，v3 未重建该表），真实库存量值也只有这两种。
- **参数的一处例外**：`transition_spec` 不暴露 `user_granted`。它只用于 dsh 的协作确认，本切片没有协作态。
- **服务名**：MCP 服务在 Claude Code 里注册为 `forge`，工具在对话里的名字形如 `mcp__forge__create_spec`。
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
- **后续影响（见 [task-dispatch/spec.md](../task-dispatch/spec.md)）**：任务调度引入会话绑定后，缺省顺序补一级「已绑定的会话工作目录」，排在进程工作目录之前；`install` 另写 MCP 条目的 `env` 与 hook 配置。本切片不承接。
- **`project_path` 必须是可达的绝对路径**：相对路径或不可达路径返回明确错误。原因是项目键先取真实路径再派生，不可达路径会原样参与派生，算出与 dsh 不同的键，spec 静默落到别的项目下。
- **项目键算法同 dsh**：真实路径规范化 → 落在 `.forge\worktrees\` 下才查 git 归拢到主检出 → `扁平化路径@sha256 前 8 位`。大小写不同的路径变体算出同一个键。
- **不查项目注册表，也不写项目行**：参照的规格域本身就是这么做的（`plugins/spec/host/domain/specs/service.ts:345` 传入的注册表查询恒返回空），所以本切片与 dsh 规格域的落键行为一致。dsh 的项目注册表若主路径陈旧，分裂发生在 project 域与 spec 域之间，两边的规格键仍相同；该风险归「项目与 worktree」节点。

### 3.5 forge 根发现

MCP 进程自己找 forge 根，不要求调用方传：

1. 环境变量 `FORGE_HOME`
2. 环境变量 `DSH_HOME` 下的 `forge`
3. `%APPDATA%\dsh-desktop\harness\forge`
4. `~/.dsh/forge`

前三者以库文件已在为命中条件，都不命中则落到第 4 级并新建库。`forge_dirs` 的返回带解析到的 forge 根路径，写到哪个库一眼可见。本机核实：`%APPDATA%\dsh-desktop` 是指向 `Z:\dsh_desktop_data` 的目录联接，第 3 级与 dsh 用的是同一个库文件。

### 3.6 存储兼容

- **开哪个文件**：forge 根下的 `db/forge/forge.db`，所有域共用。参照 worktree 里 `plugins/spec` 单装时缺省开 `db/spec/spec.db`，那是单装形态，不是本切片的目标。
- **域锚**：`spec`。版本行与指纹行都落在 `schema_meta`、`migration_digests` 的 `(domain='spec', version)` 上。
- **迁移语句**：原样携带 spec 域 v1 到 v3 的语句文本。三版语句全是纯字符串，指纹即 `SHA-256(JSON.stringify(语句数组))`。真实库的三个指纹已取到，固化为测试期望值。
- **开库同构 dsh**：WAL；忙等待 5000 毫秒；外键约束设为开并回读断言；迁移在 `BEGIN IMMEDIATE` 事务内先重读版本再应用，事务内开启延迟外键校验（v3 是整表重建，重建期间要允许外键暂态悬空）；库文件已存在且有待应用迁移时先备份再迁移。
- **打开期的四种判定**：本域指纹不一致即拒绝打开；本域已应用版本缺指纹时按当前语句集回填；本域版本高于代码上限即拒绝打开；版本表里有空域名的旧形状行时照常打开并写一行警告到标准错误。最后一条的理由：版本门与指纹校验都只读本域的行，空域行对本域无害；而 dsh 只认领指纹能对上的旧线行，对不上的会永久留在原处，拿它当拒开条件会把用户堵死。本机真实库的版本行全部按域分行，没有旧形状行。
- **版本门只判本域**，不给其它域加版本。
- **不做占用锁**：共库靠 WAL、忙等待与短事务共存。

### 3.7 安装

| 范围 | 写什么 |
|---|---|
| 用户级 | `~/.claude/skills/grilling/SKILL.md`；`~/.claude/CLAUDE.md` 的一段托管块；`~/.claude/agents/` 下六份专家文件；经 `claude mcp add --scope user` 登记 MCP 服务 |
| 项目级 | `<项目>/.claude/skills/grilling/SKILL.md`；`<项目>/.claude/agents/` 下六份专家文件；`<项目>/.mcp.json` 里的本服务条目 |

- **SKILL.md 是完整全文**：grilling 五步流程、六档位与判别图、slug 取值规则、无锚与草稿成文规则、成文前经 `list_specs` 查重、流转授权规则。工具名按 Claude Code 改写，不引用 `enter_spec`、`exit_spec`、知识检索与设计技能；成文位置由 `forge_dirs` 现查。
- **托管块放常驻规则**，五部分：交流方式、代码与注释、文档风格、文档位置与产物管理（含 ADR 的落点）、目录信息以工具返回为准。逐字全文见附录。标记格式按总纲终态预留版本字段，本切片填 0，只不发对账逻辑；这样节点 9 不必迁移用户文件里的旧块。
- **不碰别人的内容**：托管块标记之外不动；`.mcp.json` 只增改本服务的键，已有同名条目时跳过并报告；专家文件见 3.8。
- **用户级 MCP 登记走官方命令**，不直接改写 `~/.claude.json`；`claude` 不在 PATH 上时报错并打印可复制的登记命令。
- **卸载原样撤回**四样，托管块按标记删除。
- **与总纲短桩形态的衔接**：节点 9 把技能改为短桩时，由 `install` 原位替换已装的全文技能，卸载路径保持兼容。
- **判据里的 `~`**：安装的用户级根是一个 HOME 根参数，运行时取用户目录，测试时取临时目录。判据里的 `~/.claude` 指这个根下的路径。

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

- **正文照搬**：职责、边界、信条三节与 dsh 档案逐字相同，只换工具名。比对的基准是随仓库固化的 dsh 档案快照，先按上表与替换规则变换，再逐字节比对。
- **丢弃的**：`job_*`（Claude Code 的子代理不能再起后台任务）、`title`、`provider`；不写 `model`，继承对话的模型。
- **不覆盖别人的文件**：目标目录里已有同名文件且不含本应用标记时，报出该文件并跳过；带标记的才覆盖。
- **放哪**：用户级 `~/.claude/agents/<name>.md`，项目级 `<项目>/.claude/agents/<name>.md`，随 `--scope` 走。Claude Code 监视这两个目录，写入后几秒内生效。

### 3.9 交付档位

`public-api`（MCP 服务真装配、MCP 登记与复原、本机真实库只读核对、Claude Code 真机走通与专家委派）、`internal-api`（共库兼容、规格内核、MCP 工具契约、项目键）、`function`（状态机引擎与边表、词表、forge 根发现、目录键、方法文本、专家档案、安装的文件操作）、`chore`（构建）。

## 4. 改动范围（事实）

### 4.1 触点清单

工作区骨架已建：根 `Cargo.toml`、五个 crate 的清单与空源文件、`lints/` 下的检查程序。本切片在此基础上实现：

| 路径 | 内容 |
|---|---|
| `Cargo.toml`、`Cargo.lock` | 工作区根：成员、共享依赖版本、工作区 lint 配置 |
| `lints/` | `forge-lints`：crate 结构契约的机械检查；源码规则由 `ast-grep` 承载；统一入口 `cargo gate` |
| `crates/forge-db/Cargo.toml`、`crates/forge-db/src/{lib,open,migrations,digest}.rs` | 数据库 |
| `crates/forge-infra/Cargo.toml`、`crates/forge-infra/src/{lib,ports}.rs`、`crates/forge-infra/src/{forge_home,forge_dirs,project_key,status_machine,tiers}/mod.rs` | 基础设施 |
| `crates/forge-spec/Cargo.toml`、`crates/forge-spec/src/{lib,machines,migrations,repos,specs,roadmap,milestone,doc_writer,errors}.rs` | 规格域 |
| `crates/forge-mcp/Cargo.toml`、`crates/forge-mcp/src/{lib,server,tools/*,render,errors}.rs` | MCP 服务 |
| `crates/forge-cli/Cargo.toml`、`crates/forge-cli/src/{main,install/*}.rs`、`crates/forge-cli/assets/{grilling,tenets}.md`、`crates/forge-cli/assets/experts/*.md` | 二进制、安装、方法文本、六份专家档案 |
| 各 crate 的 `tests/fixture/` | 测试样本按使用方放：共库样本与指纹期望在 forge-spec，路径样本与期望键在 forge-infra，dsh 档案快照在 forge-cli |
| 各 crate 的 `tests/` | 契约测试与进程内测试 |

目录键注册表放 forge-infra 的 `forge_dirs` 子模块：基座键（`forge.home`）、六个项目键（`project.runtime_dir`、`docs_dir`、`probes_dir`、`spikes_dir`、`tmp_dir`、`worktrees_dir`）、两个规格键（`spec.dir`、`spec.dossier_dir`），共九个。

已于成文时改完并提交、不需再派任务的：`.forge/specs/forge-studio/spec.md`（命令行口径与路线图）、`AGENTS.md`（节点数）。

### 4.2 复用核销

- **参照源**：规格域规则取自 `plugins/spec/host/domain/specs/service.ts`、`status-machines.ts`、`objective-lifecycle.ts`、`completed-derivation.ts`；迁移语句取自 `plugins/spec/host/db/migrations/version-{1,2,3}.ts`；开库与指纹取自 `lib/db/src/open.ts`；项目键取自 `lib/path/src/{project-key,derive-dir}.ts`；目录键取自 `plugins/spec/host/forge-dir-entries.ts` 与 `plugins/project/host/dirs/`。
- **测试当规格**：dsh 的现有测试先把源码注释转写成契约测试，再写实现。
- **依赖**（选型已定，细节见设计文档 `design/architecture.md` 的「技术选型」一节）：SQLite 用 `rusqlite` 0.44（只开 `bundled`），MCP 用官方 Rust SDK `rmcp` 3.13（stdio 传输）；tokio、serde、uuid、sha2、chrono、clap、thiserror、tempfile 各取当前稳定版；不引日志框架与第三方测试框架。两者中 `rmcp` 关系协议版本、`rusqlite` 关系库格式，都是成熟通用库，不做额外核实；升级各按一次迁移对待。
- **MCP 原语**：prompts、resources 与 Skills over MCP 不采用。Skills over MCP 处于公测，需 Claude Code 2.1.331 以上，且无头模式不支持；本机为 2.1.278。
- **专家档案**：六份取自 dsh 的 `plugins/spec/experts/`（architect、design-reviewer、formal-verifier、ui-designer、test-master）与 `plugins/forge/experts/security-auditor.md`。Claude Code 的子代理文件格式见其文档：只有 `name` 与 `description` 必填，`tools` 省略即继承全部。
- **安装命令**：`claude mcp add`、`claude mcp remove` 已在本机 `claude mcp --help` 核实。用户级指令文件是 `~/.claude/CLAUDE.md`，本机尚不存在。
- **插件机制**：Claude Code 与 Antigravity 各有一套互不通用的插件格式，且 Claude Code 不加载插件根目录的 `CLAUDE.md`，所以不走插件。

### 4.3 测试缝

以下外部依赖经构造参数注入，替身在测试进程内装配，测试不依赖开发机状态：

| 依赖 | 缝 | 替身 |
|---|---|---|
| forge 根候选、库文件存在性、进程工作目录 | 环境探针 | 临时目录与假探针 |
| worktree 归拢的 git 调用、安装时的 `claude mcp add` 与 `claude mcp remove` | 命令执行器 | 固定的 porcelain 输出、记录调用的假执行器 |
| 路径规范化 | 规范化函数 | 按样本给出真实路径 |
| 时间 | 时钟 | 固定时钟 |
| 安装的目标根目录 | HOME 根参数 | 临时目录 |

### 4.4 真机取证方式

- **环境**：本机 Claude Code 2.1.278，交互式终端会话；真实的共库 `forge.db`。
- **测试项目**：`.forge/tmp/` 下的一个一次性目录，项目键独立，不混入 forge-studio 项目。
- **链路**：访谈 → `create_spec` → `transition_spec` 送审；随后在 dsh 侧用 `list_specs`、`query_spec` 读同一行。断言只落在工具调用与落库事实上，访谈对话的质量不设判据；证据留会话记录导出、规格 slug 与项目键、时间。
- **专家委派**：在同一会话里按名委派 `design-reviewer`。工具白名单的执行由 Claude Code 平台保证，不做留痕取证，只确认子代理被唤起、返回产出、会话里没有工具不可用类错误。
- **安装闭环**：对真实的 `~/.claude` 安装、核对、卸载、复原。安装前该目录下没有本应用的文件，卸载后恢复原状。
- **收尾**：测试规格由人在 dsh 里废弃。

Claude Code 起 stdio 子进程时给的工作目录是什么，实现时记入证据，不作为验收面。

「含××」一类针对方法文本的判据，判定方式是人对照 `crates/forge-cli/assets/` 下的正本文件逐条核对。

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
| 13 | 仓库 | 五个 crate：forge-db 只有数据库，forge-infra 是跨域基础设施（内部子模块分目录），forge-mcp 是协议适配，另加 forge-spec 与 forge-cli |
| 14 | forge 根 | MCP 进程自主发现 |
| 15 | MCP 登记 | 用户级走 claude mcp add，项目级写 .mcp.json |
| 16 | 项目级内容 | 技能、专家与 MCP 配置，不碰项目指令文件 |
| 17 | 卸载 | 提供 |
| 18 | 总纲 | 只改文档与路线图，AC 不动 |
| 19 | 项目寻址 | 显式 project_path，缺省取进程工作目录 |
| 20 | 专家范围 | 只装访谈与方案评审会用的六份，其余随对应节点补 |
| 21 | 专家验收 | Claude Code 真机按名委派一次 |
| 22 | 插件 | 不做插件包，保持 install 写通用文件 |
| 23 | 项目行 | 不查注册表、不写项目行，与 dsh 规格域一致 |
| 24 | 占用 | 总纲的实例占用判据归后续节点，本切片不承接 |
| 25 | 旧形状版本行 | 空域名的旧形状行不触发拒开，写警告后照常打开 |
| 26 | user_granted | transition_spec 不暴露该参数，判据写明例外 |
| 27 | 服务名 | MCP 服务注册为 forge |

## 6. 目标与验收判据

各判据所属档位见方括号。

### 目标 1：基座：开库、迁移指纹、状态机引擎、目录键、项目键

能打开 dsh 创建的共库并读写 spec 域，指纹、目录键与项目键口径与 dsh 一致。

- 能打开按 dsh 迁移链建出的共库样本并读出 spec 域八张表。〔internal-api〕
- 打开前后库结构快照零差异。〔internal-api〕
- 打开前后其它域的版本行不变。〔internal-api〕
- 开库时把外键约束设为开并回读断言。〔internal-api〕
- 开库时把忙等待上限设为 5000 毫秒。〔function〕
- 对契约样本核对，spec 域 v1 到 v3 的迁移指纹与 dsh 侧一致。〔internal-api〕
- 空库可自行应用 spec 域 v1 到 v3 迁移。〔internal-api〕
- 空库应用迁移后落下与 dsh 同算法的指纹。〔internal-api〕
- 迁移在 BEGIN IMMEDIATE 事务内执行并先重读版本。〔internal-api〕
- 迁移事务内开启延迟外键校验。〔internal-api〕
- 库文件已存在且有待应用迁移时先备份再迁移。〔internal-api〕
- 本域指纹不一致时拒绝打开并提示版本差。〔internal-api〕
- 本域已应用版本缺指纹时按当前语句集回填。〔internal-api〕
- 本域版本高于代码上限时拒绝打开并提示版本超前。〔internal-api〕
- 版本表里有空域名的旧形状行时照常打开并写一行警告。〔internal-api〕
- 与第二个连接并发写同一库时，本域写操作要么成功要么返回忙错误。〔internal-api〕
- 本域写入提交后另一个连接无需重开即可读到。〔internal-api〕
- forge 根发现的前三级以库文件已在为命中条件。〔function〕
- 前三级都不命中时落到 ~/.dsh/forge 并新建库。〔function〕
- 对已登记主检出形态的路径样本，算出的项目键与固化期望值一致。〔internal-api〕
- 对未登记目录形态的路径样本，算出的项目键与固化期望值一致。〔internal-api〕
- 对 .forge/worktrees 下 worktree 形态的路径样本，算出的项目键与固化期望值一致。〔internal-api〕
- 路径仅大小写不同的变体算出同一个项目键。〔internal-api〕
- project_path 是相对路径时返回明确错误。〔internal-api〕
- project_path 指向不可达路径时返回明确错误。〔internal-api〕
- 通用状态机引擎对非法边报错。〔function〕
- 六档位词表与 dsh 一致。〔function〕
- 六档位各自的含义文本与 dsh 一致。〔function〕
- 旧档位值到六档位的换算与 dsh 一致。〔function〕
- 目录键注册表合并基座键、项目键与规格键。〔function〕
- 以只读方式打开本机真实共库，spec 域三个指纹与固化期望值一致。〔public-api〕
- 以只读方式打开本机真实共库，forge-studio 项目的存量项目键与算出的键一致。〔public-api〕

### 目标 2：规格内核

规格、目标与判据、路线图与里程碑的增改查与流转，四台状态机边表与隐含流转，文档落盘。

- 规格可创建。〔internal-api〕
- 创建时规格行、目标、判据、文档登记与 spec.md 文件在同一事务落盘。〔internal-api〕
- slug 重复时创建被拒且零落库。〔internal-api〕
- 文档路径已被占用时创建被拒且零落库。〔internal-api〕
- 挂链的里程碑不存在时创建被拒。〔internal-api〕
- 挂链的里程碑不属于同一项目时创建被拒。〔internal-api〕
- 规格可更新标题。〔internal-api〕
- 规格可更新档位。〔internal-api〕
- 规格可更新文档路径。〔internal-api〕
- 规格可更新挂链。〔internal-api〕
- 规格处于已完成时更新被拒。〔internal-api〕
- 规格处于已废弃时更新被拒。〔internal-api〕
- 目标与判据可整体替换。〔internal-api〕
- 整体替换后目标数为零时被拒。〔internal-api〕
- 规格可按 slug 查询。〔internal-api〕
- 查询结果带该规格的目标。〔internal-api〕
- 查询结果带每条目标的判据。〔internal-api〕
- 查询结果带文档登记。〔internal-api〕
- 查询结果带流转台账。〔internal-api〕
- 规格可按状态过滤列出。〔internal-api〕
- 列表未给过滤时不含已废弃的规格。〔internal-api〕
- 规格流转按边表校验。〔internal-api〕
- 规格流转的现值与台账在同一事务写入。〔internal-api〕
- 规格流转缺必填理由时被拒。〔internal-api〕
- 路线图可创建。〔internal-api〕
- 路线图可更新。〔internal-api〕
- 路线图可流转。〔internal-api〕
- 路线图可查询。〔internal-api〕
- 路线图可列出。〔internal-api〕
- 路线图流转缺必填理由时被拒。〔internal-api〕
- 里程碑可创建。〔internal-api〕
- 里程碑可更新。〔internal-api〕
- 里程碑可移动顺序。〔internal-api〕
- 里程碑可流转。〔internal-api〕
- 里程碑可查询。〔internal-api〕
- 里程碑可列出。〔internal-api〕
- 里程碑流转缺必填理由时被拒。〔internal-api〕
- 路线图下首个里程碑创建即开工。〔internal-api〕
- 首个里程碑创建时路线图转入进行中。〔internal-api〕
- 里程碑完成时同事务让后继里程碑开工。〔internal-api〕
- 全部里程碑完成时路线图转入待验收。〔internal-api〕
- 挂链的规格被废弃时同事务摘链。〔internal-api〕
- 规格被批准时目标已全部完成则同事务连跳到待验收。〔internal-api〕
- 规格状态机的边表与 dsh 逐边一致。〔function〕
- 目标状态机的边表与 dsh 逐边一致。〔function〕
- 里程碑状态机的边表与 dsh 逐边一致。〔function〕
- 路线图状态机的边表与 dsh 逐边一致。〔function〕

### 目标 3：MCP 服务与工具面

stdio 方式对外提供 20 个工具，不绑定任何 agent；人专边不开放。

- forge-studio mcp 可启动并以 stdio 对外提供 MCP 服务。〔public-api〕
- 工具清单恰为约定的 20 个。〔internal-api〕
- 规格六个工具的名字与 dsh 内置工具一致。〔internal-api〕
- 规格六个工具的参数与 dsh 内置工具一致，transition_spec 的 user_granted 除外。〔internal-api〕
- 路线图五个工具的名字与 dsh 内置工具一致。〔internal-api〕
- 路线图五个工具的参数与 dsh 内置工具一致。〔internal-api〕
- 里程碑六个工具的名字与 dsh 内置工具一致。〔internal-api〕
- 里程碑六个工具的参数与 dsh 内置工具一致。〔internal-api〕
- forge_dirs 的名字与 dsh 内置工具一致。〔internal-api〕
- forge_dirs 的参数与 dsh 内置工具一致。〔internal-api〕
- forge_resolve_path 的名字与 dsh 内置工具一致。〔internal-api〕
- forge_resolve_path 的参数与 dsh 内置工具一致。〔internal-api〕
- forge_dirs 列出本切片涉及的各目录键及其解析路径。〔internal-api〕
- forge_dirs 的返回带解析到的 forge 根路径。〔internal-api〕
- forge_resolve_path 可解析规格目录。〔internal-api〕
- forge_resolve_path 可解析卷宗目录。〔internal-api〕
- 提供 restore_context 工具。〔internal-api〕
- restore_context 的返回含规格文档正文。〔internal-api〕
- restore_context 的返回含目标与判据。〔internal-api〕
- restore_context 的返回含最近的流转记录。〔internal-api〕
- restore_context 的返回含所属路线图与里程碑位置。〔internal-api〕
- 每次工具调用可带 project_path 指明项目。〔internal-api〕
- 未带 project_path 时取 MCP 进程的工作目录。〔internal-api〕
- 规格转入已废弃经 MCP 调用被拒绝并返回明确错误。〔internal-api〕
- 规格转入已完成经 MCP 调用被拒绝并返回明确错误。〔internal-api〕
- 规格从已废弃恢复经 MCP 调用被拒绝并返回明确错误。〔internal-api〕
- 里程碑转入已完成经 MCP 调用被拒绝并返回明确错误。〔internal-api〕
- 路线图转入已完成经 MCP 调用被拒绝并返回明确错误。〔internal-api〕
- 规格从待评审退回草稿经 MCP 调用放行。〔internal-api〕
- 规格从待评审退回草稿缺理由时被拒。〔internal-api〕
- 规格从待验收退回进行中经 MCP 调用放行。〔internal-api〕
- 规格从待验收退回进行中缺理由时被拒。〔internal-api〕
- 里程碑从待验收退回进行中经 MCP 调用放行。〔internal-api〕
- 里程碑从待验收退回进行中缺理由时被拒。〔internal-api〕
- 路线图从待验收退回进行中经 MCP 调用放行。〔internal-api〕
- 路线图从待验收退回进行中缺理由时被拒。〔internal-api〕
- 工具集里没有 enter_spec 与 exit_spec。〔internal-api〕
- 工具集里没有派发循环类工具。〔internal-api〕
- 写工具的回执末尾带当前阶段，取连跳后的终态。〔internal-api〕
- 写工具的回执末尾带下一步指引。〔internal-api〕
- 工具失败时返回结构化错误码。〔internal-api〕
- 经 MCP 写入的流转台账，操作者记为 plugin-tool。〔internal-api〕

### 目标 4：安装与卸载

install 与 uninstall 两个方向的子命令，首批适配 Claude Code；文件操作与 claude 命令调用以临时目录和替身做进程内验证，真机只收口登记与复原。

- 用户级安装把 grilling 技能写入 HOME 根下 .claude/skills/grilling/SKILL.md。〔function〕
- 用户级安装把交流信条以托管块写入 HOME 根下 .claude/CLAUDE.md。〔function〕
- 写入托管块时，标记之外已有的内容逐字节不变。〔function〕
- 重复安装时托管块被替换为当前内容。〔function〕
- 重复安装时托管块标记之外的内容不变。〔function〕
- 托管块标记之间存在手工改动时，卸载仍按标记删除整块，标记之外不变。〔function〕
- 托管块标记不成对时安装报错且不动文件。〔function〕
- 项目级安装把 grilling 技能写入项目的 .claude/skills/grilling/SKILL.md。〔function〕
- 项目级安装把 MCP 服务条目写进项目的 .mcp.json。〔function〕
- .mcp.json 已有其它服务条目时只增改本服务的键。〔function〕
- .mcp.json 已有同名服务条目时跳过并报告。〔function〕
- 项目级安装不修改项目的指令文件。〔function〕
- 卸载移除 .claude/CLAUDE.md 里的托管块，标记之外的内容不变。〔function〕
- 卸载移除技能目录。〔function〕
- 项目级卸载移除项目里的技能目录。〔function〕
- 项目级卸载移除 .mcp.json 里的该服务条目，其余条目不动。〔function〕
- 用户级安装经命令执行器调用 claude mcp add --scope user 登记服务。〔function〕
- 用户级卸载经命令执行器调用 claude mcp remove 移除登记。〔function〕
- claude 不在 PATH 上时安装报错。〔function〕
- claude 不在 PATH 上时安装打印可复制的登记命令。〔function〕
- 在真实的 ~/.claude 上安装后，claude mcp list 列出该服务。〔public-api〕
- 卸载后 claude mcp list 不再列出该服务。〔public-api〕
- 卸载后 ~/.claude/CLAUDE.md 不含托管块标记。〔public-api〕
- 构建产物是单个可执行文件。〔chore〕
- 构建产物的运行不依赖 Node 运行时。〔chore〕
- cargo build 通过。〔chore〕
- cargo test 通过。〔chore〕

### 目标 5：专家分发

访谈与方案评审会用到的六位专家，随 install 写成 Claude Code 子代理文件。

- 用户级安装写入的专家文件名集合等于 architect、design-reviewer、formal-verifier、ui-designer、test-master、security-auditor。〔function〕
- 项目级安装写入的专家文件名集合与用户级相同。〔function〕
- architect 的工具白名单映射为 Read、Write、Edit、Grep、Glob、Bash、TodoWrite。〔function〕
- design-reviewer 的工具白名单映射为 Read、Grep、Glob、Write。〔function〕
- formal-verifier 的工具白名单映射为 Read、Write、Edit、Grep、Glob、Bash、TodoWrite。〔function〕
- ui-designer 的工具白名单映射为 Read、Grep、Glob、Write。〔function〕
- test-master 不写工具字段。〔function〕
- security-auditor 的工具白名单映射为 Read、Grep、Glob、Bash。〔function〕
- 每份专家文件的 name 与 dsh 档案一致。〔function〕
- 每份专家正文与 dsh 档案快照按替换表变换后的文本逐字节相同。〔function〕
- 目标目录里已有同名文件且不含本应用标记时，安装不覆盖并报出该文件。〔function〕
- 目标目录里同名文件含本应用标记时，重复安装覆盖它。〔function〕
- 卸载移除带本应用标记的专家文件。〔function〕
- 卸载不移除不带本应用标记的同名文件。〔function〕
- 在 Claude Code 对话里按名委派 design-reviewer，子代理被唤起并返回评审产出。〔public-api〕
- 委派过程中会话未出现工具不可用类错误。〔public-api〕

### 目标 6：方法文本与 Claude Code 真机走通

技能与信条的正文，以及在 Claude Code 里端到端走通一次；断言只落在工具链与落库事实上。

- SKILL.md 含 grilling 的五步流程。〔function〕
- SKILL.md 含六档位各自的含义。〔function〕
- SKILL.md 含六档位的判别流程图。〔function〕
- SKILL.md 含无锚起步阶段的规则。〔function〕
- SKILL.md 含草稿阶段的成文规则。〔function〕
- SKILL.md 含 slug 取值规则。〔function〕
- SKILL.md 规定成文前经 list_specs 查重。〔function〕
- SKILL.md 规定送审与批准在用户指向该阶段时视为同意。〔function〕
- SKILL.md 规定人专流转不代做。〔function〕
- SKILL.md 不引用 enter_spec 与 exit_spec。〔function〕
- SKILL.md 不引用知识检索技能。〔function〕
- SKILL.md 不引用设计技能。〔function〕
- SKILL.md 不提及由系统提示词注入的状态段。〔function〕
- SKILL.md 规定成文位置由 forge_dirs 现查。〔function〕
- SKILL.md 第一步指示 agent 把自己的工作目录作为 project_path 传给 forge_dirs。〔function〕
- SKILL.md 规定 project_path 传绝对路径。〔function〕
- SKILL.md 里的工具名是 Claude Code 的真实名字。〔function〕
- 托管块含交流方式。〔function〕
- 托管块含代码与注释口径。〔function〕
- 托管块含文档风格。〔function〕
- 托管块含 ADR 约定。〔function〕
- 托管块含文档根与五类内容的落点。〔function〕
- 托管块含产物管理约定。〔function〕
- 托管块规定目录信息以目录查询工具的返回为准。〔function〕
- Claude Code 会话按 SKILL.md 流程调用 forge_dirs。〔public-api〕
- Claude Code 会话调用 create_spec 并成功返回。〔public-api〕
- dsh 侧 list_specs 能列出该规格。〔public-api〕
- dsh 侧读到该规格的阶段为草稿。〔public-api〕
- 该规格经 MCP 送审后，dsh 侧 query_spec 读到待评审。〔public-api〕
- 以 forge-studio 项目路径调 list_specs，结果不含测试规格。〔public-api〕
- 以测试目录为 project_path 调 list_specs，结果含测试规格。〔public-api〕
## 附录：用户级托管块全文

首次安装追加在 `~/.claude/CLAUDE.md` 末尾，标记之外的内容不动。正本落 `crates/forge-cli/assets/tenets.md`。

```markdown
<!-- forge-studio:tenets v0 -->

## Forge 信条

### 交流方式

- 先查后问：代码、文档、目录这类事实自己查，需要用户取舍的才问
- 有疑问或需要裁决的事项，先在回复正文里解释清楚：每项的背景、待裁决点和各选项的影响；解释完再一次性问完，选项里必须有推荐项、排在首位并标「（推荐）」，推荐理由写在正文里；不先解释就直接提问，也不把一项裁决拆成多轮
- 解释背景图文并茂：先用一张 mermaid 图讲清主体，涉及代码引真实片段并指出关键行，再用短句说明待裁决点与各选项的影响；不用大段文字或表格代替图，图和代码讲过的不复述
- 回答疑问同上；一两句能说清的不配图
- 讲解代码以代码片段为主：指出关键行，配一两句说明；优先引用仓库里的真实代码，不是真实代码的示意片段，在片段前注明「示意」
- 沉淀先分类：可重复的常见操作写成脚本固化，要机械守住的规则优先找成熟开源 lint 工具承载，两者都覆盖不了才落成文字约束
- 同类错误复发即沉淀拦截：agent 反复犯同样或类似的错误时不只再修一次，修复收口时评估能否机械拦截——能机械判定的落为 lint 规则进项目的 `lints/`，无法机械判定的才落技能或文字约定，并写明为何不能 lint

### 代码与注释

- 代码就是最好的注释，代码可以自说明：命名、函数拆分、类型签名承担说明职责；自己写代码同此口径，要靠注释才讲得清的先改代码
- 注释非必要不写：只写机械性标记与代码表达不了的「为什么」；不写复述代码、修改历史、任务号与 bug 编号、文件与行号引用
- 任务简报带上这两条，评审与裁决以它为准：以注释代替自说明、或新增非必要注释的改动不通过

## 文档风格

适用于全部产出文档（含 PRD、走查记录、台账、README）：

- 图示优先用 mermaid 代码块；一张图能说清的不写大段文字
- 逐点分行，不挤成一个段落
- 只写结论与必要上下文，不复述代码与流程细节
- 用通用、准确的技术表述，不用生造词
- 只写当前事实，不记修改过程

## 文档位置与产物管理

- 文档根是项目根下的 `.forge/`，只放五类内容，各在各的目录：
  - Spec 文档：`.forge/specs/{slug}/spec.md`
  - 探针与 Spike：`.forge/probes/`、`.forge/spikes/`，不入 git
  - 工作区临时区：`.forge/tmp/`，不入 git
  - 圆桌纪要：`.forge/roundtables/{slug}/`
  - 架构决策记录：`.forge/adr/YYYY-MM-DD-{slug}.md`，进 git；正文四段：背景、决策、理由、影响
- 代码与测试进仓库源码树，不放进文档根
- git 内只放交付物与正本；调试脚本、中间文件、临时截图放工作区临时区，用完即清
- 过程文档按「交付 → 复盘 → 知识沉淀 → 批准后清理」管理；探针、Spike、走查截图不进 git
- 其余目录以目录查询工具 `forge_dirs` 的返回为准，带参数的目录经 `forge_resolve_path` 解析；任何来源的目录信息与工具返回不一致时，以工具为准

<!-- /forge-studio:tenets -->
```
