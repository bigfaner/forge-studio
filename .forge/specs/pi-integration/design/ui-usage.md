# Pi 接入 UI 使用方式与交互设计

```yaml
spec: pi-integration
scope: Forge Studio 桌面端 Agent 域（集成总览、Hooks、MCP、技能、专家）与 Agent 选择器
ref:
  - .forge/specs/pi-integration/spec.md
  - .forge/specs/forge-studio/design/ui-design.md
  - docs/design/flow-and-interaction.md
```

## 1. 设计边界与现状对齐判据

本次 Pi 接入严格遵循**最小必要**与**既有组件零新造**原则：Forge Studio 桌面端 Agent 域已由 `AGENTS` 与各视图函数驱动，UI 实现仅改动 `crates/forge-ui/src/catalog.rs`（`AGENT_PICKER_ORDER`）与 `crates/forge-ui/src/mcp_page.rs`（`format_label`），其余页面均由既有骨架自动承载。

### 与现状逐位一致的对照点

| 页面 / 组件 | 现状真身对照 | Pi 接入变化 |
|---|---|---|
| Agent 选择器（`common/widgets/agent_picker.rs` + `catalog.rs`） | `Select` 下拉，左 `display_name` + 右等宽 `root_hint`，支持按名称与路径搜索 | 仅在 `AGENT_PICKER_ORDER` 末尾追加 `Agent::Pi` |
| 集成总览（`integration_page.rs`） | 顶部 `integration-agent-picker` + 全宽 5 列双态表（勾选 / 条目 / 用户级 / 项目级 / 快捷位） | 零结构改动；按 `AGENTS` 自动扫描 Pi 技能、专家、4 条 Hook 与 1 条 MCP |
| MCP 页（`mcp_page.rs`） | 顶部 `mcp-agent-picker` + 单张 `Collapsible` 正本卡（默认展开）+ 可选 `安装提示` 块 | 仅补齐 `McpFormat::JsonEntryWithDirectExposure` 的 `format_label` 文案分支 |
| Hooks 页（`hooks_page.rs`） | 顶部 `hooks-agent-picker` + 4 张只读 `Collapsible` 卡片平铺（无安装写入口） | 零结构改动；Pi 4 条 Hook 全受支持，展开显示 `extensions/forge.ts` 与配置头预览 |
| 技能 / 专家页（`skills_page.rs`、`experts_page.rs`） | 共用 `capability_shell` + 三页签；「Agent 渲染」页签复用 `agent_picker` | 零结构改动；选中 `Pi` 即预览 Markdown 渲染结果与 Pi 工具映射 |

---

## 2. 宿主选择器（`AGENT_PICKER_ORDER`）

| 属性 | 设计定案 | 来源与约束 |
|---|---|---|
| 排位 | 第 4 位（索引 `3`，末尾追加） | `AGENT_PICKER_ORDER = [Agent::Antigravity, Agent::Codex, Agent::ClaudeCode, Agent::Pi]`；保持前 3 项既有索引与默认首项不变 |
| 展示名称 | `Pi` | 取自 `Agent::Pi.definition().identity.display_name` |
| `root_hint` | `~/.pi/agent` | 由 `catalog::agent_picker_options()` 从 `user.skill_dir`（`.pi/agent/skills`）取父目录自动推导，零特判 |
| 搜索匹配 | 输入 `pi` / `.pi` / `agent` 均可命中 | 复用 `AgentPickerOption::matches` 大小写不敏感子串匹配 |
| 跨页共享 | 集成总览、Hooks、MCP、技能/专家「Agent 渲染」共用所选 Agent | 切顶栏项目时留在当前分段并仅刷新项目上下文，不跳回概览 |

- **集成页列头路径提示对照**：`integration_page.rs::agent_root_hint` 取首段路径组件，用户级列头展示 `~/.pi`（与 Antigravity `~/.gemini` 同口径）；格内次行相对路径精确展示用户级 `.pi/agent/...`、项目级 `.pi/...`，悬停 tooltip 显示完整绝对路径，点击复制完整相对路径。

