# design：Studio 骨架与能力页（应用壳、正本目录、技能、专家团与 Agent 集成）

```yaml
spec: studio-shell-skills-experts
created: 2026-12
status: 已汇总，待用户审阅
产物: design/architecture.md（architect）· design/ui-usage.md（ui-designer）· design/test-strategy.md（test-master）
依据: spec.md（已批准）、.forge/adr/2026-12-16-domain-api-self-contained.md
```

本文汇总三份专家产出，逐 Goal 对齐 AC；只引用，不另起设计。

## 1. 架构（来源：architecture.md）

### 1.1 页面注册表与壳

- `pages.rs` 静态数组 `PAGES`，登记项 = `PageMeta`（标识、显示名、图标、分组、顺序）+ 建页函数 `fn(&mut Window, &mut Context<Studio>) -> AnyView` + 跳转注入函数 `SelectionApplier`；`grouped_pages()` 纯函数单测分组排序。
- 建页函数内部完成「建实体 + `cx.subscribe` 订阅页事件」（`AnyView` 无法被壳二次 downcast 订阅，建页函数是唯一能同时做两件事的位置）；页 `EventEmitter<NavEvent>`，`NavEvent = Navigate(PageId, Selection)`。
- `Studio` 只持 `current / collapsed / pending / views`；一次建页、会话内保活，切页不销毁重建（重建会丢搜索词与焦点）。
- 跨页跳转：页发 `Navigate` → 壳置 `current` 与 `pending` → 目标页经跳转表消费；页与页互不引用。

### 1.2 页实体与状态

- 三段式：纯数据业务状态（如 `SkillsState { query, selected, view, preview_agent_ix }`）+ 纯迁移函数 + 渲染；`Entity<InputState>` / `Entity<TableState>` 由页模块持有，`InputEvent::Change` 同步进业务状态。
- 预览目标 Agent 用下标存（索引 `AGENTS`），不用 `Agent` 值比较——避开 lint 子规则 e。
- catalog 快照作 gpui `Global`：集成页触发 `catalog::rescan` → `set_global` → 各页 `observe_global` 刷徽标；壳不感知内容。

### 1.3 catalog 模块

- 纯函数：`description`（frontmatter 提取，缺失空串）、`matches`（小写子串过滤）、`skill_state` / `expert_state`（用户级落点读盘；外部自建按技能子目录名、专家文件形态反推名称，杂项不计入）、`locate`（基目录与 PATH 条目、PATHEXT 全部经参数注入）、`rescan`（遍历 `AGENTS`，UI 线程同步，约 70 次 metadata）。
- 清单读 `forge_agents::SKILLS / EXPERTS`；落点经 `definition().install.layout(Scope::User)`、`agents_dir`、`is_expert_file_installed`、`expert_file`。

### 1.4 与安装内核的接缝

- `install::run` 是同步阻塞函数，丢 `background_executor().spawn`；`emit` 闭包在后台收集 `Vec<(bool, String)>`，回 UI 线程逐条呈现；页状态 `busy` 禁用按钮，`finish_run` 内重扫并解禁。
- **执行器接缝（用户裁决）**：forge-agents 新增 `InstallRequest::system(scope, home_root, project_root, exe, claude, now_utc, eager_tool_names)` 生产构造函数，内部装配 `SystemRunner`；`run` 与 `runner` 字段保持可注入供测试；forge-ui 只调 `system` + `run`，代码里不出现 forge-infra 类型。
- `eager_tool_names` 取 `forge_mcp::tools::TOOL_NAMES`（forge-ui 对 forge-mcp 的依赖仅限于此）。

### 1.5 真机取证的缝

- 组合根 `main.rs` 一次性采集 `InstallEnv { home_root, project_root, path_entries, pathext }`，经构造参数注入页实体；测试注入 tempdir。装/卸编排提成自由函数 `perform()`，UI 只是调用方。

### 1.6 模块与依赖

```text
crates/forge-ui/src/
  main.rs            组合根：application().with_assets().run + open_window；采集 InstallEnv / exe / claude
  shell.rs           Studio：current / collapsed / pending / views；侧栏、顶栏、状态栏、NavEvent 分发
  pages.rs           PageId / PageMeta / PageEntry / PAGES / Selection / NavEvent / grouped_pages
  catalog.rs         CatalogSnapshot(Global) / rescan / description / matches / skill_state / expert_state / locate
  widgets.rs         无状态组件：page_header / badge_row / segmented / mono_block / file_list
  skills_page.rs     SkillsPage + SkillsState 迁移 + 页 layout
  experts_page.rs    ExpertsPage（同构）
  integration_page.rs IntegrationPage + 表格 + perform() + dialog 确认
```

- forge-agents 触点：`install/mod.rs` 新增 `InstallRequest::system`；`Identity` 增 `display_name`。
- 依赖：`main → shell → pages / catalog`；页 → `widgets + catalog`；页与页零引用；`catalog → forge-agents (+ forge-mcp 仅 TOOL_NAMES)`。白名单登记 `forge-ui → [forge-agents, forge-mcp]`。
- 模块/依赖图与状态流转图见 architecture.md 末两图。

## 2. UI 使用方式（来源：ui-usage.md，逐页对齐原型 studio-v2）

