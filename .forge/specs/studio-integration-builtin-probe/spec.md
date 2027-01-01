# Studio 集成总览：探查 codex 与 agy 内置技能与子代理

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。承接 [studio-agent-integration-page/spec.md](../studio-agent-integration-page/spec.md) 交付的集成总览页，在其上加「应用内置」一层。
> 前置：[host-descriptions/spec.md](../host-descriptions/spec.md)（agent 应用声明式定义，本 spec 在定义上加内置来源条目）；[agy-install](../agy-install/spec.md)、[codex-install](../codex-install/spec.md)。
> 事实依据：[../../docs/codex.md](../../docs/codex.md)、[../../docs/agy.md](../../docs/agy.md)，取数日期 2026-12-29（codex-cli 0.180.0；agy 1.6.5 / Antigravity App 44.9.1）。
> 共识来源：2026-12-29 grilling 访谈；同日经架构 / 自洽 / 可测三方评审两轮原地修订，裁决见第 5 章。

术语：**应用内置**指 agent 应用随版本带进来、不是 Forge 装出去的技能与子代理；分三类来源：系统（随包写盘的技能）、编译内置（编进二进制或只在静态表里、磁盘不可见）、插件（经应用 Marketplace 安装）。**落点**指 agent 应用解析技能 / 子代理的一个根：用户级（可写）、项目级（可写）、应用内置（只读）。

## 1. 用户旅程

```mermaid
flowchart LR
    dev(("开发者")) -->|"Agent › 集成总览，选 codex / agy"| page["集成总览<br/>存储路径列"]
    page -->|"进页 / 切 Agent / 切项目 / 写入后"| probe["探查（现算、不落库）"]
    probe --> c1["codex .system 技能"]
    probe --> c2["codex / agy 插件清单与技能目录"]
    probe --> st["assets/agent-builtin/*.toml"]
    page -->|"查看 ↗"| ro["技能编辑器只读态"]
    page -->|"⚠ 同名行"| jump["跳到同落点的 Forge / 外部行"]
```

**根本需求界定**：集成总览现在只盘点「Forge 装出去的」与「别人放在磁盘上的」，对 Agent 应用自身随版本带进来的技能与子代理是盲区——既无法据此避让撞名（Forge 技能 vs 系统技能、自定义专家 vs 内置子代理），也不知道委派时应用有哪些内置子代理可用。本 spec 让人在一个页面上看清「这个 Agent 应用开箱带什么」，与托管项、外部项并列且不混淆。

**意图**：`enhancement`。在既有集成总览上加「应用内置」来源，并把用户级 / 项目级两个具名状态列收成一个「存储路径」列，使三种落点同一抽象。

**不做的事**：

- 不做运行时版本探测，静态表不做版本范围。
- 不做 agy 内置插件（官方无清单、磁盘无路径）。
- 不扫 agy workspace 级插件（`<workspace>/.agents/plugins/`），只扫用户级。
- 不做 Claude Code 的内置来源（定义留空位，日后加一条定义即接入）。
- 不做纳管、安装、卸载、启停插件；内置行只读。
- 不改 Hook 与 MCP 行的扫描与动作。
- 不改 forge-cli 安装器与 MCP 工具面。
- 不新增工作区依赖，不落库，不新增数据库迁移与仓库写径。

## 2. 方案

### 2.1 落点抽象与「存储路径」列

集成总览由 5 列双态表改为 4 列：勾选 / 条目 / 存储路径 / 快捷。一行一条目；「存储路径」格内每个落点一行，只列适用落点：

```text
☐ 条目               存储路径                                                          快捷
  grilling          用户级 ~/.codex        [已安装] 卸载  .codex/skills/grilling        正本 ↗
  技能 · Forge 内置    项目级 forge-studio     [未安装] 安装  .agents/skills/grilling
  openai-docs       Codex内置             [随应用] 只读  .codex/skills/.system/openai-docs  查看 ↗
  技能 · 系统
  worker            Codex内置             [随应用] 只读  编译内置                           —
  子代理 · 编译内置    项目级 forge-studio     [⚠ 同名 · 外部专家] .codex/agents/worker.toml  ← 仅撞名时出现
```

