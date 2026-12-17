# Studio 骨架与能力页：应用壳、正本目录、技能、专家团与 Agent 集成

```yaml
spec: studio-shell-skills-experts
parent: forge-studio
created: 2026-12
status: 待评审（两轮设计评审通过）
前置: install-kernel —— forge_agents::install::run 定稿后才拆解开工
参照: .forge/specs/forge-studio/design/prototype/studio-v2.html（应用壳、renderSkillsPage / renderAgentsPage / renderIntegrationsPage）、design/ui-design.md 第 5 节状态词汇表、.forge/spikes/gpui-windows/README.md
```

## 用例图

```mermaid
flowchart LR
    U["开发者"] --> N["切换一级导航 / 折叠侧栏"]
    U --> S["技能页：搜索 · 选中 · 源文 / Markdown / Agent 渲染"]
    U --> E["专家团页：搜索 · 选中 · Markdown / Agent 产物"]
    U --> I["Agent 集成页：看实况 · 安装 / 卸载 · 重扫"]
    N --> Shell["应用壳（按页面注册表渲染）"]
    Shell -.建页.-> S
    Shell -.建页.-> E
    Shell -.建页.-> I
    S --> Cat["正本目录 catalog"]
    E --> Cat
    I --> Cat
    Cat --> L["forge_agents 公开的内嵌清单"]
    Cat --> D["磁盘：各 Agent 用户级落点"]
    S --> R["forge_agents::render_skill_files"]
    E --> R2["forge_agents::render_expert"]
    I -->|"进程内"| K["forge_agents::install::run"]
    I -.跳转请求.-> Shell
```

## 用户旅程

1. 开发者启动 `forge-studio`，看到顶栏、左侧导航（只有已实现的页面）、主区与状态栏。
2. 点「技能」：左栏是全部技能，每条带描述与各 Agent 的安装徽标；输入关键字列表即时收窄。
3. 选中一条：右侧显示名称、徽标、文件清单里的 `SKILL.md`；在源文、Markdown 预览、Agent 渲染预览之间切换，渲染预览可换目标 Agent。
4. 点「专家团」：同样的列表与搜索；右侧在 Markdown 预览与 Agent 产物预览之间切换，产物预览显示目标 Agent 的安装路径。
5. 点「Agent 集成」：左栏各 Agent，右栏表格显示该 Agent 磁盘上实际装了什么；点「安装到此 Agent」确认后执行，报告行逐条呈现，表格与各页徽标随即刷新；「卸载」同理；「正本 ↗」跳回对应条目。
6. 点底部「收起」：侧栏收成纯图标，主区变宽；再点展开。

## 方案

### 架构约束（用户裁决）

- **组件化**：可复用片段（页头、资产卡片、徽标行、分段切换、等宽文本块、文件清单）是无业务状态的组件——自由函数，只接收数据、只发出事件（回调），不持状态、不读盘。
- **有状态叶子**：gpui-kit 的文本输入与表格必然持有 `Entity<InputState>` / `Entity<TableState>`，不属于无状态组件；它们是呈现基础设施，由页面模块直接创建与持有，其值经事件（如 `InputEvent::Change`）同步进页面的业务状态。
- **模块化**：一页一模块，只依赖 `widgets` 与 `catalog`；页与页互不引用。
- **跨页跳转**：页面发出「跳转到某页并选中某条目」的请求，应用壳接收后按注册表切换页面并注入选中项（壳持待注入的选中项，目标页创建或激活时消费）。
- **layout 分层组装**：壳 layout（顶栏 / 侧栏 / 主区 / 状态栏）→ 页 layout（页头 + 可拖动分栏）→ 区块（列表区 / 详情头 / 文件清单 / 内容区）→ 组件。每层只做排布与分发，不写死文案与内容构造；区块所需数据经参数下传。
- **状态与渲染分离**：页面的业务状态是纯数据结构（选中项、搜索词、预览 Agent、当前视图），状态迁移是纯函数，可单测；渲染只读状态。

