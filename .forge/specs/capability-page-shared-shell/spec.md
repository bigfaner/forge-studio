# 能力四页共用壳：左列表 + 右详情，列表项与详情框架统一

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> L["左：列表<br/>名称 · 描述 · 启用 · 内置/自定义"]
  L --> R["右：详情<br/>标题头（名称 · 启用 · 动作）→ 页签内容 → Agent 预览"]
  R --> S["选 Agent<br/>技能/专家：Agent 渲染 · Hook：JSON 预览 · MCP：登记形态与命令"]
```

**根本需求界定**：技能、专家、Hook、MCP 四页是同一类管理页，共用一个页面壳——左侧正本列表、右侧详情；列表项结构统一，详情框架统一，详情里按 Agent 预览该 Agent 上的形态。四页只差正文与预览的内容实现，除非必要不对列表项与详情做个性化展示。

**意图**：`refactor` + `enhancement`。技能/专家页已是左列表 + 右详情但两页各自实现；Hooks 页是三栏加浮动面板；MCP 页左栏列的是 Agent 而不是正本条目。`architecture-reviewer` 把技能/专家页的删除弹窗、note 面板、编辑条列为高成本重复簇，用户裁决独立成 spec，并把 Hook/MCP 页一并对齐到同一壳。

**前置与衔接**：

- `capability-scope-consolidation`（草稿）：四页去掉作用范围与安装状态，安装只在 Agent 集成页。本 spec 在其之后做，列表项不含安装状态。
- `studio-hooks-manage` / `studio-mcp-manage`（草稿）：自定义 Hook / MCP 的正本管理与详情头动作，落在各自页面的详情标题头动作区。
- `bug-paydown-5` G1 的标签列与弹窗令牌与本 spec 的详情标题头尺寸共用同一套常量。

**边界**：

- 不改 Agent 集成页。
- 不定义各页正文与预览的内容实现，只定框架与插槽。
- 各页详情页签按现有形态保留（技能/专家：源文 / Markdown 预览 / Agent 渲染），不强求页签数量一致。

## 方案

**页面壳**：左列表栏 + 右详情栏的共用件，放 `common/widgets/capability_shell.rs`；页面只提供数据、列表项构造与详情内容插槽。

**列表项模板**（四页统一）：名称、一句话描述、启用开关、来源标识（「内置」或「自定义」）。内置条目无启用开关时该位留空，不换其它控件。

**详情框架**（四页统一）：标题头（名称、启用开关、动作按钮区）→ 页签行 → 内容区。标题头与页签行由壳渲染，页签集合与内容由页面传入。

**Agent 预览**：四页共用的 Agent 选择件；选中后在页签内容区显示该 Agent 的形态——技能/专家为渲染结果，Hook 为 JSON 配置片段与字段说明，MCP 为登记形态、条目预览与手工登记命令。

**Hooks 页**：三栏与浮动说明面板收为两栏；事件、匹配器、命令进详情正文，字段说明进 Agent 预览。

**MCP 页**：左列表改为 MCP 正本条目（内置 `forge` 服务与自定义）；Agent 选择移入详情的预览区。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/common/widgets/capability_shell.rs`（新） | 新建 | 页面壳：列表栏、详情框架（标题头 + 页签行 + 内容插槽）、Agent 选择件、列表项模板 |
| `crates/forge-ui/src/common/widgets/detail.rs` | 改 | 详情标题头改调壳的标题头 |
| `crates/forge-ui/src/skills_page.rs`、`experts_page.rs` | 改 | 列表栏与详情栏容器改调壳；列表项改用统一模板；删除弹窗、note 面板、编辑条抽为壳的对话框族（安装弹窗已由 capability-scope-consolidation 移出四页，不在抽取范围） |
| `crates/forge-ui/src/hooks_page.rs` | 改 | 三栏 → 两栏；中栏内容与浮动面板并入详情 |
| `crates/forge-ui/src/mcp_page.rs` | 改 | 左列表改为正本条目；Agent 清单并入详情预览区 |
| `crates/forge-ui/tests/visual/scenarios/{skills,experts,hooks,mcp}.rs` | 改 | 布局与锚点随壳更新；新增四页同构取证（列表项结构、详情框架、Agent 预览切换） |
| `.forge/specs/forge-studio/design/ui-design.md` | 改 | §4.13–§4.16 写明共用壳、统一列表项与详情框架 |

**复用核销**：技能/专家页现有列表与详情的容器布局即目标形态，壳从中抽取而非新造。左栏宽度取技能/专家页现有的 340px 可拖拽；Hooks/MCP 页现有的 285 固定常量随之退役。Agent 选择复用 Hooks 页现有 Select。

