> **用户裁决修订（2026-12-17）**：移除应用内 40px 顶栏与面包屑（本文 §1.1 作废，D9 相应作废）；品牌标记与「Forge Studio」移入 gpui-kit `TitleBar`（客户端自绘标题栏，可拖动移动窗口、含窗口控制按钮）；当前页由侧栏高亮表示。
# ui-usage：Studio 骨架与能力页 · UI 档位使用方式

```yaml
spec: studio-shell-skills-experts
tier: ui
基准: .forge/specs/forge-studio/design/prototype/studio-v2.html（走查基准）
口径: design/ui-design.md 第 5 节（反馈时长分级）、第 7 节宽度策略（被原型固定尺寸覆盖）
取证: release 构建截图 × 4（骨架 / 技能页 / 专家团页 / Agent 集成页），1280 档
```

本文逐页说明本 spec 三个页面与应用壳的使用方式：每条给出「原型锚点（选择器 / 函数名）→ 本 spec 的呈现」。凡因用户裁决偏离原型的呈现，集中列在「偏离项」一节，正文只描述本 spec 形态。

## 0. 布局总图

```mermaid
flowchart TB
    subgraph app-shell["app-shell：grid 40px / 1fr / 26px × 168px(54px) / 1fr"]
        TB["顶栏 40px：品牌 F + Forge Studio › 面包屑（当前页名 chip.cur）"]
        subgraph body["中部 1fr"]
            SB["侧栏 168px<br/>技能 · 专家团 · Agent 集成<br/>底部：收起（54px 折叠为纯图标）"]
            MAIN["主区 main-wrap<br/>subtabs 38px 页头 → split-page 可拖动分栏"]
        end
        ST["状态栏 26px：左侧占位 · 右侧 AGENTS 各显示名"]
    end
    TB --> body --> ST
    SB --> MAIN
```

---

## 1. 应用壳

### 1.1 顶栏（40px）

- 原型锚点：`.app-shell` grid-template-rows `40px 1fr 26px`；`.topbar`（`padding: 0 12px`，下边框 `--bd-1`）；`.brand`（`.brand-mark` 20×20px、圆角 5px、深底白字「F」+ 文字「Forge Studio」）；`.crumbs` / `.crumb-chip.cur`（高 24px、圆角 999px、mono 12px）。
- 本 spec 呈现：顶栏高度 40px，左起品牌标记 + 「Forge Studio」，其后面包屑只渲染**当前页名**一枚 `crumb-chip.cur`（技能 / 专家团 / Agent 集成），无多级面包屑（本 spec 无项目层级）。面包屑随页面切换而更新（壳按注册表分发）。

### 1.2 侧栏（168px / 折叠 54px）

- 原型锚点：`.sidebar`（`padding: 8px 6px`，右边框）；`.nav-item`（高 34px、圆角 `--radius-sm`、图标 18×18 + 标签）；`.nav-item.active`（`--bg-active` 底 + 加粗）；`.app-shell.nav-collapsed`（列宽 54px，`.nav-label` 隐藏）；`#btnCollapseNav`（「收起」，28px 高，`NAV_ICONS.collapse/expand` 图标切换）。
- 本 spec 呈现：
  - 侧栏只渲染注册表产出的三项：**技能**、**专家团**、**Agent 集成**（图标沿用原型 `NAV_ICONS` 的 skills / agents / integrations 形态），底部「收起」按钮。
  - 当前页 `nav-item.active` 高亮；点击切换主区。
  - 点「收起」：列宽 168→54px，标签隐藏、仅图标（`transition 0.16s ease`，原型 `.app-shell` 的过渡口径）；再点展开还原，主区宽度随之变化。折叠态图标可悬停出显示名提示。
  - 未注册页面（项目、Hooks、MCP、知识库、设置）不出现、不画占位（偏离项 D1）。

### 1.3 状态栏（26px）

- 原型锚点：`.statusbar`（跨两列、上边框、`font-size: 11.5px`、`--tx-3`）；`.sb-left / .sb-right`（gap 14px）。
- 本 spec 呈现：左区留空（本 spec 无调度 / 待裁决口径），右区列出 AGENTS 清单中每个 Agent 的 `identity.display_name`（遍历 `AGENTS`，不写死数量），形态对齐原型 `.sb-right` 的「已接入: …」文本项。

### 1.4 主区分发

