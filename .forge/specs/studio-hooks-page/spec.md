# Studio Hooks 页：hook 入口清单、各 Agent 安装状态与配置片段预览

```yaml
spec: studio-hooks-page
created: 2026-12
status: 待评审（设计评审两轮通过）
前置: studio-shell-skills-experts（应用壳、页面注册表、组件与正本目录）
后续: studio-hooks-manage（启用、自定义 hook、按单项安装——本 spec 只做查看）
参照: .forge/specs/forge-studio/design/prototype/studio-v2.html（renderHooksPage）、crates/forge-agents/src/{definition.rs,hooks_config.rs,agents/*.rs}
```

## 用例图

```mermaid
flowchart LR
    U["开发者"] --> H["Hooks 页：选入口 · 看各 Agent 状态与片段 · 看该 Agent 的说明"]
    H --> Shell["应用壳（按页面注册表渲染）"]
    Shell -.建页.-> H
    H --> R1["hooks_config::installed_entries"]
    H --> R2["hooks_config::entry_preview"]
    H --> DOC["Agent 定义里的说明数据<br/>作用 · 字段逐项说明"]
    R1 --> D["各 Agent 用户级 hooks 文件"]
    R2 --> DEF["Agent 定义：事件 · 匹配器 · 入口 · 命令格式"]
```

## 用户旅程

1. 开发者点侧栏「Hooks」：左栏是定义里的 hook 入口（PreToolUse、WorkerStart、WorkerStop、Stop），每条带各 Agent 的安装徽标。
2. 选中一条：中栏按 Agent 分组，列出事件、匹配器、执行命令、hooks 文件落点与状态；某个 Agent 的 hooks 文件读不出来时，该行标琥珀并显示错误信息。
3. 切换目标 Agent，「JSON 配置片段预览」显示该 Agent 将写入的片段。
4. 最右侧说明面板同步显示该 Agent 对这个入口的作用与每个输入字段的含义——同名入口在不同 Agent 上的事件名与字段不同，说明按 Agent 分别书写。

## 方案

- **按 Agent 定义建模**：hook 的正本不是全局清单，而是每个 Agent 定义里的安装条目（`definition.hook.install.entries`：事件、匹配器、入口）与文件形状（`hook.install.shape`）；入口只有 `HookEntry` 的四个变体。界面按入口组织左栏，按 Agent 展开差异。
- **按 Agent 的说明数据**：每个 Agent 定义以纯数据 const 承载每个入口的说明——作用一句话 + 输入字段逐项说明（字段名、含义）。各 Agent 分别书写，不假设同名入口字段相同：例如 WorkerStart 在 Claude Code 是 `SubagentStart`、以 `agent_id` 判工人；在 Antigravity 是 `SessionStart`、以根会话号判工人，输入为 `conversationId / rootConversationId / TypeName`；在 Codex 是 `SubagentStart` 且合并会话参数、四个必需字段。字段说明至少覆盖定义里 `required` 列出的字段。
- **三栏 layout**：左栏入口列表 → 中栏按 Agent 的详情与片段预览 → 最右侧说明面板（所选 Agent 对当前入口的作用与字段）。说明面板是新的无状态组件，只收说明数据。说明面板与中栏经 `resizable` 共享可拖宽度，且可折叠——1280 档主区约 1100px，三栏并排偏紧；走查截图在 1280 档取证。
- **读面由 forge-agents 提供**：`hooks_config` 现只有 `validate / install / uninstall`，缺两个读面，首参均为 `&AgentDefinition`（lint 子规则 g）：
  - `installed_entries(definition, file) -> Result<Vec<HookEntry>, io::Error>`：文件中已存在的本应用条目。**已装 = 标记命中**（`hook <入口> --agent <cli>`），不校验 exe 与 matcher 是否与当前定义一致、不区分过旧。命中判定要覆盖两种形状：`HooksKey` 的组包裹（`group.hooks[]`）与 `TopLevelKey` 的直接 handler 数组——现有 `is_our_group` 只认前者，需泛化为形态无关的判定，否则 Antigravity 全空。
  - `entry_preview(definition, entry, exe) -> String`：单条目将写入的配置片段（事件、匹配器、`"<exe>" hook <入口> --agent <cli>`、超时），纯函数不触盘。
  - 错误口径对齐 `validate`：文件缺失与空文件返回空集合；非法 JSON、顶层非对象、键类型错误返回带文件名前缀的 `InvalidData`。
