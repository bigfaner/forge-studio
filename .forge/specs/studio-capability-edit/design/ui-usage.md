# ui-usage：Studio 能力写路径（新建 / 编辑 / 删除 / 启用 / 按单项安装）· UI 档位使用方式

```yaml
spec: studio-capability-edit
tier: ui
基准: .forge/specs/forge-studio/design/prototype/studio-v2.html（走查基准，本 spec 取 renderSkillsPage / renderAgentsPage 写动作部分与 renderModals 的 installOne / newSkill / newAgent 模态）
承接: .forge/specs/studio-shell-skills-experts/design/ui-usage.md（D1–D11 只读视图口径全部沿用；其中 D2、D3 的「不做」由本 spec 翻为「做」，其余偏离项不重开）
口径: design/ui-design.md 第 5 节（反馈时长分级）、第 7 节宽度策略（被原型固定尺寸覆盖）
取证: release 构建截图 × 3（新建 / 编辑 / 安装报告），1280 档
```

本文逐项说明本 spec 写动作的使用方式：每条给出「原型锚点（选择器 / id / 函数名）→ 本 spec 的呈现」。只读视图（布局骨架、左栏卡片三行、文件树、分段切换、Agent 集成页表格）以壳 spec ui-usage 为准，本文不重复；凡偏离原型的呈现集中列在「偏离项」一节。

---

## 0. 布局总图与状态联动

写动作控件全部落在壳 spec 已有布局的既有位置，不新增区域：

```mermaid
flowchart TB
    subgraph subtabs["页头（38px，两页同构）"]
        L["左：标题 + 计数 + 搜索框（沿用）"]
        R["右：搜索框 + 「+ 新建技能 / + 新建专家」按钮<br/>原型 #btnNewSkill / #btnNewAgent"]
    end
    subgraph card["左栏列表卡 .item-card"]
        N["名称行右侧：启用开关 .switch（仅自定义条目渲染）"]
        B["徽标行：内置 pill / 自定义 pill + mini-b 徽标行（含新三态）"]
    end
    subgraph head["右栏详情头 .editor-head"]
        O["row-right 操作区：<br/>「保存修改」「删除」「安装到 Agent」<br/>原型 #btnSaveSkillFile / #btnDelSkill / #btnInstallOneSkill"]
    end
    subgraph tree["技能页文件树 .pkg-tree"]
        A["目录行悬出「+」.tree-act-btn → 行内输入 .tree-inline-input"]
    end
    M["模态：installOne（安装/删除级联）<br/>newSkill / newAgent（新建）"]
    R --> M
    O --> M
    A --> N
```

启用开关 × 安装状态联动（每 Agent 徽标独立判定）：

```mermaid
stateDiagram-v2
    direction LR
    state "未装（中性）" as NI
    state "已装（绿）" as SY
    state "待更新（amber）" as OD
    state "待卸载（amber）" as PU
    state "未知（中性）" as UN

    NI --> SY: 安装成功（installOne 报告行）
    SY --> OD: 保存正本（摘要变化）
    OD --> SY: 重新安装成功
    SY --> PU: 关闭启用开关（仅自定义）
    PU --> SY: 重新打开开关（已装未卸时还原）
    PU --> NI: 一键卸载成功
    NI --> NI: 开关关（禁用项不可安装）
    UN --> SY: 重新安装成功
    UN --> PU: 关闭启用开关
```

判定口径（来自 spec 摘要登记）：**待更新** = 按当前正本重渲染后的 sha256 ≠ 记录的渲染摘要；**待卸载** = 已装且已禁用；**未知** = 摘要记录缺失或 digests.json 不可读。三态均按 Agent 逐个判定。

---

## 1. 新增控件落位

### 1.1 页头右侧「新建」按钮