- 托管行与外部行：列用户级、项目级两行，落点可处未安装态；未选项目时项目级行仍渲染，格态为「选项目后可用」（与现状一致）；行序用户级 → 项目级。
- 内置行：应用内置行在前；有撞名时提示行紧随（按用户级、项目级序）。静态表里的技能（agy 的 5 个）与编译内置子代理同形：路径位「编译内置」、快捷位空、路径为空。
- 「列即落点」改为「格内一行一落点」：点哪一行的动作，就写哪个落点；勾选、批量、「确认框单选落点」、撤销只认用户级 / 项目级，语义不变。
- 行内不显 Agent 名（页头已选 Agent）。
- 路径显示与托管行同口径：有文件承载的落点显示以用户根为基准的相对路径，过长省略中段，悬停完整路径，点击复制相对路径。
- 数据模型：`IntegrationRow` 的 `user` / `project` 两个 `ScopeCell` 收成落点列表，每项含落点范围与格状态。落点范围是独立枚举（用户级 / 项目级 / 应用内置），不复用安装写径 `Scope`；落点范围到写径 `Scope` 的转换返回 `Option`，只有用户级 / 项目级为 `Some`。
- 行同时承载两个字段：「展示简介」= 首句，供行内与既有详情弹层标题；「完整 description」= 原文全文，供弹层正文。

### 2.2 来源与词表

- 来源枚举新增**独立于 Forge 内置**的应用内置变体，显示词为「<应用显示名>内置」（取 `identity.display_name`：Codex内置 / Antigravity内置）。
- 来源细分：系统 / 编译内置 / 插件 · <插件名>；搜索匹配细分文本。
- 类型：技能 / 子代理（应用内置的子代理显示「子代理」，不称专家）。
- 胶囊：「随应用」灰；禁用插件以「已禁用」替换「随应用」。
- 筛片：全部 / 待处理 / 已安装 / <应用显示名>内置。内置行只在「全部」与第四片出现。应用无内置来源（表为空、无系统技能目录、无插件目录）时不渲染内置组、隐藏第四片，筛片选中态回到「全部」。
- 行序：Forge 技能 → Forge 专家 → Hook → MCP → 外部技能 → 外部专家 → **应用内置**（技能在前、子代理在后、各按名）→ 外部 Hook → 外部 MCP。

### 2.3 探查

随现有扫描（进页 / 切 Agent / 切项目 / 写入后）一并探查，现算不落库；三类来源互不影响，某来源读失败只让该组显示带来源名的警告行（与 `custom_error` 同类）。探查不调用 codex / agy 进程。

**系统技能**（codex）：`<用户根>/.codex/skills/.system/<name>/SKILL.md` 每个成一条「系统」技能，简介取 frontmatter `description`。agy 的内置技能磁盘不可见，走静态表。

**插件**：
- codex：`<用户根>/.codex/plugins/cache/<marketplace>/<plugin>/<version>/.codex-plugin/plugin.json`，`skills` 字段为字符串或数组，所指目录下 `<skill>/SKILL.md` 每个成一条「插件 · <plugin>」技能；同一 `<marketplace>/<plugin>` 下多个版本目录时取最高 SemVer 版本，版本目录名不是 SemVer 时该插件记错误并跳过；版本进悬停；启停读 `.codex/config.toml` 的 `[plugins."<plugin>@<marketplace>"] enabled`。codex 插件清单无 `agents`，不带子代理。
- agy：`<用户根>/.gemini/config/plugins/<plugin>/plugin.json`，默认 `skills/` 与 `skills` 字段所指目录下 `<skill>/SKILL.md` 每个成一条「插件 · <plugin>」技能；`agents` 名单中存在于 `agents/<name>.md` 或 `agents/<name>/agent.md` 的成一条「插件 · <plugin>」子代理，简介取 frontmatter `description`，名单有而两种路径都无则跳过；`disabled = true` 标「已禁用」。
- 去重：`skills` 字段重复指向或包含默认目录时按规范化目录去重；agy 同名子代理 `<name>.md` 与 `<name>/agent.md` 并存时取 `<name>/agent.md`（假设，官方未给优先级）。
- 插件目录不存在返回空；插件目录存在但清单文件缺失、或清单损坏，记该插件错误，其余插件与系统技能结果保留。探查错误是 typed 枚举（清单缺失、清单损坏、版本目录非 SemVer、目录不可读、表解析失败等），forge-ui 只渲染结构化诊断。