- **异常行的触发源**：读盘（校验或读面）任一返回错误即标琥珀并显示错误信息。`validate` 对 `TopLevelKey` 形状只做 JSON 与顶层对象检查，两种形状覆盖面不同，本 spec 不扩展 `validate`。
- **exe 口径**：片段预览里的可执行文件路径与 Agent 集成页同一口径（同目录 `forge`，再 PATH）；定位函数的搜索输入经参数注入。exe 未定位时片段以占位路径渲染并说明原因（本页只读，没有可禁用的按钮）。
- **架构约束**：沿用应用壳 spec 的组件化、模块化、layout 分层；本页只在 `pages.rs` 加一条登记，复用 `widgets` 的页头、分段切换、徽标行、等宽文本块，新增说明面板组件。
- **不做**（留给 `studio-hooks-manage`）：启用开关——正本与存储没有启用态；自定义 hook 与新建/保存/删除——没有自定义正本的存储位置；按单项安装——hook 随 Agent 集成页按 Agent 整体安装/卸载。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-agents/src/agents/{claude_code,antigravity,codex}.rs` 与 `definition.rs` | 定义增按入口的说明数据（作用 + 字段逐项说明），`HookDefinition` 增对应字段；纯数据 const |
| `crates/forge-agents/src/hooks_config.rs` | 新增公开 `installed_entries`、`entry_preview`；复用 `entries`、`marker`、`handler`、`invalid`；`is_our_group` 泛化为形态无关的命中判定 |
| `crates/forge-agents/tests/hooks_config_read.rs`（新增） | 读面集成测试：两种形状写入后读回；缺失与空文件为空集合；非法 JSON 与键类型错误为错误；说明覆盖 required 字段 |
| `crates/forge-ui/src/hooks_page.rs`（新增） | 页面模块：业务状态 + 迁移函数 + 三栏页 layout |
| `crates/forge-ui/src/widgets.rs` | 新增说明面板组件（无状态） |
| `crates/forge-ui/src/pages.rs` | 加一条登记 |
| `crates/forge-ui/src/catalog.rs` | 复用 exe 定位；加 hook 安装状态的读盘封装 |

## tiers 交付档位

- `internal-api`：forge-agents 的两个读面函数与说明数据，临时目录集成测试。
- `function`：页面注册与业务状态的纯逻辑，单元测试。
- `ui`：页面交互与呈现，release 构建截图走查。
- `chore`：依赖边界不变，质量门。

## Goals

1. G1 Hook 读面与说明数据
   - AC: 三个 Agent 定义各自以纯数据 const 承载每个 hook 入口的说明：作用一句话，以及输入字段逐项说明（字段名与含义）；说明按 Agent 分别书写，不假设同名入口的字段相同（internal-api）
   - AC: forge_agents::hooks_config 新增两个公开读面函数：installed_entries(definition: &AgentDefinition, file: &Path) -> Result<Vec<HookEntry>, io::Error>，返回 hooks 文件中已存在的本应用条目，标记命中即为已装，不校验 exe 与 matcher 是否与当前定义一致、不区分过旧；entry_preview(definition: &AgentDefinition, entry: HookEntry, exe: &Path) -> String，返回单条目将写入的配置片段，纯函数不触盘。命中判定覆盖组包裹与直接数组两种形状（internal-api）
   - AC: 两个读面函数有集成测试：临时目录里经 install 写入后读回的条目与片段和写入一致，两种形状都覆盖；文件缺失与空文件返回空集合，非法 JSON 与键类型错误返回带文件名前缀的 InvalidData 错误，全程不写盘；每个 Agent 的每个入口都有说明且字段说明覆盖定义里 required 列出的字段（internal-api）
2. G2 Hooks 页
   - AC: Hooks 页经页面注册表登记，应用壳代码零改动；页面业务状态为纯数据结构，状态迁移有单元测试（function）
   - AC: 左栏列出定义中的 hook 入口（PreToolUse、WorkerStart、WorkerStop、Stop），每条显示入口名与每个 Agent 的安装徽标（ui）
   - AC: 中栏按 Agent 分组列出事件、匹配器、执行命令、hooks 文件落点与状态；读盘（校验或读面）返回错误时该 Agent 行标琥珀并显示错误信息（ui）
   - AC: 「JSON 配置片段预览」显示所选 Agent 将写入的片段，可切换目标 Agent，内容来自 forge_agents 的公开读面函数；exe 未定位时片段以占位路径渲染并说明原因（ui）
   - AC: 最右侧说明面板显示所选 Agent 对当前入口的作用与输入字段逐项说明，内容来自 Agent 定义；切换 Agent 时同步更新（ui）
3. G3 质量门
   - AC: cargo gate 全绿；forge-ui 的内部依赖仍只有 forge-agents 与 forge-mcp，且本 spec 不新增依赖（chore）
   - AC: 界面走查使用 release 构建截图取证一张，在 1280 档主区宽度下（ui）