- 原型锚点：`.main-wrap`；`renderMain()` 按 `state.nav` 分发到各 render 函数。
- 本 spec 呈现：壳按页面注册表（`pages.rs`）分发主区——同一分发语义，来源从 if-链换为注册表；壳只持当前页视图、折叠状态、待注入选中项。

---

## 2. 技能页与专家团页（两页同构）

### 2.1 页头（subtabs，38px）

- 原型锚点：`.subtabs`（高 38px、`padding: 0 16px`、下边框）；技能页左区 `<b>技能</b> + <span class="blk-count">N 项</span>`，右区 `#skillSearch`（`.input`，宽 170px，placeholder「搜索技能…」）；专家团页同构（「专家团」+「N 位」+ `#agentSearch` 160px）。
- 本 spec 呈现：页头左侧标题 + 计数（技能「N 项」、专家团「N 位」），右侧仅搜索框（无「从 URL 拉取 / 新建 / 角色筛选」——偏离项 D2、D4）。

### 2.2 搜索过滤

- 原型锚点：`renderSkillsPage` 内 `filter`（name+desc 小写包含）；`$('#skillSearch').oninput` 即时 `renderAll()`。
- 本 spec 呈现：输入即过滤（名称或描述、不分大小写），列表即时收窄；清空恢复全部。选中项不在过滤结果时，选中回退到过滤后的第一条（对齐原型 `sel = find(...) || filtered[0]` 语义）。纯过滤逻辑（catalog.rs）有单元测试。

### 2.3 左栏列表卡片（可拖动分栏左列）

- 原型锚点：`.split-page`（`grid-template-columns: var(--split-left-w, 285px) 1fr`）；`.split-resizer`（6px 宽、col-resize、hover/dragging 时 `rgba(37,99,235,.35)`）；`.item-card`（`padding: 10px 12px`、底边框、`.active` 用 `--bg-active`）；`.item-desc`（12px、`--tx-3`、单行省略）。
- 本 spec 呈现：每条卡片三行——
  1. 名称（mono 加粗）；
  2. 描述（frontmatter `description`，缺失为空串不占位）；
  3. 徽标行：「内置」pill（原型 `s.builtin ? '<span class="pill">内置</span>'`，技能卡有、专家卡用名称区形式）+ `multiAgentBadges` 形态的多 Agent 安装徽标行（见 4.4 状态词汇）。
  - 左栏宽度可拖动（resizer 交互逐位对齐原型：hover 出蓝条、拖动实时改宽）。

### 2.4 右栏详情头

- 原型锚点：`.editor-head`（`padding: 12px 16px`、`#fcfcfd` 底）；技能页首行 `15px mono 加粗名称 + multiAgentBadges + 内置 pill`；专家页 `内置`/`自定义` pill + 徽标行。
- 本 spec 呈现：名称（15px、mono、加粗）+ 安装徽标行 + 「内置」pill。无操作按钮区（删除 / 保存 / 安装到 Agent——偏离项 D3）。

### 2.5 文件清单与内容区（技能页）

- 原型锚点：`.pkg-split`（`grid-template-columns: 210px 1fr`）；`.pkg-tree-h`（「技能包文件 (N)」，11.5px 加粗）；`.tree-node`（mono 12px、26px 高、缩进 `depth*14+6px`、`.active` 高亮、SKILL.md 排最前）；`.pkg-editor-bar`（文件名 + `.seg` 分段切换 + Agent 下拉）；内容区 `.code-area`（源文）/ `.md-view`（Markdown）/ `.preview-area`（Agent 渲染、mono pre-wrap）。
- 本 spec 呈现：
  - 左窄列：文件清单树，「技能包文件 (N)」头 + 树节点，`SKILL.md` 恒排最前，无「+ 文件 / 删文件 / 在此目录新建」钮（偏离项 D3）。
  - 编辑条：当前文件名（mono 加粗）+ 分段切换 + Agent 下拉（仅 Agent 渲染预览视图出现，`.select` 高 24px）。
  - 分段切换（`.seg` 形态，gpui-kit `tab (segmented)`）：**源文 / Markdown 预览 / Agent 渲染预览** 三段，默认**源文**。仅 `SKILL.md` 提供 Agent 渲染预览段（对齐原型 `state.selectedSkillFile==='SKILL.md'` 的条件）；其余文件提供源文（Markdown 文件另有 Markdown 预览）。
  - Agent 渲染预览内容 = `forge_agents::render_skill_files` 对所选目标 Agent 的产物，等宽文本块呈现；切换目标 Agent 即时重渲染。
  - 内置技能只读，无编辑段（原型内置技能隐藏「编辑」钮的同语义）。