**静态表**（磁盘不可见的内置项）：
- 文件：`assets/agent-builtin/<cli_name>.toml`，即 `codex.toml`、`agy.toml`；经 `include_str!` 内嵌，与技能 / 专家正本同一资产机制；`toml_edit` 导航解析，不新增依赖。解析入口是以表文本为入参的纯函数，`OnceLock` 只包内嵌文本。
- 字段：顶层 `app`（必填，须等于该应用 `identity.cli_name`）；`[verified]` 的 `version`（字符串）、`date`（YYYY-MM-DD）、`source`（依据 URL）必填；`[[skills]]`、`[[subagents]]` 可省略表示空，只收磁盘不可见项；条目 `name`（组内唯一）、`description`（原文全文，非空）必填，`note` 可选；无 `since` / `until`。
- 简介：行内展示简介取 `description` 首个 `.`、`。` 或换行之前的文本，无则全文；弹层显示完整 `description`。
- 校验：缺字段或为空（`app`、`version`、`date`、`source`、`name`、`description`）、`app` 不一致、`date` 非真实日期、`source` 非合法 URL 均返回解析错误；forge-agents 单测守两份内嵌表可解析、name 组内唯一、`app` 与 `cli_name` 一致。
- 多版本兼容：不做范围；组头标「<应用显示名>内置 · 取证 <version> · <date>」；Forge 核对应用新版本时人工更新表。

**声明式定义**：`AgentDefinition` 加内置来源定义（系统技能目录、插件布局、静态表文本），三应用各一条纯数据，定义保持 `Copy`；Claude Code 为空。forge-ui 只经 forge-agents crate 根 re-export 调用，不按应用名分支；`bundled.rs` 内不出现应用目录字面量。

**撞名**：内置条目与用户级 / 项目级落点上**实际存在文件**（已安装托管项或外部项）的同名同类条目（技能 ↔ 技能、子代理 ↔ 专家）并存时，该落点行追加「⚠ 同名 · <来源>」；只在内置行显示，点击按目标行的完整身份（类型、来源、名称）定位并高亮；托管行与外部行不反向标；不写谁生效（codex 解析优先级未核销）。

### 2.4 只读打开

有文件承载的内置技能（系统、插件）行「查看 ↗」发页内导航事件；目标携带稳定身份（应用、来源细分、条目名）与文件路径，标题由显示层从 `display_name` 派生；壳映射到技能页 `PageSeed`。技能页进入只读态：标题「只读 · <应用显示名>内置」、源文 / Markdown 预览可切、正文不可编辑、保存与 Ctrl+S 无副作用、离开不触发未保存守卫。只读态是 `PageSeed` 一次性态：任何新导航（选正本技能、切 Agent、切项目、换页）都退出；历史后退恢复只读态；目标文件缺失时显示错误而不显示正文。只读导航不新增面包屑层级。

内置行（含编译内置项）的简介全文改用点击弹层：复用既有 `detail` Popover（与 Hook / MCP 行同构），正文渲染行的「完整 description」而非首句，不依赖悬停 tooltip。

## 3. 改动范围

### 改动文件清单

