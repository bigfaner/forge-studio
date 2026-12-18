> **用户裁决修订（2026-12-18）**：目标 Agent 无派生字段（不存在落盘差异）时，「落盘差异说明」面板整体隐藏（含折叠标题条）；有差异时才显示，折叠态为窄标题条、单行不换行。
> **用户裁决修订（2026-12-17）**：技能页文件树列与正文之间可左右拖动改宽（gpui-kit resizable），默认宽度收窄至约 150px，不再显示「技能包文件 (N)」标题行——本文 §2.5 的 210px 固定列与「技能包文件 (N)」头作废。折叠态说明面板为窄标题条、单行不换行。
> **用户裁决修订（2026-12-17）**：「落盘差异说明 / 条件产物说明」面板改为**悬浮面板（不透明底色）**：悬浮于内容区之上、不占布局高度、可折叠为标题条、可拖动改变位置、默认停靠角落不遮挡正文主体。本文 §2、§3、§5.1 中「段下方/上方挂说明面板」的排布条目作废，字段内容与形态口径不变。
# ui-usage：能力视图（SkillView / ExpertView / HookView / McpView）· UI 档位使用方式

```yaml
spec: capability-views
tier: ui
基准: .forge/specs/forge-studio/design/prototype/studio-v2.html（走查基准）
口径: 页面各自渲染自己的视图结构，只共用小零件（徽标行 · 等宽文本块 · 说明面板 · 文件清单）；四页互不引用
偏离项: 见 studio-shell-skills-experts/design/ui-usage.md D1–D11 与 studio-hooks-page / studio-mcp-page spec 的方案段，本文不重开
取证: release 构建截图 × 4（技能页 / 专家团页 / Hooks 页 / MCP 页），1280 档
```

本文回答四个 View 结构的字段在页面上各落在哪、用什么原型形态呈现、四页如何各自排版而不互相引用。每条给出「原型锚点（选择器 / 渲染函数）→ 呈现」。链路为 读面 → 视图 → 页面渲染：页面模块不出现任何 Agent 名字，一切按形状分臂的判定止于 forge-agents。

## 0. 布局总图

```mermaid
flowchart TB
    subgraph V["forge-agents views.rs（四个应用无关结构）"]
        SV["SkillView：文件清单与各文件文本<br/>落点目录 · 条件产物与条件字段 · 状态"]
        EV["ExpertView：产物文本 · 产物种类 · 落点文件<br/>追加字段与不落盘的 MCP 工具 · 状态"]
        HV["HookView：事件名 · 匹配器 · 命令 · 文件落点<br/>字段说明列表 · 状态"]
        MV["McpView：形态 · 落点或注册表说明 · 重复策略<br/>条目文本 · 手工命令 · 提示 · 状态"]
    end
    subgraph P["四页各自排版"]
        PG1["技能页：pkg-split 左树右内容"]
        PG2["专家团页：pkg-editor 无树，seg 两段"]
        PG3["Hooks 页：三栏（入口列表 → 按 Agent 详情 → 说明面板）"]
        PG4["MCP 页：Agent 列表 → 登记描述 + 条目预览 + 提示"]
    end
    SV --> PG1
    EV --> PG2
    HV --> PG3
    MV --> PG4
    W["共用小零件：徽标行 · 等宽块 · 说明面板 · 文件清单"] -.-> P
```

---

## 1. 四个 View 的字段 → 原型锚点映射表

### 1.1 SkillView → 技能页（renderSkillsPage 区域）