### 2.6 内容区（专家团页）

- 原型锚点：`renderAgentsPage` 右栏 `.pkg-editor`（无 pkg-tree，专家无文件树）；`.pkg-editor-bar` 内 `.seg`（Markdown 预览 / Agent 产物预览）+ 右侧 `targetAg.paths.agentUser(sel.name)` 路径文本（11.5px mono `--tx-3`）。
- 本 spec 呈现：分段切换两段——**Markdown 预览**（默认）/ **Agent 产物预览**；产物预览内容 = `forge_agents::render_expert` 结果，编辑条右侧显示该目标 Agent 的用户级安装路径（`.md-view` / `.preview-area` 形态逐位对齐）。

---

## 3. Agent 集成页

### 3.1 页头

- 原型锚点：`renderIntegrationsPage` 的 `.subtabs`：左 `<b>Agent 集成 · 查看各 Agent 实际安装了什么</b>`，右 `#btnRescanInt`（「↻ 重新扫描磁盘」btn sm）。
- 本 spec 呈现：标题文案沿用；右侧「↻ 重新扫描磁盘」按钮保留。原型的「同步 N 待更新」主按钮不进本 spec（按单项同步语义，偏离项 D5）；安装/卸载入口在右栏工具区（3.3）。

### 3.2 左栏 Agent 卡

- 原型锚点：`.split-left` 内 `TARGET_AGENTS.map(...)` 的 `.item-card`：名称（加粗）+ 版本 pill、用户级根目录（11.5px mono）、待同步计数（amber pill「⚠ N 项待同步」或「✓ 全部已同步」）。
- 本 spec 呈现：每卡三行——
  1. 显示名（`identity.display_name`）；
  2. 用户级根目录（mono、`--tx-3`）；
  3. **未装项计数**（正本清单里未装到该 Agent 的条目数；0 项显示中性「全部已装」，>0 显示计数徽标）。
  - 不显示版本号 pill（偏离项 D6）。点击切换右栏，`.item-card.active` 高亮。

### 3.3 右栏表格

- 原型锚点：`.editor-head` + `.tbl`（表头 sticky、`#fafbfc` 底、11.5px 加粗 `--tx-3`；行 `padding: 9px 12px`、hover `--bg-hover`）；列序 **类型 / 名称 / 来源 / 磁盘落点 / 状态 / 操作**；类型列 `.pill`（技能/子代理/Hook/MCP/指令托管块），名称列 mono 加粗，落点列 mono 11.5px `--tx-3`，操作列白不换行。
- 本 spec 呈现：
  - 表格只列**技能**与**专家**两类行（不列 Hooks/MCP/托管块，偏离项 D7），无作用域切换 seg、无类型筛选 seg（偏离项 D7、D5）。
  - 每行：类型 pill（「技能」/「专家」）、名称（mono 加粗）、来源（「Forge 托管」pill；外部自建项来源标「外部自建」）、磁盘落点（该 Agent 用户级落点，来自 `definition.install.layout(Scope::User)`）、状态徽标、操作。
  - 状态与操作：
    - 已装 / 未装 → 行内操作只有「正本 ↗」；安装与卸载是按 Agent 整体的动作，入口只在右栏工具区（3.4），行内不画（偏离项 D11：粒度一致，行内细粒度操作另立 spec）；
    - 外部自建 → 状态标「外部」（中性 pill），**只读无操作**（原型 external 行无卸载/更新钮的同语义），显示「查看」仅当需要呈现路径细节时可省——本 spec 外部行只读展示，不设按钮。
  - 「正本 ↗」：发跨页跳转请求，壳切到技能页/专家团页并注入选中项（对齐原型 `data-int-goto` 的 `state.nav + selectedId` 语义，机制改为壳注册表注入）。

### 3.4 安装 / 卸载按钮与确认对话框

