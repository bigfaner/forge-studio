# Forge Studio 功能详解与进阶指南

本文系统梳理 Forge Studio 的核心设计哲学、**Studio 桌面端（UI）全页功能**、**事件驱动调度流程**、**Spec 驱动与证据复核机制**，以及技能、专家、MCP 工具、多宿主适配与 CLI 命令。快速安装与最短上手路径见 [Quick Start](./quick-start.md)。

---

## 一、核心哲学：Spec 驱动、状态在应用里与证据复核

Forge Studio 围绕三条架构原则与一套可验证的交付哲学设计：

1. **对话是一次性的，状态在应用里**
   - Agent 会话会结束、上下文会压缩、宿主工具会切换，但规格（Spec / Goal / AC）、任务依赖图（DAG）、尝试记录、阻塞处置、Bug 台账与飞轮指标全部持久化在本地 `forge.db` 中。
   - 任意新会话只需调用 `restore_context(slug)`，即可一次性找回 Spec 正文、全部 Goal/AC、最近状态流转、路线图位置与当前阶段建议。
2. **应用是唯一权威，规则靠程序守门**
   - 状态流转合法性、任务前置依赖、并发上限、身份防伪覆盖、仅限人类执行的终验与废弃操作，全部由 Rust 内核与 SQLite 事务强制校验，不靠提示词「自觉」。
3. **Spec 驱动开发（Spec-Driven Development）**
   - 所有非琐碎改动遵循 **先共识（`grilling`）→ 再成文立约（`to-spec`）→ 人类审批 → 多视角设计（`to-design`）→ 逐 AC 原子拆解（`to-tasks`）→ 调度执行（`run-tasks`）**。
   - Goal 与 Acceptance Criteria（AC）是唯一的交付契约，每个任务必须挂接 verbatim AC 与交付档位（`ui` / `public-api` / `internal-api` / `function` / `chore` / `docs`）。
4. **证据复核与闭环质量（Evidence-First Verification）**
   - **自证不够，必须交物**：子代理结算时必须先调用 `submit_task(preflight=true)` 获取该卡的最小合法骨架，逐条回报 `ac_results` 并附真实落盘产物或测试命令结果；声明了改动文件时必须先完成 `git commit` 并附 `commit_hash`。
   - **证据两形与显式欠账**：当场能交付真实截图、trace、日志或测试文件时填 `evidence`；仅 `ui` 与 `public-api` 两档允许在受限时登记 `evidence_debt`（如 E2E 旅程规格），系统会当场结算并**自动派生依赖的补测任务**，把欠账显式化而不是默默跳过。
   - **交叉评审与逐卡核销**：全部任务完成后，主 Agent 并行派发 `architect`、`code-reviewer`、`ac-auditor` 三方交叉评审，并对照真实代码与测试证据逐张调用 `review_task_ac` 核销 AC；任何未达成项会自动将任务转回 `interrupted` 并派生修复卡。
   - **飞轮指标与人类终验关口**：复盘收口调用 `record_impl_checkpoint(mark="retro-done")` 时，内核自动计算四项飞轮指标（一次通过率、返工增量比、修正波次、修复密度），并将 Spec 推至 `awaiting_acceptance`；最终 `awaiting_acceptance → completed` 仅限人类在 Studio UI 中确认，MCP 工具拒绝 Agent 代为终验。

---

## 二、Forge Studio 桌面端（Studio UI）使用指南

Forge Studio 是用 GPUI 原生构建的跨平台桌面控制台，与各 Agent 宿主共享同一份 `forge.db` 并通过 `db_watch` 实时监听变更自动刷新。

### 1. 全局壳层与快捷键

- **三栏骨架**：左栏导航与项目结构树（`Cmd/Ctrl+B` 折叠）、中画布主工作区、右栏 Inspector 上下文面板（`Cmd/Ctrl+Shift+B` 折叠）；主区宽度低于 `1120px` 时自动收折适配窄屏。
- **顶部栏与导航**：支持项目快速切换、前进/后退历史栈（macOS `Cmd+[` / `Cmd+]`，Win/Linux `Alt+Left` / `Alt+Right`）、手动刷新（`Cmd/Ctrl+R`）与全局命令面板（`Cmd/Ctrl+K`）。

### 2. 项目管理四子页

