# capability-views 架构设计：views 模块与 HookDefinition 扩展

spec：`.forge/specs/capability-views/spec.md`（已批准）。本文只做结构与接口设计，不改码。引用一律给真实代码 `文件:行号`。

> **归属修订（用户裁决，2026-12-17）**：hook 与 MCP 的读面（`installed_entries` / `entry_preview` / `mcp_registration` / `mcp_registered`）与 `HookDefinition` 的说明数据由本 spec 交付，与视图函数同在 forge-agents 一处；无状态说明面板组件由本 spec G3 在 `forge-ui/src/widgets.rs` 交付；Hooks 页与 MCP 页的页面模块由各自页面 spec 交付、只消费 View。读面的内部设计（新文件 `install/mcp_read.rs`、复用 `entry_text / forge_table_text / add_command / remove_command`、错误口径对齐 `validate`）沿用 `studio-mcp-page/design/architecture.md` §1.1–§1.2 与 §2，内容有效、归属在本 spec；Hooks 读面的错误口径与 `is_our_group` 泛化沿用 `studio-hooks-page` 原方案段（已并入本 spec G1 AC2–AC3）。

## 结论先行

1. `views.rs` 放 `crates/forge-agents/src/views.rs`，lib.rs 加 `mod views;` + `pub use`；四个结构**全部 owned**（`String`/`PathBuf`），仅声明侧常量字段用 `&'static str`；**视图函数不返回 `Result`**，读盘/渲染失败进视图内的状态枚举 `ViewStatus::Unavailable(String)`，页面据此标琥珀。
2. 四个视图函数首参：`skill_view / expert_view / hook_view` 用 `&AgentDefinition`，`mcp_view` 用 `Agent`（与其组合的读面 `install::mcp_registration / mcp_registered` 首参一致，见本 spec G1）——均满足 lint 子规则 g；内部只按 `ExpertFormat / HooksShape / McpFormat` 分臂。
3. `HookDefinition` 只加两个字段：`fields: &'static [FieldSpec]`、`purposes: &'static [(HookEntry, &'static str)]`，数据落在三个 `agents/*.rs` const；钉表测试只新增「required ⊆ fields」「purposes 覆盖全部入口」两条断言，不重钉 `install.entries` 与 `input.required` 的具体内容（已有测试钉住，见下文 §3）。
4. 与在途改动的同文件冲突面集中在 `definition.rs`：`session-identity-boundary` 先行（删 `Identity.session_prefix` 及其测试），本 spec 之后进，只动 `HookDefinition` 结构体与新增测试；`render.rs` 只改两处可见性。
5. 读面复用不重写：`hook_view` 调 `hooks_config::{installed_entries, entry_preview}`，`mcp_view` 调 `install::{mcp_registration, mcp_registered}`；`hooks_config.rs` 另需提升 `event_name / entry_cli / command` 为 `pub(crate)` 供事件名与命令字段，`render.rs` 提升 `has_disable_model_invocation / is_readonly_expert`。

---

## 1. views.rs 的位置与公开面

### 1.1 位置与门面

- 新增 `crates/forge-agents/src/views.rs`；`lib.rs` 模块表（`lib.rs:4-14`）加 `mod views;`，公开导出区（`lib.rs:16-36`）加：

```rust
pub use views::{
    ExpertView, FieldSpec, HookEntryView, HookView, McpManualCommands, McpRegistered,
    McpTarget, McpView, SkillFileView, SkillView, ViewStatus, expert_view, hook_view,
    mcp_view, skill_view,
};
```

- 门面注释（`lib.rs:1-2`）已声明约定：公开函数首参 `Agent` 或 `&AgentDefinition`。四个视图函数全部遵守，`views.rs` 内不出现 `Agent::` 变体匹配臂（lint 子规则 d/e，`lints/rules/forge-agent-single-source.yml:28-58`）。注意 `lib.rs:91-128` 的 `scanned_source_files()` 期望清单要加 `views.rs`——这是本 spec 对 lib.rs 测试的唯一改动。