**抽壳前的现状分歧**（壳要吸收的差异，不是新造的理由）：

- 左栏：技能/专家 340 可拖拽，Hooks/MCP 285 固定。
- 详情头：技能/专家是名称 + 逐 Agent 状态徽标 + 编辑 / 安装 / 删除；Hooks 是入口下拉 + 状态胶囊；MCP 是标题 + 徽标内联。安装动作与状态徽标由 `capability-scope-consolidation` 先移除，壳再统一为「名称 · 启用 · 动作区」。
- 详情骨架：技能页带可拖拽文件树，专家页平铺滚动，Hooks 详情加预览两段，MCP 限宽滚动。文件树留在技能页自己的内容插槽里。
- 列表行语义：技能/专家行是能力条目；Hooks/MCP 行现在是 Agent 卡片，MCP 要改正本条目，属重写不是抽取。
- 状态与事件：四页各有一套 State / Event，技能页多出文件树与查看文件事件。壳的列表项模板只依赖统一的条目视图，页面事件留在页面。
- 技能页仍持有 catalog 助手的本地副本（草稿模板、frontmatter 名称、安装选择、合并状态、名称校验），专家页已改用 catalog 版；抽壳时一并收敛。
- 技能/专家两页约二十个成对私有件（写径作业与结果类型、落点根、逐 Agent 结果 toast、删除目标行、对话框装配）是重复主体，不只是容器。

**约束**：`forge-ui-page-no-cross-import`——壳放 `common/widgets/`，页面不互 import；读走后台 Task（装配期一次，切口径/切 Agent 只换内存数据）。

## tiers 交付档位

- `ui`：四页布局、列表项、详情框架、Agent 预览。
- `chore`：壳抽取与页面去重、弹窗族下沉。
- `docs`：`ui-design.md` 四页一节。

## Goals 与 AC

### Goal 1 共用壳

- 四页共用同一个页面壳组件，壳位于 common/widgets/。〔chore〕
- 四页页面文件中不再各自实现列表栏与详情栏容器。〔chore〕
- 技能页与专家页的删除对话框、note 面板、编辑条为同一份共用实现。〔chore〕
- 技能页不再持有 catalog 已有函数的本地副本。〔chore〕
- 技能页与专家页的写径作业类型、逐 Agent 结果 toast、落点推导、删除目标行为同一份共用实现。〔chore〕

### Goal 2 列表项统一

- 四页列表项结构相同：名称、一句话描述、启用开关、来源标识。〔ui〕
- 内置条目的来源标识显示「内置」。〔ui〕
- 自定义条目的来源标识显示「自定义」。〔ui〕
- 四页列表项不显示安装状态。〔ui〕
- 四页左栏初始宽度一致（340px）且可拖拽调整，列表首项顶对齐。〔ui〕

### Goal 3 详情框架

- 四页详情标题头结构相同：名称、启用开关、动作按钮区。〔ui〕
- 四页详情的页签行由壳渲染，页签集合由页面传入。〔ui〕
- 技能页与专家页详情保留「源文」「Markdown 预览」「Agent 渲染」三个页签。〔ui〕
- 技能页的文件树区属于页面内容插槽，不进壳。〔ui〕
- 详情标题头渲染路径不克隆整条目。〔chore〕

### Goal 4 Agent 预览

- 四页的 Agent 选择为同一共用件。〔ui〕
- 技能页切换 Agent 后「Agent 渲染」页签显示该 Agent 的渲染结果。〔ui〕
- Hooks 页切换 Agent 后预览区显示该 Agent 的 JSON 配置片段与字段说明。〔ui〕
- MCP 页切换 Agent 后预览区显示该 Agent 的登记形态与手工登记命令。〔ui〕

### Goal 5 Hooks 与 MCP 页对齐

- Hooks 页为左列表与右详情两栏，不再有浮动说明面板。〔ui〕
- Hooks 页详情正文显示所选入口的事件、匹配器与命令。〔ui〕
- MCP 页左列表为 MCP 正本条目。〔ui〕
- MCP 页详情显示所选条目的登记描述。〔ui〕

### Goal 6 设计文档同步

- ui-design.md §4.13 与 §4.14 写明专家页与技能页使用共用壳、统一列表项与详情框架。〔docs〕
- ui-design.md §4.15 写明 Hooks 页为两栏并使用共用壳。〔docs〕
- ui-design.md §4.16 写明 MCP 页左列表为正本条目并使用共用壳。〔docs〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`（旅程 A ①的壳、列表项、详情框架、Agent 预览）；页面布局以 `.forge/specs/forge-studio/design/ui-design.md` 为正本。