- 原型锚点：`renderModals` 的 `agentSync` 模态：`.modal-backdrop`（`rgba(15,23,42,.36)`）+ `.modal`（660px）+ `.modal-h`（标题 + ✕）+ `.modal-b`（待同步变更清单 blk）+ `.modal-f`（右对齐「取消」+ `.btn.primary`「执行同步 (N)」，清单为空时禁用）。
- 本 spec 呈现：
  - 右栏工具区提供「安装到此 Agent」「从此 Agent 卸载」按钮（`.btn` / `.btn.danger` 形态）；点击开确认对话框（gpui-kit `dialog`，视觉对齐 `.modal` 家族）。
  - 对话框内容：目标 Agent（当前选中，仅此一个）+ 将写入的条目清单（名称 + 目标落点路径，逐行）+ 提示文案（写入用户级目录）；底部「取消」+ 主按钮「执行安装 (N)」/「执行卸载 (N)」。
  - 确认后经 `forge_agents::install::run` 在界面进程内执行（后台任务），内核内部的外部命令照常发生，结果进报告行。

### 3.5 报告行区与重扫反馈

- 原型锚点：执行完成 `toast()`（`.toast`：深底白字圆角胶囊、顶部居中、2.6s 自动消失）；重扫 `toast('已完成 … 磁盘校验扫描')`；报告逐行呈现的原型同语义为 agentSync 清单行（pill + mono 名称 + 路径）。
- 本 spec 呈现：
  - 安装/卸载完成后，报告区（表格下方 blk 形态）**逐条呈现报告行**：每条 = 动作（pill：安装/卸载）+ 名称（mono）+ 结果；失败行用 red pill 形态（`--red-bg / --red-bd / --red`，原型 `.pill.red`）+ 错误摘要，**不静默**。
  - 重扫为 UI 线程同步（毫秒级），完成后 toast「已完成 {Agent} 磁盘扫描」，表格与三页徽标随即刷新（重扫全量 AGENTS × SKILLS/EXPERTS）。
  - exe 取不到 `forge` 时，「安装到此 Agent」禁用并在按钮旁/对话框内说明原因（「未找到 forge 可执行文件」），绝不回退 forge-studio。

---

## 4. 反馈与状态（跨页共用）

### 4.1 状态词汇（本 spec 全集）

| 状态 | 形态 | 原型锚点 |
|---|---|---|
| 已装（绿） | `.pill.green` / `.mini-b.synced`：`--green-bg` 底 + `--green-bd` 边 + `#15803d` 字 | `singleAgentBadge('synced')`、`.mini-b.synced` |
| 未装（中性） | `.pill`（无色类）：`--bg-subtle` 底 + `--bd-2` 边 + `--tx-2` 字 | `singleAgentBadge(else)` 分支 |
| 外部（只读） | `.pill` 中性 + 文案「外部」 | `r.status === 'external' → '<span class="pill">· 外部</span>'` |
| 内置 | `.pill` 中性，文案「内置」 | 技能页 `sel.builtin ? '<span class="pill">内置</span>'` |
| 失败（报告行） | `.pill.red`：`--red-bg / --red-bd / #b91c1c` | `.pill.red` 定义 |

列表卡片的徽标行用 `.mini-b` 形态（10.5px、4px 圆角、每 Agent 一枚，title = Agent 名）；表格状态列用 `.pill` 形态。**不用**原型的 amber 系（过旧/手改/待卸载）、nav-badge、agent-sync-pill——本 spec 无过期语义（徽标只有已装/未装两态 + 外部标注，见偏离项 D8）。

### 4.2 反馈时长分级（ui-design.md 第 5 节 Orca 规则）

| 时长 | 呈现 |
|---|---|
| < 2 秒 | 不显示反馈，直接出结果（重扫即此档） |
| 2–5 秒 | 转圈字形（安装在快盘上的典型档） |
| 5–30 秒 | 转圈 + 「正在安装…」/「正在卸载…」 |
| > 30 秒 | 转圈 + 已用时；超时限给琥珀提示（amber 系仅此处入场） |

### 4.3 执行期间禁用

- 执行期间（后台任务未完成）：页内全部安装/卸载按钮与确认对话框主按钮 `disabled`（`.btn:disabled`：`opacity .45` + not-allowed），避免重复触发；状态栏/页头不锁，可切页查看。完成后自动重扫 → 表格 + 技能页/专家团页徽标刷新，按钮恢复。

### 4.4 空态与边界

- 技能页无选中：右栏居中 `--tx-3` 文案（对齐原型「请选择或新建一个技能」去新建语义 → 「请选择一个技能」）。
- 搜索无结果：左栏空、右栏维持最后选中或空态文案。
- 专家目录杂项（不符合专家文件形态）：不计入列表与表格。