| SkillView 字段 | 原型锚点 | 页面呈现 |
|---|---|---|
| 文件清单（各文件名） | `.pkg-split` 左窄列 210px；`.pkg-tree-h`「技能包文件 (N)」；`.tree-node`（mono 12px、26px 高、缩进 `depth*14+6px`、`.active` 高亮） | 左窄列渲染文件树；`SKILL.md` 恒排最前；无「+ 文件 / 删文件」钮（偏离 D3） |
| 各文件文本（源文） | `.pkg-editor-bar` 文件名（mono 加粗）+ `.seg` 分段切换；内容区 `.code-area` | 源文段（默认）：等宽文本块逐文件呈现 SkillView 的文件文本 |
| 各文件文本（Markdown） | `.md-view` | Markdown 文件的预览段：Markdown 渲染 |
| 各文件文本（Agent 渲染） | `.preview-area`（mono pre-wrap）+ 编辑条 `.select`（高 24px）Agent 下拉 | 仅 `SKILL.md` 有「Agent 渲染预览」段：内容 = `render_skill_files` 对所选目标 Agent 的产物（artifact_kind 决定：Markdown 文件出 Markdown 渲染，其余一律等宽块），切换目标 Agent 即时重渲染 |
| 落点目录 | 原型同语义为 `targetAg.paths.skillUser(sel.name)` 路径文本（`renderAgentsPage` 编辑条右侧，11.5px mono `--tx-3`） | 编辑条右侧显示 SkillView 落点目录（mono 11.5px），随目标 Agent 变 |
| 条件产物与条件字段（Codex `agents/openai.yaml`、Antigravity 追加/剔除的 frontmatter 字段） | 原型无此形态（原型只有「内置·只读」pill 的只读语义） | **新增**：出现在「Agent 渲染预览」段上方的说明面板（见 5.2），逐条列派生字段与触发条件（如「Codex：追加 agents/openai.yaml（disable-model-invocation 为真时）」「Antigravity：不落盘 MCP 工具」）；均为只读文本，无开关 |
| 状态（内置/已装徽标） | `s.builtin ? '<span class="pill">内置</span>'`；`multiAgentBadges`；`.mini-b` | 徽标行：内置 pill + 每 Agent 安装徽标（词汇见 5.1） |

### 1.2 ExpertView → 专家团页（renderAgentsPage 右栏区域）

| ExpertView 字段 | 原型锚点 | 页面呈现 |
|---|---|---|
| 产物文本 | `.pkg-editor-bar` 的 `.seg`（Markdown 预览 / Agent 产物预览）+ 内容区 `.md-view` / `.preview-area` | 「Agent 产物预览」段：`render_expert` 结果，等宽 pre-wrap 块 |
| 产物种类 | `.seg` 段名本身 + `.pkg-editor`（无 pkg-tree，专家无文件树） | 产物种类由编辑条呈现：单文件产物两段（Markdown 预览 / Agent 产物预览）；不出现文件树 |
| 落点文件 | `targetAg.paths.agentUser(sel.name)` 路径文本（编辑条右侧，11.5px mono `--tx-3`） | 编辑条右侧显示 ExpertView 落点文件 |
| 追加字段（extra_fields 定义常量 / sandbox_mode 条件派生 / 不落盘的 MCP 工具） | 原型无此形态（原型专家详情只有角色 pill 与只读开关） | **新增**：产物预览段下方说明面板，逐条列自动追加的字段与不落盘的 MCP 工具（含触发条件，如「sandbox_mode：只读专家时追加」）；只读文本，无开关（原型 `.switch` 不画，偏离 D3/D4） |
| 状态 | 内置/自定义 pill + `multiAgentBadges` | 详情头徽标行（词汇见 5.1） |

### 1.3 HookView → Hooks 页（见 3）

| HookView 字段 | 原型锚点 | 页面呈现 |
|---|---|---|
| 事件名 | `.pill mono`（左栏卡徽标行 `esc(h.event)`） | 左栏入口卡：事件名 mono pill |
| 匹配器 | `renderHooksPage` 中栏「匹配条件」字段位（原型为 `.input`，本页只读） | 中栏按 Agent 分组：匹配器以 mono 文本呈现，不可编辑 |
| 命令 | 原型「执行命令」字段位（`.input` mono） | 中栏：执行命令等宽文本块；片段预览里的命令来自 `entry_preview` |
| 文件落点 | `.blk-h` 内 `.blk-tools` 里的 `targetAg.paths.hookUser`（mono 11px `--tx-3`） | 片段预览块头部显示该 Agent hooks 文件落点 |
| 字段说明列表（FieldSpec + purposes，必填按入口 `input.required` 标出） | 原型无此形态 | 最右说明面板逐项呈现（见 3.3） |
| 状态 | `multiAgentBadges` / `.mini-b` | 左栏入口卡每 Agent 一枚安装徽标 |