### 应用壳

- 新建 `crates/forge-ui`，可执行文件 `forge-studio`，技术栈 GPUI + gpui-kit 0.13（结论见 `.forge/spikes/gpui-windows/README.md`）。
- 布局按原型 `app-shell`：顶栏 40px、状态栏 26px、侧栏 168px（折叠 54px）、主区自适应；这一固定宽度覆盖 ui-design.md 第 7 节的三档宽度策略（用户裁决以原型为准）。
- 导航形态按原型 v2 的扁平单列，**不按 ui-design.md 的四项**。
- **页面注册表**（`pages.rs`）：每条登记 = 元数据（标识、显示名、图标、分组、顺序）+ 建页函数 `fn(&mut Window, &mut Context<Studio>) -> AnyView`。应用壳只持「当前页视图 + 折叠状态 + 待注入选中项」，按注册表渲染侧栏、分发主区；新增页面只加一条登记，`shell.rs` 零改动。分组与排序是纯逻辑，可单测。
- **只显示已实现的页面**：本 spec 注册技能、专家团、Agent 集成三页，侧栏即三项加底部「收起」；项目、Hooks、MCP、知识库、设置在各自 spec 实现时注册，未注册的不出现，不画空态占位。
- 各页的持久状态（业务状态与有状态叶子实体）放各页自己的实体，壳不感知。

### 正本目录

- 界面不内嵌任何资产：清单读 `forge_agents` 公开的 `SKILLS` / `EXPERTS`（由 `install-kernel` 提供）。
- 安装状态只读磁盘、只看用户级落点；落点经 `definition.install.layout(Scope::User)`、`agents_dir`、`is_expert_file_installed` 取得。
- 「外部自建」：技能以技能目录下子目录名不在 `SKILLS` 清单为准；专家目录的顶层条目按该 Agent 的专家文件形态（平铺 `<name>.<ext>` 或嵌套 `<name>/agent.md`，见 `forge_agents::expert_file`）反推名称，不在 `EXPERTS` 清单即外部；不符合形态的杂项不计入。
- Agent 显示名取 `identity.display_name`；遍历 `AGENTS`，不写死数量。lint 规则 `forge-agent-single-source` 禁止界面以 `Agent::变体` 作匹配臂，界面只读定义字段。

### 技能页与专家团页

- 两页同构：页头（标题 + 计数 + 搜索框）→ 可拖动分栏（左列表 / 右详情）→ 详情头（名称、徽标、分段切换）→ 内容区。
- 预览全部复用 `forge_agents` 的渲染器：技能 `render_skill_files`，专家 `render_expert`；纯字符串处理，同步渲染。

### Agent 集成页（最小闭环）

