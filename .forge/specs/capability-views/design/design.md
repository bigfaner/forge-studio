# design：能力视图（Agent 定义里的 hook 声明是 schema，四种能力各有视图函数与结构）

```yaml
spec: capability-views
created: 2026-12
status: 已汇总，待用户审阅
产物: design/architecture.md（architect）· design/ui-usage.md（ui-designer）· design/test-strategy.md（test-master）
依据: spec.md（已批准）、.forge/adr/2026-12-16-domain-api-self-contained.md
排期裁决: 紧跟 studio-shell-skills-experts 之后（读面并入本 spec，用户裁决）
```

本文汇总三份专家产出，逐 Goal 对齐 AC；只引用，不另起设计。

> **归属修订（用户裁决，2026-12-17）**：hook 与 MCP 的读面（`installed_entries` / `entry_preview` / `mcp_registration` / `mcp_registered`）与 `HookDefinition` 的说明数据改由本 spec 交付，与视图函数同在 forge-agents 一处；本文「读面由页面 spec 交付」的表述作废，G1 相应扩为「定义、读面与各能力视图」，测试不再有「排在页面读面之后」的两波问题。实现细节仍以本文与 architecture.md 为准（读面的签名、复用路径、错误口径不变，只是归属移动）。

## 1. 架构（来源：architecture.md）

### 1.1 位置与公开面

- 新增 `crates/forge-agents/src/views.rs`，`lib.rs` 加 `mod views;` 并 `pub use` 四个结构与函数；`lib.rs` 的守护测试扫描清单补入 `views.rs`。
- 四个 View 结构全 owned（`String` / `PathBuf`），仅声明侧常量用 `&'static str`。
- **错误形态（用户裁决）**：视图函数不返回 `Result`，读盘或渲染失败进 `ViewStatus::Ready | Unavailable(String)`（`io::Error` 转字符串），页面据此统一标琥珀并显示原因——四页不各写错误分支。

### 1.2 四个视图函数

| 函数 | 首参 | 组合的既有能力 | 结构要点 |
|---|---|---|---|
| `skill_view` | `&AgentDefinition` | `render_skill_files` | 文件清单与各文件文本、落点目录、条件产物（`agents/openai.yaml`）及触发条件、状态 |
| `expert_view` | `&AgentDefinition` | `render_expert`、`expert_file` | 产物文本、产物种类、落点文件、自动追加字段（`extra_fields` 常量；`sandbox_mode` 条件派生；不落盘的 MCP 工具）、状态 |
| `hook_view` | `&AgentDefinition` | `hooks_config::installed_entries` + 逐条 `entry_preview` | 事件名、匹配器、命令、文件落点、字段说明列表、状态 |
| `mcp_view` | `Agent` | `install::mcp_registration` / `mcp_registered` | 形态、落点或注册表说明、重复策略、条目文本、手工命令、提示、状态 |

- 内部只按形状枚举分臂（`ExpertFormat`、`HooksShape`、`McpFormat`），不以应用变体分臂；子规则 g 合规。
- 条件派生判定复用 `render.rs` 的 `has_disable_model_invocation`、`is_readonly_expert`（提升 `pub(crate)`）；`hook_view` 另需 `hooks_config::{event_name, entry_cli, command}` 提升 `pub(crate)`——只改可见性不改签名。

### 1.3 HookDefinition 扩展

- 只加 `fields: &'static [FieldSpec]`（name / label / kind，kind 最小化为 `Text | Path`）与 `purposes: &'static [(HookEntry, &'static str)]`；数据落三个 `agents/*.rs` const。
- 钉表不重复：`install.entries` 与 `input.required` 已有全量钉表，只新增「required ⊆ fields」「purposes 覆盖全部入口」两条关系断言。与 `studio-hooks-page` 的「说明数据」是同一份数据，两 spec 的任务卡互相引用，不建两张表。

### 1.4 在途边界

- `definition.rs` 与 `session-identity-boundary` 交错（它删 `Identity.session_prefix` 及其测试；本 spec 只动 `HookDefinition` 与 tests 末尾）——按前置让它先行。
- 对 `install/` 零改动，只做读面调用方；`render.rs` 仅两行可见性。
- 模块依赖单向无环；View ↔ 读面关系图见 architecture.md。

## 2. UI 使用方式（来源：ui-usage.md）

- 四个 View 的字段 → 原型锚点映射表：`artifact_kind` 决定渲染（JSON 走 `pre.json-pre` 高亮、Markdown 走 `.md-view`、其余等宽块）；`state` 走徽标行（列表卡 `.mini-b`、详情头 `.pill`）；`notes` 按 kind 分组进说明面板；`location` 落编辑条或块头的 mono 路径文本。
- 技能页 / 专家团页：页头、搜索、卡片、分栏、文件树、分段切换、徽标逐位沿用壳 spec 的 ui-usage；新增派生字段说明面板与条件产物的「条件」中性 pill。
- Hooks 页三栏：中栏按 Agent 呈现事件 / 匹配器 / 命令 / 落点 / 状态，片段预览入 `.json-pre`；右栏说明面板逐项呈现 purposes 一句话 + 字段名 mono + 显示名 + 含义 + 「必填」pill；可折叠、与中栏 `resizable` 共享拖宽，1280 档取证。
- MCP 页：左栏列 Agent；注册表形态如实呈现——中性「注册表」徽标 + 「需在 Claude Code 内查看」+ 可复制的手工登记 / 移除命令块，不发起外部命令。
- 共用小零件四个（徽标行、等宽块、说明面板、文件清单），各页独有部分与走查核对表见 ui-usage.md 第 5 节。

## 3. 测试策略（来源：test-strategy.md）

- `skill_view` / `expert_view` 纯组合归单元；`hook_view` / `mcp_view` 组合读盘读面归集成（tempdir 造 hooks / MCP 配置）。不写 e2e，页面渲染走查归各页面 spec。
- 钉表走 `AGENTS` 全量遍历：required ⊆ fields；空 required 的 Agent 断言必填列表 == 空集。同一入口（WorkerStart）三个 Agent 各在自己的 tempdir 装盘下逐字段与定义相等，并与读面同目录输出相等。
- 条件派生两例：Codex 技能含 / 不含 `disable-model-invocation` → `openai.yaml` 有 / 无；只读 vs 含写工具 → `sandbox_mode` 有 / 无，并断言 `pub(crate)` 判定与视图同输入同输出。
- 不 stub 读面：读面与视图同在本 spec，一致性断言在同一个临时目录上直接可红。
- 落位：单元内联 `#[cfg(test)]`；集成 `crates/forge-agents/tests/views_read_face.rs`；无新增 dev-dependency。

## 4. 逐 Goal 对齐

| Goal | 架构落点 | UI 落点 | 测试落点 |
|---|---|---|---|
| G1 定义与各能力视图 | `views.rs` 四函数四结构（§1.2）；`HookDefinition` 扩展与关系断言（§1.3）；读面组合与可见性提升 | 四页字段映射表（§2） | 钉表、同一入口三 Agent、条件派生两例、读面一致性集成 |
| G2 页面接入 | 页面只消费 View 结构，无按应用分支 | 四页落位与走查核对表 | 页面 spec 只测「预览 == 视图输出」；`cargo gate` |

## 5. 裁决记录

1. 错误形态：状态进结构（`ViewStatus`），不返回 `Result`。
2. 排期：读面并入本 spec（原「整体排在页面读面之后」的裁决由此修订），本 spec 紧跟壳之后。