### 1.4 McpView → MCP 页（见 4）

| McpView 字段 | 原型锚点 | 页面呈现 |
|---|---|---|
| 形态 | 原型 `.pill mono`（transport 位置） | 左栏 Agent 卡与右栏登记描述：形态名（注册表 / JSON 条目 / 带 eager 清单的 JSON 条目 / TOML 表）以 mono pill 呈现 |
| 落点或注册表说明 | `.blk-h` 内 `targetAg.paths.mcpUser`（mono 11px） | 条目预览块头部显示文件路径；注册表形态显示注册表说明文案（见 4.2） |
| 重复策略 | 原型无此形态 | 右栏登记描述区一行只读文本（如「重复登记：移除旧条目后写入」），措辞与读面 `mcp_registration` 一致 |
| 条目文本 | `renderMcpPage` 的 `pre.json-pre` + `highlightJson` | 「条目预览」等宽块；artifact_kind 决定渲染：JSON 形态走高亮 pre，TOML 表段为纯等宽块 |
| 手工命令 | 原型无此形态 | 注册表形态新增「手工登记 / 移除命令」等宽块，可复制；非注册表形态不出现 |
| 提示 | 原型无此形态 | 右栏底部提示区：逐条只读文本（按 HintScope 过滤，ProjectOnly 不显示） |
| 状态 | `multiAgentBadges` | 左栏 Agent 卡与详情头徽标行 |

---

## 2. 技能页 / 专家团页：替换 SKILLS/EXPERTS 直读与 render_* 直调后的不变与新增

两页此前直接读 SKILLS/EXPERTS 清单并对每帧调 `render_skill_files` / `render_expert`；接入 SkillView / ExpertView 后，视图在选中（或目标 Agent 变化）时一次性装配，页面只渲染结构。

### 2.1 呈现不变（逐位对齐原型）

- 页头、搜索过滤、左栏卡片、分栏与 resizer、详情头、文件树、分段切换、Agent 下拉交互：全部沿用 studio-shell-skills-experts/design/ui-usage.md 第 2 节的锚点与形态，不改。
- 源文 / Markdown 预览 / Agent 产物内容本身不变：SkillView 的文件文本与 render_skill_files 产物一致（spec 单元测试已断言），专家产物与 render_expert 一致。
- 状态词汇与徽标行不变（见 5.1）。

### 2.2 新增：派生字段说明（两页同形态）

- 原型锚点：无（原型专家详情只有角色/只读开关与编辑区）。
- 呈现：Agent 渲染预览（专家为产物预览）视图下，内容区上方/下方挂一个**说明面板**（`widgets` 既有说明面板组件，无状态），标题形如「落盘差异说明」，条目来自视图结构的派生字段：
  - 技能页：定义常量 `extra_fields`（Antigravity 追加的 subagent/mainAgent/model/commandExecutionPolicy）、Antigravity 不落盘 MCP 工具、Codex 条件文件 `agents/openai.yaml`（触发条件：`has_disable_model_invocation`）。
  - 专家团页：`extra_fields` 定义常量、Codex `sandbox_mode`（触发条件：`is_readonly_expert`）、Claude Code 内联 tools。
- 每条 = 字段名（mono）+ 一句话说明 + 触发条件（非条件派生项写「始终」）。全部只读文本，不是输入，不提供开关。

### 2.3 新增：条件产物提示（技能页）

