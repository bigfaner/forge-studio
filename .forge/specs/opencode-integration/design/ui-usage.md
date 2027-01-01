# OpenCode 接入 UI 使用方式与交互设计

```yaml
spec: opencode-integration
scope: Forge Studio 桌面端 Agent 域（宿主选择器、集成总览、MCP、Hooks、技能、专家）与慢层 UI 走查场景
ref:
  - .forge/specs/opencode-integration/spec.md
  - .forge/specs/pi-integration/design/ui-usage.md
  - .forge/specs/forge-studio/design/ui-design.md
  - docs/design/flow-and-interaction.md
```

## 1. 设计边界与现状对齐判据

本次 OpenCode 接入遵循**最小必要**与**既有组件零新造**原则：Forge Studio 桌面端 Agent 域已由 `AGENTS` 与既有视图函数驱动，UI 源码仅改动 `crates/forge-ui/src/catalog.rs`（`AGENT_PICKER_ORDER`）与 `crates/forge-ui/src/mcp_page.rs`（`format_label`），其余页面均由既有骨架自动承载。

### 与现状逐位一致的对照点

| 页面 / 组件 | 现状真身对照 | OpenCode 接入变化 |
|---|---|---|
| Agent 选择器（`common/widgets/agent_picker.rs` + `catalog.rs`） | `Select` 下拉，左 `display_name` + 右等宽 `root_hint`，支持按名称与路径搜索 | 仅在 `AGENT_PICKER_ORDER` 末尾追加 `Agent::OpenCode`（第 5 位） |
| 集成总览（`integration_page.rs`） | 顶部 `integration-agent-picker` + 全宽 5 列双态表（勾选 / 条目 / 用户级 / 项目级 / 快捷） | 零结构改动；按 `AGENTS` 自动扫描 OpenCode 技能、专家、4 条 Hook 与 1 条 MCP |
| MCP 页（`mcp_page.rs`） | 顶部 `mcp-agent-picker` + 单张 `Collapsible` 正本卡（默认展开）+ 可选 `安装提示` 块 | 仅补齐 `McpFormat::OpenCodeJson` 的 `format_label` 文案分支 |
| Hooks 页（`hooks_page.rs`） | 顶部 `hooks-agent-picker` + 4 张只读 `Collapsible` 卡片平铺（无安装写入口） | 零结构改动；OpenCode 4 条 Hook 全受支持，展开显示 `plugins/forge.ts` 与配置头预览 |
| 技能 / 专家页（`skills_page.rs`、`experts_page.rs`） | 共用 `capability_shell` + 三页签；「Agent 渲染」页签复用 `agent_picker` | 零结构改动；选中 `OpenCode` 即预览带 `mode: subagent` 的 Markdown 与只读 `permissions` 拒绝块 |

---

## 2. 宿主选择器（`AGENT_PICKER_ORDER`）

| 属性 | 设计定案 | 来源与约束 |
|---|---|---|
| 排位 | 第 5 位（索引 `4`，末尾追加） | `AGENT_PICKER_ORDER = [Agent::Antigravity, Agent::Codex, Agent::ClaudeCode, Agent::Pi, Agent::OpenCode]`；保持前 4 项既有索引与默认首项不变 |
| 展示名称 | `OpenCode` | 取自 `Agent::OpenCode.definition().identity.display_name` |
| `root_hint` | `~/.config/opencode` | 由 `catalog::agent_picker_options()` 从 `user.skill_dir`（`.config/opencode/skills`）取父目录自动推导，零特判 |
| 搜索匹配 | 输入 `opencode` / `open` / `.config` 均可命中 | 复用 `AgentPickerOption::matches` 大小写不敏感子串匹配 |
| 跨页共享 | 集成总览、Hooks、MCP、技能/专家「Agent 渲染」共用所选 Agent | 切顶栏项目时留在当前分段并仅刷新项目上下文，不跳回概览 |

- **集成页列头路径提示对照**：`integration_page.rs::agent_root_hint` 取 `user.skill_dir` 首段路径组件，用户级列头展示 `用户级（~/.config）`（与 Antigravity `~/.gemini`、Pi `~/.pi` 同口径）；格内次行相对路径精确展示用户级 `.config/opencode/...`、项目级 `.opencode/...`，悬停 tooltip 显示完整绝对路径，点击复制完整相对路径。

---

## 3. MCP 页：`McpFormat::OpenCodeJson`

### 3.1 `format_label` 文案

