# Forge Studio Quick Start

本指南覆盖获取与启动 **Forge Studio 桌面端** 和 **`forge` CLI**、向各 Agent 宿主安装技能与配置，到走通完整研发周期的最短路径。各模块的哲学、UI 视图、调度内核与参数细节见 [功能详解与进阶指南](./guide.md)。

---

## 一、获取与安装 Forge Studio 与 `forge` CLI

### 方式 A：下载预编译发行版（推荐）

前往 GitHub Releases 下载对应平台的资产：
- **Forge Studio 桌面端**：`forge-studio-<v>-<os>-<arch>.{dmg,deb,zip}`（桌面端内置 `forge` CLI，首次启动会自动将 `forge` 落位到 `<forge_home>/bin/`）
- **独立 `forge` CLI**：`forge-<v>-<os>-<arch>[.exe]`，放入系统 `PATH` 即可使用

### 方式 B：从源码构建

在仓库根目录执行：

```bash
# 安装 forge CLI 到 Cargo PATH
cargo install --path crates/forge-cli --locked

# 或直接启动 Forge Studio 桌面端（开发期）
cargo run --release -p forge-ui
```

验证 CLI 安装成功：

```bash
forge version
```

---

## 二、安装 Skill、专家与配置到各个 Agent

`forge install` 支持三个宿主（`claude` 对应 Claude Code、`agy` 为 Antigravity 缩写、`codex` 对应 Codex CLI）和两个作用域（`user` 缺省 / `project`）：

```bash
# 用户级安装（默认 --scope user：安装信条托管块、全局 MCP、7 项技能、20 份专家与 hooks）
forge install --agent claude
forge install --agent agy
forge install --agent codex

# 项目级安装（在目标项目根目录执行：不改项目 AGENTS.md / CLAUDE.md，只写项目级配置与资产）
forge install --agent claude --scope project
forge install --agent agy    --scope project
forge install --agent codex  --scope project
```

### 安装后的首次宿主确认

- **Codex（CLI / App）**：
  - Codex CLI 与 Codex App 共享用户级 `~/.codex/` 及项目级配置，安装一次即可同时在 TUI 与 App 中使用。
  - 安装后在 Codex 会话中执行 `/hooks` 确认信任 Forge hooks。
  - 若使用 `--scope project`，需在 Codex 中将该目录标记为受信任项目（`.codex/config.toml` 仅在受信任项目中生效）。
- **Claude Code / Antigravity（CLI / App）**：
  - Antigravity CLI 与 Antigravity App 共享 `~/.gemini/config/` 与项目级 `.agents/`，安装后即可在 TUI 与 App 中使用，无需额外手工注册。

---

## 三、启动 Agent 会话与 Studio 桌面端

- **打开 Forge Studio 桌面端**：
  - 启动 `Forge Studio` 应用，在顶部项目切换器选择目标项目，即可实时查看 Spec 进度、任务 DAG/泳道、AC 证据、Bug 台账，并在**概览 → 待裁决区**或**规格详情页**直接完成审批与终验。
- **在桌面 App 中使用 Agent（Antigravity App / Codex App）**：
  - 完成第 2 步安装后，直接在 Antigravity App 或 Codex App 中打开目标项目目录即可使用（与 CLI 共享同一份用户级/项目级 MCP、技能、专家与 hooks 配置）。
- **在终端 TUI 中使用 Agent**：通过内置启动器在指定项目目录下启动对应宿主 CLI（透传尾随参数）：

```bash
forge claude --dir /path/to/project
forge agy    --dir /path/to/project
forge codex  --dir /path/to/project
```

- `forge claude` 默认附加 `--dangerously-skip-permissions`（如需关闭，传入 `--no-skip-permissions`）。
- `forge agy` 与 `forge codex` 不注入权限跳过参数。
- 透传含 `-` 的参数给宿主时，可用 `--` 分隔，例如：`forge codex --dir /path/to/project -- --model o3`。

---

## 四、全生命周期使用流程

先区分两个概念：
- **Skill（技能）**：`forge install` 写入宿主的方法文档（`grilling`、`to-spec`、`to-design`、`to-tasks`、`run-tasks`、`submit-task`、`fix-bug`），用于指导 Agent 按流程协作，不直接写库。
- **MCP 工具**：`forge mcp` 暴露的持久化操作接口（如 `create_spec`、`transition_spec`、`claim_task`、`submit_task`、`review_task_ac`、`record_impl_checkpoint`、`record_bug` / `resolve_bug`），所有数据库状态变更必须经工具完成。

### 多阶段规划与连续执行（可选）：Roadmap / Milestone 与 Schedule

- **Roadmap（路线图）与 Milestone（里程碑）**：如果一个大需求需要拆成多个 Spec 分阶段交付，可以先创建 Roadmap 定义产品级目标与验收标准，再拆分为**单一线性**顺序推进的 Milestone，并将各个 Spec 关联到对应里程碑下；Spec 推进时会自动联动里程碑与路线图进度。
- **Schedule（执行链）**：不依赖 Roadmap，用于将任意多个 Spec 编排为串行执行队列，前一个 Spec 收口后自动推进下一个，让 Agent 持续干活。
- 单个独立需求可以直接跳过以上两项，从下方第 1 步 `grilling` 开始。