---

## 5. 偏离项（用户裁决，逐条：原型这样做 → 本 spec 这样做 → 依据）

| # | 原型这样做 | 本 spec 这样做 | 依据 |
|---|---|---|---|
| D1 | 侧栏七项（项目/技能/专家团/Hooks/MCP/Agent 集成/知识库）+ 底部设置 + 收起 | 只显示注册表已注册的三页 + 底部「收起」，未注册页不出现、不画占位 | spec「只显示已实现的页面」（菜单动态注册，后续 spec 注册时自然出现） |
| D2 | 技能页页头有「↓ 从 URL 拉取」「+ 新建技能」按钮 | 页头只有标题 + 计数 + 搜索框 | 写路径（新建/导入）留给 `studio-capability-edit` |
| D3 | 技能卡/专家卡有启用开关（`.switch`）、详情头有删除/保存/安装到 Agent 按钮、文件树有 + 文件/删文件 | 全部不画：开关、删除、保存、按单项安装均无 | spec 明确排除项（启用态 ≠ 生效态；写路径另立 spec） |
| D4 | 专家团页页头有角色筛选 seg（全部/Subagent/主 Agent）、卡片有角色 pill 与「只读」pill | 无角色筛选、无角色/只读标签 | 正本无角色字段 |
| D5 | 页头有「同步 N 待更新」主按钮，右栏有用户级/按项目作用域 seg 与类型筛选 seg，行内有更新/看差异/按单项卸载 | 安装/卸载按 Agent 整体（对话框确认 → `install::run`），无作用域切换、无类型筛选、无差异/更新语义 | spec 裁决：闭环粒度按 Agent；项目级作用域、版本漂移语义留各自 spec |
| D6 | Agent 卡有版本号 pill「✓ N」 | 不显示版本号 | spec 裁决：Agent 版本号 → 各自 spec |
| D7 | 表格含 Hook/MCP/指令托管块行（`typeLabel` 五类） | 只列技能与专家两类行 | spec 裁决：Hooks/MCP/托管块行 → 各自 spec |
| D8 | 徽标四态（✓同步/⚠过旧/⚠手改/○待卸载/○未装）+ amber 系 + nav-badge 待同步计数 | 徽标两态（已装绿/未装中性）+「外部」只读标注；无 amber 同步语义 | 本 spec 无启用/过期状态源，画出即显示态 ≠ 生效态 |
| D9 | 顶栏有 agent-sync-pill、命令面板（⌘K）；状态栏左区有 MCP/调度/待裁决项 | 顶栏仅品牌 + 面包屑；状态栏左区留空、右区仅 AGENTS 显示名 | 命令面板与调度/待裁决口径不在本 spec 范围 |
| D11 | 行内有安装 / 卸载 / 更新 / 看差异按钮 | 行内只留「正本 ↗」；安装/卸载按 Agent 整体，入口在工具区 | 用户裁决：按钮粒度须与执行粒度一致（所见即所得）；行内细粒度操作另立 spec |
| D10 | 宽度自适应三档（ui-design.md 第 7 节） | 原型固定尺寸（40/26/168/54px）覆盖三档；走查统一在 1280 档取证 | 用户裁决：以原型为准 |

---

## 6. 走查清单（release 构建截图 × 4，1280 档取证）

### ① 骨架（启动默认页）

| 核对点 | 判据（原型锚点） |
|---|---|
| 顶栏高度与品牌 | 40px；`.brand-mark` 20×20 深底白字 F + 「Forge Studio」；下边框 `--bd-1` |
| 面包屑 | 当前页名一枚 `crumb-chip.cur`（高 24px、999px 圆角、mono 12px） |
| 侧栏项 | 恰三项（技能/专家团/Agent 集成）+ 底部「收起」；无项目/Hooks/MCP/知识库/设置占位 |
| 当前项高亮 | `.nav-item.active`：`--bg-active` 底 + 加粗 |
| 侧栏尺寸 | 168px；折叠后 54px 纯图标（第二张折叠态截图或同帧前后对比），主区变宽 |
| 状态栏 | 26px；上边框；右区逐个列出 AGENTS 显示名，无写死数量 |
| 布局骨架 | grid 40/1fr/26 × 168(54)/1fr |