| `McpFormat` 变体 | `format_label` 中文文案 | 对齐判据 |
|---|---|---|
| `Registry` | `注册表` | 既有 |
| `JsonEntry` | `JSON 条目` | 既有 |
| `JsonEntryWithEagerTools` | `JSON 条目（含 eager 清单）` | 既有 |
| `JsonEntryWithDirectExposure` | `JSON 条目（直连暴露）` | 既有 |
| `OpenCodeJson` | **`OpenCode JSON`** | 新增；与 spec §2.1 口径一致，清晰区分顶层 `mcp` 键与数组 `command` 形态 |
| `Toml` | `TOML 表` | 既有 |

### 3.2 正本卡收起态与展开态呈现（复用既有 `service_card`）

- **收起态卡头（`mcp-header`）**：`ChevronRight` + `MCP 正本` + 次级摘要 `OpenCode JSON · forge`。
- **展开态正文（默认展开）**：
  - `形态`：`OpenCode JSON`
  - `服务`：`forge`（等宽字体 `theme.mono_font_family`）
  - `重复策略`：`同名键已存在时覆盖`（`DuplicatePolicy::Overwrite`，覆盖顶层 `mcp.forge` 并保留同文件内 `provider` 与第三方 `mcp.*`；兼容 `DuplicatePolicy::Skip` 判定）
  - `作用域`（两级并列行，复用 `scope_row`）：
    - **用户级**：状态胶囊（`用户级 · 已登记 / 待更新 / 未登记 / 配置无效 / 不可用`）+ 完整绝对路径 + 复制按钮（`mcp-user-copy-target`）。路径由内核经 `.jsonc` 优先解析给出：同目录已存在 `opencode.jsonc` 时显示 `~/.config/opencode/opencode.jsonc`，否则显示 `~/.config/opencode/opencode.json`。
    - **项目级**：状态胶囊（`项目级 · ...`）+ 完整绝对路径 + 复制按钮（`mcp-project-copy-target`）。同目录已存在 `.opencode/opencode.jsonc` 时显示 `{project_root}/.opencode/opencode.jsonc`，否则显示 `{project_root}/.opencode/opencode.json`；未选项目时灰显 `项目级 · 选择项目后可查看`。
  - `配置片段`（含复制按钮 `mcp-copy-snippet`）：等宽代码块展示顶层 `mcp.forge` 完整 JSON（不写 `environment.FORGE_HOME`）：
    ```json
    {
      "mcp": {
        "forge": {
          "type": "local",
          "command": ["<exe>", "mcp"]
        }
      }
    }
    ```
    未定位 Forge CLI 时显示 `未找到 Forge CLI，无法生成配置片段`。
  - `安装提示`（`hints_block`）：若 `InstallDefinition.hints` 命中当前作用域，在卡片下方渲染 `安装提示` 区块；无提示时不渲染。

- **`.json` / `.jsonc` 读写与状态判别一致性**：内核 `mcp_read` 针对 `OpenCodeJson` 共用 `.jsonc` 优先路径解析，读取时剥离 `//`、`/* */` 注释与尾逗号（保留字符串字面量内的 `https://...` 等），并独立解析数组 `command`（`command[0]` 为命令、`command[1..]` 为 args）与 `environment`，确保 `已登记` / `待更新` / `未登记` / `配置无效` / `不可用` 与集成页外部 MCP 列表判别准确；写回时以标准格式化 JSON 覆盖原路径。

---

## 4. 脚本型 Hook 交互、异常态与状态词汇

### 4.1 两页分工与操作流转

```mermaid
flowchart LR
    subgraph HooksPage["Agent › Hooks（只读查阅面）"]
        H1["Agent Select 选 OpenCode"] --> H2["4 张 Collapsible 卡片<br/>PreToolUse · SubagentStart · SubagentStop · Stop"]
        H2 --> H3["展开态：事件 / 匹配器 / 命令 / 落点 plugins/forge.ts / 配置头开关预览"]
    end

    subgraph IntPage["Agent › 集成总览（唯一写入口）"]
        I1["Agent Select 选 OpenCode<br/>双列直显 User / Project"]
        I1 -->|"点未安装格「安装」"| I2["直接原子写入对应作用域 plugins/forge.ts<br/>目标开关置 true + 5 秒撤销 toast"]
        I1 -->|"点项目级已安装格「卸载」"| I3["免确认直接置 false + 5 秒撤销 toast<br/>（若用户级已装，提示已回落至用户级）"]
        I1 -->|"点用户级已安装格「卸载」"| I4["确认框（对象 · 落点 · 影响所有项目）<br/>确认后置 false"]
        I3 & I4 -->|"该作用域 4 条全关"| I5["内核物理删除对应作用域 plugins/forge.ts<br/>4 行回到「未安装」且收起相对路径"]
        I1 -->|"托管头损坏 / 缺字段"| I6["格显「未知」灰描边胶囊 + 「覆盖更新」<br/>点击过确认框；无托管标记则 fail-closed 报错"]
    end

    IntPage -.行内「详情」Popover / 快捷查阅.-> HooksPage
```