### 1.2 生命周期：owned 还是 `&'static str`

裁决：**结构体全部 owned，不做生命周期参数**。规则两条：

- 来自**定义常量**且页面原样展示的字段用 `&'static str`（事件名、匹配器、`extra_fields` 表、提示文案）——零拷贝、`Copy` 语义可保留在 `Debug/Clone` 上。
- 来自**渲染/读面派生**的字段用 `String` / `PathBuf`（`render_expert` 产物、`entry_preview` 片段、`installed_entries` 结果、落点路径 resolve 结果）。

理由：页面把视图装进业务状态并跨 GPUI 帧持有（studio-shell-skills-experts「状态与渲染分离」），带生命周期的结构（尤其借用调用方传入的正本 `&str`）会迫使页面与源文同帧存活，复杂度高于两次 `to_owned`；borrow 结构省下的分配是微秒级，不值得。

### 1.3 读盘错误怎么进结构：Result 还是状态枚举

裁决：**视图函数返回裸 `XView`，不包 `Result`；错误进视图内状态枚举**。

```rust
/// 视图状态：Ready 可正常渲染；Unavailable 携带人话原因，页面标琥珀展示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewStatus {
    Ready,
    Unavailable(String),
}
```

理由：

- spec AC 把「状态」列为每个视图结构的一个字段（spec.md:39-40），页面旅程明说「读不出来时该行标琥珀并显示错误信息」（studio-hooks-page 用户旅程 2）。`Result` 会把错误推回调用方，等于让 forge-ui 重建琥珀分支——违背「差异止于 forge-agents」。
- `io::Error` 不是 `Clone/Eq`，进结构前 `format!("{e}")` 转 `String`；`RenderError` 同理（`render.rs:12-18`，四种失败都能 Display）。
- 部分可用时不整体作废：`hook_view` 里读盘失败只影响 `installed` 判定，事件名/匹配器/命令/片段预览仍是纯函数结果照常给出——这正是「状态」而非「成败」的语义。

### 1.4 四个 View 结构的精确字段

按 spec AC（spec.md:62-63）逐字段列出；来源列标注取值路径。