### ② 技能页

| 核对点 | 判据 |
|---|---|
| 页头 | 「技能」加粗 + 「N 项」计数（`--tx-3` 12px）+ 搜索框（170px、「搜索技能…」）；无新建/拉取按钮 |
| 左栏卡片 | 名称 mono 加粗 / 描述单行省略 / 「内置」pill + `mini-b` 徽标行（绿=已装、中性=未装）；无开关 |
| 分栏 | 默认左列 285px，拖动 resizer 生效（hover 蓝条） |
| 搜索即时性 | 输入「_keyword_」列表即时收窄（名称或描述命中、不分大小写）；清空恢复 |
| 详情头 | 名称 15px mono + 徽标行 + 「内置」pill；无删除/保存/安装按钮 |
| 文件清单 | 「技能包文件 (N)」+ 树（mono 12px、26px 节高、SKILL.md 最前） |
| 分段切换 | 源文（默认）/ Markdown 预览 / Agent 渲染预览（仅 SKILL.md）；`.seg` 形态 |
| Agent 渲染 | 切目标 Agent 出 `.select` 下拉，内容为 `render_skill_files` 产物（等宽 pre-wrap）；内置技能无编辑态 |

### ③ 专家团页

| 核对点 | 判据 |
|---|---|
| 页头 | 「专家团」+「N 位」+ 搜索框（160px）；无角色筛选 seg、无新建按钮 |
| 左栏卡片 | 名称/描述/徽标行同技能页；无开关、无角色/只读 pill |
| 分段切换 | Markdown 预览（默认）/ Agent 产物预览，两段 |
| 产物预览 | 内容为 `render_expert` 结果；编辑条右侧显示该 Agent 用户级安装路径（mono 11.5px） |
| 搜索即时性 | 同技能页口径 |

### ④ Agent 集成页

| 核对点 | 判据 |
|---|---|
| 页头 | 「Agent 集成 · 查看各 Agent 实际安装了什么」+「↻ 重新扫描磁盘」；无同步主按钮、无作用域 seg |
| 左栏 Agent 卡 | 显示名 / 用户级根目录（mono）/ 未装项计数（0 项中性、>0 计数徽标）；无版本号 |
| 表格 | 列序 类型/名称/来源/落点/状态/操作；只含技能与专家行；表头 sticky `#fafbfc` |
| 状态词汇 | 已装=绿 pill、未装=中性 pill、外部=中性「外部」只读无操作 |
| 操作列 | 已装行与未装行只有「正本 ↗」；外部行无按钮；行内无安装/卸载 |
| 确认对话框 | `.modal` 家族：标题 + 条目清单（名称+落点）+ 取消/主按钮；空清单主按钮禁用 |
| 报告行 | 安装后逐条报告（含失败 red pill 行，不静默）；表格与技能页/专家团页徽标随之刷新 |
| 禁用 | 执行期间安装/卸载按钮 `opacity .45` 不可点 |
| 重扫反馈 | toast 深底白字胶囊（顶部居中、约 2.6s） |
| 正本跳转 | 点「正本 ↗」切到对应页且对应条目选中（左栏 `.item-card.active`） |
| exe 缺失 | 拔掉 forge 可执行文件时安装按钮禁用并显示原因文案 |

## 7. 落地映射：原型 CSS → gpui-kit（来源：Spike `.forge/spikes/gpui-theme-mapping/README.md`）

GPUI 没有 CSS。本文所有原型锚点按下列方式落地，**全局令牌走主题 JSON，局部锚点走代码组合**；逐像素复刻 CSS 层叠不是目标形态，等价形态已由 Spike 以 release 构建实测跑通。

