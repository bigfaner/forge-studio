# 能力作用域收口：四页只管正本，Agent 集成页统一安装与外部能力纳管

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> C["技能 / 专家 / Hook / MCP 四页<br/>只管正本与预览 · 无作用范围"]
  C --> I["Agent 集成页<br/>三段开关 生效 / 用户级 / 项目级"]
  I --> R["每行：状态 + 来源 chip（项目级 / 用户级）"]
  I --> A["行内安装 / 更新 / 卸载 · 批量 · 整体安装（选落点）"]
  I --> X["外部行：Agent 目录里应用不认识的能力"]
  X -->|"技能 / 专家"| M["纳管：复制为正本（可改名）"]
  X -->|"Hook / MCP"| V["只展示 · 纳管归 hooks-manage / mcp-manage"]
```

**根本需求界定**：作用范围只在把能力装到某个 Agent 时才有意义。四页（技能、专家、Hook、MCP）是正本与内置定义的管理面，不带作用范围；Agent 集成页是唯一有作用范围的页面，安装时选用户级或项目级，并把 Agent 目录里应用之外、但符合该 Agent 规范的能力找出来，可纳管。

**意图**：`enhancement`。`capability-scope` 给五页都加了三段开关与按口径徽标，实现后用户发现四页的开关是噪音：当前项目名左上角已有，安装状态散在四页反而看不全。本 spec 把作用范围收口到 Agent 集成页，四页回到「只管正本」，并补上外部能力的发现与纳管。

**前置与衔接**：

- `capability-scope`（已实现）：内核两级摘要、按落点安装卸载、删除级联、toast 与跳转、`catalog::merge_status`、`InstallTargetPick`——全部保留，供集成页使用。
- `studio-integration-item-actions`（待审批）：集成页行级安装 / 更新 / 卸载、批量、外部行卸载、卡片徽标、表格行按页头口径取根。本 spec 只补它没定义的三件：来源 chip 常显与按视图过滤、外部 Hook / MCP 行的发现展示、外部技能 / 专家行的纳管。两者对集成页的改动在同一张表上，拆解时合并排序。

**边界**：

- Hook 与 MCP 的纳管不做（归 `studio-hooks-manage` / `studio-mcp-manage`，它们定义自定义 Hook / MCP 的正本模型）。
- 纳管只复制为用户级正本；正本没有项目级。
- 不做可回看的纳管记录；结果只有 toast。

## 方案

**正本页**：技能、专家、Hook、MCP 四页。都是管理页：管正本与内置定义，不显示任何 Agent 的安装或登记状态，没有安装、登记、卸载入口。

**外部能力**：所选 Agent 的落点目录（或配置文件）里，既不在内置名单也不在自定义名单的条目。

**纳管**：把一个外部技能或专家复制为用户级正本；原位置文件不动。

### 四页

| 页 | 列表 / 左栏 | 详情 / 右栏 | 详情头动作 |
|---|---|---|---|
| 技能 | 名称、触发条件一句话、启用开关 | 正文、短桩预览、适配表渲染预览 | 编辑、删除、启用开关 |
| 专家 | 名称、职责一句话、启用开关 | 档案正文 | 编辑、删除、启用开关 |
| Hook | hook 入口清单（按事件分组） | 选 Agent 的 JSON 配置片段预览与字段说明 | 自定义 hook 的新建、编辑、删除、启用（由 `studio-hooks-manage` 实现）；无安装 |
| MCP | forge 服务定义 | 选 Agent 的登记形态、条目预览与手工登记命令 | 自定义 MCP 的新建、编辑、删除、启用（由 `studio-mcp-manage` 实现）；无登记 |

- 四页页头没有三段开关；详情头没有 Agent 徽标、没有内容摘要哈希。
- Hook / MCP 页的管理能力指正本管理（自定义条目的新建、编辑、删除、启用），由 `studio-hooks-manage` / `studio-mcp-manage` 定义并落在各自页面；本 spec 不移除、不实现。这两个草稿里的「按单项安装 / 登记」改由 Agent 集成页承接，不在 Hook / MCP 页做。
- 删除自定义技能或专家仍级联卸载用户级与所有已登记项目的落点（`capability-scope` 已实现），这是四页唯一的写径之一。
- MCP 页的预览按所选 Agent 的用户级登记形态渲染（登记形态由 Agent 决定，不随项目变）。

### Agent 集成页

- 保留页头三段开关；开关下方不显示项目名（当前项目只在左上角选择器显示）。
- **来源 chip**：每行常显来源，取值「项目级」或「用户级」。生效视图显示实际生效那一份的层级；用户级视图显示「用户级」；项目级视图下项目级已装显示「项目级」，项目级未装而用户级已装显示「用户级」。两级都未装的行不显示 chip（状态列已写「未安装」）。
- **按视图过滤**：用户级视图只显示用户级已装的行；项目级视图显示项目级已装或用户级已装的行；生效视图显示全部行。
- **过滤与动作**：行内与批量动作只作用于当前视图可见的行；被过滤掉的行不执行，也不计入执行数与跳过数。
- 行级安装 / 更新 / 卸载、批量、整体安装与落点选择由 `studio-integration-item-actions` 交付。
- **外部行**：以「外部」来源标识显示在所属 Agent 下，四类能力都有：技能与专家来自落点目录扫描（用户级与当前项目级各扫一次，按视图显示对应层级），既不在内置名单也不在自定义名单的才算外部；Hook 来自该 Agent 配置里非 Forge 托管的 hook 条目；MCP 来自该 Agent 配置里非 `forge` 服务的条目。这两类条目的枚举由 `forge-agents` 提供读面，应用不自行解析 Agent 配置。
- **纳管动作**：只在外部技能行与外部专家行上。确认框含名称输入（默认原名）；确认后复制为用户级正本，成功弹一条 toast。正本已有同名、或名称不合法时拒绝并提示。来源目录名与其内文件声明的名称不一致不构成拒绝，正本名称以确认框输入为准。纳管后该行状态按盘上比对重新判定（技能通常立即「已安装」；专家正本渲染会补 frontmatter，可能显「待更新」，用户点「更新」即覆盖）。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/skills_page.rs` | 改 | 移除页头 `scope_bar`、按口径徽标、安装对话框、卸载确认；保留编辑、删除（级联）、启用 |
| `crates/forge-ui/src/experts_page.rs` | 改 | 同技能页 |
| `crates/forge-ui/src/hooks_page.rs` | 改 | 移除 `scope_bar` 与安装状态徽标；保留 Agent 选择与 JSON 预览 |
| `crates/forge-ui/src/mcp_page.rs` | 改 | 移除 `scope_bar` 与登记状态徽标；预览固定按用户级形态 |
| `crates/forge-ui/src/common/widgets/detail.rs` | 改 | 详情头移除「安装到 Agent」「卸载」、Agent 徽标与 `sha` 摘要行；安装回调由必选参数改为可选 |
| `crates/forge-ui/src/common/widgets/scope.rs` | 改 | `scope_bar` 去掉项目名副标签；`scope_choice_row` / `project_select` / `target_path_rows` 保留 |
| `crates/forge-ui/src/catalog.rs` | 改 | `external_skills` / `external_experts` 增作用域参数并排除自定义名单；`external_hooks` / `external_mcp` 改调 `forge-agents` 的条目枚举；`adopt_external(kind, agent, name, new_name)` 把落点条目复制为用户级正本；合并状态带来源层级供 chip |
| `crates/forge-agents/src/hooks_config.rs` 与 MCP 配置模块 | 改 | 新增只读枚举：Agent 配置里的全部 hook 条目、全部 MCP 服务条目；不改安装与卸载语义 |
| `crates/forge-ui/src/integration_page.rs` | 改 | 行增来源 chip 列；按视图过滤；外部 Hook / MCP 行；纳管动作与确认框 |
| `crates/forge-ui/tests/visual/scenarios/{skills,experts,hooks,mcp,scope_bar,integration}.rs` | 改 | 删除四页开关 / 徽标 / 对话框场景；`scope_bar` 收窄到集成页；新增 chip、过滤、外部行、纳管场景 |
| `.forge/specs/forge-studio/design/ui-design.md` | 改 | §4.13–§4.16 回到只管正本；§4.21 补来源 chip、过滤、外部能力发现与纳管；§5「用户级」徽标词汇改为集成页来源 chip |