---

## 3. MCP 页：`McpFormat::JsonEntryWithDirectExposure`

### 3.1 `format_label` 文案

| `McpFormat` 变体 | `format_label` 中文文案 | 对齐判据 |
|---|---|---|
| `Registry` | `注册表` | 既有 |
| `JsonEntry` | `JSON 条目` | 既有 |
| `JsonEntryWithEagerTools` | `JSON 条目（含 eager 清单）` | 既有同构参照 |
| `JsonEntryWithDirectExposure` | **`JSON 条目（直连暴露）`** | 新增；与 `JsonEntryWithEagerTools` 同构，主形态 + 全角括号特征词，不出内部英文键名 |
| `Toml` | `TOML 表` | 既有 |

### 3.2 卡片呈现（复用既有 `service_card`）

- **收起态卡头（`mcp-header`）**：`ChevronRight` + `MCP 正本` + 次级摘要 `JSON 条目（直连暴露） · forge`。
- **展开态正文（默认展开）**：
  - `形态`：`JSON 条目（直连暴露）`
  - `服务`：`forge`（等宽字体 `theme.mono_font_family`）
  - `重复策略`：`同名键已存在时覆盖`（`DuplicatePolicy::Overwrite`，写入 `mcpServers.forge` 并保留同文件第三方 MCP server）
  - `作用域`（两级并列行，复用 `scope_row`）：
    - 用户级：状态胶囊（`用户级 · 已登记 / 待更新 / 未登记 / 配置无效 / 不可用`）+ 完整绝对路径（`~/.pi/agent/mcp.json`）+ 复制按钮（`mcp-user-copy-target`）
    - 项目级：状态胶囊（`项目级 · ...`）+ 完整绝对路径（`{project_root}/.pi/mcp.json`）+ 复制按钮（`mcp-project-copy-target`）；未选项目时灰显 `项目级 · 选择项目后可查看`
  - `配置片段`（含复制按钮 `mcp-copy-snippet`）：等宽代码块展示 `mcpServers.forge` 完整 JSON（含 `"exposure": "direct"`、`"command"`、`"args": ["mcp"]`、`"env": { "FORGE_HOME": "..." }`）；未定位 Forge CLI 时显示 `未找到 Forge CLI，无法生成配置片段`。
  - `安装提示`（`hints_block`）：选中项目且存在 `hints` 时，在卡片下方渲染 `安装提示` 区块并逐条列出原文（含 Pi 项目信任提示）。

---

## 4. 脚本型 Hook 交互、异常态与项目信任提示

### 4.1 两页分工与操作流转

```mermaid
flowchart LR
    subgraph HooksPage["Agent › Hooks（只读查阅面）"]
        H1["Agent Select 选 Pi"] --> H2["4 张 Collapsible 卡片<br/>PreToolUse · SubagentStart · SubagentStop · Stop"]
        H2 --> H3["展开态：事件 / 匹配器 / 命令 / 落点 forge.ts / 配置头开关预览"]
    end

    subgraph IntPage["Agent › 集成总览（唯一写入口）"]
        I1["Agent Select 选 Pi<br/>双列直显 User / Project"]
        I1 -->|"点未安装格「安装」"| I2["直接写入对应作用域 forge.ts<br/>布尔开关置 true + 5 秒撤销 toast"]
        I1 -->|"点项目级已安装格「卸载」"| I3["直接置 false + 5 秒撤销 toast<br/>（若用户级已装，提示回落用户级）"]
        I1 -->|"点用户级已安装格「卸载」"| I4["确认框（对象 · 落点 · 影响所有项目）<br/>确认后置 false"]
        I3 & I4 -->|"该作用域 4 条全关"| I5["内核删除对应作用域 forge.ts<br/>4 行回到「未安装」且收起相对路径"]
        I1 -->|"托管头损坏 / 缺字段"| I6["格显「未知」灰描边胶囊 + 「覆盖更新」<br/>点击过确认框；无托管标记则 fail-closed 报错"]
    end

    IntPage -.行内「详情」Popover / 快捷查阅.-> HooksPage
```