- 原型锚点：`renderSkillsPage` L2487–2488——右区搜索框后依次 `#btnPullUrl`（「↓ 从 URL 拉取」）与 `#btnNewSkill`（`.btn sm`「+ 新建技能」）；`renderAgentsPage` L2668 同构 `#btnNewAgent`（「+ 新建专家」），无拉取按钮。
- 本 spec 呈现：
  - 技能页页头右区：搜索框（170px）后「+ 新建技能」（`.btn sm` 形态，逐位对齐原型）；专家团页：搜索框（160px）后「+ 新建专家」。
  - **「↓ 从 URL 拉取」不做**（壳 spec D2 只翻「新建」半边；导入语义不在本 spec，不画按钮）。
  - 两按钮点击开对应新建模态（见 §2），打开时输入框自动聚焦（对齐原型 `newSkill`/`newAgent` 模态的焦点行为，原型命令面板 `setTimeout(() => inp.focus(), 20)` 同口径）。

### 1.2 卡片右上启用开关

- 原型锚点：`renderSkillsPage` L2496——名称行右侧 `<button class="switch on" data-toggle-skill title="启用/禁用">`；CSS L238–247：`switch` 约 28×15px 胶囊，`.on` 深底 `#111827`，滑块 `::after` 白点，开启时 `translateX(13px)`；专家页 L2676 `data-toggle-agent` 同构。点击行为 L2565–2574：`stopPropagation`（不触发卡片选中）+ 状态翻转 + toast「已启用/禁用技能 …」。
- 本 spec 呈现：
  - 开关形态逐位对齐原型 `.switch`（尺寸、滑块位移、`.on` 深底）。
  - **只对自定义条目渲染**；内置条目该位置不渲染开关（不是禁用置灰——内置无启用语义，见 1.4）。专家卡同理。
  - 点击：`stopPropagation` 不改变选中项；翻转启用态（写 `capabilities/manifest.json` 禁用名单）+ toast「已启用/禁用技能 {name}」+ 重渲染。徽标联动见 §7。
  - 开关状态即生效：禁用即不可安装（安装对话框内该条目标灰，见 §6），启用即恢复。

### 1.3 详情头操作区

- 原型锚点：
  - 技能页 L2512–2518：`.editor-head` 首行 `.row-right` 右对齐——`#chkDisableImp`「禁止隐式触发」复选、`#btnDelSkill`（`.btn sm danger`「删除」，仅非内置）、`#btnInstallOneSkill`（`.btn sm primary`「安装到 Agent」）；编辑条右侧 L2540–2543：`#btnDelPkgFile`（「删文件」，非 SKILL.md 时）+ `#btnSaveSkillFile`（`.btn sm primary`「保存文件」）。
  - 专家页 L2692–2694：`.row-right`——`#btnDelAgent`（danger「删除」）+ `#btnSaveAgent`（「保存修改」，均仅非内置）+ `#btnInstallOneAgent`（primary「安装到 Agent」）。
- 本 spec 呈现：
  - 详情头 `.row-right` 操作区：**「保存修改」（`.btn sm primary`）→「删除」（`.btn sm danger`）→「安装到 Agent」（`.btn sm primary`）**。专家页对齐原型 `#btnSaveAgent` 的顺序（保存在前），技能页编辑态的保存落编辑条右侧（对齐原型 `#btnSaveSkillFile` 位置），详情头只放删除与安装。
  - 原型的「禁止隐式触发」复选、角色下拉、只读沙箱复选**不做**（本 spec 正本无这些字段，壳 spec D4 的延伸，见偏离项）。
  - 点击行为：保存 → §3 语义；删除 → 确认模态（§5，原型是直接删 + toast，本 spec 加确认框，见偏离项）；安装到 Agent → `installOne` 模态（§6）。
  - 「安装到 Agent」对已禁用的自定义条目 `disabled`（`.btn:disabled`：opacity .45 + not-allowed），旁注「已禁用，启用后可安装」。

### 1.4 内置条目的控件规则

