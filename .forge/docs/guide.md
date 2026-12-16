# Forge Studio 功能详解与进阶指南

本文从使用视角介绍 Forge Studio 的全部核心功能，包括多阶段规划、规格与任务全生命周期、技能与 MCP 工具区分、专家分工、多宿主适配（TUI 与桌面 App）、CLI 命令与多分支工作区管理。快速安装与上手见 [Quick Start](./quick-start.md)。

---

## 一、核心使用理念

- **对话是一次性的，状态在应用里**：规格、任务、进展与评审记录都持久保存在本地状态库中，不依赖单次对话记忆；新开对话或切换 Agent 宿主时，恢复现场即可接手。
- **规则由程序把关**：前置依赖、并发控制、结算校验、仅限人类执行的终验与废弃操作都由工具强制保障，不靠提示词自觉。
- **以项目为单位管理**：所有项目共用同一份本地状态库，每次操作按项目路径自动隔离与索引。

---

## 二、多阶段规划与连续执行：Roadmap、Milestone 与 Schedule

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

- **Roadmap**：定义跨阶段的产品级目标与验收标准（AC），用于管理一条完整能力线的总体进展。
- **Milestone**：同一个 Roadmap 下的里程碑是**单一线性**的（`M1 → M2 → M3` 按序推进），每个里程碑可定义模块级 AC，并支持用 `move_milestone` 调整前后顺序。
- **状态自动联动**：创建或更新 Spec 时关联 `milestone_id` 后，随着 Spec 的开工与收口，对应里程碑和路线图的状态会自动联动推进；最终验收（`awaiting_acceptance → completed`）保留给人类确认。

### 2. Schedule（执行链）

- **独立于 Roadmap**：Schedule 不强依赖 Roadmap，无论 Spec 是否关联了里程碑，都可以把多个 Spec 编排进同一条串行执行链。
- **让 Agent 持续干活**：通过 `create_schedule(slugs=[...])` 指定多个 Spec 的执行顺序（例如 `["codex-install", "codex-dispatch"]`）；在前一个 Spec 完成收口（`retro-done`）之前，系统会阻止跳过顺序领取后续 Spec，前一个收口后即可紧接着推进下一个。
- 执行过程中可通过 `update_schedule` 动态追加或移除 Spec，或用 `stop_schedule` 显式关闭执行链。

---

## 三、规格、任务与自动化调度功能

### 1. 规格（Spec）生命周期与恢复现场

- **完整状态流转**：`draft`（草稿）→ `awaiting_approval`（待审批）→ `approved`（已批准）→ `in_progress`（实现中）→ `awaiting_acceptance`（待验收）→ `completed`（已完成）。
  - 审阅批准（`awaiting_approval → approved`）：经用户明确批准后，可由 Agent 调用 `transition_spec` 推进。
  - 退回修改（如 `awaiting_acceptance → in_progress`）：必须填写退回原因。
  - 终验完成（`awaiting_acceptance → completed`）、废弃与恢复：仅限人类执行，MCP 工具拒绝 Agent 代为操作。
- **一键恢复现场**：新开对话或换了宿主后，让 Agent 调用 `restore_context(slug)`，即可一次性读回 Spec 正文、全部 Goal/AC、最近状态流转、所属路线图/里程碑位置以及当前阶段的下一步建议。

### 2. 自动化任务调度与防漏保障

- **自动连续推进**：对 Agent 说「调度 `<slug>`」后，主 Agent 领取首张就绪任务并派发对应专家子代理；子代理完成后自行提交代码并结算，主会话结束回合时系统自动领取下一张就绪任务，持续推进直到全部任务完成。
- **结算把关**：子代理调用 `submit_task` 时必须逐条回报 AC 结果、提供对应档位的测试/取证产物及代码提交哈希；若子代理漏掉结算就想退出，系统会主动拦停提醒。
- **随时暂停与恢复**：调度中途想切回普通对话时，让 Agent 调用 `stop_task_loop` 解除当前会话绑定（已有任务状态与进度全部保留）；需要继续时重新触发调度即可无缝续跑。

### 3. 阻塞自动处置与人工介入

- 任务执行中遇到阻碍时，子代理以 `blocked` 结算并说明原因。
- 系统会自动引导主 Agent 派发 `triage-analyst` 诊断根因并给出处置决策（`submit_triage`）：
  - **派生修复卡（`add-fix`）**：自动创建前置修复任务并阻塞原任务，修完后原任务自动恢复可执行；
  - **拆分剩余工作（`split-remainder`）**：将未完成部分拆为后续任务；
  - **等待外部容器（`wait-external`）**：登记跨容器依赖；
  - **升级人工裁决（`escalate`）**：暂停推进，将问题完整呈报给人类决定。
- 同一任务连续处置超过 3 次仍未解决时，也会自动暂停并等待人类裁决，避免死循环。

### 4. 收口交叉评审、复盘与质量指标

当容器内所有可领任务完成后，自动进入收口流程：

1. **三方交叉评审**：主 Agent 并行派发 `architect-reviewer`、`code-reviewer` 与 `ac-auditor` 三个子代理，分别从架构边界、代码与测试质量、AC 逐条对账三个维度审查交付物。
2. **逐卡复核 AC 与返工**：对照真实代码与测试证据逐张调用 `review_task_ac`；若有未达成项，系统自动将该任务转回已中断并派生修复卡，重开调度修完。
3. **复盘与登记里程碑检查点**：全部通过后结合评审意见与执行过程完成复盘，调用 `record_impl_checkpoint(slug, mark="retro-done")`，系统自动记录四项交付质量指标（一次通过率、返工增量比、修正波次、修复密度），并将 Spec 推进至 `awaiting_acceptance` 等待人工终验。

