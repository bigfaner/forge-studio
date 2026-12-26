# 项目域 v5 交互收口：Commit 摘要缓存、全实体流转与返回栈、AC 依据与视频、左树搜索与 Worktree

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> T["项目导航左树: 实时搜索 slug/title · 展示 M{seq} 与真实待裁决数"]
  U --> O["项目概览: 活跃规格 / 待评审+待验收+阻塞 · 右栏 Worktree 与 .forge/ 目录"]
  U --> S["Spec 详情 AC 证据: Worker 完成依据 + 视频元数据卡(唤起系统播放器)/截图/日志/报告"]
  U --> B["全应用 Bug/Task/Commit 闭环: 悬浮看 commit message · 短哈希展开流转 · 返回栈 ← 退回"]
  U --> E["只读设置页与知识库静默占位"]
```

**根本需求界定**：作为 `studio-v5-ui-overhaul` **Wave 3（项目域单源收口与 v5 交互补齐）**，单源承接终版交互原型 `.forge/specs/forge-studio/design/prototype/studio-v5.html` 在项目域新增的全部内核读面、依赖倒置公共模块与交互闭环——`CommitDetail` 完整 commit message 与轻量批量摘要缓存、弹窗返回栈 `dialog_stack.rs`、支持 `≥7` 位短哈希自动展开的 `resolve_bug` UI 流转写径、Task 人工流转子集、`ac_projection` 穿透 `ac_results[].evidence` 与视频实证卡片预览、左树实时搜索、Git Worktree 同步读面及只读设置页。

**意图**：`enhancement`。严守领域内核同步约束与 `common/` 零逆向依赖门禁，杜绝跨页复制实现。

**前置与衔接**：

- `bug-paydown-5`（Wave 1）：已定型主题与任务/AC 单源词表、`doc-md` 满宽、`evidence.rs` 去源码芯片与门禁汉化、`commit_detail_dialog` 短哈希防崩。
- `bug-paydown-6`（Wave 2a）与 `forge-ui-layering-read-paths`（Wave 2b）：已落地 2 栏最大法则、共享 `common/widgets/bug_row.rs` 及 `common/` 零逆向依赖防线。
- `studio-keyboard-ergonomics`（Wave 5）：复用本批 `dialog_stack` 的 `try_pop()` 接口实现全局分层 `Esc`，并在命令面板索引本批新增的「设置」页。
- 与 **Wave 4** 若并行推进：后合并方负责 `pages.rs` / `shell.rs` 的 `PageId::Settings` 与侧栏单测对账。

**边界**：

- 不触及 Agent 域五分段与 `forge-agents`（归 Wave 4）。
- 不新增数据库表结构迁移（`task_settlements.ac_results_json`、`bugs`、`roadmaps.brief` 均已落库）。

## 方案

### 1. Commit 完整 Message 与轻量批量摘要缓存（依赖倒置 `common/commit_cache.rs`）

- **内核同步读面**：`crates/forge-project/src/lib.rs` 根 re-export `CommandRunner`；修改 `commit_detail.rs` `commit_meta_args` 格式串使 `CommitDetail` 携带完整 `message`（`subject` + 多行 `body`），零额外子进程；新增同步函数 `read_commit_summaries(runner, root, worktree, hashes)` 采用控制字符分隔符（`\x1f` / `\x1e`）经单次 `git show -s --no-patch` 批量读取多提交 `hash / author / time / subject / body`（兼容含空行与特殊字符的多行正文）。
- **依赖倒置 UI 缓存**：`crates/forge-ui/src/common/commit_cache.rs` 仅定义纯内存缓存 `CommitMetaCache` 与窄加载 trait `CommitSummaryLoader`（零 `studio_read` / `pages` 引用），由 `studio_read.rs` 按项目 `project_root` 实现并在 `shell.rs` 挂载；页面加载列表后后台预热一次，全应用 `commit_pill` 经 `gpui-kit` `Tooltip::element` O(1) 渲染 `commit hash / author / time / commit message`（未就绪或非 git 目录回退完整 hash），`commit_detail_dialog` 在元信息行与 Diff 之间渲染独立的 commit message 区块。

### 2. 弹窗返回栈、短哈希展开的 Bug 流转与 Task 人工流转子集

- **纯闭包弹窗返回栈**：`crates/forge-ui/src/common/dialog_stack.rs` 仅持有重开上一层弹窗的纯闭包帧栈（零 `SharedReader` / `DecisionWrite` / `NavTarget` 依赖）并暴露 `try_pop()` 供 `←` 返回按钮、取消钮与 Wave 5 分层 `Esc` 共用；从列表直达时栈为空、不显 `←`。
- **支持短哈希展开的 Bug 流转**：`StudioDecisionFaces` 增显式测试注入构造入口 `decision_faces_at(forge_root, runner, clock)` 并按目标 `project_root` 传 `git_cwd`；`bug_transition_dialog`（只收回调闭包）支持 `fixed`（允许输入 **≥7 位短哈希** + 修复说明，后台写径先在 `project_root` 经注入的 `CommandRunner` 执行 `git rev-parse --verify <hash>^{commit}` 解析为 40 位完整 SHA 后再调内核 `BugService::resolve_bug`，解析失败当场报错零落库）、`unresolved`（原因）与 `closed`（关闭类型+说明）；概览、里程碑、规格、台账与 Bug 详情弹窗的 `待修复 ▾` 统一唤起该框，非 `open` 终态渲染静态胶囊。
- **Task 人工流转子集与全实体后台写径**：UI 侧明确暴露 `pending / suspended / interrupted` 人工目标态子集，终态按 `TaskStatus::is_terminal()`（`Completed / Skipped / Rejected`）渲染静态胶囊；因内核 `forge_task::transition::transition_human` 强制非空 `reason`，`Switchable` 免填边由 `studio_read` 适配层填充默认审计原因 `"人工切换"`；Roadmap / Milestone / Spec / Task / Bug 状态写径全部走 `cx.background_spawn` 且严格取内核状态机合法边表（不伪造 `InProgress -> Completed` 跨级假边）。Task 详情弹窗内提交哈希改为可点带悬浮的 `commit_pill` 并接入返回栈。

### 3. AC 证据 Worker 完成依据穿透与视频实证元数据卡片

- **读面穿透**：`crates/forge-dispatch/src/studio_read/ac_projection.rs` 反序列化 `task_settlements.ac_results_json` 时保留 `evidence: Option<String>` 透传至 `AcTaskRef`。
- **展示与视频预览**：`spec_detail/evidence.rs` 在每条 AC 下渲染带 `依据` 标签的完成依据行（空依据不占位）；产物分类将 `.mp4/.webm/.mov` 识别为 `Video`（按 `视频 → 截图 → 日志 / 报告` 排序）；点击证据芯片打开全宽实证预览弹窗（顶部显路径、多条前后切换与 `Worker 依据`），其中 `Video` 渲染**结构化元数据占位卡**（图标、文件名、大小、修改时间、相对路径）+「系统播放器打开」与「打开所属文件夹」按钮（复用 `common/opener.rs` 同构的可注入 `FileOpener` 缝，不引入视频解码库，测试期零外部窗口弹出）。

### 4. 左树搜索、同步 Worktree 读面、五处待裁决单源与只读设置页

- **左树实时搜索与字段对齐**：`TreeRailState` 顶部增实时搜索框（按 `slug` / `title` 匹配并自动展开命中分支）；补齐 Roadmap `title`+状态点、Milestone `M{seq} · title`、Spec `title` tooltip；空「独立 Spec」不占位，0 计数不显多余数字；左树待裁决数改读内核 `tree.pending_count`。
- **五处待裁决单源对齐**：将 `awaiting_approval`（待评审）与待裁决 `reason` 副行纳入 `forge-spec` / `forge-dispatch::pending` 公共单源，保证顶栏项目点、底栏、左树 `tree.pending_count`、概览 KPI 与待裁决列表五处口径严格一致；概览 KPI 第 2 格补齐「活跃规格」计数。
- **同步 Worktree 读面与容错**：`crates/forge-project/src/git.rs` 新增**同步函数** `list_worktree_entries(runner: &dyn CommandRunner, project_root: &Path)`（对 `prunable`/已删子目录容错降级而不拖垮整卡）；`config.rs` 经 `background_spawn` 渲染概览右栏「Worktree」卡片，并将 `.forge/` 缺失目录提示改为行内可见的「`目录尚未生成`」。
- **Roadmap / Milestone / Bug 搜索细节与设置页**：`RoadmapHead` 补读 `brief` 在透视页头展示；里程碑页补「查看 Roadmap ›」与中文列头 `AC / 关联 Spec`；`forge-project/src/repos.rs` `BUG_SEARCH_COLUMNS` 补 `id` 与 `commit_hash` 并修尾列 `ESCAPE '\\'`；新增 `crates/forge-ui/src/pages/settings.rs`（只读环境信息与快捷键表，经 `common/widgets/` 预设装配）及一级侧栏「知识库（规划中，`disabled` 静默态不弹诱饵 toast）」「设置」入口。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-project/src/{commit_detail,git,repos,lib}.rs` | 改 | 根导出 `CommandRunner`；`CommitDetail` 补 `message`；新增同步 `read_commit_summaries`（控制字符分隔）与同步 `list_worktree_entries`（含坏目录容错）；`BUG_SEARCH_COLUMNS` 补 `id`/`commit_hash` 与尾列 `ESCAPE '\\'` |
| `crates/forge-spec/src/`、`crates/forge-dispatch/src/{pending.rs,studio_read/{ac_projection,roadmap,overview,tree,shell,types}.rs}` | 改 | `ac_projection` 穿透 `ac_results[].evidence`；`awaiting_approval` 与 `reason` 纳入 `pending` 单源；`RoadmapHead` 补 `brief`；`SpecNode` 补 `title`；概览补 `active_specs` |
| `crates/forge-ui/src/common/{commit_cache,dialog_stack}.rs`（新）、`common/{opener,dialogs}.rs`、`common/widgets/{tag,task_detail,bug_row}.rs` | 新建/改 | 依赖倒置 `CommitMetaCache` + `CommitSummaryLoader`、纯闭包 `dialog_stack`、`FileOpener` 注入缝、`bug_transition_dialog`、完整 `commit_detail_dialog`、`commit_pill` `Tooltip::element`、实证预览弹窗（含视频元数据卡）、Task 详情可点 `commit_pill` |
| `crates/forge-ui/src/studio_read.rs`、`common/wire.rs`、`pages/project/{tree_source,config,overview,roadmap_xray,milestone,ledger}.rs`、`spec_detail/{evidence,docs,page_head,dialogs}.rs` | 改 | `decision_faces_at` 测试注入缝与 `project_root` `git_cwd`；短哈希 `rev-parse` 展开 + `resolve_bug` 与 Task 人工子集（免填边默认 `"人工切换"`）后台写径；左树搜索；概览 Worktree 卡片与目录可见缺失提示；AC 依据行与视频分类；Milestone `查看 Roadmap ›` 与中文列头；终态静态胶囊 |
| `crates/forge-ui/src/pages/settings.rs`（新）、`pages.rs`、`shell.rs` | 新建/改 | 只读设置页与一级侧栏「知识库（规划中，`disabled` 静默）」「设置」入口 |