- 原型锚点：技能页 `isSkillReadOnly = sel.builtin`（L2476）——L2516 删除按钮条件渲染、L2533 编辑段条件渲染、L2523 「+ 文件」按钮条件渲染；专家页 `isAgentReadOnly`（L2652）同构；`#btnInstallOneSkill` 对内置也渲染（内置可装）。
- 本 spec 呈现：
  | 控件 | 内置条目 | 自定义条目 |
  |---|---|---|
  | 「+ 新建技能/专家」 | 页头按钮，与选中项无关 | 同左 |
  | 启用开关 | **不渲染** | 渲染 |
  | 「保存修改」 | **不渲染**（只读无编辑段，原型同语义） | 渲染 |
  | 「删除」 | **不渲染** | 渲染 |
  | 「安装到 Agent」 | **渲染可点**（内置可安装） | 渲染（禁用时 disabled） |
  | 文件树「+ 文件」/ 目录行「+」 | **不渲染**（原型 `!skill.builtin` 条件一致） | 渲染 |
  - 详情头保留「内置」pill 标注（沿用壳 spec）。

---

## 2. 新建对话框（newSkill / newAgent）

- 原型锚点：`renderModals` L3601–3604 `newSkill`——`.modal sm`（modal-h「新建技能包」+ ✕；modal-b 两个 `.input`：`#nsN_` placeholder「技能标识 (slug)」mono 字体、`#nsD_` placeholder「触发描述」；modal-f「取消」+ `.btn primary`「创建」）。L3611–3614 `newAgent` 同构：`#naN_`「专家标识」、`#naD_`「职责描述」+ `#naR_` 角色下拉。创建后 `globalSkills.unshift` / `globalAgents.unshift`、选中新项、`popModal()`、重渲染。
- 本 spec 呈现：
  - 模态骨架逐位对齐 `.modal sm` 家族（`.modal-backdrop rgba(15,23,42,.36)`、modal-h/modal-b/modal-f 三段、底部「取消」+ primary「创建」）。
  - 字段：
    1. **名称输入**（`.input`，mono，placeholder「技能标识（小写字母、数字、连字符）」/「专家标识（…）」）——必填，即时校验（输入即校验，失焦也校验）：
       - 规则：`^[a-z0-9-]+$`，不与内置清单（SKILLS / EXPERTS）重名，不与既有自定义条目重名；
       - **错误文案位置**：输入框正下方一行 12px 红/琥珀字（amber 令牌：`--amber` `#d97706` 字 + 无底色，对齐原型表单错误口径；非法字符与重名均在此行），出现时「创建」按钮 disabled；
       - 合法时文案行清空。
    2. **源文模板预览**：名称下方 `.blk` 形态预览块（对齐原型 `pullUrl` 的「目录树预览」blk：`blk-h` 标题 + mono 内容区）——展示将生成的正本模板（技能 = `capabilities/skills/<name>/SKILL.md` 的 frontmatter 模板，`name`/`description` 占位随输入实时回填；专家 = `capabilities/experts/<name>.md` 模板）。预览只读，等宽 pre-wrap。
  - 本 spec 模态**不做**原型的「触发描述」独立输入、专家的角色下拉与只读沙箱复选（描述进模板 frontmatter 编辑，见偏离项）。
  - 「创建」：经 capabilities 模块建条目（名称校验在模块层再拦一道，fail-closed）→ 关模态 → 左栏选中新项 → 右栏进入该条目源文编辑态（默认段：技能「编辑」/ 专家「Markdown 预览」前再加编辑段，见 §3）。
  - 「取消」/✕/点 backdrop：关模态不落盘（原型 `bd.onclick = e.target === bd → popModal()` 同口径）。

---

## 3. 编辑态与保存

- 原型锚点：
  - 编辑段：技能页 L2533 `data-skm="edit"` seg 按钮（仅非内置），内容区 L2545–2546 `<textarea class="code-area" id="skillCodeArea">`；专家页 L2707/2715–2716 `#agInst` 同构。`.code-area` CSS L457：无边框、`--mono` 12.5px、`--bg-surface` 底、padding 12px 14px。
  - 保存：L2593 `#btnSaveSkillFile`——写回内存 + `markSyncedOutdated`（L2645–2647：所有 `synced` 翻 `outdated`）+ toast「已保存 {name}/{file}」+ 重渲染。
  - 预览段：`.md-view`（Markdown 渲染）、`.preview-area`（等宽 pre-wrap）。