### 4.2 OpenCode 4 条脚本型 Hook 展示口径

4 条入口在 OpenCode 下**全部受支持（`supported = true`）**，遵守健康静默原则，Hooks 页与集成页均不显示「不支持」胶囊：

| 入口键 | 主行事件名 | 匹配器展示 | 落点相对路径（User / Project） |
|---|---|---|---|
| `pre-tool-use` | `PreToolUse` | `mcp__forge__\|^subagent$` | `.config/opencode/plugins/forge.ts` / `.opencode/plugins/forge.ts` |
| `worker-start` | `SubagentStart` | `*`（集成页主行不拼 matcher） | 同上 |
| `worker-stop` | `SubagentStop` | `*`（集成页主行不拼 matcher） | 同上 |
| `stop` | `Stop` | `*`（集成页主行不拼 matcher） | 同上 |

- **外部 Hook 兼容**：`external_hooks` 遇到 `HooksShape::ManagedScript` 返回空列表，集成页不产生 JSON 解析错误行。
- **Hooks 页展开预览**：复用既有 `detail_column` 与 `preview_column`（「JSON 配置片段预览」区块 + `hooks-copy-preview-{key}` 一键复制按钮），展示 `hooks_config::entry_preview` 返回的单条布尔开关预览片段；落点行（`hooks-kv-target`）显示真实 `plugins/forge.ts` 路径并支持复制（`hooks-copy-target-{key}`）。

### 4.3 托管头损坏（`Unavailable`）、非托管同名文件与全关删除

| 场景 | 触发条件 | 集成总览表现 | Hooks 页表现 | 恢复 / 后续动作 |
|---|---|---|---|---|
| 托管头 JSON 损坏或缺字段 | `plugins/forge.ts` 含托管标记但配置头无法解析或缺开关字段，读面返回 `ViewStatus::Unavailable(reason)` | 对应作用域 4 条 Hook 格均显示 **`未知`**（`PillVariant::Gray` / `TagPreset::SecondaryOutline`），保留次行相对路径便于定位，格内按钮为 **`覆盖更新`** | `AgentHooksCard.unavailable_reason = Some(reason)`（对应状态词 **`不可用`** / `PillVariant::Amber`）；4 张卡片仍可读事件/匹配器/命令/落点/预览，不空白崩页 | 点集成页「覆盖更新」过确认框后重建受管 `plugins/forge.ts` |
| 同名文件不含托管标记 | 目录已有用户自写 `plugins/forge.ts`（无托管标记），尝试安装或覆盖 | 写径 fail-closed 拒绝覆写，弹出**不自动隐藏**错误 toast（`Notification::error(...).autohide(false)`，`安装失败：{内核原因}`），原文件零改动 | 只读，不改动原文件 | 用户自行备份或移走同名文件后重试安装 |
| 4 条 Hook 全部关闭 | 卸载某作用域下最后一条已开启的 Hook | 内核自动物理删除该作用域 `plugins/forge.ts`；4 行该列全部切回 **`未安装`**（`PillVariant::Default`）+「安装」按钮，次行相对路径收起 | 刷新后落点仍展示目标路径，配置头预览照常可读 | 项目级刚卸载时可在 5 秒内点 toast「撤销」（`integration-undo-btn`）重建 `plugins/forge.ts` 并恢复该条开关 |

### 4.4 状态与动作词汇表（全应用唯一口径）