| 页面 | 核心功能与使用场景 |
|---|---|
| **概览（Overview）** | 项目的日常指挥台：<br>1. **KPI 五格**：点击可快速筛选或定位区块；<br>2. **待裁决区**：集中呈现待审批 Spec、待终验交付物、已升级（`escalated`）或阻塞任务，人类可直接在 UI 中完成批准、终验通过、退回修改或转中断；<br>3. **执行链（Schedule）**：可视化创建、重排、移除或关闭多 Spec 串行队列；<br>4. **进行中四分段**：实时切换查看**工人（Workers）**、**尝试（Attempts）**、**时间线（Timeline）**与**审计日志（Audit）**；<br>5. **右栏配置**：查看项目路径与 `forge worktree` 多分支状态。 |
| **路线图透视（RoadmapXray / Milestone）** | 四列联动血缘视图（`Roadmap → Milestone → Spec → Task`）：支持悬浮高亮上下游血缘连线、展开各节点前 5 条 AC 预览、点击任意节点打开摘要弹窗并直达对应详情。 |
| **规格详情（SpecDetail）** | 围绕单个 Spec 展开四个深度视图：<br>- **AC ↔ Task 连线**：核对 Goal/AC 与任务的覆盖关系；<br>- **Goal 与 AC 证据**：逐条查看 AC 达成状态、交付证据文件与补测欠账；<br>- **任务 DAG**：查看前置依赖拓扑与阻塞链；<br>- **任务泳道**：按状态分栏查看任务进展。<br>同时支持在页头直接对 `awaiting_acceptance` 状态的 Spec 执行人类终验（通过或退回），并在下方查看关联 Bug 与状态流转历史。 |
| **Bug 台账（Ledger）** | 项目级缺陷分析中心：顶部展示**状态分布环形图**（待修复 / 已修复 / 无法复现 / 已关闭）、**复发链环形图**（复发 / 首次登记）与**错误类型柱状图**；支持点击图表或筛选条按状态、类型、关键词检索，并弹出详情查看复发链上下文与修复提交。 |

### 3. Agent 资源管理与自定义扩展

在 Studio 左侧「Agent」导航组中，你可以集中管理所有与宿主协作的资源，无需手工翻找配置文件：

- **集成总览（Integration）**：查看与管理 Claude Code、Antigravity（`agy`）、Codex 三宿主的安装落点与状态，一键安装或卸载。
- **技能（Skills）与专家（Experts）**：支持按「源码 / Markdown 预览 / Agent 渲染」三种视角查看内置的 7 项技能与 20 位专家档案。**你也可以随时点击右上角「+ 新建技能」「+ 新建专家」或「导入」，通过输入 URL（如 GitHub 仓库/子目录链接或压缩包地址）或选择本地文件/文件夹，自行添加或导入所需的 Skill 与专家到应用中**，并同步渲染到各宿主。
- **MCP 与 Hooks**：集中查看已注册的 MCP 工具清单与生命周期 Hook 挂载规则（含 `SubagentStart`、`PreToolUse`、`SubagentStop`、`Stop` 等），方便排查与按需扩展。
- **设置（Settings）**：配置 Studio 全局偏好与环境信息。

---

## 三、事件驱动调度流程全解析

Forge 的调度不是把所有提示词塞进一个长对话，而是由 **主 Agent + 专家子代理 + 宿主 Hooks + Rust 状态机** 驱动的事件循环：

```mermaid
flowchart TD
    Start["用户触发：调度 &lt;slug&gt;"] --> Claim["主 Agent 调用 claim_task"]
    Claim -->|"领取就绪任务"| Dispatch["派发指定专家子代理"]
    Dispatch --> HookIn["SubagentStart / PreToolUse Hook<br/>注入工作纪律、简报与真实身份"]
    HookIn --> Work["子代理执行实现、测试与 git commit"]
    Work -->|"尝试不结算直接退出"| Guard["SubagentStop Hook 拦停<br/>强制要求 submit_task"]
    Guard --> Work
    Work --> Settle["子代理调用 submit_task(success / blocked)"]
    Settle --> MainStop["主会话回合结束 → Stop Hook 触发"]
    MainStop -->|"仍有就绪任务"| Claim
    MainStop -->|"任务 blocked"| Triage["主 Agent 派发 triage-analyst 诊断<br/>调用 submit_triage"]
    Triage -->|"add-fix / split-remainder"| Claim
    Triage -->|"escalate / 连续 3 次未解"| Human["暂停推进，进 Studio 待裁决区"]
    MainStop -->|"no_claimable_tasks"| Review["三方交叉评审 + review_task_ac 逐卡核销"]
    Review -->|"有未达成 AC"| FixCard["自动转 interrupted 并派生修复卡"]
    FixCard --> Claim
    Review -->|"全部通过"| Retro["复盘 + record_impl_checkpoint(retro-done)"]
    Retro --> Accept["Spec 流转为 awaiting_acceptance<br/>等待人类在 Studio UI 终验"]
```