- 看实况 → 按Agent 安装/卸载 → 重新扫描 → 表格与徽标刷新。闭环粒度是**按 Agent**，与 `forge install` 的能力对齐。
- **写路径**：经 `forge_agents::install::run` 在界面进程内执行，不另起 `forge` 子进程；`InstallRequest` 的 `eager_tool_names` 取 `forge_mcp::tools::TOOL_NAMES`（forge-ui 对 forge-mcp 的依赖仅限于此，不调用任何 MCP 协议面）；安装内核内部既有的外部命令（如 Claude Code 的 MCP registry 登记调用 `claude`）照常发生，其结果在报告行呈现。执行放后台任务，完成后重扫；执行期间按钮禁用。
- **执行器接缝（用户裁决）**：业务 API 的签名不向调用方露出机制层类型——forge-agents 提供生产构造函数（如 `InstallRequest::system(...)`，内部装配 `SystemRunner`），界面经它取得执行器与环境；`run` 与 `runner` 字段保持可注入供测试；forge-ui 的代码里不出现 `CommandRunner` 等 forge-infra 类型，白名单不动。
- **exe 口径**：MCP 登记用的可执行文件路径取与 `forge-studio` 同目录的 `forge`，找不到再取 PATH 上的 `forge`；都取不到时安装按钮禁用并说明原因，绝不回退为 `forge-studio` 自身。定位函数的搜索输入（基目录、PATH 条目列表）经参数传入，测试注入替身序列，不依赖本机环境。
- **重扫**：AGENTS 清单每个 Agent × SKILLS / EXPERTS 清单长度，量级为数十次 `metadata`，毫秒级，UI 线程同步重扫即可，不引入后台任务。
- **报告与失败**：每条报告行与每个失败都呈现，不静默。
- 原型里的以下元素**不进本 spec**，留给后续 spec：
  - 技能与专家卡片的启用开关——正本与存储里没有启用态，画出即显示态 ≠ 生效态；专家的角色筛选与只读标签——正本无角色字段；新建、编辑、删除、按单项安装 → `studio-capability-edit`。
  - 项目级作用域切换、Hooks / MCP / 托管块行、Agent 版本号 → 各自 spec。

## 改动范围

| 触点 | 动作 | 复用核销 |
|---|---|---|
| `Cargo.toml` | workspace 依赖加 `forge-ui`、`gpui-kit` | — |
| `lints/src/lib.rs` `internal_allowed()` | 登记 `forge-ui → [forge-agents, forge-mcp, forge-infra]` | 用户已批准；forge-mcp 仅读 `TOOL_NAMES`，forge-infra 仅 dev-dependency 供测试替身 |
| `crates/forge-agents/src/definition.rs` 与 `agents/*.rs` | `Identity` 增 `display_name` | 单源定义 |
| `crates/forge-agents/src/install/mod.rs` | 新增 `InstallRequest::system(...)` 生产构造函数，内部装配 `SystemRunner` | 业务 API 不露出机制层类型 |
| `lints/rules/forge-domain-api-no-infra-leak.yml` | `InstallRequest::system` 落地后摘除 ignores 中 `crates/forge-agents/src/install/mod.rs` 条目（由 domain-api-leak-paydown 移交） | 清偿收尾 |
| `crates/forge-ui/src/main.rs` | 应用启动、主窗口 | 沿用 Spike 的 `application().with_assets()` 写法 |
| `crates/forge-ui/src/pages.rs` | 页面注册表：元数据 + 建页函数；本 spec 注册技能、专家团、Agent 集成 | 纯逻辑，单测分组与排序 |
| `crates/forge-ui/src/catalog.rs` | 清单、描述提取、搜索过滤、安装状态、外部自建判定、forge 二进制定位 | `forge_agents::{agents_dir, is_expert_file_installed, expert_file, SKILLS, EXPERTS}` |
| `crates/forge-ui/src/shell.rs` | 根实体：当前页、折叠状态、待注入选中项；按注册表渲染侧栏、顶栏、状态栏并分发主区 | gpui-kit `sidebar`、`status_bar`、`breadcrumb` |
| `crates/forge-ui/src/widgets.rs` | 无状态组件：页头、分段切换、安装徽标行、等宽文本块、文件清单 | gpui-kit `tab`（segmented）、`tag` |
| `crates/forge-ui/src/skills_page.rs` | 技能页：业务状态 + 迁移函数 + 页 layout | `render_skill_files`、`text::markdown`、`resizable`、`input` |
| `crates/forge-ui/src/experts_page.rs` | 专家团页：同上 | `render_expert`、`text::markdown`、`resizable`、`input` |
| `crates/forge-ui/src/integration_page.rs` | Agent 集成页：实况表、确认对话框、后台执行与重扫、报告呈现 | `forge_agents::install::run`、`table`、`dialog` |

## tiers 交付档位