```rust
// ---------- SkillView ----------
pub struct SkillView {
    /// 落点目录：definition.install.user.skill_dir.resolve(home_root) 再 join(技能名)
    pub target_dir: PathBuf,
    /// 文件清单与文本，相对 target_dir 的路径为键（BTreeMap 序转 Vec，渲染顺序稳定）
    pub files: Vec<SkillFileView>,
    pub status: ViewStatus,
}

pub struct SkillFileView {
    /// 相对路径，如 "SKILL.md"、"agents/openai.yaml"
    pub rel_path: String,
    pub text: String,
    /// 条件产物的触发条件说明；SKILL.md 恒为 None。
    /// "agents/openai.yaml" 为 Some("正本 frontmatter 含 disable-model-invocation: true 时追加（仅 TOML 形态宿主）")
    pub condition: Option<&'static str>,
}

// ---------- ExpertView ----------
pub struct ExpertView {
    /// 产物种类，由 ExpertFormat 臂派生："markdown" | "toml"
    pub artifact_kind: &'static str,
    /// render_expert 的输出
    pub artifact_text: String,
    /// 落点文件：render::expert_file(definition, agents_dir, name)
    pub target_file: PathBuf,
    /// 定义常量，直读 ExpertFormat::Markdown(rules).extra_fields；
    /// Toml 形态为 &[]（Codex 的追加字段走 sandbox_mode 条件派生）
    pub extra_fields: &'static [(&'static str, &'static str)],
    /// 条件派生：ExpertFormat::Toml(rules) 且 is_readonly_expert(正本 tools) 时
    /// Some(rules.readonly_sandbox_mode)，否则 None
    pub sandbox_mode: Option<&'static str>,
    /// 形状派生说明：expert_tool_map 存在映射为空表的工具（即该宿主不落盘的 MCP 工具）
    /// 时给出说明文案，否则 None
    pub mcp_tool_note: Option<&'static str>,
    pub status: ViewStatus,
}

// ---------- HookView ----------
pub struct HookView {
    /// hooks 文件落点（调用方传入的 file 原样带回，便于页面显示路径）
    pub hooks_file: PathBuf,
    pub entries: Vec<HookEntryView>,
    /// 读盘（installed_entries）失败的整体原因；单条目已装与否不明时逐条带出
    pub status: ViewStatus,
}

pub struct HookEntryView {
    pub entry: HookEntry,
    /// 事件名："PreToolUse" / "SubagentStart" / "SessionStart" / "SubagentStop" / "Stop"
    pub event_name: &'static str,
    pub matcher: Option<&'static str>,
    /// 命令文本："\"<exe>\" hook <入口> --agent <cli>"
    pub command: String,
    /// entry_preview 的 JSON 片段（含事件、匹配器、命令、超时）
    pub preview: String,
    /// 该入口在 hooks 文件中是否已有本应用条目（installed_entries 命中即已装）；
    /// 读盘失败时 Err(原因)
    pub installed: Result<bool, String>,
    /// 该入口的作用一句话（HookDefinition.purposes 查得）
    pub purpose: &'static str,
    /// 该入口的字段说明，required 字段在前且标必填（input.required 为真值）
    pub fields: Vec<HookFieldDoc>,
}

pub struct HookFieldDoc {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: FieldKind,
    pub required: bool,
}

// ---------- McpView ----------
pub struct McpView {
    pub format: McpFormat,
    /// 落点或注册表说明：文件形态为 Some(PathBuf)，Registry 为注册表说明文案
    pub target: McpTarget,
    pub duplicate: DuplicatePolicy,
    /// 将写入的条目文本（install::mcp_registration，与安装写入同一渲染函数）
    pub entry_text: String,
    /// 仅 Registry 形态：手工登记与移除命令
    pub manual: Option<McpManualCommands>,
    /// 安装提示，按 HintScope 过滤（视图按传入 scope 过滤 ProjectOnly）
    pub hints: Vec<&'static str>,
    /// 读面 install::mcp_registered 的结果：已登记 / 未登记 / 注册表形态（不读盘）/
    /// 文件不可解析（带文件名前缀原因）
    pub registered: McpRegistered,
}

pub enum McpTarget {
    File(PathBuf),
    Registry,
}

pub struct McpManualCommands {
    pub register: String,
    pub remove: String,
}

/// 与 install::mcp_registered 的返回对齐（归视图命名），不做第二次读盘
pub enum McpRegistered {
    Registered,
    NotRegistered,
    RegistryForm,
    Invalid(String),
}
```

`FieldSpec` / `FieldKind` 定义在 `definition.rs`（声明侧 schema），见 §3：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: FieldKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Path,
}
```

`FieldKind` 只两个变体：hook 输入字段是字符串（session_id / tool_name / agent_id / agent_type）或路径（cwd），按最小必要不预留在意种类。`HookFieldDoc` 是视图侧（事实，带 required），`FieldSpec` 是声明侧（schema，不带 required）——命名与裁决一致：schema 不含必填，真值在 `input.required`（`definition.rs:99`）。

---

## 2. 四个视图函数的签名

### 2.1 签名表

```rust
pub fn skill_view(
    definition: &AgentDefinition,
    home_root: &Path,
    name: &str,
    canonical: &str,          // 正本全文（assets::SKILLS 的内容）
) -> SkillView;

pub fn expert_view(
    definition: &AgentDefinition,
    home_root: &Path,         // 落点取 install.user.agents_dir（页面只看用户级）
    name: &str,
    canonical: &str,          // assets::EXPERTS 的内容
) -> ExpertView;

pub fn hook_view(
    definition: &AgentDefinition,
    hooks_file: &Path,        // 该 Agent 用户级 hooks 文件（catalog 解析）
    exe: &Path,               // 片段预览与命令的 exe 口径
) -> HookView;