### 关键机制说明

- **防漏结算与防伪身份**：`SubagentStart` 向子代理注入真实身份与任务上下文；`PreToolUse` 防止身份伪造；`SubagentStop` 在子代理未调用 `submit_task` 就尝试退出时将其拦停。
- **阻塞自动处置与无人值守（`submit_triage`）**：任务遇阻后由 `triage-analyst` 自动诊断根因，优先通过**自动派生前置修复任务（`add-fix`）**、**拆分剩余工作（`split-remainder`）**或**登记外部依赖（`wait-external`）**消化阻塞并继续推进，**尽量做到全流程无人值守**；仅在确实需要人类裁决（`escalate`）或同一任务连续处置超过 3 次仍未解决时，才暂停并呈报到 Studio 待裁决区。
- **随时暂停与续跑**：调度途中想切回普通对话，让 Agent 调用 `stop_task_loop` 解除当前会话绑定（任务状态与进度完整保留）；之后再次说「调度 `<slug>`」即可无缝续跑。

---

## 四、多阶段规划与连续执行：Roadmap、Milestone 与 Schedule

```mermaid
flowchart LR
    subgraph M1["Milestone 1"]
        direction TB
        S1["Spec A"]
        S2["Spec B"]
    end
    subgraph M2["Milestone 2"]
        direction TB
        S3["Spec C"]
    end
    subgraph M3["Milestone 3"]
        direction TB
        S4["Spec D"]
    end
    M1 --> M2 --> M3
```

### 1. Roadmap（路线图）与 Milestone（里程碑）

- **Roadmap**：定义跨阶段的产品级目标与验收标准（AC），管理一条完整能力线的总体进展。
- **Milestone**：同一个 Roadmap 下的里程碑是**单一线性**的（`M1 → M2 → M3` 按序推进），每个里程碑可定义模块级 AC，并支持用 `move_milestone` 调整前后顺序。
- **状态自动联动**：Spec 关联 `milestone_id` 后，随着 Spec 开工与收口，对应里程碑和路线图的状态自动联动推进；终验（`awaiting_acceptance → completed`）保留给人类在 Studio UI 中确认。

### 2. Schedule（执行链）与多 Worktree 并行推进

- **独立于 Roadmap**：Schedule 不强依赖 Roadmap，可把任意多个 Spec 编排进同一条串行执行链（也可在 Studio 概览页直接管理）。
- **全天候连续推进**：通过 `create_schedule(slugs=[...])` 指定执行顺序；前一个 Spec 完成收口（`retro-done`）前系统会阻止跳过顺序领取后续 Spec，前一个收口后即可自动紧接着推进下一个——无论白天连续开发还是夜间算力低峰期无人值守，都能持续干活。支持 `update_schedule` 动态增删，或 `stop_schedule` 显式关闭。
- **原生多 Worktree 并行推进**：当多个 Spec 或分支需要并行开发而互不干扰时，Forge 原生支持多 `git worktree` 并行推进——既可以在 **Studio 概览页右栏**可视化新建、查看与管理 Worktree，也可以通过 **`forge worktree` CLI/API** 在隔离工作区中并发执行不同任务。

---

## 五、技能（7 项）、MCP 工具与专家（20 位）清单

先区分边界：
- **Skill（技能）**：`forge install` 安装到宿主的方法指南（`SKILL.md`），教 Agent 在每个阶段**按什么流程协作、何时调什么工具**，本身不直接写库。
- **MCP Tool（工具）**：`forge mcp` 提供的持久化接口，负责**实际读写 `forge.db` 并执行状态机校验**。

### 1. 七项核心技能（Skill）

| 技能 | 适用阶段 | 核心作用 |
|---|---|---|
| `grilling` | 需求探索 | 持续追问澄清边界，产出交棒成文的共识清单（不写代码、不直接建 Spec） |
| `to-spec` | 规格成文 | 核收共识、判定交付档位与改动范围、生成 Spec 文档并注册入库 |
| `to-design` | 技术设计 | 为已批准的 Spec 组织多视角专家设计并汇总设计文档（不写业务代码） |
| `to-tasks` | 任务拆解 | 将 Spec 的 Goal 与 AC 逐条拆解为带依赖关系的原子任务批次 |
| `run-tasks` | 调度执行 | 指导主 Agent 领取任务、派发专家子代理并按回执推进循环直至收口 |
| `submit-task` | 任务结算 | 指导子代理按 `preflight` 骨架填写摘要、关键决策、AC 结论、证据与受阻三步 |
| `fix-bug` | 缺陷修复 | TDD 修缺陷工作流：理解 → 同成因复现 → 失败测试先行 → 最小修复 → 原子提交，全程两阶段落库 Bug 台账 |

