# ui-usage：Studio MCP 页 · UI 档位使用方式

```yaml
spec: studio-mcp-page
tier: ui
基准: .forge/specs/forge-studio/design/prototype/studio-v2.html（走查基准，本页对应 renderMcpPage，约 2849 行起）
参照: .forge/specs/studio-shell-skills-experts/design/ui-usage.md（应用壳与组件形态，D1–D11 偏离项沿用，不在此重开）
取证: release 构建截图 × 1，1280 档
```

> **归属修订（用户裁决，2026-12-17）**：读面 `mcp_registration` / `mcp_registered` 归 `capability-views` 交付；本文出现的这两个读面名一律读作 `McpView` 的对应字段（形态 / 落点 / 重复策略 / 条目文本 / 手工命令 / 状态），页面只调 `mcp_view`。

本文说明 MCP 页的使用方式：每条给出「原型锚点（选择器 / 函数名）→ 本 spec 的呈现」。凡因 spec 裁决偏离原型的呈现，集中列在「偏离项」一节；组件与令牌形态沿用应用壳 spec 的 ui-usage.md 口径，正文不重复定义。

本页只做**查看**：按 Agent 看 forge 服务（正本仅一个内置服务）在各 Agent 的登记形态、条目预览与安装提示。新增/编辑/删除/启用、按 Agent 的登记与移除不在本页（留 `studio-mcp-manage`）。

## 0. 布局总图

```mermaid
flowchart TB
    subgraph main["主区 main-wrap"]
        HDR["subtabs 页头 38px<br/>MCP + N 个 Agent ｜（右侧无按钮）"]
        subgraph split["split-page：grid var(--split-left-w, 285px) 1fr + split-resizer 可拖"]
            LEFT["split-left：Agent 卡列表<br/>item-card 三行：显示名 / 用户级落点形态 / 登记状态徽标"]
            RIGHT["split-right"]
            subgraph rc["右栏结构（自上而下）"]
                EH["editor-head：显示名 + 形态 pill + 状态徽标"]
                D1b["登记描述 blk：形态 / 落点 / 重复策略 / 状态（ovl-kv 键值行）"]
                D2b["条目预览 blk：blk-h（标题 + Agent 下拉 + 落点路径）+ 等宽着色块<br/>注册表形态 → 手工登记/移除命令块（可复制）"]
                D3b["安装提示 blk：ovl-sec 列表（HintScope 过滤，仅用户级）"]
            end
        end
    end
    HDR --> split
    LEFT --> rc
```

---

## 1. 布局

### 1.1 页头（subtabs，38px）

- 原型锚点：`renderMcpPage` 的 `.subtabs`——左区 `<b>MCP</b> + <span class="blk-count">N 项</span>`，右区 `#btnAddMcp`（「+ 新增 MCP 服务」btn sm）。
- 本 spec 呈现：左区沿用 **MCP（加粗）+ 「N 个 Agent」计数**（计数语义从「服务数」改为 AGENTS 清单数，`--tx-3` 12px）。右区**无任何按钮**——「+ 新增 MCP 服务」无正本支撑（偏离项 M1）。

### 1.2 分栏（split-page）

- 原型锚点：`.split-page`（`grid-template-columns: var(--split-left-w, 285px) 1fr`）+ `.split-resizer`（6px、col-resize、hover/dragging 蓝条 `rgba(37,99,235,.35)`）。
- 本 spec 呈现：逐位沿用——默认左列 285px 可拖动，交互（hover 蓝条、拖动实时改宽）与技能页/Agent 集成页一致。

### 1.3 左栏 Agent 卡（与 Agent 集成页左栏同形不同内容）

- 原型锚点：MCP 页 `.item-card`（名称行 + `.item-desc` + pill/徽标行）与 Agent 集成页左栏同家族。
- 本 spec 呈现：左栏列 **AGENTS 清单中的每个 Agent**（不是服务清单），每卡三行：

| 行 | 内容 | 形态 |
|---|---|---|
| 1 | 显示名（`identity.display_name`） | mono 加粗 |
| 2 | 用户级落点形态（`mcp_registration` 返回的落点摘要） | mono 11.5px `--tx-3`；注册表形态显示「注册表（claude mcp add）」，文件形态显示文件名（如 `config.toml`、`mcp_config.json`、`.mcp.json`） |
| 3 | 登记状态徽标 | `.pill` 形态：已登记=绿、未登记=中性、注册表形态=中性「注册表」、文件不可解析=琥珀（见 §2.4 状态词汇） |