- 本 spec 呈现：
  - **源文编辑**：`.code-area` 形态逐位对齐（等宽、无边框、surface 底）。技能页对树内任意文件可编辑；专家页对正本单文件编辑。
  - **Markdown 预览**：`.md-view` 段沿用壳 spec 口径（只读渲染，不经编辑态）。技能页其余 `.md` 文件同有 Markdown 预览段；Agent 渲染预览仅 SKILL.md（壳 spec 2.5 不变）。
  - **保存**：「保存修改」/「保存文件」（位置见 1.3）：
    1. 保存自定义专家时对三个 Agent 定义 `render_expert` 干跑（spec「保存即校验」）；
    2. 失败：**拒绝保存、零落盘**，错误呈现在编辑条下方一行红字（`.pill.red` 系令牌：`--red-bg`/`--red-bd`/`#b91c1c`，文案含渲染失败原因，如「渲染失败：{agent} {原因}」），`.code-area` 内容保留不丢；
    3. 成功：更新 canonical 摘要 + toast「已保存 {name}」+ 重渲染。
  - **保存后徽标即时反馈**：已装 Agent 的徽标同帧从「已装」翻「待更新」（amber `mini-b.warn` / 表格 `.pill.amber`「⚠ 待更新」），对齐原型 `markSyncedOutdated` 的即时翻转语义；判定源换为 digests.json 的渲染摘要比对（见 §7）。
  - 内置条目无编辑段（沿用壳 spec 2.5）。

---

## 4. 文件树内新建文件与子目录（技能页）

- 原型锚点：
  - L2523 `.pkg-tree-h` 右侧 `#btnAddPkgFile`「+ 文件」（仅非内置）——根目录入口。
  - L2466 目录行 `.tree-act-btn`「+」（`title="在此目录下新建文件"`，CSS L442–448：默认 opacity 0，`.tree-node:hover` 时显现，hover `--bd-1` 底）。
  - L2453–2457 行内输入：目录前缀下插一个 `.tree-node` 含 `.tree-inline-input`（placeholder「输入文件名，回车创建」，CSS L449：mono、无边框、透明底）。
  - 提交语义 L2598–2630：**Enter 创建**、**Esc 取消**、**失焦即提交**（`onblur → commit`）；`commit`：去首部斜杠 → 空则静默退出 → 重名/撞 SKILL.md 则 toast 提示 → 成功则建文件（按扩展名给模板：`.json` → `{\n \n}`，`.md` → `# 名\n`，其余 → `# 路径\n`）、选中新文件、`markSyncedOutdated`、toast「已创建 {fullPath}」。
- 本 spec 呈现：
  - 「+ 文件」（树头）与目录行「+」（悬出）两个入口齐全，形态逐位对齐；子目录输入支持 `a/b/c.md` 形式隐式建目录。
  - 行内输入：Enter 创建、Esc 取消、失焦提交（原型三键全保留）。
  - **路径越界错误提示**：拒绝 `..`、绝对路径（`/` 开头、盘符 `X:`）与空名——提交时输入框边框转红 + toast red pill「路径越界：{原因}」（如「不允许 `..`」/「不允许绝对路径」），不落盘、输入保留可改。校验在 capabilities 模块（树路径不得越出 `<name>/`），界面呈现其错误。
  - 重名提示沿用原型 toast 语义（「文件已存在：{路径}」）；`SKILL.md` 已存在的提示文案同原型「SKILL.md 为固定入口文件，已存在」。
  - 创建成功后 canonical 摘要更新、已装徽标翻「待更新」（同 §3 保存联动）。
  - 删文件按钮（原型 `#btnDelPkgFile`，SKILL.md 除外）：保留，点击即删 + toast「已删除文件」+ 徽标翻「待更新」。SKILL.md 不可删（唯一必需入口）。

---

## 5. 删除确认对话框