- `ui`：应用壳与三页的交互与呈现，验证方式为 release 构建截图走查。
- `internal-api`：页面安装/卸载动作进程内组装真实 `forge-agents` 入口（eager 工具清单同源注入），临时目录验证落盘；真机取证在本机 Claude Code 上装→看表→卸→看表，以临时用户目录（HOME / USERPROFILE）隔离，不动真实 `~/.claude`。
- `function`：正本目录、页面注册表与页面业务状态的纯逻辑，验证方式为单元测试（临时目录）。
- `chore`：依赖登记、字体族名约束与开工前置，验证方式为质量门。

## Goals

1. G1 应用骨架
   - AC: 启动 forge-studio 打开主窗口，显示窗口标题栏（品牌标记 + Forge Studio + 窗口控制按钮，可拖动移动窗口）、左侧导航、主区与状态栏；应用内不再有顶栏（ui）
   - AC: 左侧导航由页面注册表驱动：页面在启动时登记标识、显示名、图标、分组、顺序与建页函数，应用壳只按注册表渲染侧栏并分发主区；新增页面只在注册表加一条登记，应用壳代码零改动（function）
   - AC: 本 spec 注册的页面为技能、专家团、Agent 集成，侧栏只显示这三项与底部「收起」，未注册的页面不出现；点击切换主区且当前项高亮（ui）
   - AC: 界面按组件化、模块化、layout 分层组装：可复用片段为无业务状态的组件（只收数据、只发事件），页面模块互不引用，壳 → 页 → 区块 → 组件每层只做排布与分发、不写死文案与内容构造（ui）
   - AC: 跨页跳转由页面发出「跳转到某页并选中某条目」的请求，应用壳按注册表切换页面并注入选中项，页面之间不相互引用（ui）
   - AC: 页面的业务状态为纯数据结构，状态迁移（选中、搜索过滤、视图切换）有单元测试；gpui-kit 有状态组件（输入框、表格）的实体由页面模块持有，其值经事件同步进业务状态（function）
   - AC: 导航可折叠为纯图标并可展开还原，主区宽度随之变化（ui）
   - AC: 窗口标题栏承载品牌标记与「Forge Studio」，不显示面包屑；当前页由侧栏高亮表示（ui）
   - AC: 状态栏列出 AGENTS 清单中每个 Agent 的显示名（ui）
   - AC: 中文字体族名只用本地化名（Microsoft YaHei UI 或内置族名），代码中不出现 SimSun 等英文名（chore）
2. G2 正本目录
   - AC: 技能与专家清单直接读 forge_agents 公开的内嵌清单 SKILLS 与 EXPERTS，条目数与两个清单的长度一致（function）
   - AC: 每条目的描述取自正本 frontmatter 的 description 字段，缺失时为空串不报错（function）
   - AC: 各 Agent 的安装状态按用户级落点读磁盘：技能查 <skill_dir>/<name>/SKILL.md，专家查 forge_agents::is_expert_file_installed；文件在为已装，否则为未装（function）
   - AC: 磁盘上有而清单里没有的条目判为「外部自建」：技能以技能目录下的子目录名不在 SKILLS 清单为准，专家以专家目录下的顶层条目按该 Agent 的专家文件形态反推名称后不在 EXPERTS 清单为准，不符合专家文件形态的杂项不计入（function）
   - AC: Agent 显示名来自 forge_agents 定义的 identity.display_name，forge-ui 内不以 Agent 变体作匹配（function）
3. G3 技能页
   - AC: 左栏列出全部技能，每条显示名称、描述与每个 Agent 的安装徽标（已装绿、未装中性）（ui）
   - AC: 搜索框按名称或描述不区分大小写过滤列表，清空即恢复全部（ui）
   - AC: 选中技能后主区显示名称、安装徽标与「内置」标签，并显示文件清单中的 SKILL.md（ui）
   - AC: 分段切换提供源文、Markdown 预览、Agent 渲染预览三种视图，默认源文（ui）
   - AC: Agent 渲染预览可切换目标 Agent，内容为 forge_agents::render_skill_files 对该 Agent 的产物（ui）