- 文件树中的条件产物（Codex `agents/openai.yaml` 形态文件）在树节点名旁以中性 pill 标「条件」（`.pill` 形态，title 显示触发条件）；未触发该条件的 Agent 渲染预览下不出现该节点。其余树节点无新标签。

---

## 3. Hooks 页三栏与 HookView 落位

### 3.1 三栏布局

```mermaid
flowchart LR
    subgraph HOOKS["Hooks 页（1280 档三栏并排）"]
        L["左栏：入口列表<br/>PreToolUse · WorkerStart · WorkerStop · Stop<br/>每条带每 Agent 安装徽标"]
        M["中栏：按 Agent 分组详情<br/>事件 · 匹配器 · 命令 · 文件落点 · 状态<br/>+ JSON 片段预览（Agent 下拉）"]
        R["右栏：说明面板（可折叠）<br/>该 Agent 对该入口的作用<br/>+ 输入字段逐项说明"]
    end
    L -->|选中入口| M
    M -->|目标 Agent 同步| R
```

- 原型锚点：`.split-page`（两栏，`--split-left-w` 可拖）——本页在 split 语义上扩展为三栏：左栏沿用 `.split-left/.item-card` 形态；中栏+右栏经 `resizable` 共享可拖宽度，右栏可折叠（折叠后中栏占满）。说明面板是无状态组件（本 spec G3 在 widgets 交付，Hooks 页只消费 HookView 的字段说明列表）。
- 1280 档主区约 1100px，三栏并排偏紧；走查截图在 1280 档取证（含折叠态或拖宽后的取证帧）。

### 3.2 中栏：HookView 的详情字段

- 原型锚点：`renderHooksPage` 中栏「触发事件 / 匹配条件 / 执行命令」字段位与「JSON 配置片段预览」`.blk`（`.blk-h` + `.blk-tools` 的 Agent 下拉 `#selHkAg` + `targetAg.paths.hookUser`）。
- 呈现（全部只读，原型为 `.input` 的位置改为文本行）：
  - 按 Agent 分组：每个 Agent 一组，组头 = 显示名 + 安装状态徽标；
  - 组内逐行：事件名（mono）、匹配器（mono）、执行命令（等宽块）、hooks 文件落点（mono 11.5px `--tx-3`）；
  - 读盘错误（校验或 `installed_entries` 任一返回错误）：该 Agent 组标琥珀（amber pill + 错误信息，amber 系仅此处入场）；
  - 片段预览：`entry_preview` 产物入 `.json-pre` 高亮块（原型同位）；Agent 下拉切换即时更新；exe 未定位时以占位路径渲染并在块内说明原因（本页只读，无禁用按钮）。

### 3.3 右栏说明面板：HookView 字段说明列表逐项形态

| 数据 | 原型锚点 | 呈现 |
|---|---|---|
| 入口作用（purposes[entry]） | 原型「说明」字段位（`.input`，只读改文本） | 面板首段一句话 |
| 字段名 | 原型无 | 每条字段一行：字段名 mono + 显示名 |
| 必填 | 原型无 | 视图按 `input.required` 标出的字段名尾随 `.pill` 中性徽标「必填」；非必填不标（FieldSpec 不含必填，由视图装配） |
| 字段含义（说明文本） | 原型无 | 字段名下一行 12px `--tx-3` 说明文本 |
| 切换 Agent / 入口 | — | 说明随所选 Agent 与入口即时更新（同名入口在不同 Agent 的事件名与字段不同，说明按 Agent 分别书写） |

---

## 4. MCP 页与 McpView 落位

### 4.1 布局

```mermaid
flowchart LR
    subgraph MCP["MCP 页（两栏 split-page）"]
        L["左栏：Agent 列表<br/>显示名 · 用户级落点形态 pill · 登记状态徽标"]
        R["右栏：登记描述<br/>形态 · 路径或注册表说明 · 重复策略 · 状态<br/>+ 条目预览 / 手工命令<br/>+ 安装提示"]
    end
    L -->|选中 Agent| R
```

