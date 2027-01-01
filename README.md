# Forge Studio

**让 AI 编码从「一次性聊天」变成「可追踪、可验证、可接力」的工程研发中心。**

用 **Antigravity** 或 **Codex** 写代码时，对话一长就失忆、改完没有证据不敢合并、多工具无法接力？**Forge Studio** 用一个原生桌面控制台 + 统一的 `forge` 底座，把**规格、任务依赖、执行现场、交付证据与缺陷台账**全部留在本地应用里，尽量无人值守推进闭环。

### 3 分钟看懂 Forge Studio（操作与调度演示 · 内嵌中文字幕）

https://github.com/user-attachments/assets/86e71db7-c084-4cfd-bdb4-4e9282aa45bd

---

## 为什么选择 Forge Studio

```mermaid
flowchart LR
    human["你<br/>审批规格 · 裁决阻塞 · 终验交付"]
    ui["Forge Studio 桌面端<br/>概览待裁决 · 路线图透视 · 规格与证据 · Bug 台账"]
    subgraph hosts["你常用的 AI 编码工具（同一份状态）"]
        agy["Antigravity (agy)"]
        codex["Codex CLI / App"]
    end
    db[("本地状态库 forge.db<br/>规格 · 任务 · 证据 · 台账")]

    human -->|"可视化查看与拍板"| ui --> db
    agy & codex -->|"一次安装，无缝接力"| db
```

- **对话是一次性的，状态在应用里**
  - 今天在 Codex 里把需求聊透并立成 Spec，明天打开 Antigravity 也能一键恢复现场（`restore_context`）继续拆解和开发，换窗口、换模型、换工具都不丢进度。
- **Spec 驱动，先立约再动手**
  - 从探索共识（`grilling`）→ 生成规格（`to-spec`）→ **人工审批** → 技术设计（`to-design`）→ 逐条验收标准拆解（`to-tasks`）→ 自动调度执行（`run-tasks`），每个任务都锚定明确的验收条件（AC）。
- **程序守门与证据复核，不靠「自觉」**
  - 子代理提交任务时必须逐条汇报 AC 结果并附真实证据（测试结果、截图、日志与 `commit_hash`）；UI 或对外接口受限时可显式登记 `evidence_debt`，系统会自动派生补测任务，不让问题被悄悄跳过。
  - 所有任务完成后，自动进入三方交叉评审（`architect` 架构 / `code-reviewer` 代码 / `ac-auditor` AC 逐条核销）与复盘，最后由**人类在 Studio UI 中亲自终验**。
- **阻塞自动处置，尽量无人值守**
  - 执行遇阻时自动由 `triage-analyst` 诊断根因并派生修复或拆解任务，**尽量做到全流程无人值守连续推进**；仅在确实需要人类拍板或连续多次未解时才升级到 Studio 待裁决区。
- **一次安装，多宿主协同，资源可扩展**
  - 一条 `forge install` 命令，即可把 **7 项核心技能**、**20 位专家角色**与自动化调度 Hooks 同步配置到 Antigravity 与 Codex（TUI 与桌面 App 共用），且不破坏你原有的个人配置；在 Studio UI 中也可**自行新建，或通过输入 URL（如 GitHub 链接）/ 本地文件导入所需的 Skill、专家、Hook 与 MCP**。

---

## Forge Studio 桌面端一览

打开 Forge Studio，你可以直观掌控每个项目的全貌，无需在命令行里翻找日志：

- **概览（项目指挥台）**：在一个页面看清 KPI 指标、当前正在运行的工人与尝试记录、实时工作时间线；所有**待你审批的 Spec、待终验的交付物、阻塞升级的任务**都会汇聚在「待裁决区」，点一下即可拍板；右栏原生支持多 `git worktree` 并行推进与管理（同步提供 `forge worktree` CLI/API）。
- **路线图透视**：从 `Roadmap → Milestone → Spec → Task` 四列联动展开，鼠标悬浮即可高亮上下游血缘关系。
- **规格详情（4 种视图）**：随时切换 **AC ↔ Task 连线**、**Goal 与 AC 证据**、**任务 DAG**、**任务泳道**，每一条需求有没有代码和证据支撑一目了然。
- **Bug 台账**：用状态分布图、复发链比例和错误类型排行，帮你一眼识别反复出现的同类缺陷。
- **Agent 资源中心**：集中管理**技能、专家、MCP、Hooks 与宿主集成**，支持按需**自行新建，或输入 URL（如 GitHub 等来源）/ 本地文件导入**自己的 Skill 与专家。

---

## 3 分钟快速上手

1. **安装 Forge Studio 与 CLI**
   - 前往 GitHub Releases 下载对应系统安装包（macOS `.dmg` / Linux `.deb` / Windows `.zip`，桌面端已内置 `forge` CLI），或使用源码安装 CLI：
     ```bash
     cargo install --path crates/forge-cli --locked
     ```
2. **接入你的 AI 编码工具**
   ```bash
   forge install --agent agy      # Antigravity (CLI / App)
   forge install --agent codex    # Codex (CLI / App)
   ```
3. **开始第一个 Spec 闭环**
   - 打开 **Forge Studio** 桌面端选中你的项目；
   - 在任意已安装的 Agent 会话里输入 `/grilling` 探讨需求 → `/to-spec` 生成规格 → 在 Studio UI 点「批准」→ 让 Agent 自动拆解并说「调度 `<slug>`」开跑！

---

## 文档导航

- **[Quick Start（快速上手）](./.forge/docs/quick-start.md)**：安装、三宿主首次确认、启动桌面端与 8 步全生命周期最短路径。
- **[功能详解与进阶指南](./.forge/docs/guide.md)**：Spec 驱动与证据复核哲学、Studio UI 全页功能与快捷键、事件驱动调度流程图、7 项技能与 20 位专家清单、多宿主落点与 `FORGE_HOME` 共库说明。
- **开发者与维护者文档**：[架构原则与模块边界](./.forge/docs/architecture.md) · [打包与发布指南](./.forge/docs/packaging.md) · [Codex 适配](./.forge/docs/codex.md) · [Antigravity 适配](./.forge/docs/agy.md)