- 应用壳：grid `40px / 1fr / 26px × 168px(54px) / 1fr`；顶栏品牌 + 仅当前页名一枚面包屑；侧栏只渲染注册表三项 + 底部「收起」（折叠 54px 纯图标）；状态栏右区遍历 `AGENTS` 显示名。
- 技能页 / 专家团页同构：页头（标题 + 计数 + 搜索）→ 285px 可拖分栏 → 左栏三行卡片（名称、描述、「内置」+ 徽标行）→ 详情头 → 内容区。技能页文件清单 `SKILL.md` 恒最前，分段切换「源文（默认）/ Markdown / Agent 渲染」；专家页「Markdown（默认）/ Agent 产物」并显示目标 Agent 用户级安装路径。
- Agent 集成页：左栏 Agent 卡（显示名、用户级根目录、未装项计数）；右栏表格列序「类型 / 名称 / 来源 / 落点 / 状态 / 操作」，只列技能与专家行；已装行「卸载 + 正本 ↗」、未装行「安装」、外部行只读无操作；确认对话框（目标 Agent + 条目清单 + 落点）；报告区逐条呈现、失败红标不静默；exe 缺失时安装禁用并说明原因。
- 状态词汇：已装（绿）/ 未装（中性）/ 外部（只读）/ 内置 / 失败（红）；不用 amber 系。反馈按 ui-design.md 时长分级四档；执行期间按钮禁用。
- 偏离项 D1–D10 见 ui-usage.md 第 5 节（侧栏裁减、去开关/筛选/写路径、按 Agent 粒度、无版本号、无 amber 语义、固定宽度覆盖三档等，每条附依据）。
- 走查清单（release 截图 × 4，1280 档）见 ui-usage.md 第 6 节，每点带原型锚点判据。

## 3. 测试策略（来源：test-strategy.md）

- 分层：单元 ≈ 70%（catalog 全部纯判定、注册表分组排序、各页状态迁移，tempdir / 纯构造）；集成 ≈ 20%（`install::run` 进程内组装 + FakeRunner + tempdir 作用户目录，断言落盘与逐条报告行；渲染器对接断言页面预览串 == 渲染器产物）；真机 / 走查 ≈ 10%（本机 Claude Code 装再卸；release 截图走查）。
- 不写的一层：无 GPUI 进程外 e2e 自动化；渲染正确性由「可自动化的代理断言（注册表条目数、状态字段）+ 截图走查」双轨覆盖。
- 注入缝清单八项全部已存在（`InstallRequest` 七字段 + exe 定位参数），无新架构决策；替身只经构造参数注入。
- 逐 AC 用例表（G1–G6）见 test-strategy.md 第 3 节；真机取证方案（前置备份并经用户同意、步骤、断言范围、截图清单、失败判据）见第 4 节。
- 质量门要点：白名单登记；禁 `Agent::` 变体臂（现有规则覆盖）；注释密度 ≤ 5%；页 layout 函数拆区块以上帝函数阈值；dev-dependency 仅 `tempfile`。

## 4. 逐 Goal 对齐

| Goal | 架构落点 | UI 落点 | 测试落点 |
|---|---|---|---|
| G1 应用骨架 | 注册表 + 建页内订阅 + Studio 四字段 + 一次建页保活（§1.1） | 壳四区尺寸与折叠、面包屑、状态栏（ui-usage §1） | 注册表分组排序单测、壳状态迁移单测、走查 ① |
| G2 正本目录 | catalog 纯函数与读盘（§1.3） | 徽标行、外部只读（ui-usage §4.1） | catalog 五组单测、显示名单测 |
| G3 技能页 | SkillsState 三段式、预览 Agent 下标（§1.2） | 页头 / 卡片 / 文件清单 / 三段切换（ui-usage §2） | 搜索与视图单测、渲染对接集成、走查 ② |
| G4 专家团页 | 同构（§1.2） | 两段切换 + 安装路径（ui-usage §2.6） | 同构单测、渲染对接集成、走查 ③ |
| G5 Agent 集成页 | 后台执行、busy 禁用、`InstallRequest::system` 接缝、`perform()`、`InstallEnv`（§1.4–1.5） | 表格、对话框、报告行、exe 缺失禁用（ui-usage §3） | `install::run` 集成、报告行逐条断言、exe 三分支、真机取证、走查 ④ |
| G6 质量门与边界 | 白名单、依赖方向、lint 符合性（§1.6） | 走查截图四张 | `cargo gate` 整体承担；eager 同源集成断言 |

## 5. 裁决记录（汇总时发现的不一致，已由用户裁决）

1. **测试侧替身**：forge-ui 的集成测试自写 `FakeRunner`，放在 forge-ui 自己的测试代码（`tests/`）里；forge-ui 对 forge-infra 仅作 dev-dependency（白名单登记时注明仅限 dev）。正式代码零替身、零 forge-infra 类型。
2. **集成页行内按钮**：行内不画安装/卸载（按钮粒度须与执行粒度一致）；安装/卸载只在工具区按 Agent 整体执行。行内细粒度操作另立 `studio-integration-item-actions`。ui-usage.md 偏离项 D11 已登记。
3. **数字口径**：`EXPERTS` 为 18 条（`crates/forge-agents/src/assets.rs`），architecture.md 中的 16 为笔误，以代码为准。