## tiers 交付档位

- `ui`：富悬浮 tooltip、提交详情 message 盒、弹窗返回按钮、Bug 流转弹窗、AC 依据行与视频元数据预览弹窗、左树搜索、Worktree 卡片、只读设置页。
- `internal-api`：同步 `CommitDetail.message` / `read_commit_summaries` / `list_worktree_entries`、`ac_projection` 穿透、短哈希展开 + `resolve_bug` / Task 后台写径（含可注入 `CommandRunner`/`forge_root`）、五处待裁决单源、`RoadmapHead.brief`、Bug 搜索列扩展。
- `function`：`dialog_stack` 压栈/退栈状态机、左树过滤匹配展开与证据扩展名四分类纯函数单测。

## Goals 与 AC

### Goal 1 Commit 完整 Message、批量摘要缓存与富悬浮 Tooltip

- `forge-project` 根导出 `CommandRunner`，`CommitDetail` 包含完整 `message`（subject 与多行 body）且不增加单提交查询的 git 子进程数。〔internal-api〕
- `forge-project` 提供同步批量读面 `read_commit_summaries`，采用控制字符分隔符经单次 git 调用读取多条含多行空行正文的 `hash / author / time / subject / body`。〔internal-api〕
- `common/commit_cache.rs` 通过窄加载接口解耦 `studio_read`，按 `(project_key, hash)` 后台预热并缓存提交摘要，UI 渲染路径 O(1) 读内存零同步子进程。〔internal-api〕
- `commit_detail_dialog` 在元信息行与 Diff 之间完整展示 commit message（标题与多行正文）。〔ui〕
- 全应用 `commit_pill` 经 `gpui-kit` `Tooltip::element` 展示 `commit hash / author / time / commit message`（未就绪或非 git 仓库优雅回退完整 hash）。〔ui〕