pub fn mcp_view(
    agent: Agent,             // 与 install 读面首参一致
    scope: Scope,
    home_root: &Path,
    project_root: &Path,
    exe: &Path,
    eager_tool_names: &[&str], // 与 install::run 注入同源（TOOL_NAMES）
) -> McpView;
```

首参合规：三个 `&AgentDefinition`、一个 `Agent`，lint 子规则 g（`forge-agent-single-source.yml:184-246`）直接命中白名单类型文本，无生命周期参数（note 明言带生命周期的引用是已知不命中面，本设计避开）。lib.rs 的 `public_fns_first_param_is_definition` 钉表测试（`lib.rs:49-67`）追加四个函数指针断言。

### 2.2 内部装配与读面调用

- **skill_view**：落点目录 = `definition.install.user.skill_dir.resolve(home_root).join(name)`；文件来自 `render::render_skill_files(definition, canonical)`（`render.rs:246-264`）。`RenderError` → `status: Unavailable(...)`、`files: []`。`condition` 按形状派生：文件集中出现 `agents/openai.yaml`（即 `ExpertFormat::Toml(_)` 且 `has_disable_model_invocation(canonical)` 命中，`render.rs:255-262`）时给触发条件文案——判定经提升为 `pub(crate)` 的 `has_disable_model_invocation` 复用，不重写（spec.md:64）。
- **expert_view**：产物文本来自 `render::render_expert`（`render.rs:210-220`），落点来自 `render::expert_file`（`render.rs:297-307`），种类按 `ExpertFormat` 臂。`sandbox_mode` = `ExpertFormat::Toml(rules)` 且 `is_readonly_expert(正本 tools)`（`render.rs:174-178`，提升 `pub(crate)`）→ `Some(rules.readonly_sandbox_mode)`。`mcp_tool_note` 按 `expert_tool_map` 表内容派生（存在映射为 `&[]` 的条目即该宿主不落盘 MCP 工具，如 `definition.rs:478-513` 的 agy 表）——按表形状，不按应用名。`RenderError` → `Unavailable`。
- **hook_view**：对 `definition.hook.install.entries`（`definition.rs:66`）逐条装配：
  - `event_name / matcher` 直读条目表；`event_name` 经提升 `pub(crate)` 的 `hooks_config::event_name`（`hooks_config.rs:40-48`），命令经 `hooks_config::command`（`hooks_config.rs:73-80`，提升 `pub(crate)`）；
  - `preview` 调读面 `hooks_config::entry_preview(definition, entry, exe)`（本 spec G1 交付，`hooks_config.rs` 新增，纯函数不触盘）；
  - `installed` 调读面 `hooks_config::installed_entries(definition, hooks_file)`（本 spec G1 交付）一次，`Ok(list)` 时逐条 `list.contains(&entry)`，`Err(e)` 时整体 `status: Unavailable` 且每条 `Err(format!("{e}"))`；
  - `purpose / fields` 查 `definition.hook.purposes` 与 `fields`，`required` 以 `input.required`（`definition.rs:99`）为真值按入口标记，required 字段排前。
- **mcp_view**：`format / duplicate` 直读 `definition.install.layout(scope).mcp`（`layout.rs:21-42`）；`entry_text / target / manual` 调读面 `install::mcp_registration(agent, scope, home_root, project_root, exe, eager_tool_names)`（本 spec G1 交付，首参 `Agent`，`install/mod.rs:103` 同款参数注入风格）；`registered` 调 `install::mcp_registered(agent, scope, root)`，返回值与 `McpRegistered` 一一映射，`Invalid(reason)` 原样带出；`hints` 过滤 `definition.install.hints`（`definition.rs:40`）按传入 scope 剔除 `HintScope::ProjectOnly`（口径同 `install/mod.rs:329-340`）。

**错误传递总结**：两个 hook 读面与 mcp_registered 的 `io::Error` 在视图内就地转 `String`（`ViewStatus::Unavailable` / `McpRegistered::Invalid` / `installed: Err`），视图函数零 `Result` 返回；`mcp_registration` 是纯描述函数，无 io 错误面。

### 2.3 自检：一个典型调用

技能页「Agent 渲染预览」选 Codex + 技能 `grilling`（正本含 `disable-model-invocation: true`）：

```rust
let v = skill_view(Agent::Codex.definition(), &home, "grilling", CANONICAL);
// v.target_dir == home.join(".codex/skills/grilling")
// v.files.len() == 2：SKILL.md(condition: None) + agents/openai.yaml(condition: Some(...))
// v.status == ViewStatus::Ready
```

一次调用拿到页面需要的全部事实（清单、文本、落点、条件说明、状态），页面不触碰 `render_skill_files` 也不自己判条件——调用面成立。

---

## 3. HookDefinition 扩展的最小形状

### 3.1 放哪

- 类型 `FieldSpec` / `FieldKind` 加在 `definition.rs`（紧邻 `HookDefinition`，`definition.rs:55-61` 下方）；
- `HookDefinition` 增两个字段：

```rust
pub struct HookDefinition {
    pub install: HookInstall,
    pub input: HookInput,
    pub envelope: HookEnvelope,
    pub worker_start: WorkerStartAssembly,
    pub session_params: SessionParamMerge,
    /// 字段说明（schema）：字段名、显示名、种类；必填以 input.required 为真值，不在此重复
    pub fields: &'static [FieldSpec],
    /// 每个入口的作用一句话
    pub purposes: &'static [(HookEntry, &'static str)],
}
```

- 数据落在三个纯数据 const：`agents/claude_code.rs:80`、`agents/antigravity.rs:94`、`agents/codex.rs:72` 的 `hook: HookDefinition { ... }` 块内补 `fields` 与 `purposes` 两个字面量——`agents/` 子规则 f 保证纯数据无 fn（`forge-agent-single-source.yml:149-181`），中文说明文案就地书写，各 Agent 分别写、不假设同名入口字段相同（对齐 studio-hooks-page 方案「按 Agent 的说明数据」）。

### 3.2 三个 const 的填充要点

- `fields` 是**全入口去重**的字段表（一个 Agent 一份）：Claude Code 覆盖 `session_id / tool_name / agent_id / agent_type`；Antigravity 覆盖 `conversationId / rootConversationId / TypeName`；Codex 覆盖 `session_id / tool_name / agent_id / agent_type / cwd`（required 表见 `definition.rs:356-367`）。
- `purposes` 覆盖该 Agent `install.entries` 出现过的每个 `HookEntry`（Claude/Codex 四个入口，Antigravity 三个——worker-stop 不挂载，`hooks_config.rs` 测试 419 行已钉）。

### 3.3 与既有钉表测试如何不重复

既有测试已钉死真值，新测试**只钉关系，不重钉内容**：

| 真值 | 既有钉表 | 新增测试 |
|---|---|---|
| `install.entries`（事件、匹配器、入口） | `definition.rs:246-300` 逐 Agent 全量等值 | 无（不重复） |
| `input.required`（字段名、按入口必填） | `definition.rs:302-375` 全量等值 | 无（不重复） |
| `fields` ⊇ required | — | **新增**：对 AGENTS × required 每对 `(entry, names)`，断言每个字段名都在 `fields` 里且 `FieldSpec` 有非空 `label`（即 spec 钉表「每个入口 required 的字段名都在 fields 里」，spec.md:62） |
| `purposes` 覆盖入口 | — | **新增**：断言 `purposes` 的入口集合 == `install.entries` 去重后的入口集合（无孤儿、无缺失） |

位置：`definition.rs` 的 `#[cfg(test)] mod tests` 末尾追加；`skill_view / expert_view` 的一致性测试（AC：与 render_skill_files、render_expert 输出一致，含 Codex 条件文件与条件 sandbox_mode 两例）放 `views.rs` 内联 tests——对 Codex 只断言形状（`ExpertFormat::Toml` 臂 + sandbox_mode 有值），不出现应用变体名（lib.rs 的变体名扫描会拒收，`lib.rs:77-89`）。