- **与 Agent 集成页左栏的区分判据**（同 `.item-card` 家族，逐位对照时看内容行）：
  - Agent 集成卡第 2 行是**用户级根目录**（路径），第 3 行是**未装项计数**；
  - 本页卡第 2 行是**落点形态摘要**（文件名或「注册表」），第 3 行是**登记状态徽标**（单枚 pill，非计数徽标行）。
- 点击切换右栏，`.item-card.active` 高亮（`--bg-active` 底），无开关、无删除钮。

### 1.4 右栏结构

- 原型锚点：`.editor-head`（12px/16px 内距、`#fcfcfd` 底）+ `.blk` / `.blk-h`（38px 头、`#fcfcfd` 底、`.blk-tools` 右对齐工具区）。
- 本 spec 呈现：`editor-head` + 三个 `.blk` 块（登记描述 / 条目预览 / 安装提示），纵向排列，内容区 `max-width: 660px` 居左（对齐原型 MCP 页 `max-width:660px` 的收窄口径）。各块详见 §2–§5。

---

## 2. 登记描述区

### 2.1 呈现形态：`.blk` + `.ovl-kv` 键值行

- 原型锚点：`.ovl-kv`（`grid 84px 1fr`、行间 `--bd-1` 分隔、`.k` 12px `--tx-3` / `.v` 12.5px `--tx-1`）——原型中用于详情浮层键值对；MCP 页原型本体无此区（原型只有配置预览块）。
- 本 spec 呈现：登记描述做成一个 `.blk`（`.blk-h` 标题「登记描述」），块体用 `.ovl-kv` 键值行逐项列出，共四行：

| 键 | 值来源 | 形态 |
|---|---|---|
| 形态 | `mcp_registration(...).format` | 中文文案：注册表 / JSON 条目 / JSON 条目（含 eager 清单）/ TOML 表 |
| 落点 | 文件路径或注册表说明 | mono 11.5px；注册表形态显示说明文案「由 `claude mcp add` 写入 Claude Code 内部注册表」 |
| 重复策略 | 读面返回的重复策略 | 中文文案（已有同名键时的处理语义） |
| 状态 | `mcp_registered(...)` | pill 徽标（见 2.4）；文件不可解析时琥珀 + 原因 |

- 选 `.ovl-kv` 而非多个 `.blk` 的理由：四项是同一登记事实的正交属性，键值行密度低、逐项可扫读；`.blk` 家族保留给「块状内容」（条目文本、命令、提示列表）。

### 2.2 落点路径

- 原型锚点：`blk-tools` 内 `targetAg.paths.mcpUser` 路径文本（mono 11px `--tx-3`，renderMcpPage 第 2896 行）。
- 本 spec 呈现：完整用户级路径在登记描述的「落点」键值行给出（mono）；条目预览块头右侧保留同款路径文本（§3.2），两处同源（同一读面返回值），不重复计算。

### 2.3 文件不可解析

- 本 spec 呈现：状态行标**琥珀**（amber pill：`--amber-bg / --amber-bd / #92400e` 系，原型 `.decision-blk .blk-h` 的琥珀词汇），值区附原因文本——`mcp_registered` 返回的**带文件名前缀的原因**（如 `config.toml: 无法解析`），原样展示不转译。

### 2.4 状态词汇（本页全集）

| 状态 | 形态 | 语义 |
|---|---|---|
| 已登记（绿） | `.pill.green` | 服务键存在（与 `uninstall` 的 remove 口径同源，不校验 command 与当前 exe 一致） |
| 未登记（中性） | `.pill` | 文件可读但无 forge 服务键 |
| 注册表（中性） | `.pill` 文案「注册表」 | 注册表形态不读盘，如实标注 |
| 不可解析（琥珀） | amber pill | 文件存在但解析失败，附原因 |

无「外部」「内置」以外的扩展词汇；amber 仅「不可解析」一处入场。

---

## 3. 条目预览

### 3.1 块头（blk-h）

- 原型锚点：`renderMcpPage` 的 `.blk`——`.blk-h`「配置预览 (JSON 高亮)」+ `.blk-tools` 内 Agent 下拉（`.select` 高 24px）+ 落点路径文本。
- 本 spec 呈现：标题改**「条目预览」**（预览的是将写入的**单条 forge 服务条目**，非整个配置文件）；`.blk-tools` 右侧同位保留 Agent 下拉 + 落点路径文本（mono 11px `--tx-3`），形态逐位一致。

### 3.2 Agent 下拉切换

- 原型锚点：`#selMcpAg` 的 `onchange → renderAll()`（切换后整页重渲）。
- 本 spec 呈现：下拉列出 AGENTS 全部 Agent，切换即重取该 Agent 的 `mcp_registration` / `mcp_registered` 读面结果，登记描述、条目预览、安装提示三块联动刷新；纯状态迁移有单元测试。