### 2. Forge MCP 工具清单

| 领域 | 工具 | 主要用途与权限边界 |
|---|---|---|
| 规格与现场 | `create_spec`、`update_spec`、`replace_spec_goals`、`transition_spec`、`query_spec`、`list_specs`、`restore_context` | 管理 Spec/Goal/AC 与恢复现场；`awaiting_approval → approved` 经用户批准后可由 Agent 调用，`awaiting_acceptance → completed`、`→ discarded` 与恢复仅限人类执行 |
| 任务与结算 | `add_tasks`、`update_task`、`requeue_task`、`transition_task`、`query_task`、`list_tasks`、`task_stats`、`submit_task` | 任务建卡、改卡、统计查询与结算提交 |
| 调度与评审 | `claim_task`、`stop_task_loop`、`submit_triage`、`review_task_ac` | 领取任务与绑定/解绑会话、提交阻塞处置决策、收口逐卡复核 AC |
| Bug 台账 | `record_bug`、`update_bug`、`resolve_bug`、`get_bug`、`list_bugs` | 两阶段缺陷管理：诊断后 `record_bug` 登记 `open`（支持 `recurrence_of` 挂接复发链），提交后 `resolve_bug` 回填 `fixed` / `unresolved` / `closed` |
| 规划与执行链 | `create_schedule`、`update_schedule`、`stop_schedule`、`create_roadmap`、`update_roadmap`、`query_roadmap`、`list_roadmaps`、`create_milestone`、`update_milestone`、`move_milestone`、`query_milestone`、`list_milestones`、`transition_roadmap`、`transition_milestone` | 多 Spec 串行执行链与产品/模块级路线图管理；路线图与里程碑的 `awaiting_acceptance → completed` 同样仅限人类执行 |
| 检查点与目录 | `record_impl_checkpoint`、`query_impl_checkpoints`、`forge_dirs`、`forge_resolve_path` | 登记/查询实现检查点与飞轮指标，查询项目 `.forge/` 目录路径 |

### 3. 二十位专家角色分工

| 类别 | 专家 | 职责说明 |
|---|---|---|
| 探索与规划 | `architect`、`design-reviewer`、`ui-designer`、`task-reviewer` | 架构设计、技术设计评审、界面方案设计、任务批次复核（`task-reviewer` 为只读角色） |
| 编码与修复 | `feature-builder`、`refactor-surgeon`、`ui-craftsman`、`bug-hunter`、`forge-worker` | 新建与增强功能、行为不变重构、界面实现、TDD 缺陷定位与修复、未安装指定专家时的通用兜底执行者 |
| 测试与验证 | `test-master`、`test-contract-author`、`test-journey-author`、`test-script-author`、`test-runner` | 测试方案设计（只读）、契约文档、端到端旅程、单元/集成测试脚本、测试与质量门执行 |
| 文档与审计 | `tech-writer`、`formal-verifier`、`security-auditor`、`code-reviewer`、`ac-auditor`、`triage-analyst` | 文档撰写与归并、状态空间推演、安全审计、代码质量与范围评审、AC 逐条对账、阻塞定性分析（`triage-analyst` 为只读角色） |

---

## 六、多宿主支持（TUI 与桌面 App）

`forge install` 一套资产适配三个宿主，且 **Antigravity 与 Codex 的 CLI/TUI 和桌面 App 共享同一套配置与技能目录**，安装一次即可在终端与 App 中同时使用。

### 1. 用户级与项目级落点

| 宿主 × 范围 | MCP 配置位置 | 全局指令位置 | Skills 目录 | 专家目录 | Hooks 配置 |
|---|---|---|---|---|---|
| `claude` × `user` | Claude MCP 注册表 | `~/.claude/CLAUDE.md` | `~/.claude/skills/` | `~/.claude/agents/*.md` | `~/.claude/settings.json` |
| `claude` × `project` | `.mcp.json` | 不修改 | `.claude/skills/` | `.claude/agents/*.md` | `.claude/settings.json` |
| `agy` × `user` | `~/.gemini/config/mcp_config.json` | `~/.gemini/config/AGENTS.md` | `~/.gemini/config/skills/` | `~/.gemini/config/agents/*/agent.md` | `~/.gemini/config/hooks.json` |
| `agy` × `project` | `.agents/mcp_config.json` | 不修改 | `.agents/skills/` | `.agents/agents/*/agent.md` | `.agents/hooks.json` |
| `codex` × `user` | `~/.codex/config.toml` | `~/.codex/AGENTS.md` | `~/.codex/skills/` | `~/.codex/agents/*.toml` | `~/.codex/hooks.json` |
| `codex` × `project` | `.codex/config.toml` | 不修改 | `.agents/skills/` | `.codex/agents/*.toml` | `.codex/hooks.json` |