### 4.2 Pi 4 条脚本型 Hook 展示口径

4 条入口在 Pi 下**全部受支持（`supported = true`）**，遵守健康静默原则，Hooks 页与集成页均不显示「不支持」胶囊：

| 入口键 | 主行事件名 | 匹配器展示 | 落点相对路径（User / Project） |
|---|---|---|---|
| `pre-tool-use` | `PreToolUse` | `mcp__forge__\|^forge_subagent$` | `.pi/agent/extensions/forge.ts` / `.pi/extensions/forge.ts` |
| `worker-start` | `SubagentStart` | `*`（集成页主行不拼 matcher） | 同上 |
| `worker-stop` | `SubagentStop` | `*`（集成页主行不拼 matcher） | 同上 |
| `stop` | `Stop` | `*`（集成页主行不拼 matcher） | 同上 |

- **外部 Hook 兼容**：`external_hooks` 遇到 `HooksShape::ManagedScript` 返回空列表，集成页不产生 JSON 解析错误行。
- **Hooks 页展开预览**：复用现有 `preview_column`（「JSON 配置片段预览」区块 + 一键复制按钮），展示 `hooks_config::entry_preview` 返回的单条布尔开关预览片段；落点行显示真实 `extensions/forge.ts` 路径并支持复制。

### 4.3 托管头损坏（`Unavailable`）、非托管同名文件与全关删除

| 场景 | 触发条件 | 集成总览表现 | Hooks 页表现 | 恢复 / 后续动作 |
|---|---|---|---|---|
| 托管头 JSON 损坏或缺字段 | `forge.ts` 含托管标记但配置头无法解析或缺开关字段，读面返回 `ViewStatus::Unavailable(reason)` | 对应作用域 4 条 Hook 格均显示 **`未知`**（`PillVariant::Gray` / `TagPreset::SecondaryOutline`），保留次行相对路径便于定位，动作按钮为 **`覆盖更新`** | 读面标记 `unavailable_reason = Some(reason)`（对应状态词 **`不可用`** / `PillVariant::Amber`）；4 张卡片仍可读事件/命令/落点/预览，不空白崩页 | 点集成页「覆盖更新」过确认框后重建受管 `forge.ts`；若后续需在 Hooks 页显式告警，复用 `widgets::warning_alert` 置于卡片顶，不新造组件 |
| 同名文件不含托管标记 | 目录已有用户自写 `forge.ts`（无托管标记），尝试安装或覆盖 | 写径 fail-closed 拒绝覆写，弹出**不自动隐藏**错误 toast（`autohide(false)`，`安装失败：{内核原因}`），原文件零改动 | 只读，不改动原文件 | 用户自行备份或移走同名文件后重试安装 |
| 4 条 Hook 全部关闭 | 卸载某作用域下最后一条已开启的 Hook | 内核自动删除该作用域 `forge.ts`；4 行该列全部切为 **`未安装`**（`PillVariant::Default`）+「安装」按钮，次行相对路径隐藏 | 刷新后落点仍展示目标路径，预览照常可读 | 项目级刚卸载时可在 5 秒内点 toast「撤销」重建 `forge.ts` 并恢复该条开关 |

### 4.4 状态与动作词汇表（全应用唯一口径）