**不改**：`forge-agents` 的安装、卸载与两级摘要语义（含 `skill_view` / `expert_view` 作用域参数）、gpui-kit。`forge-agents` 只新增上面两处只读枚举：现有 `hooks_config::installed_entries` 只遍历 Forge 自有入口，`mcp_view` 没有条目清单，都给不出外部条目。

**复用核销**：

- 纳管：复制走 `forge_agents::capabilities` 的本地来源导入（`studio-capability-import` 已落地文件夹 / 单文件导入），以外部条目路径为来源、以新名称为目标；纳管径不走导入的「来源内声明名称须与导入名称一致」校验。
- 外部技能 / 专家扫描：`catalog::external_skills` / `external_experts`（现只扫用户根且只排除内置名单，加作用域参数并排除自定义名单）。
- 外部 Hook / MCP 扫描：新增的 `forge-agents` 枚举，在 UI 侧按 Forge 托管 / `forge` 服务过滤。
- 来源层级：`catalog::merge_status` 已判定取值来源，补一个带来源的返回形态。

**验证约定**：夹具只经生产写径预置，外部条目用临时根下按 Agent 规范手写的目录 / 文件（它们本就不是应用写出来的）；断言锚：chip 与路径用文本断言，过滤结果读页面状态；toast 等到场再断。