| 文件 | 动作 |
|---|---|
| `assets/agent-builtin/codex.toml`、`assets/agent-builtin/agy.toml` | 新增：静态表 |
| `crates/forge-agents/src/bundled.rs` | 新增：内置来源定义类型、静态表纯函数解析、typed 探查错误、系统技能与插件探查（含去重与 SemVer 选择） |
| `crates/forge-agents/src/assets.rs` | 改：`include_str!` 两份表 |
| `crates/forge-agents/src/definition.rs` | 改：`AgentDefinition` 加内置来源定义字段（纯数据，保持 `Copy`） |
| `crates/forge-agents/src/agents/{codex,antigravity,claude_code}.rs` | 改：各加一条内置来源定义，claude 为空 |
| `crates/forge-agents/src/lib.rs` | 改：`mod bundled` 与 crate 根 re-export |
| `crates/forge-agents/tests/bundled.rs` | 新增：表有效性（含畸形文本）、系统技能与插件扫描夹具（SemVer 夹具带 `1.9.0` 对 `1.10.0`） |
| `crates/forge-agents/tests/fixture/plugins/{codex-cache,agy-config}/…` | 新增：插件缓存夹具（含多版本、非 SemVer、禁用、清单缺失与损坏、重复目录各一例）；真机 `~/.codex` 比对以环境变量门控，不进默认 gate |
| `crates/forge-ui/src/catalog.rs` | 改：落点列表与独立落点范围（到写径 `Scope` 的 `Option` 转换）、首句简介与完整 description 双字段、来源「应用内置」、第四筛片与切应用复位、内置行扫描与撞名、搜索、批量排除、组序 |
| `crates/forge-ui/src/integration_page.rs` | 改：四列、存储路径格、内置组头、撞名行与跳转、查看 ↗、简介弹层正文、筛片；走查锚：表头 `test_text`、每落点行 `integration-row-{n}-cell` 与撞名行独立点击锚 `integration-row-{n}-conflict`、组头、警告行、「查看 ↗」文案、弹层正文 `detail-pop-{n}-body` 观察文本 |
| `crates/forge-ui/src/pages.rs` | 改：类型化只读导航目标与 `PageSeed` 只读字段 |
| `crates/forge-ui/src/shell.rs` | 改：只读导航映射、历史栈与面包屑 |
| `crates/forge-ui/src/skills_page.rs` | 改：只读态与一次性态退出；走查锚：只读标题 `skill-readonly-title`、只读正文 `skill-ro-body`、分片条 `skill-readonly-seg` |
| `crates/forge-ui/src/common/labels.rs` | 改：来源标签函数与细分、胶囊词、「子代理」类型词 |
| `crates/forge-ui/src/common/widgets/`（segmented） | 改：仅为走查补第四筛片 Tab 观察文本 |
| `crates/forge-ui/tests/integration_install.rs` | 改：既有黑盒用例随行模型与列数调整 |
| `crates/forge-ui/tests/visual/scenarios/integration_builtin.rs` | 新增：内置行（codex / agy）、撞名跳转、只读打开四组走查 |
| `crates/forge-ui/tests/visual/scenarios/mod.rs`、`support.rs` | 改：登记新走查面；共享步骤仅在两处以上引用时下沉 |
| `.forge/specs/forge-studio/design/ui-design.md` | 改：§4.21、状态词表导语与词条、决策记录 |
| `.forge/docs/codex.md`、`.forge/docs/agy.md` | 改：补内置项与插件事实，与静态表同批核销 |

### 复用核销

- 资产内嵌：沿用 `assets.rs` 的 `include_str!` 单源模式。
- TOML 读取：沿用 `render.rs` 的 `DocumentMut::parse` + `get().as_str()` 导航；codex `config.toml` 路径取 `Layout.mcp_file`，不写第二份路径。
- 行扫描与筛片：沿用 `catalog.rs` 的 `scan_integration_rows` / `filter_integration_rows` / `StatusFilter` / `is_row_batch_selectable`。
- 页内导航：沿用 `NavEvent` / `NavTarget` / `PageSeed` 与壳的 `navigate` / `current_seed` / 历史栈。
- 编辑器：复用 `skills_page.rs` 既有编辑态与 `SkillView` 切换，不另建查看器；简介全文复用既有 `detail` Popover（正文加观察文本）。
- 外部扫描排除规则不动：`.system` 与插件缓存本就不在外部扫描范围。
- 扫描边界：forge-agents 只负责应用自有来源与插件清单解释；forge-ui 只做行聚合与外部扫描，不复刻插件解析。
- 走查：沿用 `harness::Scenario` / `Step` 与 `integration.rs` 的夹具预置步骤。
- 官方没有：两应用均无内置项读面 → 静态表自建。

### UI 对齐门

`ui-design.md` §4.21 是集成总览的界面正本。本 spec 把 5 列双态改为 4 列（勾选 / 条目 / 存储路径 / 快捷），「列即落点」改为「格内一行一落点」，状态词表导语由「双列状态」改为存储路径格内落点行，「已禁用」语义扩展到内置插件禁用态，决策 #24 追加「存储路径列重新引入，语义为格内一行一落点」的修订说明；走查以修订后的 §4.21 为基准。

### 官方核销结论

- codex 系统技能：`include_dir!` 内嵌，`install_system_skills()` 按 `.system/.codex-system-skills.marker` 指纹整目录重写（`codex-rs/skills/src/lib.rs`，rust-v0.180.0）；本机 7 个，frontmatter 含 `description`。
- codex 插件缓存：`plugins/cache/<marketplace>/<plugin>/<version>`（`core-plugin-common/src/installed.rs`）；清单 `.codex-plugin/plugin.json`，`skills` 为字符串或字符串数组（`plugin-materialization/src/manifest.rs`）；无 `agents`；启停 `config.toml [plugins."<p>@<m>"] enabled`。多版本取最高 SemVer 与非 SemVer 记错是本 spec 的假设，非官方口径。
- codex 内置子代理：`core/src/agent/role.rs` 注册 default / explorer / worker；app-server 无 agent types 读面。
- agy 内置项：官方文档枚举（部分）；本机 `language_server.exe`（App 44.9.1）含名字字符串；`agy agents` 输出为空且无 `--json`；`agy plugin list --json` 返回 `[]`。
- agy 插件：`~/.gemini/config/plugins/<plugin>/plugin.json`（`skills` 额外目录字符串或数组、`agents`、`disabled`），默认 `skills/`；`agy plugin list --json` 字段 name / enabled / version / source / path / skills / agents / rules / mcpServers / hooks（官方）。子代理双路径并存的优先级官方未给，取 `<name>/agent.md` 是假设。
- 同名优先级（agy 官方）：仓库个人目录 > workspace > `~/.gemini/config` > `~/.agents/skills` > 内置；codex 未核销。
- 文档依赖：`.forge/docs/codex.md`、`agy.md` 的内置项事实与 Goal 1 静态表同批核销，文档先行或同批。