```mermaid
flowchart LR
    R["可选：Roadmap → Milestone<br/>多阶段规划"] -.->|"关联 Spec"| B
    A["1. 共识探索<br/>Skill: grilling"] --> B["2. 规格成文<br/>Skill: to-spec → MCP: create_spec"]
    B --> C{"3. 人工审批 Spec<br/>MCP: transition_spec(approved)"}
    C --> D["4. 技术设计<br/>Skill: to-design"]
    D --> E["5. 拆解任务<br/>Skill: to-tasks → MCP: add_tasks"]
    E --> F["6. 调度执行<br/>Skill: run-tasks → MCP: claim_task / submit_task"]
    F --> G["7. 三方交叉评审与复盘<br/>MCP: review_task_ac → record_impl_checkpoint"]
    G --> H{"8. 人工验收 Spec<br/>awaiting_acceptance → completed"}
```

在已安装的 Agent 会话中，按以下 8 个阶段推进一个需求：

1. **共识探索（Skill：`grilling`）**
   - 触发：在对话中调用 `/grilling`（或显式要求使用 `grilling` 技能）并描述想法。
   - 产出：Agent 逐轮追问澄清边界，输出交棒成文的共识清单。
2. **成文与注册（Skill：`to-spec` → MCP：`create_spec` / `transition_spec`）**
   - 触发：确认共识后，让 Agent 执行 `to-spec`。
   - 产出：生成 `.forge/specs/<slug>/spec.md`，调用 MCP 工具 `create_spec` 注册为 `draft`，再调用 `transition_spec` 送审为 `awaiting_approval`。
3. **人工审批 Spec（人工关口）**
   - 操作：在 **Forge Studio 桌面端**（概览 → 待裁决区或规格详情）审阅并直接点击批准，或由人类审阅后授权 Agent 调用 MCP 工具 `transition_spec(to="approved")` 推进为 `approved`。
4. **技术设计（Skill：`to-design`）**
   - 触发：Spec 批准后，让 Agent 执行 `to-design`。
   - 产出：主 Agent 按交付档位委派架构、评审、测试、界面等子代理产出设计文档，汇总至 `.forge/specs/<slug>/design/`。
5. **拆解任务（Skill：`to-tasks` → MCP：`add_tasks`）**
   - 触发：设计就绪后，让 Agent 执行 `to-tasks`。
   - 产出：将 Spec 的全部 Goal 与 AC 原子拆解，调用 MCP 工具 `add_tasks` 一次性提交任务批次。
6. **自动调度执行（Skill：`run-tasks` + `submit-task` → MCP：`claim_task` / `submit_task`）**
   - 触发：对 Agent 说「调度 `<slug>`」或「开跑」。
   - 过程：
     - 主 Agent 调用 MCP 工具 `claim_task` 领取任务并派发指定专家子代理；
     - 宿主 hook 自动向子代理注入工作纪律、任务简报与真实身份；
     - 子代理完成实现与验证后，按 `submit-task` 技能规范提交 `git commit` 并调用 MCP 工具 `submit_task` 结算；
     - 主 Agent 结束回合时，由 `Stop` hook 自动领取下一张任务继续推进，直至全部可领任务完成。
7. **交叉评审、复盘与收口（MCP：`review_task_ac` / `record_impl_checkpoint`）**
   - 触发：收到「没有可领取任务（`no_claimable_tasks`）」回执后自动进入。
   - 过程：
     - 主 Agent 并行派发 `architect`、`code-reviewer` 与 `ac-auditor` 三个子代理交叉评审；
     - 对照真实代码与测试证据逐张调用 MCP 工具 `review_task_ac` 对账判据（未达成则自动派生修复卡并重开修完）；
     - 结合评审意见与执行过程完成复盘；
     - 调用 MCP 工具 `record_impl_checkpoint(slug="<slug>", mark="retro-done")` 落库四项飞轮指标，Spec 自动流转为 `awaiting_acceptance`。
8. **人工验收（仅限人类操作）**
   - 操作：在 **Forge Studio 桌面端**（概览 → 待裁决区或规格详情页）核验 AC 证据与交付物后直接点击验收通过（或退回修改），将 Spec 从 `awaiting_acceptance` 推进为 `completed`（该边为人类专属操作，MCP 工具拒绝由 Agent 代为完成）。

---

## 五、卸载

如需从某个宿主移除 Forge 安装的资产与配置（保留用户原有配置与非受管文件）：

```bash
forge uninstall --agent claude --scope user
forge uninstall --agent agy    --scope user
forge uninstall --agent codex  --scope user
```

项目级卸载只需将 `--scope user` 改为 `--scope project` 并在目标项目根目录执行。

---

## 延伸阅读

- [功能详解与进阶指南](./guide.md)
- [架构总览](./architecture.md)
- [Codex 宿主适配说明](./codex.md)
- [Antigravity 宿主适配说明](./agy.md)
