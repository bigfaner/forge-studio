# 能力视图：Agent 定义里的 hook 声明是 schema，四种能力各有视图函数与结构

```yaml
spec: capability-views
created: 2026-12
status: 待评审（第二轮：读面归属已裁决）
前置: install-kernel；session-identity-boundary（它对 definition.rs 的删除先行，避免同文件返工两次）
读面归属: 读面由页面 spec 交付（studio-hooks-page 的 entry_preview / installed_entries，studio-mcp-page 的 mcp_registration / mcp_registered），本 spec 的 hook_view / mcp_view 是其上的组合层，不重写读面；链路为 读面 → 视图 → 页面渲染。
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
- **共用小零件**：`widgets` 里已有的徽标行、等宽文本块、说明面板；不新造「变体组件」。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-agents/src/definition.rs` 与 `agents/*.rs` | `HookDefinition` 新增 `fields: &[FieldSpec]` 与 `purposes`；钉表测试同步 |
| `crates/forge-agents/src/views.rs`（新增）与 `lib.rs` | 四个视图函数与四个结构，门面公开 |
| `crates/forge-agents/src/render.rs` | `has_disable_model_invocation`、`is_readonly_expert` 提升为 `pub(crate)` |
| `crates/forge-agents/src/hooks_config.rs`、`install/` | 不改读面；视图组合调用页面 spec 交付的读面 |
| 四份页面 spec 的页面模块 | 改为消费对应视图结构 |

## tiers 交付档位

- `function`：声明与四个视图函数，单元测试。
- `ui`：页面各自渲染，走查在各页面 spec。
- `chore`：质量门。

## Goals

1. G1 定义与各能力视图
   - AC: forge-agents 的 HookDefinition 扩展为完整的 hook 声明：保留 install.entries（入口、事件名、匹配器）与 input（字段名、按入口的 required）为唯一真值，新增 fields（每项 FieldSpec：字段名、显示名、种类，不含必填）与 purposes（每个入口的作用一句话）；三个 Agent 各自定义，不另起声明类型、不重复真值；有钉表测试断言每个入口 required 列出的字段名都在 fields 里，视图按入口把 required 字段标为必填（function）
   - AC: forge-agents 新增 views 模块，四种能力各自的视图函数返回各自的结构，不共用统一信封：skill_view -> SkillView（文件清单与各文件文本、落点目录、条件产物与条件字段及其触发条件、状态），expert_view -> ExpertView（产物文本、产物种类、落点文件、自动追加的字段：extra_fields 为定义常量、sandbox_mode 按正本 tools 条件派生、该 Agent 不落盘的 MCP 工具、状态），hook_view -> HookView（事件名、匹配器、命令、文件落点、字段说明列表、状态），mcp_view -> McpView（形态、落点或注册表说明、重复策略、条目文本、手工命令、提示、状态）；首参 &AgentDefinition 或 Agent，只按形状枚举分臂，不以应用变体分臂（function）
   - AC: hook_view 与 mcp_view 是组合层：复用 studio-hooks-page 与 studio-mcp-page 定义并交付的读面（entry_preview、installed_entries、mcp_registration、mcp_registered），views.rs 只补声明侧说明并装配成结构，不重写读面；条件派生的判定（has_disable_model_invocation、is_readonly_expert）提升为 pub(crate) 供视图复用，不重写（function）
   - AC: 每个视图函数有单元测试：hook 与 mcp 视图断言与声明及读面一致；skill 与 expert 视图断言文件清单与落点与 render_skill_files、render_expert 的输出一致，含 Codex 条件文件与条件 sandbox_mode 两例（function）
2. G2 页面接入
   - AC: 技能页、专家团页、Hooks 页、MCP 页各自渲染自己的视图结构，可共用现有小零件（徽标行、等宽文本块、说明面板）；页面模块内无按应用的分支，由 lint 子规则 d/e 守住（ui）
   - AC: cargo gate 全绿；forge-ui 不新增对 forge-agents 以外内部 crate 的依赖（chore）