| 语境 | 状态 / 动作词 | 样式令牌 / 组件 | 语义说明 |
|---|---|---|---|
| 集成页 Hook / MCP 单元格 | `已安装` | `PillVariant::Green`（`TagPreset::Success`） | 已落盘且与正本一致 |
| 集成页 Hook / MCP 单元格 | `未安装` | `PillVariant::Default`（`TagPreset::Secondary`） | 该作用域未启用或未落盘 |
| 集成页 MCP 单元格 | `待更新` | `PillVariant::Amber`（`TagPreset::Warning`） | 已登记但数组 `command` 等内容过期 |
| 集成页 Hook 单元格（损坏） | `未知` | `PillVariant::Gray`（`TagPreset::SecondaryOutline`） | `ViewStatus::Unavailable` 映射结果，配置头损坏或读盘失败 |
| 集成页动作按钮 | `安装` / `更新` / `卸载` / `覆盖更新` | `Button::outline().small()` | 安装/更新/项目级卸载直执 + 5 秒撤销；用户级卸载与覆盖更新过确认框 |
| MCP 页作用域胶囊 | `已登记` / `待更新` / `未登记` / `配置无效` / `不可用` | `Green` / `Amber` / `Default` / `Red` / `Amber` | 仅状态展示，无写入口 |
| Hooks 页卡片状态 | 健康静默（无绿胶囊）/ `不可用`（异常态） | 无胶囊 / `PillVariant::Amber` | OpenCode 4 条均受支持，不渲染「不支持」胶囊 |
| 失败反馈 | 常驻错误 toast | `Notification::error(...).autohide(false)` | 右下角避让 24px 状态栏，不自动隐藏 |

---

## 5. 慢层 UI 走查场景与视觉验收要点

按 `crates/forge-ui/tests/AGENTS.md` 规范，使用 `--profile walkthrough` 在 `1280×820` 视口下新增 2 个走查场景；全部经真实元素 ID 交互并配 `settle_when`、落盘文件内容断言与必会失败的 `ExpectState` 断言，同场景截图不得字节相同。

### 环境隔离：`clear_opencode_dirs()`

两个场景首尾均执行 `clear_opencode_dirs()`：清理隔离 `FORGE_HOME` 下的用户级目录 `{forge_home}/.config/opencode` 与项目级目录 `{forge_home}/project/.opencode`（存在即 `remove_dir_all`），杜绝跨场景残留污染。

### 场景 1：`integration-opencode-dual-scope`（`crates/forge-ui/tests/visual/scenarios/integration.rs`）

验证集成页 OpenCode 双作用域（用户级含 `AGENTS.md`、项目级无 `AGENTS.md`）整体安装流程、落盘产物与 MCP 页 `OpenCode JSON` 文案呈现：

- **操作序列与关键帧**：
  1. `Resize(1280×820)` → `clear_opencode_dirs()` → `badge_fixture_steps(PageId::Integration)` 进入集成页。
  2. 点击 `integration-agent-picker` 打开下拉，选择第 5 项 `OpenCode`（`agent_card_ix("OpenCode")`），等待扫描收敛。
  3. 点击 `install-to-agent` 打开整体安装确认框（默认用户级），断言 `overall-blocks` 包含 `AGENTS.md` → 截帧 `opencode-user-dialog`。
  4. 点击 `scope-choice-project` 切至项目级，等待 `overall-blocks` 更新为含 `不涉及指令托管块`；点击 `confirm-install` 执行项目级安装，等待成功 toast 到场。
  5. 落盘断言：
     - `{forge_home}/project/.opencode/opencode.json` 存在，解析 JSON 断言顶层 `mcp.forge.type == "local"`、`mcp.forge.command` 为 `["<exe>", "mcp"]` 且不含 `environment.FORGE_HOME`；
     - `{forge_home}/project/.opencode/plugins/forge.ts` 存在；
     - `{forge_home}/project/.opencode/AGENTS.md` 不存在；
     - 用户级 `{forge_home}/.config/opencode/plugins/forge.ts` 未被写入 → 截帧 `opencode-project-installed`。
  6. 点击侧栏切换至 MCP 页（`PageId::Mcp`），点击 `mcp-agent-picker` 选择 `OpenCode`，等待 `mcp-card`、`mcp-copy-snippet`、`tag-项目级 · 已登记` 收敛；断言 `mcp_page::format_label(McpFormat::OpenCodeJson) == "OpenCode JSON"` 且 `tag-用户级 · 未登记`、`tag-项目级 · 已登记`、`mcp-copy-snippet` 均可见 → 截帧 `opencode-mcp-label`。
  7. 末尾调用 `clear_opencode_dirs()`。
- **视觉验收要点**：
  - 帧 1（`opencode-user-dialog`）：确认框勾选 `OpenCode`，落点单选在用户目录，`overall-blocks` 明确列出 `~/.config/opencode/AGENTS.md` 托管块，无文字裁切；
  - 帧 2（`opencode-project-installed`）：集成页表格项目级列呈绿胶囊 `已安装` + 次行 `.opencode/...`，用户级列保持中性灰 `未安装`，右下角成功 toast 不遮挡底栏；
  - 帧 3（`opencode-mcp-label`）：MCP 正本卡卡头与形态行显示 `OpenCode JSON`，作用域两行清晰区分 `用户级 · 未登记`（`~/.config/opencode/opencode.json`）与 `项目级 · 已登记`（`.../project/.opencode/opencode.json`），配置片段代码块完整展示顶层 `mcp.forge`；三帧两两字节不同。