### 方案不确定面

- agy 插件目录布局仅官方文档取证（本机无插件）：以按官方布局构造的夹具做单测核销；本机后续若安装任一 Marketplace 插件，补一次真机核对，不作为交付门槛。
- codex 多版本缓存取最高 SemVer、agy 子代理双路径优先级为假设：若后续核销到官方口径，改为读官方规则。

### 真机取证方式

- 走查 `--profile walkthrough`，run-once；场景用临时 FORGE_HOME 与临时用户根预置 `.system` 与插件缓存夹具，截图落 `FORGE_VISUAL_OUT`；四组场景：codex 内置行、agy 内置行、撞名跳转、只读打开。
- 探查失败夹具用确定性内容损坏（非法 JSON、清单缺失、dir-as-file、非 SemVer 目录名），不用 ACL 拒绝；撞名夹具避免仅大小写差异的名字。
- 只读态 Ctrl+S 断言：只读正文无可聚焦元素，不以键位接通为前提，直接断言 `edit.is_none()` 与夹具文件字节不变。
- 真机 `~/.codex` 只读比对以环境变量门控（默认不跑），不进 `cargo gate`。
- 面包屑层级在 `shell.rs` 内联单测验证；其余行模型在 `catalog.rs` 内联单测验证。

### 拆解时写入任务 context 的约定引用

`docs/conventions/coding.md#comments`（代码改动）、`docs/conventions/quality-gate.md#walkthrough`（ui）、`crates/forge-ui/AGENTS.md`（forge-ui src）、`crates/forge-ui/tests/AGENTS.md`（走查）、`docs/design/flow-and-interaction.md`（integration_page.rs / skills_page.rs 交互流程）、`lints/README.md`（`forge-ui-no-kernel-internal-path`：forge-ui 只走 crate 根 re-export）。

## 4. tiers 交付档位

`ui`、`function`、`docs`、`chore`。界面与走查为 ui；静态表解析、探查、行模型为 function；界面正本与事实文档为 docs；依赖、迁移与质量门为 chore。

## 5. 裁决