- 原型锚点：`renderMcpPage` 的 `.split-page` 两栏结构、`.item-card` 左栏卡、`.editor-head` 详情头、`.blk` + `.blk-h/.blk-tools` + `pre.json-pre` 条目预览、`targetAg.paths.mcpUser` 路径文本。
- 本页正本只有一个内置服务 `forge`：左栏列的是 **Agent**（AGENTS 清单），不是 MCP 服务清单——每卡三行：显示名、用户级落点形态（mono pill）、登记状态徽标。原型的多服务列表、`+ 新增 MCP 服务`、启用开关、删除钮均不画（studio-mcp-page 方案段裁决）。

### 4.2 McpView 字段呈现

| McpView 字段 | 原型锚点 | 呈现 |
|---|---|---|
| 形态 | 左栏卡 transport 位 `.pill mono` | 卡片与登记描述各一枚形态 pill |
| 落点 | `.blk-h` 内 `.blk-tools` 的 `targetAg.paths.mcpUser`（mono 11px） | 条目预览块头部显示文件路径（该 Agent 用户级） |
| 注册表说明 | 原型无 | 形态为注册表时，落点位显示文案「注册表登记，需在 Claude Code 内查看」——如实呈现：状态徽标为中性「注册表」而非绿/红，本页不发起外部命令、不读盘 |
| 重复策略 | 原型无 | 登记描述区一行只读文本 |
| 条目文本 | `pre.json-pre` + `highlightJson` | 「条目预览」等宽块：JSON 形态高亮（JSON 为 pretty 加换行），TOML 为 forge 表段纯等宽块；与安装写入同一渲染函数，所见即所写 |
| 手工命令 | 原型无 | 注册表形态新增「手工登记 / 移除命令」blk：两条命令各一个等宽块，块头带复制动作；非注册表形态不出现此块 |
| 提示 | 原型无 | 右栏底部「安装提示」区：逐条只读文本；ProjectOnly 提示不显示 |
| 状态 | `multiAgentBadges` / `.mini-b` | 左栏卡徽标行 + 详情头徽标行 |
| 文件不可解析 | 原型无 | 登记描述标琥珀 + 带文件名前缀的原因文本（amber 系仅此处入场） |

---

## 5. 共用小零件清单与走查核对

### 5.1 共用小零件（widgets 既有，四页皆可取用；不新造变体组件）

| 零件 | 形态 | 原型锚点 | 使用页 |
|---|---|---|---|
| 徽标行 | `.pill` / `.pill.green` / `.pill mono` / `.mini-b` / `multiAgentBadges` | `.pill` 家族、`.mini-b`（10.5px、4px 圆角、title=Agent 名）、`multiAgentBadges` | 四页（列表卡用 `.mini-b`，详情头用 `.pill`） |
| 等宽文本块 | `.code-area` / `.md-view` / `.preview-area` / `pre.json-pre` | 对应选择器 | 技能页（三段内容）、专家团页（产物）、Hooks 页（命令与片段）、MCP 页（条目与手工命令） |
| 说明面板 | 无状态面板：标题 + 字段行（mono 字段名 + 说明文本） | 原型 `.blk/.blk-h` 骨架承载；面板组件本体由本 spec G3 交付 | 技能/专家团页（派生字段说明）、Hooks 页（入口作用与字段说明） |
| 文件清单 | `.pkg-tree-h` + `.tree-node` 树 | `.pkg-split` 左窄列 | 仅技能页 |

各页独有部分：技能页 = 文件树 + 三段切换 + 条件产物 pill；专家团页 = 两段切换 + 落点路径文本；Hooks 页 = 三栏布局 + 折叠说明面板 + 按 Agent 分组详情；MCP 页 = Agent 列表卡 + 登记描述 + 手工命令块 + 提示区。四页互不引用对方的渲染函数与模块状态。

### 5.2 状态词汇（四页全集）