### 3.4 跨 spec 冲突核对

`studio-hooks-page` 只消费 HookView 的字段说明列表，不另有说明数据。覆盖性断言由 §3.3 的钉表测试满足，读面集成测试不重复该断言。`studio-hooks-manage`（表单消费 `HookDefinition.fields`）只读不写，无冲突。

---

## 4. 与在途改动的边界

| 在途 spec | 触点 | 本 spec 触点 | 冲突面与顺序 |
|---|---|---|---|
| `session-identity-boundary`（先行） | `definition.rs` 删 `Identity.session_prefix`（`definition.rs:29`）、删 `from_session_prefix`（`definition.rs:180-190`）及其测试（`definition.rs:517-539`）、改 `normalize.rs` | 同文件改 `HookDefinition`（`definition.rs:55-61`）、新增 `FieldSpec` 类型与两条测试（tests mod 末尾） | **结构体区域零重叠**；测试模块同文件追加——必须等它先落地，避免 tests mod 的增删交错返工两次（spec 头部 `前置` 已写明顺序，spec.md:7）。本 spec 不碰 `Identity`、`normalize.rs` |
| `install-kernel`（已落地） | `install/mod.rs` 的 `InstallRequest`（`install/mod.rs:74-100`）与 `run` 编排（`install/mod.rs:103-206`） | 本 spec 在 `install/{mod.rs,mcpjson.rs,mcptoml.rs,registry.rs}` 加读面 `mcp_registration / mcp_registered`，只新增函数、复用既有渲染与读写函数，不改 `InstallRequest` 与 `run` | 同文件追加，无语句重叠；任务卡开工时先核对 install-kernel 已落地版本 |
| `studio-shell-skills-experts`（先行） | `forge-ui/src/{pages.rs,catalog.rs,widgets.rs}` | G3 在 `widgets.rs` 加说明面板，技能页、专家团页改为渲染 SkillView / ExpertView | 同文件追加；Hooks 页与 MCP 页不在本 spec 建，归各自页面 spec |
| 本 spec 自身 | `definition.rs`（HookDefinition + FieldSpec + 测试）、`render.rs`（两处可见性：`render.rs:174` `is_readonly_expert`、`render.rs:222` `has_disable_model_invocation`）、`hooks_config.rs`（三处可见性：`event_name / entry_cli / command`）、新增 `views.rs`、`lib.rs`（mod + pub use + 扫描清单） | — | `render.rs` / `hooks_config.rs` 的改动均为单行 `fn` → `pub(crate) fn`，与 `studio-shell-skills-experts`（只消费，不改这两个文件）无冲突 |