| 原型 CSS | gpui-kit 落地 | 依据 |
|---|---|---|
| `:root` 调色板（bg-app/surface/subtle/hover/active、bd-1/2/3、tx-1..4、accent、amber/green/red） | 一张主题 JSON（`studio-theme.json`）按名装载进 `ThemeColor`：bg-app→background、bg-surface→popover/sidebar/title_bar、bg-subtle→secondary/muted、bg-hover→secondary_hover、bg-active→secondary_active、bd-1→border、tx-1→foreground、tx-2→secondary_foreground、tx-3→muted_foreground、accent→primary/link/ring、green→success、amber→warning、red→danger | `Theme::update` + `apply_config`（theme/mod.rs:308、schema.rs:1087）；`--bg-hover/active`→`secondary_hover/active`（theme_color.rs:227/231） |
| bd-2/3、amber-bg、green-bd、tx-4 等软色 | 不进 `ThemeColor`（无语义槽位），应用层 `rgb()` 常量 | Spike 已验证 |
| 13px 正文、11.5 / 12 / 12.5 / 15px 各级 | 主题 `font_size=13` 为基准；元素级 `text_size(px(n))` 任意小数 px | Spike 实测五档 |
| `--mono` 等宽族、中文字体 | 主题 `mono_font.family`（Consolas）；元素级 `font_family`（styled.rs:708）；中文用本地化族名 `Microsoft YaHei UI` | Spike 约束一 |
| `--radius-md/sm/xs`、pill 999px | 主题 `radius=10` 一档；sm/xs 元素级 `rounded(px(6|4))`；pill `rounded_full()`（mod.rs:62） | Spike 实测 |
| 间距刻度 2–16px | `px(px(n))` / `p_1..p_6` 任意 | — |
| CSS grid（app-shell 行列、split-page 两列） | `v_flex`/`h_flex` + 固定宽列 `flex_shrink_0` + `flex_1().min_w_0()`（styled.rs:181） | Spike `shell` 模式 |
| `:hover` / `:active` / `.active` | `Styled::hover`（div.rs:865）、`active`（div.rs:1607）；`.active` 用索引状态 + `when()` | Spike 实测 |
| `::after` 下划线（subtab） | `relative()` 容器 + `absolute()` 2px 子元素 | Spike 实测 |
| sticky 表头 | `DataTable` 表头独立渲染天然固定（delegate.rs:77） | Spike 200 行实测 |
| `text-overflow: ellipsis` | `text_ellipsis()`（styled.rs:89） | Spike 实测 |
| JSON 五色高亮（`.jk/.js/.jn/.jb/.jp`）、TOML 着色 | 等宽块内逐 token `text_color(rgb())`；Spike 未单独实测着色，按此落地并在走查核对 | 本表 |
| focus ring | `Theme::focus_ring` / `ring` 令牌 | Spike |
| `.mini-b` 徽标（10.5px、padding 1px 6px、圆角 4px；默认 `--bg-subtle/--bd-1/--tx-3`，`.synced` 软绿、`.warn` 软琥珀） | 无状态 `widgets::mini_badge(cx, MiniBadgeState, text)`：中性色取 `ThemeColor` 的 `muted`/`border`/`muted_foreground` 槽位，软色三件套取 `forge_ui` 主题区 `soft_green/soft_amber` 调色板 | 原型 CSS 规则（studio-v2.html `.mini-b`） |
| `.pill` 胶囊（高 20px、圆角 999px、padding 0 8px；默认 `--bg-subtle/--bd-2/--tx-2`，green/amber/red/accent 四个软色变体） | 无状态 `widgets::pill(cx, PillVariant, text)`：默认态 `secondary` + `border_strong()`（bd-2）+ `secondary_foreground`，变体取 `soft_green/soft_amber/soft_red/soft_accent` 调色板；不用 kit 实心 `Tag` 变体 | 原型 CSS 规则（studio-v2.html `.pill`） |
| `.btn` / `.btn.primary`（描边 `--bd-2`、字 `--tx-2`、悬停 `--bg-hover`；主按钮 `--accent` 底白字） | 主题 JSON `button.background/foreground/hover.background/active.background` + `button.primary.*` 映射按钮槽位；Default 按钮描边走 `input.border`（bd-2）；kit `Button::default()/primary()` 直接生效 | 原型 CSS 规则（studio-v2.html `.btn`） |

**做不到与替代**：通用 `transition`（侧栏 0.16s 展开）→ 瞬时切换（采用）或 `with_animation` 手写补间（animation.rs:98，只用于少数焦点交互）；伪元素 → `relative` + `absolute` 子元素；CSS 层叠 / `:root` 作用域 → 组合函数 + 全局主题双层；`filter: brightness`、`box-shadow` → 预置 hover 色；任意容器 sticky → 仅组件内建（DataTable / Diff），普通滚动区用「表头独立渲染」结构替代。

证据：`.forge/spikes/gpui-theme-mapping/shell.png`、`widgets.png`（release，1493×1072；像素抽检 `#f7f8fa` / `#ffffff` 逐位命中）。