## tiers 交付档位

- `ui`：四页去掉作用范围面、集成页来源 chip 与过滤、外部行、纳管动作与确认框。
- `internal-api`：两级外部扫描、Hook / MCP 外部条目过滤、纳管落盘与拒绝路径。
- `docs`：`ui-design.md` 四页与集成页一节、§5 词汇表。

## Goals 与 AC

### Goal 1 四页只管正本

- 技能页与专家页页头没有「生效 / 用户级 / 项目级」三段开关。〔ui〕
- 技能页与专家页列表不显示各 Agent 的安装状态徽标。〔ui〕
- 技能页与专家页详情头没有「安装到 Agent」入口。〔ui〕
- 技能页与专家页详情头没有「卸载」入口。〔ui〕
- 技能页与专家页详情头对自定义条目保留编辑、删除与启用开关，内置条目没有编辑与删除。〔ui〕
- 技能页与专家页详情头不显示内容摘要哈希。〔ui〕
- Hooks 页与 MCP 页页头没有三段开关。〔ui〕
- Hooks 页与 MCP 页不显示各 Agent 的安装或登记状态徽标。〔ui〕
- Hooks 页按所选 Agent 显示 JSON 配置片段预览。〔ui〕
- MCP 页按所选 Agent 显示登记形态与手工登记命令预览。〔ui〕
- Hooks 页与 MCP 页没有按 Agent 安装或登记的入口。〔ui〕
- 四页去掉安装入口后，删除自定义技能仍级联卸载用户级与所有已登记项目的落点。〔internal-api〕
- 四页去掉安装入口后，删除自定义专家仍级联卸载用户级与所有已登记项目的落点。〔internal-api〕
- 技能页与专家页在自定义清单读取失败时显示读取失败提示，自定义条目不静默消失。〔ui〕

### Goal 2 集成页来源 chip 与过滤

- 集成页三段开关下方不显示项目名。〔ui〕
- 集成页每个已安装的行显示来源 chip。〔ui〕
- 生效视图下两级都装的行，来源 chip 显示「项目级」。〔ui〕
- 生效视图下只有用户级已装的行，来源 chip 显示「用户级」。〔ui〕
- 生效视图下两级都未装的行不显示来源 chip。〔ui〕
- 项目级视图下项目级已装的行，来源 chip 显示「项目级」。〔ui〕
- 项目级视图下项目级未装而用户级已装的行，来源 chip 显示「用户级」。〔ui〕
- 用户级视图只显示用户级已装的行。〔ui〕
- 项目级视图只显示项目级已装或用户级已装的行。〔ui〕
- 生效视图显示全部行。〔ui〕
- 行内动作与批量动作只作用于当前视图可见的行；被过滤掉的行不执行、不计入执行与跳过计数。〔ui〕
- 批量确认框的「另有 M 条将跳过」只统计当前视图可见的勾选行。〔ui〕