4. G4 专家团页
   - AC: 左栏列出全部专家，每条显示名称、描述与每个 Agent 的安装徽标（ui）
   - AC: 搜索框按名称或描述不区分大小写过滤列表（ui）
   - AC: 分段切换提供 Markdown 预览与 Agent 产物预览两种视图，默认 Markdown 预览（ui）
   - AC: 产物预览可切换目标 Agent，内容为 forge_agents::render_expert 的结果，并显示该 Agent 用户级的安装路径（ui）
5. G5 Agent 集成页
   - AC: 左栏列出 AGENTS 清单中的每个 Agent，每条显示显示名、用户级根目录与未装项计数；点击切换右栏（ui）
   - AC: 右栏表格列出该 Agent 用户级的技能与专家：正本已装的显示落点路径与「已装」，未装的显示「未装」，外部自建项标「外部」且只读无操作（ui）
   - AC: 「安装到此 Agent」与「从此 Agent 卸载」经 forge_agents::install::run 在界面进程内执行（不另起 forge 子进程），带确认对话框；安装内核内部既有的外部命令照常发生，其结果逐行呈现；完成后自动重新扫描磁盘并刷新表格与徽标（ui）
   - AC: 安装/卸载的每条报告行与每个失败都在界面呈现，不静默；执行期间按钮禁用，避免重复触发（ui）
   - AC: MCP 登记用的可执行文件路径取与 forge-studio 同目录的 forge，找不到再取 PATH 上的 forge；都取不到时安装按钮禁用并说明原因，绝不回退为 forge-studio 自身（function）
   - AC: 「正本 ↗」跳到技能页或专家团页并选中对应条目（ui）
   - AC: 页面的安装与卸载动作有集成测试：以临时目录作用户目录、进程内组装真实 forge-agents 入口，断言落盘结果（internal-api）
   - AC: 真机取证：在本机 Claude Code 上安装→表格可见→卸载→表格清空，附前后截图；取证以临时用户目录隔离（forge-studio 与其拉起的 claude 子进程的 HOME / USERPROFILE 指向同一临时目录），不改动真实的 ~/.claude；断言只针对 forge 正本条目，卸载后核对托管块之外的内容未被波及（internal-api）
   - AC: 开工前置：forge_agents::install::run 由 install-kernel 定稿后，本 spec 才拆解开工（chore）
6. G6 质量门与边界
   - AC: 安装与卸载调用 forge_agents::install::run 时，eager_tool_names 取自 forge_mcp::tools::TOOL_NAMES，与 forge-cli 的取值同源（internal-api）
   - AC: 界面经 forge_agents 提供的生产构造函数（如 InstallRequest::system）取得执行器与环境，forge-ui 的代码里不出现 forge-infra 的类型（CommandRunner 等），业务 API 的签名不向调用方露出机制层类型（internal-api）
   - AC: InstallRequest::system 落地后摘除 lint 规则 B ignores 中的 crates/forge-agents/src/install/mod.rs 条目（由 domain-api-leak-paydown 移交），ast-grep scan 零命中、rule-tests 全过（chore）
   - AC: cargo gate 全绿；forge-ui 的内部依赖只有 forge-agents 与 forge-mcp（后者仅用于读取 TOOL_NAMES），forge-infra 仅作 dev-dependency 供测试代码自写替身命令执行器、正式代码零引用，三者登记在 lints 的依赖白名单（chore）
   - AC: 正本目录与页面注册表的纯逻辑（描述提取、搜索过滤、安装状态、外部自建判定、注册表的分组与排序）有单元测试，测试用临时目录，不读真实用户目录（function）
   - AC: 界面走查使用 release 构建截图取证：骨架、技能页、专家团页、Agent 集成页各一张（ui）