### Goal 2 弹窗返回栈、短哈希 Bug 流转与 Task 人工流转子集

- `common/dialog_stack.rs` 以纯闭包帧栈支持从 Bug / Task 详情压栈打开提交详情或状态流转弹窗，左上显示 `←` 返回按钮，点返回/取消退回原详情弹窗；从列表直达时无返回按钮。〔ui〕
- `StudioDecisionFaces` 支持测试注入 `forge_root` 与 `CommandRunner` 并按目标 `project_root` 执行 git；`bug_transition_dialog` 支持 `fixed`（允许输入 ≥7 位短哈希，后台经 `git rev-parse --verify` 展开为 40 位 SHA 后调 `BugService::resolve_bug`，非法哈希报错零落库）、`unresolved` 与 `closed` 三分支。〔internal-api〕
- 概览、里程碑、规格、台账与 Bug 详情弹窗中的 `待修复 ▾` 胶囊统一唤起 `bug_transition_dialog`，非 `open` 态渲染静态胶囊。〔ui〕
- Task 流转暴露 `pending / suspended / interrupted` 人工目标态子集（`Switchable` 免填边自动填入非空默认审计原因满足内核 `ReasonRequired`，终态按 `is_terminal()` 渲染静态胶囊），Roadmap / Milestone / Spec / Task / Bug 状态写径全部走 `background_spawn` 并严格遵守内核状态机边表。〔internal-api〕
- Task 详情弹窗内的提交哈希渲染为可点带悬浮 tooltip 的 `commit_pill` 并接入返回栈。〔ui〕