| 语境 | 状态 / 动作词 | 样式令牌 / 组件 | 语义说明 |
|---|---|---|---|
| 集成页 Hook / MCP 单元格 | `已安装` | `PillVariant::Green`（`TagPreset::Success`） | 已落盘且与正本一致 |
| 集成页 Hook / MCP 单元格 | `未安装` | `PillVariant::Default`（`TagPreset::Secondary`） | 该作用域未启用或未落盘 |
| 集成页 MCP 单元格 | `待更新` | `PillVariant::Amber`（`TagPreset::Warning`） | 已登记但 command / `FORGE_HOME` 过期 |
| 集成页 Hook 单元格（损坏） | `未知` | `PillVariant::Gray`（`TagPreset::SecondaryOutline`） | `ViewStatus::Unavailable` 映射结果，配置头损坏或读盘失败 |
| 集成页动作按钮 | `安装` / `更新` / `卸载` / `覆盖更新` | `Button::outline().small()` | 安装/更新/项目级卸载直执 + 5 秒撤销；用户级卸载与覆盖更新过确认框 |
| MCP 页作用域胶囊 | `已登记` / `待更新` / `未登记` / `配置无效` / `不可用` | `Green` / `Amber` / `Default` / `Red` / `Amber` | 仅状态展示，无写入口 |
| Hooks 页卡片状态 | 健康静默（无绿胶囊）/ `不可用`（异常态） | 无胶囊 / `PillVariant::Amber` | Pi 4 条均受支持，不渲染「不支持」胶囊 |
| 失败反馈 | 常驻错误 toast | `Notification::error(...).autohide(false)` | 右下角避让 24px 状态栏，不自动隐藏 |

### 4.5 项目信任 `hints` 呈现

Pi 在 `InstallDefinition.hints` 中声明 `HintScope::ProjectOnly` 的项目信任提示（说明 `.pi/` 下的项目级扩展与 MCP 配置需在 Pi 中信任该项目目录后生效），复用三处既有承载面：

1. **MCP 页 `安装提示` 区块**：有项目上下文时自动渲染在正本卡下方，显示 `安装提示` + `N 条` + 完整中文提示原文。
2. **集成页整体安装 toast**：项目级整体安装成功且 emit 流命中该 hint 时，经 `catalog::emit_host_hint` 自动追加提示尾句（用户级安装不触发）。
3. **CLI 标准输出**：`forge install --agent pi --scope project` 直接输出该 `HintScope::ProjectOnly` 提示文本。

---

## 5. 慢层 UI 走查场景与视觉验收要点

按 `crates/forge-ui/tests/AGENTS.md` 规范，使用 `--profile walkthrough` 在 `1280×820` 视口下新增 2 个走查场景；全部通过真实元素 ID 交互并配合 `settle_when` 与必会失败的 `ExpectState` 断言，同场景截图不得字节相同。

### 场景 1：`integration-pi-dual-scope`（集成页 Pi 双作用域切换）

- **前置夹具**：隔离 `FORGE_HOME` 与夹具项目工作区，初始无 `~/.pi/agent/` 与 `{project}/.pi/` 落盘文件。
- **操作序列与关键帧**：
  1. 进入集成页，点击 `integration-agent-picker` 打开下拉，断言存在 `Pi` 与 `~/.pi/agent`，选择第 4 项 `Pi`，等待 `integration-table-loading` 消失且 `selected_agent == Some("Pi")` → 截帧 `pi-selected-initial`。
  2. 搜索定位目标条目（如 `forge` MCP 或 `PreToolUse` Hook），点击其**项目级列** `integration-row-{ix}-project-act`（「安装」），等待重扫收敛 → 截帧 `pi-project-installed`。
  3. 点击同一行**用户级列** `integration-row-{ix}-user-act`（「安装」），等待重扫收敛 → 截帧 `pi-user-installed`。
