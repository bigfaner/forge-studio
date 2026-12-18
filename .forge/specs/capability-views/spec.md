# 能力视图：Agent 定义里的 hook 声明是 schema，四种能力各有视图函数与结构

```yaml
spec: capability-views
created: 2026-12
status: 已批准（读面归属已裁决：读面与视图同在本 spec 闭合）
前置: install-kernel；session-identity-boundary（它对 definition.rs 的删除先行，避免同文件返工两次）；studio-shell-skills-experts（G3 页面接入）
读面归属（用户裁决修订）: hook 与 MCP 的读面（entry_preview / installed_entries / mcp_registration / mcp_registered）与 HookDefinition 的说明数据由本 spec 交付，与视图函数同在 forge-agents 一处；hooks-page 与 mcp-page 只做页面、消费 View。链路为 读面 → 视图 → 页面渲染，全在本 spec 内闭合。
消费方: studio-shell-skills-experts（技能页、专家团页）、studio-hooks-page、studio-mcp-page、studio-hooks-manage（表单）
参照: crates/forge-agents/src/{definition.rs,format.rs,render.rs,hooks_config.rs,install/}
```

## 用例图

```mermaid
flowchart LR
    subgraph DEF["AgentDefinition（forge-agents，纯数据）"]
        ID["身份 · 落点 · 格式"]
        DECL["HookDefinition（扩展）<br/>入口 · 事件名 · 匹配器 · 字段表 · 说明"]
    end
    SRC["正本资产"] --> VS["skill_view → SkillView"]
    SRC --> VE["expert_view → ExpertView"]
    DECL --> VH["hook_view → HookView"]
    ID --> VM["mcp_view → McpView"]
    VS & VE & VH & VM -. 各自的结构 .-> P["各页面各自渲染<br/>只共用小零件：徽标行 · 等宽块 · 说明面板"]
    DECL -.管理 spec 消费.-> FORM["HookForm（归 studio-hooks-manage）<br/>选 Agent → 类型来自定义 → 字段来自定义"]
```

## 方案

- **不过度抽象（用户裁决）**：hook 与 skill 形态本就不同，不做统一信封、不做通用变体组件；四种能力各自的视图函数返回各自的结构，页面各自排版。
- **保留的铁律**：差异止于 forge-agents。视图函数首参 `&AgentDefinition` 或 `Agent`，内部只按形状枚举分臂（`ExpertFormat`、`HooksShape`、`McpFormat`），不以应用变体分臂；页面模块不出现任何 Agent 名字（lint 已禁 `Agent::变体` 匹配臂）。
- **定义即 schema（不用泛型）**：现有的 `HookDefinition` 已经是一个 Agent 的 hook 声明——`install.entries`（入口、事件名、匹配器）、`input`（字段名、按入口的 required）；不另起声明类型。只补说明层：`fields: &[FieldSpec]`（字段名、显示名、种类；必填以 `input.required` 为真值不重复，`FieldSpec` 不含必填）、`purposes: &[(HookEntry, &str)]`（入口作用一句话）；钉表测试断言每个入口 required 的字段名都在 `fields` 里，视图按入口标必填。三个 Agent 各自定义；新增 hook 类型只加一条纯数据，表单与展示零改动。
- **命名**：声明侧沿既有 `HookDefinition`，字段说明用 `FieldSpec`（是 schema）；渲染输出用 `*View`（是事实）。
- **派生字段也是数据**：技能与专家的正本 frontmatter 应用无关（`name / description / tools`、`disable-model-invocation`），但落盘 frontmatter 随 Agent 变——Antigravity 追加 `subagent / mainAgent / model / commandExecutionPolicy` 并剔除 MCP 工具，Codex 转 TOML 并对只读专家追加 `sandbox_mode`，Claude Code 把 `tools` 内联。其中 `extra_fields` 是定义常量；`sandbox_mode`（只读专家）与 Codex 技能的 `agents/openai.yaml`（`disable-model-invocation`）按正本内容**条件派生**，视图装配时求值（复用 render.rs 的 `has_disable_model_invocation`、`is_readonly_expert`，提升为 `pub(crate)`，不重写判定）；Antigravity 不落盘 MCP 工具同理列为说明。都不是用户输入，不另造声明。可编辑 schema 每种能力只有一份、应用无关，归各 manage spec。
- **四种视图结构**（按能力需要各定字段）：
  - `SkillView`：文件清单与各文件文本、落点目录、状态。
  - `ExpertView`：产物文本、产物种类、落点文件、状态。
  - `HookView`：事件名、匹配器、命令、文件落点、字段说明列表、状态。
  - `McpView`：形态、落点或注册表说明、重复策略、条目文本、手工命令、提示、状态。