| # | 问题 | 裁决 | 理由 |
|---|---|---|---|
| 1 | 形态 | 一行一条目，「存储路径」列内一行一落点 | 三种落点同一抽象；撞名就近可见；勾选 / 批量不动 |
| 2 | 列名与行内文案 | 「落点」改「存储路径」；行内不显 Agent 名 | 页头已选 Agent；#24 退役过同名列，追加修订说明 |
| 3 | 来源词汇 | 「应用自带」→「<应用显示名>内置」；细分「内置」→「编译内置」；变体独立于 Forge 内置 | 避免撞词 |
| 4 | Agent 范围 | 本期只 codex + agy | 用户点名；claude 日后加一份定义 |
| 5 | 「内置」边界 | 随包内置 + Marketplace 插件；agy 内置插件不做；agy workspace 插件不扫 | 官方无清单、磁盘无路径；用户级为主 |
| 6 | 展示 | 次行「类型 · 来源细分」；「<应用>内置」+ 灰胶囊「随应用」+ 相对路径；不取应用版本 | 扫描不跑 CLI |
| 7 | 内置项简介 | 行内显首句（`.`、`。` 或换行前），弹层显完整 description | 忠实原文；行内与弹层各取所需 |
| 8 | 交互 | 只读、不可勾选、无纳管、无安装 / 更新 / 卸载；有文件技能「查看 ↗」进编辑器只读态 | 不是 Forge 正本 |
| 9 | 刷新 / 行序 / 筛片 | 随扫描现算不落库；独立一组；第四筛片，切到无内置来源的应用时回「全部」；读失败只影响该组 | 不动既有行序；避免隐藏筛片仍生效 |
| 10 | 撞名 | 按实际存在文件判；只在内置行标，按完整行身份跳转；不写谁生效 | 噪音最小；codex 优先级未查 |
| 11 | 探查 / 存储 | 扫目录 + 静态表；不落库；typed 错误；目录去重 | 无协议读面 |
| 12 | 禁用插件 | 显示，以「已禁用」替换「随应用」 | 解释为何未生效 |
| 13 | 静态表 | `assets/agent-builtin/<cli_name>.toml` 内嵌，纯函数解析 + `OnceLock`；TOML + `toml_edit`，零新依赖；字段非空、日期与 URL 形态校验 | 与正本同一机制 |
| 14 | 多版本兼容 | 不做范围；组头标取证版本；人工维护 | 变动低频；探测要起进程且 agy 两条版本轴 |
| 15 | 内置行简介全文 | 点击简介弹层（复用 detail Popover，正文加观察文本），不靠悬停 | tooltip 无文本观察缝，AC 要可红 |
| 16 | codex 插件多版本缓存 | 同插件取最高 SemVer 版本目录，非 SemVer 记错跳过，版本进悬停 | 行身份不重复；假设，待官方口径核销 |
| 17 | Claude Code 空态 | 无内置来源时不渲染内置组、隐藏第四筛片、筛片回「全部」 | 静默空态 |
| 18 | agy 子代理双路径 | `<name>.md` 与 `<name>/agent.md` 并存时取后者 | 假设，官方未给优先级 |
| 19 | 评审修订 | 落点范围独立于写径 Scope（转换返回 Option）；只读 seed 类型化；只读态一次性（含换页）；首句切分规则；静态表负向校验；未选项目时项目级行照常渲染 | 两轮三方评审阻断与建议 |

## 6. Goals 与 AC 全集

### 目标 1：静态表
- codex 表的 app 与 Codex 定义的 cli_name 一致。〔function〕
- codex 表列出 default、explorer、worker 三个子代理名。〔function〕
- agy 表的 app 与 Antigravity 定义的 cli_name 一致。〔function〕
- agy 表列出 agy-customizations、antigravity-guide、migrate-workflows、migrate-agent-settings、env-setup 五个技能名。〔function〕
- agy 表列出 research、browser、image-generator、self 四个子代理名。〔function〕
- 两份表的每条目都含非空 description。〔function〕
- 两份表的 [verified] 含 version 字段。〔function〕
- 两份表的 [verified] 含 date 字段。〔function〕
- 两份表的 [verified] 含 source 字段。〔function〕
- 两份表内 name 组内唯一。〔function〕
- 表文本缺 app 时解析返回错误。〔function〕
- 表文本缺 version 时解析返回错误。〔function〕
- 表文本缺 date 时解析返回错误。〔function〕
- 表文本缺 source 时解析返回错误。〔function〕
- 表文本的 app 与应用 cli_name 不一致时解析返回错误。〔function〕
- 表文本的 date 非 YYYY-MM-DD 时解析返回错误。〔function〕
- 表文本的 date 非真实日期时解析返回错误。〔function〕
- 表文本的 source 为空时解析返回错误。〔function〕
- 表文本的 source 非合法 URL 时解析返回错误。〔function〕
- 表文本的 version 为空时解析返回错误。〔function〕
- 表文本的条目 name 为空时解析返回错误。〔function〕
- 工作区 Cargo.toml 与 Cargo.lock 无新增依赖。〔chore〕