### 2. 配置保护与多宿主共存

- **不破坏用户原有配置**：安装和卸载都会保留原有配置文件中的其他服务、注释、自定义 hooks 和指令正文；若目标目录已有用户自建的同名专家文件（不含 Forge 标记），安装与卸载都会跳过该文件并提示，不会覆盖或误删。
- **项目级 Skill 冲突自动备份**：在 `--scope project` 下重装或切换宿主（例如在共享 `.agents/skills/` 的 `agy` 与 `codex` 之间切换）时，若现有技能目录存在内容差异，系统会先将旧目录整树备份到 `.forge/backup/<agent>/<YYYY-MM-DDTHH-MM-SSZ>/skills/` 再覆盖，并在终端打印备份路径（`/.forge/backup/` 已加入 `.gitignore`）。
- **只读专家权限隔离**：Codex 下 `task-reviewer`、`triage-analyst`、`test-master` 三位只读专家自动启用只读沙箱，避免评审或分析阶段误改文件。

---

## 七、`forge` CLI 命令与多分支工作区

### 1. 常用 CLI 命令

| 子命令 | 用途 | 常用参数 |
|---|---|---|
| `forge install` | 向指定宿主安装技能、专家、MCP 与调度 hooks | `--agent <claude\|agy\|codex>`、`--scope <user\|project>`（缺省 `user`） |
| `forge uninstall` | 精确卸载 Forge 安装的资产与配置 | 参数同 `install` |
| `forge claude` | 在指定目录启动 Claude Code 会话 | `--dir <PATH>`、`--no-skip-permissions`、透传参数 |
| `forge agy` | 在指定目录启动 Antigravity 会话 | `--dir <PATH>`、透传参数 |
| `forge codex` | 在指定目录启动 Codex CLI 会话 | `--dir <PATH>`、透传参数 |
| `forge worktree` | 管理隔离的多分支 git worktree | `create` / `list` / `status` / `checkout` / `push` / `remove` |
| `forge completions` | 生成 Shell 动态 Tab 补全脚本 | `<bash\|zsh\|fish\|powershell>` |
| `forge version` | 查看当前 `forge` 版本号 | 无 |

> `forge mcp` 与 `forge hook` 由已安装的宿主在后台自动拉起，日常使用无需手动执行。

### 2. `forge worktree` 多分支隔离

当需要同时推进多个独立需求或分支时，可用 `forge worktree` 在主仓库下统一创建与管理隔离工作区（默认位于 `主检出/.forge/worktrees`）：

```bash
forge worktree create <name>                # 创建 worktree（默认新建同名分支）
forge worktree list                         # 查看全部 worktree
forge worktree status <target>              # 查看指定 worktree 状态
forge worktree checkout <target> <branch>   # 切换指定 worktree 的分支
forge worktree push <target>                # 推送当前分支到远端
forge worktree remove <target>              # 移除 worktree（默认保留分支）
```

---

## 八、多宿主共享数据（`FORGE_HOME`）

Forge Studio 将所有项目的状态保存在 `<root>/db/forge/forge.db` 中。程序按以下顺序查找数据目录（前三级仅在对应路径下**已存在 `db/forge/forge.db` 时**命中；若均未命中，则回落到第 4 级并自动初始化）：

1. 环境变量 `FORGE_HOME`（直接作为 `<root>`）
2. 环境变量 `DSH_HOME`（对应 `<DSH_HOME>/forge`）
3. 平台应用数据目录（对应 `<AppData>/dsh-desktop/harness/forge`）：
   - macOS：`~/Library/Application Support`
   - Linux：`$XDG_CONFIG_HOME` 或 `~/.config`
   - Windows：`%APPDATA%`
4. 默认回退：`~/.dsh/forge`

### 使用建议

- 支持多宿主与 Studio 桌面端同时读写同一份状态库；若本机同时使用 `dsh`（默认 `~/.dsh/forge`）与其他宿主，建议显式设置统一的 `FORGE_HOME` 环境变量，确保所有宿主与 Studio UI 看到同一套规格与任务进度。
- 如需用外部工具排查数据库内容，请以**只读方式**打开 `forge.db`，不要绕过 Forge 工具直接修改数据。