### 3.3 JSON 高亮的落地口径（目标形态）

- 原型锚点：`pre.json-pre`（mono 12px、`#f8fafc` 底、pre-wrap 不换行滚动）+ `highlightJson` 五色：`.jk` 键（`#0369a1` 加粗）、`.js` 字符串（`#15803d`）、`.jn` 数字（`#b45309`）、`.jb` 布尔/null（`#7c3aed` 加粗）、`.jp` 标点（`#64748b`）。
- 本 spec 呈现：JSON 形态（`JsonEntry` / `JsonEntryWithEagerTools`）的条目文本用**等宽块 + 同构五色着色**呈现——
  - 等宽块：mono 12px、`#f8fafc` 底、上下 12px/左右 14px 内距（`.json-pre` 尺寸口径），pre 语义不换行、横向滚动；
  - 着色：键 / 字符串 / 数字 / 布尔-null / 标点五类，色值与字重取原型 `.jk/.js/.jn/.jb/.jp` 同值（落到 gpui-kit 即为这五组前景色令牌映射，**可行性由主题映射 Spike 裁定，本文只描述目标形态，不在此下结论**）；
  - 内容 = `mcp_registration` 返回的条目文本，与安装写入同一渲染与序列化函数（pretty + 换行），页面不复制不重排。
- TOML 形态（Codex `config.toml`）：呈现为**同一等宽块容器**，内容为 forge 表段（读面渲染产物）；着色以 TOML 语法的同构五色为**目标形态**（键 / 字符串 / 表头 / 注释 / 标点），具体映射同样由主题映射 Spike 给出，本页不自行发明色值。无着色回退态：纯 mono 块亦可接受（Spike 未落地前的降级路径）。
- eager 工具清单（Antigravity）：条目文本内含 `TOOL_NAMES` 注入的清单（来源 `forge_mcp::tools::TOOL_NAMES`），页面如实渲染，不做折叠或摘要。

---

## 4. 注册表形态（Claude 用户级）

### 4.1 状态与说明

- 本 spec 呈现：登记状态徽标用**中性「注册表」pill**；登记描述的「落点」行显示注册表说明（「需在 Claude Code 内查看」语义，文案：**「注册表登记，需在 Claude Code 内查看」**）。本页不发起外部 `claude` 命令（读面以拒绝执行的替身命令执行器证明），因此**没有**「已登记/未登记」二态可显示——徽标恒为中性，不猜状态。

### 4.2 手工命令块

- 本 spec 呈现：条目预览块（`.blk-h`「条目预览」）在注册表形态下显示**两条手工命令**——登记命令与移除命令（文本来自 `mcp_registration` 附带的手工登记/移除命令，与 `registry` 的输出生成函数同源）：
  - 命令文本用 `pre.json-pre` 同款等宽块承载（mono 12px、`#f8fafc` 底）——**合适**：`.json-pre` 本质是「等宽 pre 块」，命令是单行/少量行等宽文本，形态同构；不做 JSON 着色，纯 mono 呈现；
  - 每条命令块右下配**复制按钮**（gpui-kit `clipboard` 能力），点击复制命令原文，成功后按钮文案短暂变「已复制」（<2 秒档反馈，不弹 toast）；
  - 移除命令与登记命令分两块或同块两段均可，实现取一即可；推荐同块两段（`.ovl-sec .st` 小标题「登记」/「移除」分段），减少块数量。

---

## 5. 安装提示

- 原型锚点：`.ovl-sec`（`#fafbfc` 底、`--radius-sm`、9px/12px 内距）+ `.ovl-sec .st`（11.5px 加粗 `--tx-3` 小标题）——原型中用于浮层分节小标题。
- 本 spec 呈现：安装提示做成 `.blk`（`.blk-h`「安装提示」），块体为 `.ovl-sec` 分节列表：
  - 每条提示一节：`.st` 小标题 + 提示正文（12.5px，`line-height 1.65`），来源 `definition.install.hints`；
  - **HintScope 过滤**：本页是用户级视图，只显示作用域为用户级（Always）的提示；`ProjectOnly` 提示不显示、不留占位节；
  - 条目数不定：过滤后为 0 条时整块不渲染（不画「无提示」占位）；有 N 条时块头计数用 `.blk-count` 形态（「N 条」）；
  - 提示为只读文本，无操作按钮。

---

## 6. 偏离项与走查核对表

### 6.1 偏离项（本 spec 相对原型 MCP 页）