| 状态 | 形态 | 锚点 |
|---|---|---|
| 已装（绿） | `.pill.green` / `.mini-b.synced` | `singleAgentBadge('synced')` |
| 未装（中性） | `.pill` 无色类 | `singleAgentBadge(else)` |
| 内置 | `.pill` 中性「内置」 | `s.builtin ? '<span class="pill">内置</span>'` |
| 外部/注册表（只读标注） | `.pill` 中性（「外部」/「注册表」） | `r.status === 'external'` 分支形态复用 |
| 读盘错误（琥珀） | amber pill + 错误信息 | `.pill.amber` 形态；仅 Hooks 页错误行、MCP 页解析失败处入场 |

### 5.3 走查核对表（release 截图 × 4，1280 档）

#### ① 技能页

| 核对点 | 判据 |
|---|---|
| 页面数据源 | 技能页渲染只消费 SkillView 结构；源文/Markdown/Agent 渲染内容与 `render_skill_files` 一致 |
| 文件树 | 「技能包文件 (N)」+ `.tree-node`（mono 12px、26px 节高、SKILL.md 最前）；条件产物节点带中性「条件」pill |
| 派生字段说明 | Agent 渲染预览下出现说明面板：extra_fields / 不落盘 MCP 工具 / Codex 条件文件，每条含触发条件；只读无开关 |
| 落点目录 | 编辑条右侧 mono 11.5px，随目标 Agent 变化 |
| 徽标行 | 内置 pill + `.mini-b` 每 Agent 徽标 |

#### ② 专家团页

| 核对点 | 判据 |
|---|---|
| 页面数据源 | 渲染只消费 ExpertView 结构；产物与 `render_expert` 一致 |
| 分段切换 | Markdown 预览（默认）/ Agent 产物预览，两段；无文件树 |
| 追加字段说明 | 产物预览下说明面板：extra_fields / sandbox_mode（条件：只读专家）/ 不落盘 MCP 工具；无角色、无只读开关 |
| 落点文件 | 编辑条右侧 mono 11.5px 路径 |

#### ③ Hooks 页

| 核对点 | 判据 |
|---|---|
| 三栏布局 | 左栏入口列表（4 入口 + 每 Agent `.mini-b` 徽标）→ 中栏按 Agent 分组 → 右栏说明面板；右栏可折叠、与中栏可拖宽；1280 档取证 |
| 中栏字段 | 每 Agent 组内：事件名、匹配器（mono）、命令（等宽块）、hooks 文件落点（mono 11.5px）、状态徽标；全部只读，无 input/开关 |
| 片段预览 | `entry_preview` 内容入 `.json-pre` 高亮块；Agent 下拉切换即时更新；exe 缺失时占位路径 + 原因说明 |
| 说明面板 | 首段入口作用一句话；字段逐项 = 字段名 mono + 显示名 + 含义；视图标出的必填字段尾随「必填」中性 pill |
| 错误行 | 读盘错误的 Agent 组标琥珀 + 错误信息，其余组不受影响 |
| 无越界 | 页面模块无按应用的分支（lint 子规则 d/e），无新建/删除/保存/安装按钮 |

#### ④ MCP 页

| 核对点 | 判据 |
|---|---|
| 左栏 | 列 Agent 而非服务：显示名 / 落点形态 mono pill / 登记状态徽标；无「+ 新增」、无开关 |
| 登记描述 | 形态 pill、文件路径（mono 11px）或注册表说明、重复策略一行、状态徽标齐全 |
| 条目预览 | JSON 形态 `.json-pre` 高亮且与安装写入一致；TOML 形态为 forge 表段等宽块 |
| 注册表形态 | 状态如实为「注册表」中性标注 + 文案「需在 Claude Code 内查看」；出现手工登记/移除命令等宽块且可复制；本页未发起外部命令 |
| 提示区 | 逐条只读安装提示；ProjectOnly 提示不出现 |
| 解析失败 | 标琥珀 + 带文件名前缀的原因 |