同文件改动顺序约定：`session-identity-boundary` → 本 spec 的 `definition.rs`/`render.rs`/`hooks_config.rs` 可见性 → `views.rs` + `lib.rs` → 页面接入（G2，归各页面 spec 的任务）。

---

## 5. 模块清单与 G1–G3 对齐表

### 5.1 模块/依赖图

```mermaid
flowchart TB
    subgraph AG["crates/forge-agents"]
        DEF["definition.rs<br/>HookDefinition +fields+purposes<br/>FieldSpec/FieldKind"]
        AGT["agents/{claude_code,antigravity,codex}.rs<br/>纯数据 const 填充"]
        FMT["format.rs<br/>ExpertFormat · McpFormat"]
        REN["render.rs<br/>render_skill_files/render_expert/expert_file<br/>pub(crate): has_disable_model_invocation · is_readonly_expert"]
        HC["hooks_config.rs<br/>读面（本 spec 交付）: installed_entries · entry_preview<br/>pub(crate): event_name · entry_cli · command"]
        INST["install/<br/>读面（本 spec 交付）: mcp_registration · mcp_registered"]
        VW["views.rs（新增）<br/>skill_view/expert_view/hook_view/mcp_view<br/>+ 四个 *View 结构 + ViewStatus"]
        LIB["lib.rs<br/>mod views + pub use + 首参钉表"]
    end
    subgraph UI["crates/forge-ui"]
        SP["skills_page / experts_page<br/>（本 spec G3 接入）"]
        HP["hooks_page（studio-hooks-page 交付）"]
        MP["mcp_page（studio-mcp-page 交付）"]
        W["widgets：徽标行 · 等宽块 · 说明面板（本 spec G3 交付）"]
    end
    AGT --> DEF
    DEF --> FMT
    VW --> DEF
    VW --> REN
    VW --> HC
    VW --> INST
    VW --> FMT
    LIB --> VW
    SP --> VW
    HP --> VW
    MP --> VW
    SP & HP & MP --> W
```