### 目标 2：探查
- codex 用户根 .codex/skills/.system/<name>/SKILL.md 每个成一条「系统」技能。〔function〕
- 系统技能简介取 frontmatter description。〔function〕
- 系统技能的完整 description 取 frontmatter 全文。〔function〕
- codex 插件清单的 skills 字段为字符串时按该目录扫描。〔function〕
- codex 插件清单的 skills 字段为数组时每个目录都被扫描。〔function〕
- codex 插件 skills 目录下 <skill>/SKILL.md 每个成一条「插件 · <plugin>」技能。〔function〕
- codex 同插件多版本目录只取最高 SemVer 版本。〔function〕
- codex 版本目录名非 SemVer 时该插件记错误并跳过。〔function〕
- skills 字段重复指向或包含默认目录时按规范化目录去重。〔function〕
- codex config.toml 中该插件 enabled = false 时条目带「已禁用」。〔function〕
- agy 插件默认 skills/ 下 <skill>/SKILL.md 每个成一条「插件 · <plugin>」技能。〔function〕
- agy 插件 skills 字段目录下 <skill>/SKILL.md 每个成一条「插件 · <plugin>」技能。〔function〕
- agy 插件 agents 名单中存在的 agents/<name>.md 成一条「插件 · <plugin>」子代理。〔function〕
- agy 插件 agents 名单中存在的 agents/<name>/agent.md 成一条「插件 · <plugin>」子代理。〔function〕
- agy 同名子代理两种路径并存时取 agents/<name>/agent.md。〔function〕
- agy 插件 agents 名单中的名字在两种路径下都不存在时跳过且无错误。〔function〕
- agy 插件 disabled = true 时条目带「已禁用」。〔function〕
- 插件目录不存在时探查返回空列表且无错误。〔function〕
- 插件目录存在但清单文件缺失时该插件记错误。〔function〕
- 清单损坏的插件记错误。〔function〕
- 某插件出错时其余插件与系统技能结果保留。〔function〕
- 探查错误以 typed 枚举返回。〔function〕
- Claude Code 的内置来源为空，探查返回空且无错误。〔function〕
- 表项行内简介取 description 首个 . 、。或换行之前的文本。〔function〕
- description 无句号且无换行时行内简介为全文。〔function〕
- 探查路径不调用 codex 或 agy 进程。〔chore〕

### 目标 3：行模型
- IntegrationRow 以落点列表承载用户级与项目级落点。〔function〕
- IntegrationRow 以落点列表承载应用内置落点。〔function〕
- 应用内置落点范围转为写径 Scope 的结果为 None。〔function〕
- 用户级与项目级落点范围可转为写径 Scope。〔function〕
- 来源枚举含独立于 Forge 内置的应用内置变体。〔function〕
- 应用内置来源的显示标签为「<应用显示名>内置」。〔function〕
- 应用内置子代理行的类型词为「子代理」。〔function〕
- 内置行同时承载首句简介与完整 description。〔function〕
- 托管行与外部行的落点行序为用户级、项目级。〔function〕
- 内置行的落点行序为应用内置在前、撞名提示行紧随。〔function〕
- 未选项目时托管行仍产生项目级落点行。〔function〕
- 内置条目与用户级或项目级落点上实际存在文件的同名同类托管或外部条目并存时产生撞名提示。〔function〕
- 该落点上不存在文件的托管行不产生撞名提示。〔function〕
- 撞名提示只含落点名与来源，不含生效方说明。〔function〕
- 撞名跳转目标携带目标行的类型、来源与名称。〔function〕
- 内置行在「待处理」筛片下不出现。〔function〕
- 内置行在「已安装」筛片下不出现。〔function〕
- 搜索命中内置行的来源细分文本。〔function〕
- 内置行不可批量勾选。〔function〕
- 应用内置落点不提供安装、更新、卸载动作。〔function〕
- 内置组排在外部专家之后。〔function〕
- 外部 Hook 与外部 MCP 行排在应用内置之后。〔function〕
- 内置组内技能在前、子代理在后。〔function〕
- 内置组内同类型按名排序。〔function〕
- 有文件承载的应用内置落点提供以用户根为基准的相对路径与绝对路径。〔function〕
- 编译内置项的路径为空。〔function〕
- 应用无内置来源时不产生内置行。〔function〕