| # | 原型这样做 | 本 spec 这样做 | 依据 |
|---|---|---|---|
| M1 | 页头「+ 新增 MCP 服务」按钮 | 页头只有标题 + 计数，无按钮 | 正本只有一个内置服务 forge，无清单可增；新增留 `studio-mcp-manage` |
| M2 | 左栏是多服务清单（`globalMcps`），每卡含启用开关 `.switch` 与「内置·只读 / 自定义」pill | 左栏是 AGENTS 各 Agent 卡（显示名 / 落点形态 / 登记状态徽标），无开关 | spec 方案：按 Agent 建模，不做启用开关（启用态无状态源） |
| M3 | 编辑头有「删除」按钮（非内置时） | 无删除 | 同 M1 |
| M4 | 编辑头有「安装到 Agent」主按钮 + 安装模态 | 无安装入口；登记与移除随 Agent 集成页按 Agent 整体执行 | spec「不做」清单；按钮粒度须与执行粒度一致（沿用 D11 裁决） |
| M5 | 右栏只有「配置预览 (JSON 高亮)」一块 | 右栏三块：登记描述（形态/落点/重复策略/状态）、条目预览、安装提示 | spec G2 AC 要求；读面 `mcp_registration` / `mcp_registered` 提供数据 |
| M6 | 计数「N 项」= MCP 服务数 | 计数「N 个 Agent」= AGENTS 清单数 | 左栏建模对象从服务换为 Agent |
| M7 | 预览内容 = 整个 `{ mcpServers: {...} }` 配置对象 | 条目预览 = 将写入的 forge 单条条目文本（与安装写入同源） | spec G1 AC：条目文本与安装写入走同一渲染函数 |

不重复列出应用壳层偏离项（侧栏页数、面包屑、状态栏等）——沿用 studio-shell-skills-experts ui-usage.md 的 D1–D11；本页侧栏入口「MCP」注册后自然出现。

### 6.2 走查核对表（release 构建截图 × 1，1280 档）

截图条件：MCP 页选中一个**文件形态** Agent（推荐 Codex TOML 形态，或任一 JSON 形态）；如单帧无法覆盖，允许同 spec 追加第二帧（注册表形态 Agent 选中态）。

| 核对点 | 判据（原型锚点） |
|---|---|
| 页头 | 「MCP」加粗 + 「N 个 Agent」计数（`--tx-3` 12px）；右侧无按钮 |
| 分栏 | 左列默认 285px；拖动 resizer 生效（hover 蓝条 `rgba(37,99,235,.35)`） |
| 左栏 Agent 卡 | 每卡三行：显示名 mono 加粗 / 落点形态（mono 11.5px，文件名或「注册表」）/ 登记状态 pill；`.active` 高亮；无开关 |
| 右栏结构 | editor-head + 三块 blk（登记描述 / 条目预览 / 安装提示）；`max-width: 660px` |
| editor-head | 显示名 15px mono 加粗 + 形态 pill + 状态徽标；无操作按钮 |
| 登记描述 | `.blk` + `.ovl-kv` 四行：形态 / 落点（mono 路径）/ 重复策略 / 状态 pill |
| 条目预览 | `.blk-h`「条目预览」+ Agent 下拉（`.select` 24px）+ 落点路径文本（mono 11px `--tx-3`）；JSON 条目着色五色（`.jk/.js/.jn/.jb/.jp` 同值）或 mono 回退；内容与安装写入一致（pretty 格式） |
| 注册表形态帧 | 中性「注册表」pill + 「注册表登记，需在 Claude Code 内查看」；手工登记/移除命令等宽块 + 复制按钮（复制成功按钮变「已复制」） |
| 安装提示 | `.ovl-sec` 分节列表；`ProjectOnly` 提示不出现；0 条时整块不渲染 |
| 琥珀态（如可构造） | 用户级配置文件加入非法内容后：状态 pill 琥珀 + 带文件名前缀的原因文本 |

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

**做不到与替代**：通用 `transition`（侧栏 0.16s 展开）→ 瞬时切换（采用）或 `with_animation` 手写补间（animation.rs:98，只用于少数焦点交互）；伪元素 → `relative` + `absolute` 子元素；CSS 层叠 / `:root` 作用域 → 组合函数 + 全局主题双层；`filter: brightness`、`box-shadow` → 预置 hover 色；任意容器 sticky → 仅组件内建（DataTable / Diff），普通滚动区用「表头独立渲染」结构替代。

证据：`.forge/spikes/gpui-theme-mapping/shell.png`、`widgets.png`（release，1493×1072；像素抽检 `#f7f8fa` / `#ffffff` 逐位命中）。