- 原型锚点：L2641 `#btnDelSkill`——原型**无确认框**（直接 splice + toast「已删除 {name}」）。确认形态借用 `installOne` 模态家族（L3211：`.modal sm` + modal-h「…」+ ✕ + modal-b 逐 Agent label 行 + modal-f「取消」+ primary）。
- 本 spec 呈现：
  - 「删除」点击开 `.modal sm` 确认框（对齐 `installOne` 家族骨架）：
    - modal-h：「删除「{name}」」+ ✕；
    - modal-b：
      1. 说明行（12px `--tx-2`）：将删除正本（技能 = 整目录树，专家 = 单文件）；
      2. **已装落点清单**（blk 形态，逐行 = Agent 名 pill + mono 落点路径，对齐 `agentSync` 清单行 L3262–3267 的形态）：注明「将从以下 Agent 级联卸载（只卸技能/专家资产，不动 MCP、hooks、托管块）」；
      3. 不可撤销文案（11.5px `--tx-3`，对齐 agentSync 底部提示行）：「删除后正本与各 Agent 落点一并移除，不可撤销；落点删除前不做备份。」
    - modal-f：「取消」+ `.btn danger`（红底变体，语义重于 primary）「删除并卸载 (N)」（N = 已装 Agent 数；未装时按钮文案「删除」）。
  - 确认后：级联卸载（逐 Agent 报告行进报告区）→ 删正本 → 从禁用名单与 digests.json 同步清理 → 左栏选中回退第一条 + 重渲染。失败行不静默（红 pill，正本不删——fail-closed）。
  - 内置条目无删除按钮（1.4）。

---

## 6. 安装对话框（installOne）与报告行

- 原型锚点：L3210–3229 `installOne`——`.modal sm`；modal-h「安装「{name}」到 Agent」；modal-b 说明行「勾选要安装的目标 Agent（用户级全局落点）：」+ 逐 Agent label 行（边框 `--bd-1` 圆角 6px、复选框默认全勾 + 加粗名 + 右侧该 Agent 当前徽标 `singleAgentBadge`）；modal-f「取消」+ primary「立即安装」；零勾选时 toast「请至少选择一个 Agent」。
- 本 spec 呈现：
  - **安装**：「安装到 Agent」开此模态——
    - 逐 Agent 复选行形态逐位对齐（复选 + 加粗名 + 右侧该 Agent 当前徽标）；默认全勾改为**默认勾选「未装 / 待更新」的 Agent**，已装且无变化的默认不勾（减少误装）；
    - 选中数反映在主按钮：「立即安装 (N)」；零勾选时按钮 disabled（原型 toast 提示改为禁用态，更早防错）；
    - 已禁用的自定义条目：模态内顶部 amber 说明行「该条目已禁用，启用后才能安装」，主按钮 disabled；
    - 确认 → 关模态 → 后台执行（执行期禁用语义见壳 spec 4.3）→ **报告行区**（表格下方 blk，沿用壳 spec 3.5 形态）逐条呈现：动作 pill + 名称（mono）+ 结果；失败行 red pill + 错误摘要；
    - 完成后自动重扫 → 徽标刷新；安装成功记该 Agent 渲染摘要。
  - **「待卸载」一键卸载**：待卸载条目（已装 × 已禁用）的徽标行旁提供行内卸载入口——报告区与详情头「安装到 Agent」位置对禁用条目变为「从 Agent 卸载」按钮（`.btn` 形态），开同家族卸载模态：勾选目标 Agent（默认勾选全部待卸载者）→「执行卸载 (N)」→ 报告行 + 重扫 + 徽标回「未装」+ 清摘要。
  - 正本损坏（读失败）时：安装模态拒绝执行，blk 内报出损坏条目与原因（fail-closed，与整体安装一致）。

---

## 7. 状态词汇扩展

在壳 spec 四态（已装绿 / 未装中性 / 外部中性只读 / 失败红）之上新增三态：