### 目标 4：集成总览界面
- 表头为勾选、条目、存储路径、快捷四列。〔ui〕
- 托管行存储路径格显示用户级与项目级两行。〔ui〕
- 未选项目时托管行显示项目级行为「选项目后可用」。〔ui〕
- 用户级格内安装动作写入用户目录。〔ui〕
- 项目级格内安装动作写入项目目录。〔ui〕
- 格内卸载动作移除对应落点。〔ui〕
- 内置行存储路径格显示「<应用显示名>内置」。〔ui〕
- 内置行存储路径格显示灰胶囊「随应用」。〔ui〕
- 禁用插件的内置行以「已禁用」替换「随应用」。〔ui〕
- 编译内置项的路径位显示「编译内置」。〔ui〕
- 内置行路径过长时省略中段。〔ui〕
- 内置行次行显示类型与来源细分。〔ui〕
- 内置行行内简介显示首句。〔ui〕
- 内置组组头显示「<应用显示名>内置」。〔ui〕
- 组头显示取证版本。〔ui〕
- 组头显示取证日期。〔ui〕
- 撞名时内置行追加「⚠ 同名 · <来源>」行。〔ui〕
- 点击撞名行跳到同名行。〔ui〕
- 跳转后同名行高亮。〔ui〕
- 托管行与外部行不显示撞名提示。〔ui〕
- 有文件的内置技能行快捷位为「查看 ↗」。〔ui〕
- 编译内置项行快捷位为空。〔ui〕
- 点击内置行简介弹层显示完整 description。〔ui〕
- 内置行无「纳管」。〔ui〕
- 内置落点格内无安装、更新、卸载按钮。〔ui〕
- 第四筛片标签为「<应用显示名>内置」。〔ui〕
- 选中第四筛片后只剩内置行。〔ui〕
- 应用无内置来源时不渲染内置组。〔ui〕
- 应用无内置来源时隐藏第四筛片。〔ui〕
- 切到无内置来源的应用时筛片回到「全部」。〔ui〕
- 某来源探查失败时内置组显示警告行。〔ui〕
- 警告行显示来源名。〔ui〕
- 某来源探查失败时其余行照常显示。〔ui〕
- 切换 Agent 后内置组标签随所选应用变化。〔ui〕
- 走查：codex 夹具用户根下断言内置行集合。〔ui〕
- 走查：codex 场景出图。〔ui〕
- 走查：agy 夹具用户根下断言内置行集合。〔ui〕
- 走查：agy 场景出图。〔ui〕

### 目标 5：只读打开
- 点「查看 ↗」后当前页为技能页。〔ui〕
- 点「查看 ↗」后技能页显示的目标文件为该 SKILL.md。〔ui〕
- 点「查看 ↗」后技能页处于只读态。〔ui〕
- 只读态标题为「只读 · <应用显示名>内置」。〔ui〕
- 只读态下源文与 Markdown 预览可切换。〔ui〕
- 只读态下正文不可编辑。〔ui〕
- 只读态下 Ctrl+S 不写文件。〔ui〕
- 只读态下离开不触发未保存守卫。〔ui〕
- 选中任一正本技能后退出只读态。〔ui〕
- 切项目后退出只读态。〔ui〕
- 切 Agent 后退出只读态。〔ui〕
- 换页后退出只读态。〔ui〕
- 历史后退恢复只读态。〔ui〕
- 目标文件缺失时只读态显示错误而不显示正文。〔ui〕
- 只读导航目标不新增面包屑层级。〔function〕

### 目标 6：文档
- ui-design.md §4.21 改为四列。〔docs〕
- ui-design.md §4.21 写明存储路径列的落点行规则。〔docs〕
- ui-design.md §4.21 写明内置组。〔docs〕
- ui-design.md §4.21 写明第四筛片。〔docs〕
- ui-design.md §4.21 写明撞名提示行。〔docs〕
- ui-design.md §4.21 写明只读打开。〔docs〕
- ui-design.md 状态词表导语改为存储路径格内落点行。〔docs〕
- ui-design.md 状态词表含「随应用」。〔docs〕
- ui-design.md 状态词表含「编译内置」。〔docs〕
- ui-design.md「已禁用」语义扩展到内置插件禁用态。〔docs〕
- ui-design.md 决策记录新增本次条目。〔docs〕
- ui-design.md 决策 #24 追加「存储路径列重新引入，语义为格内一行一落点」的修订说明。〔docs〕
- codex.md 补内置子代理全集。〔docs〕
- codex.md 补内置子代理无读面事实。〔docs〕
- codex.md 补系统技能更新机制。〔docs〕
- codex.md 补插件缓存布局。〔docs〕
- codex.md 补插件清单字段。〔docs〕
- codex.md 补插件启停位置。〔docs〕
- agy.md 补内置技能清单。〔docs〕
- agy.md 补内置子代理清单。〔docs〕
- agy.md 补内置项编译位置。〔docs〕
- agy.md 补插件目录。〔docs〕
- agy.md 补插件清单字段。〔docs〕
- agy.md 补 plugin list --json 字段。〔docs〕
- agy.md 补同名优先级。〔docs〕
- codex.md 标注取证日期与版本。〔docs〕
- agy.md 标注取证日期与版本。〔docs〕

### 目标 7：质量门
- cargo gate 通过。〔chore〕
- 不新增数据库迁移。〔chore〕
- 不新增仓库写径。〔chore〕
- 既有集成页黑盒用例按新行模型通过。〔chore〕
- 走查 run-once 全绿。〔ui〕
- 走查 index.md 列出新场景。〔ui〕