依赖方向单一：`views.rs` 只向内引用既有解释器与读面，forge-ui 只经 lib.rs 门面消费视图——无环、无越层。

### 5.2 View 结构与读面关系图

```mermaid
flowchart LR
    subgraph DECL["声明侧（schema，纯数据）"]
        HD["HookDefinition<br/>install.entries · input.required<br/>fields · purposes"]
    end
    subgraph READ["读面（本 spec G1 交付）"]
        IE["hooks_config::installed_entries"]
        EP["hooks_config::entry_preview"]
        MR["install::mcp_registration"]
        MD["install::mcp_registered"]
    end
    subgraph RENDER["渲染解释器"]
        RSF["render_skill_files"]
        RE["render_expert"]
        EF["expert_file"]
        HID["has_disable_model_invocation (pub(crate))"]
        IRO["is_readonly_expert (pub(crate))"]
    end
    SV["SkillView"] --> RSF
    SV --> HID
    EV["ExpertView"] --> RE
    EV --> EF
    EV --> IRO
    HV["HookView"] --> HD
    HV --> IE
    HV --> EP
    MV["McpView"] --> MR
    MV --> MD
    HD -.required 标必填.-> HV
    HD -.purposes · fields.-> HV
```

### 5.3 G1–G3 对齐表

| Goal / AC | 承载模块 | 设计落点 |
|---|---|---|
| G1·AC1 HookDefinition 扩展 + 钉表 | `definition.rs`、`agents/*.rs` | §3 字段形状、§3.2 const 填充、§3.3 新增两条钉表（required ⊆ fields、purposes 覆盖） |
| G1·AC2 四个视图函数与结构 | `views.rs`、`lib.rs` | §1.4 结构字段、§2.1 签名；首参合规（子规则 g），只按形状枚举分臂 |
| G1·AC3 组合层不重写读面 | `views.rs` → `hooks_config.rs` / `install/` 读面 | §2.2 调用方式与错误传递；`render.rs` 两处 `pub(crate)` 复用判定 |
| G1·AC4 视图单元测试 | `views.rs` tests、`definition.rs` tests | §3.3 测试位置；Codex 条件文件与 sandbox_mode 两例按形状断言（不含变体名） |
| G2·AC1 页面各自渲染、无应用分支 | `forge-ui` 四个页面模块 | 消费 `*View` 结构 + widgets 小零件（§5.1 图）；lint 子规则 d/e 守住 |
| G2·AC2 cargo gate 全绿、依赖不新增 | `lib.rs`、`Cargo.toml` | views.rs 在 forge-agents 内部，forge-ui 依赖面不变 |

### 5.4 留给实现的三条检查点

1. `lib.rs:91-128` 扫描清单加 `views.rs`，且 `public_fns_first_param_is_definition`（`lib.rs:49-67`）追加四个函数指针。
2. `hooks_config.rs` 提升 `event_name / entry_cli / command` 为 `pub(crate)` 时，勿改变其签名；`installed_entries / entry_preview` 与 `mcp_registration / mcp_registered` 由本 spec 的读面任务卡先交付，视图任务卡依赖它们。
3. `views.rs` 内的说明文案（`condition`、`mcp_tool_note`）是解释器层文案，按 Agent 形状书写，不出现 `.claude/.gemini/.codex` 与 `Agent::` 变体（子规则 b/c/d/e）。