| 状态 | 形态 | 原型锚点 |
|---|---|---|
| 待更新（amber） | 列表卡 `mini-b.warn`；表格 `.pill.amber` 文案「⚠ 待更新」 | `singleAgentBadge('outdated')` 的 `.pill.amber` 形态（L1105）；文案用 `multiAgentBadges` 的 stText「待更新」（L1112），不用「过旧」 |
| 待卸载（amber） | 同上 amber 形态，文案「○ 待卸载」 | `singleAgentBadge('pending_uninstall')`（L1107）逐位对齐 |
| 未知（中性） | `.pill` 中性（`--bg-subtle` 底 + `--bd-2` 边 + `--tx-2` 字），文案「? 未知」 | **新形态入场**（原型无此态）：令牌出处 = 未装态（`singleAgentBadge` else 分支 L1108）的令牌组；不加 amber 以免与「有明确动作」混淆 |

- 位置：
  - **列表卡徽标行**：`mini-b` 形态（10.5px、4px 圆角、每 Agent 一枚、title = 「{Agent}：{状态}」），amber 三态走 `.mini-b.warn`（L204：`--amber-bg`/`--amber-bd`/`#b45309`），未知走中性 `mini-b`；
  - **详情头**：徽标行同形态（沿用原型 L2510/L2691 `multiAgentBadges(sel.statuses)` 位置）；
  - **Agent 集成页表格状态列**：`.pill` 形态（沿用 `singleAgentBadge`）。
- 摘要展示：详情头显示当前正本 canonical 摘要前 8 位（mono、`--tx-3`，spec「页面展示摘要前 8 位」），供肉眼核对。
- 联动矩阵（每 Agent 独立判定）：

| 启用开关 \ 当前状态 | 未装 | 已装 | 待更新 | 待卸载 |
|---|---|---|---|---|
| 开（启用） | 可安装 | 保持 | 可安装（装后回已装） | 回「已装」（还原） |
| 关（禁用，仅自定义） | 不可安装（安装按钮 disabled） | → **待卸载**（可一键卸载） | → 待卸载（装是旧摘要） | 保持待卸载 |
| 未知 × 开关 | 未知不参与开关翻译，重装/卸载后离开未知态 | | | |

- amber 系使用边界：本 spec 的 amber 只用于「待更新 / 待卸载」徽标与「已禁用不可安装」提示行；超时提示沿用壳 spec 4.2 的 amber 档。nav-badge、agent-sync-pill 仍不入场（壳 spec D8/D9 不变）。

---

## 8. 走查核对表（release 构建截图 × 3，1280 档取证）

### ① 新建

| 核对点 | 判据（原型锚点） |
|---|---|
| 页头入口 | 技能页搜索框右侧「+ 新建技能」（`.btn sm`）；专家页「+ 新建专家」；**无**「↓ 从 URL 拉取」按钮 |
| 模态骨架 | `.modal sm`：modal-h 标题 + ✕ / modal-b / modal-f「取消」+ primary「创建」；backdrop `rgba(15,23,42,.36)`，点 backdrop 关闭 |
| 名称即时校验 | 输入非法字符或重名：输入框下红/琥珀 12px 文案，「创建」disabled；合法后文案清空 |
| 模板预览 | 名称下 blk 预览，frontmatter `name`/`description` 随输入实时回填，等宽 pre-wrap |
| 创建后落位 | 关模态，左栏新项 `.item-card.active`，右栏进编辑态；自定义条目卡片右上出现 `.switch` |
| 开关位置 | `.switch` 在名称行右侧，约 28×15px，`.on` 深底；内置条目无开关 |

### ② 编辑

| 核对点 | 判据 |
|---|---|
| 编辑段 | 自定义条目有「编辑」seg；`.code-area` 等宽 12.5px、surface 底、无边框；内置条目无编辑段 |
| 预览段 | `.md-view` Markdown 渲染；SKILL.md 另有 Agent 渲染预览（切 `.select` 下拉）；专家页 Markdown 预览 / Agent 产物预览两段 |
| 保存后徽标 | 已装 Agent 徽标同帧「已装（绿）→ 待更新（amber `mini-b.warn`）」；详情头显示 canonical 摘要前 8 位 |
| 保存失败 | 专家干跑不通过：编辑条下红字报渲染原因，零落盘，编辑内容保留 |
| 文件树操作 | 目录行 hover 出「+」（`.tree-act-btn`）；行内输入 mono 无边框；Enter 创建 / Esc 取消；成功 toast「已创建 {路径}」+ 徽标翻待更新 |
| 路径越界 | 输入 `..` 或绝对路径：toast red「路径越界：…」，零落盘 |
| 删文件 | 非 SKILL.md 可删，toast「已删除文件」；SKILL.md 无删入口 |