### Goal 3 AC 证据 Worker 完成依据穿透与视频实证预览

- `forge-dispatch::studio_read::ac_projection` 从 `task_settlements.ac_results_json` 完整透传每条 AC 的 `evidence` 字段至 `AcTaskRef`。〔internal-api〕
- `spec_detail/evidence.rs` 在每条 AC 下渲染带「`依据`」标签的 Worker 完成依据行（空依据不渲染占位）。〔ui〕
- 证据分类识别 `.mp4/.webm/.mov` 为 `Video`（按 `视频 → 截图 → 日志 / 报告` 排序）；实证预览弹窗顶部展示路径、`Worker 依据` 与多条切换，对 `Video` 渲染结构化元数据卡 + 经可注入 `FileOpener` 唤起的「系统播放器打开 / 打开所属目录」按钮（测试期零外部窗口弹出）。〔ui〕
- `dialog_stack` 压栈/退栈状态机、左树搜索过滤展开与证据扩展名四分类逻辑由纯函数单元测试钉住。〔function〕

### Goal 4 左树搜索、同步 Worktree 读面、待裁决单源与只读设置页

- 项目导航左树顶部提供实时搜索过滤框（按 `slug` / `title` 过滤并自动展开命中分支），Roadmap 显 `title`+状态点、Milestone 显 `M{seq} · title`、Spec 悬停显 `title`、空「独立 Spec」不占位。〔ui〕
- `awaiting_approval`（待评审）与 `reason` 副行纳入 `forge-spec` / `forge-dispatch::pending` 公共单源，顶栏项目点、底栏、左树 `tree.pending_count`、概览 KPI 与待裁决列表五处计数一致；概览 KPI 补齐「活跃规格」计数。〔internal-api〕
- `forge-project::list_worktree_entries` 同步枚举项目所有 Git worktree 及 dirty 状态（对失效 `prunable` 子目录容错降级），概览右栏后台渲染「Worktree」卡片并将 `.forge/` 缺失目录行内可见标为「`目录尚未生成`」。〔internal-api〕
- `RoadmapHead` 补读 `brief` 在透视页头展示；里程碑页补「查看 Roadmap ›」与中文列头 `AC / 关联 Spec`；Bug 搜索列补 `id` 与 `commit_hash` 并修复 `repos.rs` 尾列 `ESCAPE '\\'`。〔internal-api〕
- 新增只读设置页展示共享库路径、主题、默认窗口尺寸与快捷键速查，一级侧栏补 `disabled` 静默态「知识库（规划中）」（不弹诱饵 toast）与底部「设置」入口。〔ui〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`；终版原型见 `.forge/specs/forge-studio/design/prototype/studio-v5.html`。