### 场景 2：`hooks-opencode-single-toggle`（`crates/forge-ui/tests/visual/scenarios/hooks.rs`）

验证 OpenCode 4 条脚本型 Hook 的单条关闭同步 `plugins/forge.ts`、Hooks 页只读预览与全关物理删除：

- **操作序列与关键帧**：
  1. `Resize(1280×820)` → `clear_opencode_dirs()` → 经生产写径 `install_run(Agent::OpenCode, Scope::Project)` 预装 OpenCode 项目级（4 条 Hook 全开）→ `badge_fixture_steps(PageId::Integration)` 进入集成页。
  2. 集成页选择 `OpenCode`，在 `integration-search-input` 输入 `"hook"` 筛选出 4 条 `Hook · Forge 内置` 行。
  3. 点击 `Stop` 行项目级列 `integration-row-{ix}-project-act`（「卸载」，项目级可逆免确认），等待非 busy 收敛；落盘断言 `{forge_home}/project/.opencode/plugins/forge.ts` 仍在场，且受管配置头 `hooks.stop == false`、其余 3 条（`pre-tool-use` / `worker-start` / `worker-stop`）保持 `true` → 截帧 `opencode-hooks-partial-off`。
  4. 点击侧栏切至 Hooks 页（`PageId::Hooks`），点击 `hooks-agent-picker` 选择 `OpenCode`，断言 4 张卡片（`hooks-card-pre-tool-use` / `worker-start` / `worker-stop` / `stop`）全部可见且无 `hooks-card-unsupported-*` 胶囊；点击 `hooks-card-header-pre-tool-use` 展开，断言 `hooks-kv-target`（路径以 `plugins/forge.ts` 结尾）、`hooks-preview-pre-tool-use`、`hooks-copy-preview-pre-tool-use` 均可见 → 截帧 `opencode-hooks-page-expanded`。
  5. 点击侧栏切回集成页（`PageId::Integration`），选择 `OpenCode` 并搜索 `"hook"`，依次点击 `PreToolUse`、`SubagentStart`、`SubagentStop` 行的项目级「卸载」；落盘断言 `{forge_home}/project/.opencode/plugins/forge.ts` 已被物理删除，且 4 行项目级按钮全部恢复为「安装」 → 截帧 `opencode-hooks-all-removed`。
  6. 末尾调用 `clear_opencode_dirs()`。
- **视觉验收要点**：
  - 帧 1（`opencode-hooks-partial-off`）：集成页 4 条 Hook 行中仅 `Stop` 项目级呈中性灰 `未安装` +「安装」，其余 3 条保持绿胶囊 `已安装` + 次行 `.opencode/plugins/forge.ts`；
  - 帧 2（`opencode-hooks-page-expanded`）：Hooks 页 4 张 OpenCode 卡片健康静默无「不支持」胶囊；`PreToolUse` 展开态落点清晰指向 `plugins/forge.ts` 且带复制按钮，JSON 配置头开关预览清晰可读；
  - 帧 3（`opencode-hooks-all-removed`）：全关后 4 条 Hook 项目级全部恢复中性灰 `未安装` +「安装」、次行相对路径收起、右下角弹出带「撤销」的成功 toast；三帧两两字节不同。

---

## 6. 实现交接面

| 交接项 | 改动文件 | 核对要点 |
|---|---|---|
| Agent 选择器追加 OpenCode | `crates/forge-ui/src/catalog.rs` | `AGENT_PICKER_ORDER` 扩为 5 项且 `Agent::OpenCode` 在第 5 位（索引 `4`）；单测验证 `agent_picker_options()` 输出 `("OpenCode", "~/.config/opencode")` |
| MCP 形态文案 | `crates/forge-ui/src/mcp_page.rs` | `format_label(McpFormat::OpenCodeJson)` 返回 `"OpenCode JSON"`；补齐 `format_label` 单测 |
| 走查场景 | `crates/forge-ui/tests/visual/scenarios/{integration,hooks}.rs`（`mod.rs` 已注册两模块，无需新增模块项） | 新增 `integration-opencode-dual-scope` 与 `hooks-opencode-single-toggle` 2 个场景，首尾调用 `clear_opencode_dirs()` 并附落盘文件内容断言，跑 `--profile walkthrough` 出图且 `index.md` 全绿 |