---

## 四、技能（Skill）与工具（MCP Tool）的区别与清单

两者分工明确：
- **Skill（技能）**：通过 `forge install` 安装到宿主的方法指南（`SKILL.md`），教 Agent 在每个阶段**按什么流程协作、何时调什么工具**；Skill 本身不直接写库。
- **MCP Tool（工具）**：由 `forge mcp` 提供的结构化操作接口，负责**实际读写状态库并执行状态机校验**。例如：`submit-task`（连字符）是教子代理怎么填字段的 Skill，而 `submit_task`（下划线）是真正提交结算的 MCP 工具。

### 1. 六项核心技能（Skill）

| 技能 | 适用阶段 | 核心作用 |
|---|---|---|
| `grilling` | 需求探索 | 持续追问澄清边界，产出交棒成文的共识清单（不写代码、不直接建 Spec） |
| `to-spec` | 规格成文 | 核收共识、判定交付档位与改动范围、生成 Spec 文档并注册入库 |
| `to-design` | 技术设计 | 为已批准的 Spec 组织多视角专家设计并汇总设计文档（不写业务代码） |
| `to-tasks` | 任务拆解 | 将 Spec 的 Goal 与 AC 逐条拆解为带依赖关系的原子任务卡批次 |
| `run-tasks` | 调度执行 | 指导主 Agent 领取任务、派发专家子代理并按回执推进循环直至收口 |
| `submit-task` | 任务结算 | 指导子代理正确填写 `submit_task` 工具的摘要、关键决策、AC 结论与证据 |

### 2. Forge MCP 工具清单

| 领域 | 工具 | 主要用途与权限边界 |
|---|---|---|
| 规格与现场 | `create_spec`、`update_spec`、`replace_spec_goals`、`transition_spec`、`query_spec`、`list_specs`、`restore_context` | 管理 Spec/Goal/AC 与恢复现场；`awaiting_approval → approved` 经用户批准后可由 Agent 调用，`awaiting_acceptance → completed`、`→ discarded` 与恢复仅限人类执行 |
| 任务与结算 | `add_tasks`、`update_task`、`requeue_task`、`transition_task`、`query_task`、`list_tasks`、`task_stats`、`submit_task` | 任务建卡、改卡、统计查询与结算提交 |
| 调度与评审 | `claim_task`、`stop_task_loop`、`submit_triage`、`review_task_ac` | 领取任务与绑定/解绑会话、提交阻塞处置决策、收口逐卡复核 AC |
| 规划与执行链 | `create_schedule`、`update_schedule`、`stop_schedule`、`create_roadmap`、`update_roadmap`、`query_roadmap`、`list_roadmaps`、`create_milestone`、`update_milestone`、`move_milestone`、`query_milestone`、`list_milestones`、`transition_roadmap`、`transition_milestone` | 多 Spec 串行执行链与产品/模块级路线图管理；路线图与里程碑的 `awaiting_acceptance → completed` 同样仅限人类执行 |
| 检查点与目录 | `record_impl_checkpoint`、`query_impl_checkpoints`、`forge_dirs`、`forge_resolve_path` | 登记/查询实现检查点与质量指标，查询项目 `.forge/` 目录路径 |

---

## 五、十八位专家角色分工

安装后会在各宿主中生成 18 位按职责细分的专家子代理，调度时按任务类型自动匹配：

| 类别 | 专家 | 职责说明 |
|---|---|---|
| 探索与规划 | `architect`、`design-reviewer`、`ui-designer`、`task-reviewer` | 架构设计、技术设计评审、界面方案设计、任务批次复核（`task-reviewer` 为只读角色） |
| 编码与重构 | `feature-builder`、`refactor-surgeon`、`ui-craftsman`、`forge-worker` | 新建与增强功能、行为不变重构、界面实现、未安装指定专家时的通用兜底执行者 |
| 测试与验证 | `test-master`、`test-contract-author`、`test-journey-author`、`test-script-author`、`test-runner` | 测试方案设计（只读）、契约文档、端到端旅程、单元/集成测试脚本、测试与质量门执行 |
| 文档与审计 | `tech-writer`、`formal-verifier`、`security-auditor`、`ac-auditor`、`triage-analyst` | 文档撰写与归并、状态空间推演、安全审计、AC 逐条对账、阻塞定性分析（`triage-analyst` 为只读角色） |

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
| `forge install` | 向指定宿主安装技能、专家、MCP 与调度 hooks | `--agent <claude\|agy\|codex>`（`agy` 为 Antigravity 缩写）、`--scope <user\|project>`（缺省 `user`） |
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

- 支持多宿主同时读写同一份状态库；若本机同时使用 `dsh`（默认 `~/.dsh/forge`）与其他宿主，建议显式设置统一的 `FORGE_HOME` 环境变量，确保所有宿主看到同一套规格与任务进度。
- 如需用外部工具排查数据库内容，请以**只读方式**打开 `forge.db`，不要绕过 Forge 工具直接修改数据。