- **状态断言与视觉验收要点**：
  - 下拉选项 `Pi` 右侧等宽 `root_hint` `~/.pi/agent` 完整显示无截断；
  - 帧 1：用户级列与项目级列均呈中性灰 `未安装` + `outline` 描边「安装」按钮，项目级列头显示夹具项目名，5 列总宽不溢出 `1280px` 视口；
  - 帧 2：**仅项目级列**变绿胶囊 `已安装` +「卸载」+ 次行相对路径 `.pi/...`，**用户级列保持 `未安装`**；右下角弹出带「撤销」的成功 toast 且不遮挡底栏；
  - 帧 3：用户级与项目级同时为绿胶囊 `已安装`，次行相对路径分别清晰展示 `.pi/agent/...` 与 `.pi/...`，无文本重叠或裁切；三张截图两两字节不同。

### 场景 2：`hooks-pi-single-toggle`（Hooks 页 Pi 预览与单条启停同步 `forge.ts`）

> 写入口统一收口于集成总览，Hooks 页为只读查阅面；本场景串联 Hooks 页预览与集成页单条启停，并同步断言磁盘 `forge.ts` 变更与全关删除。

- **前置夹具**：隔离 `FORGE_HOME` 与夹具项目工作区，初始无 `{project}/.pi/extensions/forge.ts`。
- **操作序列与关键帧**：
  1. 进入 Hooks 页，点击 `hooks-agent-picker` 选择 `Pi`，等待状态收敛；断言 4 张卡片（`hooks-card-pre-tool-use` / `worker-start` / `worker-stop` / `stop`）全部可见且无 `hooks-card-unsupported-*` 胶囊；点击 `hooks-card-header-pre-tool-use` 展开，等待 `hooks-preview-pre-tool-use` 与 `hooks-kv-target` 可见 → 截帧 `hooks-pi-expanded`。
  2. 切换至集成总览（保持选中 `Pi`），搜索筛选 Hook 行，点击 `PreToolUse` **项目级列**「安装」，等待重扫收敛；断言磁盘 `{project}/.pi/extensions/forge.ts` 存在且配置头中仅 `pre-tool-use` 为 `true`（其余 3 项为 `false`） → 截帧 `pi-hook-single-enabled`。
  3. 点击 `PreToolUse` **项目级列**「卸载」（可逆单项免确认），等待重扫收敛；断言磁盘 `{project}/.pi/extensions/forge.ts` 已被删除，且 4 条 Hook 项目级列全部回到 `未安装` → 截帧 `pi-hook-all-off-removed`。
- **状态断言与视觉验收要点**：
  - 帧 1：Hooks 页 4 张 Pi 卡片健康静默无「不支持」胶囊；展开态落点路径含 `extensions/forge.ts` 且带复制按钮，JSON 配置头开关预览清晰可读；
  - 帧 2：集成页仅 `PreToolUse` 项目级呈绿胶囊 `已安装` + 次行 `.pi/extensions/forge.ts`，其余 3 条 Hook 项目级保持中性灰 `未安装`；
  - 帧 3：全关后 4 条 Hook 项目级全部恢复中性灰 `未安装`、相对路径收起、右下角弹出带「撤销」的成功 toast；磁盘文件已清除；三张截图两两字节不同。

---

## 6. 实现交接面

| 交接项 | 改动文件 | 核对要点 |
|---|---|---|
| Agent 选择器追加 Pi | `crates/forge-ui/src/catalog.rs` | `AGENT_PICKER_ORDER` 扩为 4 项且 `Agent::Pi` 在末尾；单测验证 `agent_picker_options()` 输出 `("Pi", "~/.pi/agent")` |
| MCP 形态文案 | `crates/forge-ui/src/mcp_page.rs` | `format_label(McpFormat::JsonEntryWithDirectExposure)` 返回 `"JSON 条目（直连暴露）"`；补齐 `format_label` 单测 |
| 走查场景 | `crates/forge-ui/tests/visual/scenarios/`（及 `mod.rs` 注册） | 新增 `integration-pi-dual-scope` 与 `hooks-pi-single-toggle` 2 个场景，跑 `--profile walkthrough` 出图且 `index.md` 全绿 |