### Goal 3 外部能力发现

- 集成页列出所选 Agent 用户级落点上应用外的技能与专家。〔internal-api〕
- 集成页列出所选 Agent 当前项目落点上应用外的技能与专家。〔internal-api〕
- 外部技能与外部专家的判定同时排除内置名单与自定义名单。〔internal-api〕
- 集成页列出所选 Agent 配置里非 Forge 托管的 hook 条目。〔internal-api〕
- 集成页列出所选 Agent 配置里非 forge 服务的 MCP 条目。〔internal-api〕
- 外部 Hook 条目与 MCP 条目的枚举由 forge-agents 提供读面，forge-ui 不自行解析 Agent 配置。〔internal-api〕
- 外部行以「外部」来源标识显示。〔ui〕
- 外部 Hook 行与外部 MCP 行没有纳管动作。〔ui〕

### Goal 4 纳管

- 外部技能行与外部专家行有「纳管」动作。〔ui〕
- 纳管确认框含名称输入，默认为原名。〔ui〕
- 确认纳管后该条目复制为用户级正本。〔internal-api〕
- 纳管不改动原位置文件。〔internal-api〕
- 正本已有同名条目时纳管被拒绝并提示改名。〔internal-api〕
- 纳管名称不合法时纳管被拒绝并提示合法字符集。〔internal-api〕
- 来源目录名与其内文件声明的名称不一致时仍可纳管，正本名称以确认框输入为准。〔internal-api〕
- 纳管后该行状态按盘上比对重新判定。〔ui〕
- 纳管成功后弹一条 toast。〔ui〕

### Goal 5 设计文档同步

- ui-design.md §4.13 写明专家页只管理正本，安装卸载走 Agent 集成页。〔docs〕
- ui-design.md §4.14 写明技能页只管理正本，安装卸载走 Agent 集成页。〔docs〕
- ui-design.md §4.15 写明 Hooks 页管理自定义 hook 正本，安装走 Agent 集成页。〔docs〕
- ui-design.md §4.16 写明 MCP 页管理自定义 MCP 正本，登记走 Agent 集成页。〔docs〕
- ui-design.md Agent 集成页一节写明来源 chip 与按视图过滤。〔docs〕
- ui-design.md Agent 集成页一节写明外部能力发现与纳管。〔docs〕
- ui-design.md §5 移除四页的「用户级」徽标词汇。〔docs〕
- ui-design.md §5 登记集成页来源 chip 的取值与含义。〔docs〕

## 修订（2026-12-26，代码深度评审）

评审发现方案的三个前提在现有代码上不成立，已按用户裁决修订：

- 外部 Hook / MCP 行没有可复用读面（`installed_entries` 只遍历 Forge 自有入口，`mcp_view` 无条目清单）——放开 forge-agents 新增两处只读枚举，「不改内核」收窄为不改安装、卸载与两级摘要语义。
- `external_skills` / `external_experts` 只排除内置名单——改动范围补「排除自定义名单」。
- 纳管走导入通道会被「来源内声明名称须与导入名称一致」拦截——纳管径不走该校验。
- 按视图过滤会隐藏未装行，与 `studio-integration-item-actions` 的行内与批量安装冲突——裁决：保留过滤，动作只作用于当前视图可见的行，被过滤的行不执行也不计入跳过。
- 另并入：自定义清单读取失败时四页显示失败提示（现为 `unwrap_or_default` 式静默消失）；`detail_head` 的安装回调由必选改可选。

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`（旅程 A ①②③；横切约定）；页面布局以 `.forge/specs/forge-studio/design/ui-design.md` 为正本。
