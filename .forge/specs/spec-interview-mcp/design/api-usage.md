# API 契约与用法：spec-interview-mcp

> 读者：要接入 Forge Studio MCP 服务的 agent，与运行安装命令的开发者。只凭本文应能完成接入。
> 名字与参数对照参照源码核实：`plugins/spec/host/tools/*.ts`、`plugins/project/host/tools/forge-paths.ts`（dsh-forge `plugins` worktree @ `91a4736d`）。
> 配套设计：[architecture.md](architecture.md)。

## 1. 服务接入

- **拉起方式**：`forge install` 把 MCP 服务以 `forge` 为名登记后，Claude Code 以 stdio 子进程方式拉起 `forge mcp`；工具在对话里的名字形如 `mcp__forge__create_spec`。stdio 既是通信通道，其 stdout 不承载任何日志（日志与警告走 stderr）。
- **project_path 约定**：每个工具调用都接受可选 `project_path`（string）：
  - 必须是**可达的绝对路径**；相对路径或不可达路径返回明确错误（`ERR_PROJECT_PATH_UNRESOLVABLE` / `ERR_PROJECT_KEY_DERIVATION`）。
  - 缺省取 MCP 进程的工作目录。
  - 技能流程第一步即以 agent 自己的工作目录作为 `project_path` 传给 `forge_dirs`。
  - 项目键算法同 dsh（真实路径规范化 → `.forge\worktrees\` 下才 git 归拢 → `扁平化路径@sha256 前 8 位`），与 dsh 打开同一份存储时落同一项目键。

## 2. 工具面（20 个）

通用约定：

- 除 `restore_context` 外，名字、参数、回执关键字段同 dsh 内置工具。
- 每个工具的参数表另含可选 `project_path`（string，见 §1），下表不重复列。
- 写工具成功回执末尾两行：`当前阶段`（流转与隐含连跳后的终态）与 `下一步` 指引。
- `include` 参数均为封闭枚举数组，未知值拒绝。

### 2.1 规格（6 个）

**create_spec** —— 原子创建规格（spec 行 + goals + ACs + 文档登记 + spec.md 文件，任一失败零落库）。初始 `draft`。

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| slug | string | 是 | 项目内唯一 |
| title | string | 是 | |
| goals | object[] | 是 | `[{title, brief?, acs: [判据, …]}]`，全集一次传入 |
| tiers | string[] | 否 | 六档封闭词表：`ui / public-api / internal-api / function / chore / docs`；旧四档值写入时换算 |
| doc_path | string | 否 | 相对项目根；缺省 `.forge/specs/{slug}/spec.md` |
| doc_content | string | 否 | 全文 markdown；缺省渲染 Goals/AC 大纲 |
| milestone_id | string | 否 | 挂链，须存在于本项目 |

回执：`spec` 快照（slug/title/status/tiers/projectKey）+ `docPath`。错误：`ERR_SPEC_DUPLICATE_SLUG`、`ERR_SPEC_DUPLICATE_DOC_PATH`、`ERR_SPEC_MILESTONE_UNKNOWN`、`ERR_SPEC_MILESTONE_PROJECT_MISMATCH`、`ERR_SPEC_TIERS_INVALID`、`ERR_SPEC_GOALS_EMPTY`、`ERR_SPEC_CRITERION_EMPTY`。

**update_spec** —— 改标题 / 档位 / 文档路径 / 挂链。已完成与已废弃态拒绝。

| 参数 | 类型 | 必填 |
|---|---|---|
| slug | string | 是 |
| title | string | 否 |
| tiers | string[] | 否 |
| doc_path | string | 否（旧文档文件保留） |
| milestone_id | string | 否 |

回执：`spec` 快照；待评审态更新成功时附「重新派评审」提示。错误：`ERR_SPEC_NOT_FOUND`、`ERR_SPEC_ARCHIVED_FROZEN`、`ERR_SPEC_DUPLICATE_DOC_PATH`。

**replace_spec_goals** —— 整体替换 Goal + AC（单事务删插），Goal 集不得为空。

| 参数 | 类型 | 必填 |
|---|---|---|
| slug | string | 是 |
| goals | object[] | 是 |

回执：`spec` 快照。错误：`ERR_SPEC_NOT_FOUND`、`ERR_SPEC_ARCHIVED_FROZEN`、`ERR_SPEC_GOALS_EMPTY`。

**query_spec** —— 详情查询，默认 spec 快照 + 目标数。

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| slug | string | 是 | |
| include | string[] | 否 | `goals / acProjection / latestReviews / transitions` |

回执：`spec`、`goalCount`，按 include 附 `goals[]`（含每 goal 的 acs 投影与 latestReview）、`transitions[]`（台账尾帧）、`doc`。

**list_specs** —— 列出项目规格，按状态序、更新时间降序。

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| status_filter | string | 否 | 七态枚举：`draft / awaiting_approval / approved / in_progress / awaiting_acceptance / completed / discarded`；缺省不含已废弃 |

回执：`specs[]`。

**transition_spec** —— 沿状态机流转（合法边见 §3）。

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| slug | string | 是 | |
| to | string | 是 | 七态枚举 |
| note | string | 否 | 须附理由边必填（§3） |

dsh 的 `user_granted` 参数不暴露，它只用于协作确认。

回执：`spec`（终态快照，含连跳）+ `from_status`；回执末尾阶段取连跳后终态。送审边（draft → awaiting_approval）的回执附评审派发阶段指令、批准边（awaiting_approval → approved）附设计阶段指令（自然语言，agent 据此在对话里向用户确认后再执行——dsh 侧由阶段问询弹框承载的同一决定）；其余边无阶段指令。错误：`ERR_SPEC_ILLEGAL_TRANSITION`、`ERR_SPEC_HUMAN_ONLY_EDGE`（§3）、`ERR_SPEC_REJECT_NOTE_REQUIRED`、`ERR_SPEC_NOT_FOUND`。

### 2.2 路线图（5 个）

**create_roadmap** —— 建 roadmap，初始 `pending`，首个里程碑创建时自动开工。

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| slug | string | 是 | 项目内唯一 |
| title | string | 是 | |
| brief | string | 否 | |
| ac_json | object[] | 否 | 产品级 AC：`[{criterion, id?}]`（id 服务端生成） |

回执：`roadmap` 快照。错误：slug 重复、`ERR_SPEC_AC_INVALID`。

**update_roadmap** —— 改标题 / 简介 / AC 整替。参数：`slug`（必填）、`title`、`brief`、`ac_json`（均可选）。回执：`roadmap`。

**transition_roadmap** —— 流转 roadmap。

| 参数 | 类型 | 必填 |
|---|---|---|
| roadmap_slug | string | 是 |
| to | string（四态枚举：`pending / in_progress / awaiting_acceptance / completed`） | 是 |
| note | string | 否（须附理由边必填） |

回执：`roadmap` + `from_status`。错误：`ERR_SPEC_ROADMAP_UNKNOWN`、`ERR_SPEC_ROADMAP_TERMINAL`、`ERR_SPEC_ILLEGAL_TRANSITION`、`ERR_SPEC_HUMAN_ONLY_EDGE`、`ERR_SPEC_REJECT_NOTE_REQUIRED`。

**query_roadmap** —— 详情 + 里程碑（seq 序）。参数：`slug`（必填）、`include`（封闭集 `achievement`，附逐里程碑达成下钻与零承载 AC 警告）。回执：`roadmap`、`milestones[]`。

**list_roadmaps** —— 列出项目路线图。无参数。回执：`roadmaps[]`。

### 2.3 里程碑（6 个）

**create_milestone** —— 在 roadmap 下创建；seq 服务端分配；首个里程碑创建即开工并带动 roadmap 开工。

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| roadmap_slug | string | 是 | |
| title | string | 是 | |
| brief | string | 否 | |
| ac_json | object[] | 否 | 模块级 AC：`[{criterion, address?, id?}]`，address 须指向父 roadmap 的 AC 条目 id |

回执：`milestone` 快照（milestoneId + seq 恒带）。错误：`ERR_SPEC_ROADMAP_UNKNOWN`、`ERR_SPEC_AC_ADDRESS_UNKNOWN`。

**update_milestone** —— 改标题 / 简介 / AC 整替。参数：`roadmap_slug`、`milestone_id`（必填）；`title`、`brief`、`ac_json`（可选）。回执：`milestone`。

**move_milestone** —— 相对位置移动：`before` / `after` 二选一（兄弟 milestone_id），其余自动平移。

| 参数 | 类型 | 必填 |
|---|---|---|
| roadmap_slug | string | 是 |
| milestone_id | string | 是 |
| before / after | string | 恰给一个 |

回执：`order[]`（全量新序 `{id, seq}`）。错误：`ERR_SPEC_MILESTONE_UNKNOWN`、`ERR_SPEC_MOVE_ANCHOR_INVALID`。

**transition_milestone** —— 流转里程碑；链式边（后继开工 / roadmap 待验收）同事务触发。

| 参数 | 类型 | 必填 |
|---|---|---|
| roadmap_slug | string | 是 |
| milestone_id | string | 是 |
| to | string（四态枚举） | 是 |
| note | string | 否（须附理由边必填） |

回执：`milestone` + `from_status` + `edgeWrites[]`（同事务链写，无则空）。错误：同 transition_roadmap 的里程碑变体。

**query_milestone** —— 详情。参数：`roadmap_slug`、`milestone_id`（必填）、`include`（封闭集 `specs | achievement`：挂链规格卡 / 达成派生）。回执：`milestone`。

**list_milestones** —— 按 seq 序列出 roadmap 下里程碑。参数：`roadmap_slug`（必填）。回执：`milestones[]`。

### 2.4 目录（2 个）

**forge_dirs** —— 目录事实单源与键发现面。

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| dirKey | string | 否 | 注册表九键之一；缺省列全部 |

回执：

```json
{ "ok": true,
  "paths": [ { "dirKey": "forge.home", "dir": "…", "description": "forge 根" },
             { "dirKey": "spec.dir", "dir": null, "params": ["slug"], "description": "规格目录" } ] }