- **共用小零件**：徽标行、等宽文本块沿用应用壳 spec 的 `widgets`；说明面板（标题 + 字段行）由本 spec G3 交付，形态为不透明底色的悬浮面板、可折叠、可拖动、不占内容区（用户裁决），技能页、专家团页与后续 Hooks 页共用；不新造「变体组件」。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-agents/src/definition.rs` 与 `agents/*.rs` | `HookDefinition` 新增 `fields: &[FieldSpec]` 与 `purposes`；钉表测试同步 |
| `crates/forge-agents/src/views.rs`（新增）与 `lib.rs` | 四个视图函数与四个结构，门面公开 |
| `crates/forge-agents/src/render.rs` | `has_disable_model_invocation`、`is_readonly_expert` 提升为 `pub(crate)` |
| `crates/forge-agents/src/hooks_config.rs` | 新增公开读面 `installed_entries`、`entry_preview`；`is_our_group` 泛化为形态无关的命中判定（否则直接数组形状的 Agent 全空）；`event_name / entry_cli / command` 提升为 `pub(crate)` |
| `crates/forge-agents/src/install/{mod.rs,mcpjson.rs,mcptoml.rs,registry.rs}` | 新增公开读面 `mcp_registration`、`mcp_registered`；复用既有条目渲染与读写函数 |
| `crates/forge-agents/tests/{hooks_config_read.rs,mcp_read.rs}`（新增） | 读面集成测试：临时目录写入后读回；缺失与空文件、非法文件口径；注册表形态以替身命令执行器证明不发起外部命令 |
| `crates/forge-ui/src/widgets.rs` | 新增无状态说明面板组件 |
| 技能页、专家团页的页面模块 | 改为渲染 SkillView / ExpertView；Hooks 页与 MCP 页由各自页面 spec 消费 HookView / McpView |

## tiers 交付档位

- `internal-api`：hook 与 MCP 的读面临时目录集成测试（注册表形态用替身命令执行器）。
- `function`：声明与四个视图函数，单元测试。
- `ui`：页面各自渲染，走查在各页面 spec。
- `chore`：质量门。

## Goals

1. G1 定义、读面与各能力视图
   - AC: 三个 Agent 定义各自以纯数据 const 承载每个 hook 入口的说明：作用一句话，以及输入字段逐项说明（字段名与含义）；说明按 Agent 分别书写，不假设同名入口的字段相同；承载在 HookDefinition 的 fields（每项 FieldSpec：字段名、显示名、种类，不含必填）与 purposes 中，保留 install.entries 与 input（含按入口的 required）为唯一真值，不另起声明类型；有钉表测试断言每个入口 required 列出的字段名都在 fields 里，且每个 Agent 的每个入口都有说明（internal-api）
   - AC: forge_agents::hooks_config 新增两个公开读面函数：installed_entries(definition: &AgentDefinition, file: &Path) -> Result<Vec<HookEntry>, io::Error>，返回 hooks 文件中已存在的本应用条目，标记命中即为已装，不校验 exe 与 matcher 是否与当前定义一致、不区分过旧；entry_preview(definition: &AgentDefinition, entry: HookEntry, exe: &Path) -> String，返回单条目将写入的配置片段，纯函数不触盘。命中判定覆盖组包裹与直接数组两种形状（internal-api）
   - AC: 两个读面函数有集成测试：临时目录里经 install 写入后读回的条目与片段和写入一致，两种形状都覆盖；文件缺失与空文件返回空集合，非法 JSON、顶层非对象与键类型错误返回带文件名前缀的 InvalidData 错误，全程不写盘（internal-api）
   - AC: forge_agents::install 新增公开读面 mcp_registration(agent, scope, root, exe, eager_tool_names)：返回 forge 服务的登记描述——落点形态（注册表 / JSON 条目 / 带 eager 清单的 JSON 条目 / TOML 表）、文件路径或注册表说明、重复策略、将写入的条目文本，注册表形态附可复制的手工登记与移除命令；条目文本与安装写入走同一渲染与序列化函数（JSON 为 pretty 加换行，TOML 为 forge 表段），不复制（internal-api）
   - AC: forge_agents::install 新增公开读面 mcp_registered(agent, scope, root)：读盘返回登记状态——已登记、未登记、注册表形态（不读盘）、文件不可解析（带文件名前缀的原因）；不写盘。已登记 = 服务键存在，不校验条目的 command 是否与当前 exe 一致（internal-api）
   - AC: 两个读面有集成测试：临时目录经 install 写入后，文件里的 forge 条目与读面条目文本解析后相等、状态为已登记，三种文件形态都覆盖（注册表形态不落盘，单独断言）；注册表形态断言手工登记与移除命令文本与 registry 的输出生成函数一致、状态为注册表形态，并以拒绝执行的替身命令执行器证明读面不发起外部命令；卸载后为未登记；非法文件返回明确错误且不写盘（internal-api）
2. G2 各能力视图
   - AC: forge-agents 新增 views 模块，四种能力各自的视图函数返回各自的结构，不共用统一信封：skill_view -> SkillView（文件清单与各文件文本、落点目录、条件产物与条件字段及其触发条件、状态），expert_view -> ExpertView（产物文本、产物种类、落点文件、自动追加的字段：extra_fields 为定义常量、sandbox_mode 按正本 tools 条件派生、该 Agent 不落盘的 MCP 工具、状态），hook_view -> HookView（事件名、匹配器、命令、文件落点、字段说明列表、状态），mcp_view -> McpView（形态、落点或注册表说明、重复策略、条目文本、手工命令、提示、状态）；首参 &AgentDefinition 或 Agent，只按形状枚举分臂，不以应用变体分臂；读盘或渲染失败进 ViewStatus::Unavailable(原因)，不返回 Result（function）
   - AC: hook_view 与 mcp_view 组合同 spec 的读面（installed_entries、entry_preview、mcp_registration、mcp_registered），views.rs 只补声明侧说明并装配成结构；条件派生的判定（has_disable_model_invocation、is_readonly_expert）提升为 pub(crate) 供视图复用，不重写（function）
   - AC: 每个视图函数有测试：hook 与 mcp 视图在同一临时目录下与读面输出逐字段相等（与读面集成测试共用临时目录装盘夹具）；skill 与 expert 视图断言文件清单与落点与 render_skill_files、render_expert 的输出一致，含 Codex 条件文件与条件 sandbox_mode 两例（function）
3. G3 页面接入
   - AC: 技能页、专家团页改为渲染各自的 SkillView / ExpertView，派生字段以「落盘差异说明」悬浮面板呈现：不透明底色、悬浮于内容区之上不占布局高度、可折叠为窄标题条（单行不换行）、可拖动改变位置、默认停靠角落不遮挡正文主体；**当前目标 Agent 没有任何派生字段（不存在落盘差异）时整个面板隐藏，连标题条也不显示**（用户裁决）；forge-ui 的 widgets 交付该说明面板组件（标题 + 字段行 + 折叠 + 拖动），供技能页、专家团页与后续 Hooks 页共用；Hooks 页与 MCP 页对 HookView / McpView 的渲染由各自页面 spec 交付，本 spec 不建这两页；页面模块内无按应用的分支，由 lint 子规则 d/e 守住（ui）
   - AC: cargo gate 全绿；forge-ui 不新增对 forge-agents 以外内部 crate 的依赖（chore）