### ③ 安装报告

| 核对点 | 判据 |
|---|---|
| 安装模态 | `.modal sm`「安装「{name}」到 Agent」；逐 Agent 复选行（复选 + 加粗名 + 右侧徽标）；未装/待更新者默认勾选 |
| 零勾选 / 禁用条目 | 主按钮 disabled；禁用条目顶部 amber 说明行 |
| 报告行 | 执行后表格下方 blk 逐条：动作 pill + mono 名称 + 结果；失败行 red pill 不静默 |
| 重扫刷新 | 完成后自动重扫，toast 深底白字胶囊，徽标/表格刷新；执行期按钮 `opacity .45` 不可点 |
| 待卸载联动 | 关开关后：徽标 amber「○ 待卸载」、安装入口变「从 Agent 卸载」；一键卸载后徽标回中性「未装」 |
| 删除确认 | `.modal sm` 列已装 Agent 与 mono 落点 + 级联说明 + 「不可撤销」文案；danger 主按钮「删除并卸载 (N)」 |
| 内置只读 | 内置条目：无开关 / 无保存 / 无删除 / 无文件树「+」，有「安装到 Agent」，标「内置」pill |

---

## 9. 偏离项（承接壳 spec D1–D11 后本 spec 的增量裁决）

| # | 原型这样做 | 本 spec 这样做 | 依据 |
|---|---|---|---|
| E1 | 「↓ 从 URL 拉取」按钮 + `pullUrl` 模态 | 不做（D2 只翻「+ 新建技能」半边） | 导入语义不在本 spec 所辖面 |
| E2 | `newSkill` 模态有独立「触发描述」输入；`newAgent` 有职责描述输入 + 角色下拉 + 只读沙箱复选 | 模态只有名称输入 + 源文模板预览；描述进模板 frontmatter 由编辑态填 | spec：新建 = 名称 + 源文模板；正本无角色字段（D4 延伸） |
| E3 | 新建名称为空时兜底 `custom-skill-{N}` / `expert-{N}` | 名称为空则「创建」disabled，无兜底名 | 名称规则 fail-closed（模块层校验同口径） |
| E4 | 名称校验无即时错误行（创建后无校验） | 输入框下即时错误文案 + 创建按钮联动 | spec 名称规则 AC 要求即时校验 |
| E5 | 删除无确认框，直接删 + toast | 确认模态列落点 + 级联说明 + 不可撤销文案 | spec AC「删除带确认对话框、列出落点级联卸载」 |
| E6 | `installOne` 复选默认全勾、零勾选 toast 提示 | 默认勾选未装/待更新者；零勾选主按钮 disabled | 减少误装；更早防错 |
| E7 | 保存按钮文案「保存文件」（技能）/「保存修改」（专家），均在编辑条右侧 | 语义沿用；专家页保存按钮对齐原型位于详情头，技能页对齐原型位于编辑条右 | 逐位对齐原型落位，不统一挪位 |
| E8 | 删文件无确认，直接删 | 沿用直接删 + toast（树内文件可由正本树重建，不属级联删除语义） | 最小必要 |
| E9 | 详情头有「禁止隐式触发」复选（技能） | 不画 | 正本无该字段（D4 同族） |
| E10 | 徽标文案「⚠ 过旧」 | 「⚠ 待更新」 | spec 状态词汇定名；形态逐位对齐 `.pill.amber` |
| E11 | 无「未知」态 | 新增中性「? 未知」（摘要缺失/不可读） | spec AC；形态取未装态令牌组，无原型锚点（新形态入场已标注） |