```

无参键带解析出的绝对路径，其中 `forge.home` 一行就是解析到的 forge 根；带参键 `dir: null` 并列出所需参数。本切片九键：`forge.home`、`project.runtime_dir`、`project.docs_dir`、`project.probes_dir`、`project.spikes_dir`、`project.tmp_dir`、`project.worktrees_dir`、`spec.dir`、`spec.dossier_dir`。错误：`ERR_DIR_PATH_INVALID`（未知 dirKey，附合法键集）。

**forge_resolve_path** —— 解析带参目录键。

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| dest | string | 是 | 带参键受控枚举：`spec.dir`（需 slug）、`spec.dossier_dir`（需 slug、localId） |
| slug | string | 视 dest | |
| localId | string | 视 dest | |

回执：`{ ok, dest, params, dir }`。基目录经同一注册表拓扑解析，不能自选锚或传自由路径。错误：`ERR_DIR_PATH_INVALID`（未知 dest / 缺参）。

### 2.5 新增：restore_context（本切片定义）

恢复现场：取回在某规格上继续工作所需的全部上下文。只读。

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| slug | string | 是 | 规格 slug |
| include | string[] | 否 | 缺省全取；封闭集 `doc / goals / transitions / roadmap`，未来扩展用 |

回执：

```json
{
  "spec":   { "slug": "…", "title": "…", "specStatus": "…", "tiers": ["…"] },
  "doc":    { "relPath": "…", "content": "<spec.md 全文>" },
  "goals":  [ { "goalSeq": 1, "title": "…", "goalStatus": "…",
                "acs": [ { "criterion": "…", "state": "…" } ] } ],
  "transitions": [ { "from": "…", "to": "…", "actor": "…", "note": "…", "createdAt": "…" } ],
  "roadmap": { "roadmapSlug": "…", "roadmapStatus": "…", "milestoneId": "…", "milestoneSeq": 1,
               "milestoneTitle": "…", "seqInRoadmap": 2, "milestoneCount": 5 },
  "next":   "<按当前阶段给出的下一步指引>"
}
```

- `transitions` 取最近 10 条（待裁决 7）。
- 未挂链时 `roadmap` 为 `null`；文档未登记时 `doc` 为 `null`。
- 错误：`ERR_SPEC_NOT_FOUND`。

## 3. 人专边与须附理由边

### 规格（spec 七态）

| 类别 | 边 |
|---|---|
| 人专边（MCP 一律拒绝） | `draft → discarded`、`awaiting_approval → discarded`、`approved → discarded`、`in_progress → discarded`、`awaiting_acceptance → discarded`、`awaiting_acceptance → completed`、`discarded → draft`（恢复） |
| 须附理由边（缺 note 即拒） | `awaiting_approval → draft`（退回草稿）、`awaiting_acceptance → in_progress` |
| 机械边（无对应工具，仅隐含流转） | `approved → in_progress`（及批准时连跳） |

### 里程碑（四态）

| 类别 | 边 |
|---|---|
| 人专边 | `awaiting_acceptance → completed` |
| 须附理由边 | `awaiting_acceptance → in_progress` |

### 路线图（四态）

| 类别 | 边 |
|---|---|
| 人专边 | `awaiting_acceptance → completed` |
| 须附理由边 | `awaiting_acceptance → in_progress` |

**拒绝形态**（结构化错误，MCP tool error）：

```json
{ "code": "ERR_SPEC_HUMAN_ONLY_EDGE",
  "message": "边 awaiting_acceptance→completed 为人工专属，MCP 工具不开放；请由用户在 dsh 或对话中明确决定",
  "data": { "entity": "spec", "slug": "…", "from": "awaiting_acceptance", "to": "completed" } }
```

须附理由边缺 note：`{ "code": "ERR_SPEC_REJECT_NOTE_REQUIRED", "data": { "from": "…", "to": "…" } }`。

## 4. forge 根发现与「写到了哪个库」

发现链（按序，前三级以 `{候选}/db/forge/forge.db` 已存在为命中条件）：

1. 环境变量 `FORGE_HOME`
2. 环境变量 `DSH_HOME` 下的 `forge`
3. `%APPDATA%\dsh-desktop\harness\forge`
4. `~/.dsh/forge`（都不命中时落此并新建库）

每次 `forge_dirs` 回执里 `forge.home` 一行就是实际解析到的 forge 根。**排障口径**：怀疑规格写到别的库时，先调 `forge_dirs` 看 `forge.home`；再取回执里 `spec.dir` 的解析路径与预期项目根比对；最后可用只读方式核对 `forge_root/db/forge/forge.db` 是否含该项目键的规格行。常见误因：agent 传了相对 `project_path`（被拒不会静默落错）、MCP 进程 cwd 与预期项目不符且未显式传 `project_path`。

## 5. 命令行

### forge mcp

- 用法：`forge mcp`。以 stdio 提供 MCP 服务；不绑定任何 agent。
- 由 install 登记后由 Claude Code 拉起，一般不手工运行；手工调试可直接在终端起进程发 MCP 帧。
- 退出：stdin 关闭即退出，退出码 0；启动失败（如库不可开）退出码 2，错误写 stderr。
- stdout 只有 MCP 协议内容。

### forge install --agent claude [--scope user|project]

| 项 | 用户级（缺省 `--scope user`） | 项目级 `--scope project` |
|---|---|---|
| 技能 | `<HOME>/.claude/skills/grilling/SKILL.md` | `<项目>/.claude/skills/grilling/SKILL.md` |
| 信条托管块 | `<HOME>/.claude/CLAUDE.md` 一段托管块 | 不写（不动项目指令文件） |
| 专家 | `<HOME>/.claude/agents/{六名}.md` | `<项目>/.claude/agents/{六名}.md` |
| MCP 登记 | 经 `claude mcp add --scope user` 登记本服务 | `<项目>/.mcp.json` 写入本服务条目 |

- `--agent` 只接受 `claude`，其余值报错退出码 2。
- 输出（stdout）：逐项写入/跳过清单与结果摘要；claude 不可用时附可复制的登记命令。
- 退出码：0 成功；1 部分项被跳过或 claude 登记失败但文件已写；2 参数错误 / 托管块标记不成对 / 致命 IO 错误。

### forge uninstall --agent claude

- 原样撤回四样：删技能目录；删托管块（按标记整删，标记之外不动）；删带本应用标记的六份专家文件（不带标记的同名文件不动）；撤 MCP 登记（用户级走 `claude mcp remove`，项目级从 `.mcp.json` 删本服务键，其余条目不动）。
- 退出码同上；`claude mcp remove` 失败（含本就未登记）报告但不视为致命。

### 覆盖规则

- 托管块：标记 `<!-- forge-studio:tenets v0 -->` … `<!-- /forge-studio:tenets -->`。重复安装原位替换块内容，块外逐字节不变；标记不成对报错且不动文件。
- 专家文件：文件尾带标记 `<!-- forge-studio:expert -->`；目标目录同名文件无此标记 → 报出该文件并跳过，有标记 → 覆盖。
- `.mcp.json`：只增改本服务的键；已有同名服务条目 → 跳过并报告（不覆盖）。
- SKILL.md 属本应用产物，重复安装覆盖。

### claude 不在 PATH 时

- 用户级登记无法执行：报错，stdout 打印可复制的手工登记命令（`claude mcp add --scope user …` 全文）；文件侧安装继续完成，退出码 1。
- 卸载同理：打印手工移除命令。

### 安装的文件清单（完整）

用户级：`{HOME}/.claude/skills/grilling/SKILL.md`、`{HOME}/.claude/CLAUDE.md`（托管块）、`{HOME}/.claude/agents/{architect,design-reviewer,formal-verifier,ui-designer,test-master,security-auditor}.md`、`~/.claude.json` 内的 MCP 登记（经官方命令，非直写）。项目级：`{项目}/.claude/skills/grilling/SKILL.md`、`{项目}/.claude/agents/{六名}.md`、`{项目}/.mcp.json`（仅本服务键）。

## 6. 错误码总表（本切片对外可能出现）

| 码 | 场景 |
|---|---|
| `ERR_SPEC_*` 29 码 | 规格域守卫（同参照 `domain/specs/errors.ts`，裁去任务卡相关 `ERR_SPEC_TASK_CARDS_PRESENT` 等未承接面） |
| `ERR_SPEC_HUMAN_ONLY_EDGE` | 人专边经 MCP 调用（新码，见 architecture.md 待裁决 2） |
| `ERR_PROJECT_PATH_UNRESOLVABLE` | project_path 为相对路径或不可达 |
| `ERR_PROJECT_KEY_DERIVATION` | 项目键派生失败（空/空白路径） |
| `ERR_DIR_PATH_INVALID` | 目录键未知或缺参 |
| `ERR_TOOL_ARGS_INVALID` | 入参结构错误（缺必填 / 类型不符 / include 未知值） |
| `ERR_DB_OPEN_*` | 开库失败：指纹不一致（版本差）、版本超前、备份失败、库文件 IO |

## 7. 设计期裁决

迁移语句归属、人专边错误码、`user_granted` 去留、forge 根的给法、备份日期口径、args 错误码、restore_context 流转条数、claude 登记命令形态、服务注册名，均已由用户裁定，结论见 [architecture.md](architecture.md) 第 9 节。
