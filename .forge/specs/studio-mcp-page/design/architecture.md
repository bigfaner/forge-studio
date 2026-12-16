# studio-mcp-page 架构设计：install 两个 MCP 读面与 forge-ui 的 MCP 页

> **归属修订（用户裁决，2026-12-17）**：本文 §1.1–1.2 描述的两个读面（`mcp_registration` / `mcp_registered`）及其复用路径、集成测试，改由 `capability-views` spec 交付（读面与 `mcp_view` 同处 forge-agents）；本 spec 只做页面（§1.3 与 ui-usage）。读面的设计与测试内容原样有效，归属移动不改细节。

spec：`.forge/specs/studio-mcp-page/spec.md`（已批准）。本文只做结构与接口设计，不改码；引用一律给真实代码 `文件:行号`。

## 结论先行

1. 两个读面放新文件 `crates/forge-agents/src/install/mcp_read.rs`，`install/mod.rs` 只加一行 `mod mcp_read;` 与一条 `pub use`——mod.rs 不新增任何带签名的 pub fn，把与 `install-kernel`、`domain-api-leak-paydown` 的同文件冲突面压到最小。
2. `mcp_registration(agent, scope, root, exe, eager_tool_names) -> McpRegistration` 是纯函数、不返回 `Result`；`mcp_registered(agent, scope, root) -> io::Result<McpRegistered>` 保持 `io::Error` 外壳（对齐 `hooks::validate` 口径），四个规格内状态进枚举，规格外 IO 失败走 `Err`。
3. 复用不复制：条目文本经 `mcpjson::service_entry / eager_tools_entry`（已是 `pub(crate)`）+ 新增 `mcpjson::entry_text`（pretty + 换行，与 `write_root` 同序列化口径）；TOML 表段经 `mcptoml::service_table`（现为私有 fn，提 `pub(crate)`，已是纯函数）+ 新增 `mcptoml::forge_table_text`；手工命令直接复用 `registry::add_command / remove_command`（已是 `pub(crate)`）；「已登记」判定复用提为 `pub(crate)` 的 `mcpjson::read_servers` 与 `mcptoml::read_doc`，键判定与 `uninstall` 的 `remove(SERVICE)` 同一把 `SERVICE`。
4. 散参收参（5 参 ≤ 7），不建 `McpReadRequest`：读面不取 `InstallRequest` 的 runner/claude/时钟字段，且不出现 forge-infra 类型。
5. 页面侧 `mcp_page.rs`：业务状态 `McpState { selected_ix: usize, error: Option<String> }` 纯数据 + 纯迁移；exe 未定位时预览用占位路径 `<forge 可执行文件路径>` 并说明原因（与 Hooks 页口径一致，`studio-hooks-page/spec.md:43`）；`pages.rs` 加一条登记，壳零改动。
6. 跨 spec 冲突核对结论：无死路。`session-identity-boundary` 改 forge-mcp 白名单不影响本 spec（forge-ui → forge-mcp 仅 `TOOL_NAMES` 的依赖方向不变）；`domain-api-leak-paydown` 摘 `install/mod.rs:80` 的 ignores 与本 spec 的 mod.rs 一行改动零重叠，且读面签名不含 forge-infra 类型、不新增命中。

---

## 1. 两个读面的精确签名与返回类型

### 1.1 签名

```rust
// crates/forge-agents/src/install/mcp_read.rs
use std::io;
use std::path::Path;
use crate::{Agent, DuplicatePolicy, McpFormat, Scope};

/// 注册表形态的手工命令对。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpManualCommands {
    pub register: String,   // registry::add_command(exe) 的原文
    pub remove: String,     // registry::remove_command() 的原文
}

/// 落点：文件形态带绝对路径；注册表形态带说明文案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTarget {
    File(std::path::PathBuf),
    Registry(String),
}

/// 登记描述：一页右栏需要的全部事实，一次调用拿全。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpRegistration {
    pub format: McpFormat,                       // definition.install.layout(scope).mcp.format
    pub target: McpTarget,
    pub duplicate: DuplicatePolicy,              // 同落点的 duplicate
    /// 将写入的条目文本；Registry 形态为 None（无文件条目可预览）
    pub entry_text: Option<String>,
    /// 仅 Registry 形态：可复制的手工登记/移除命令
    pub manual: Option<McpManualCommands>,
    /// 安装提示，按作用域过滤：scope == User 只保留 HintScope::Always（口径与 install/mod.rs:329-340 一致取反）
    pub hints: Vec<&'static str>,
}

pub fn mcp_registration(
    agent: Agent,
    scope: Scope,
    root: &Path,               // 该作用域的落点根：User → home_root，Project → project_root
    exe: &Path,
    eager_tool_names: &[&str], // forge_mcp::tools::TOOL_NAMES，仅 JsonEntryWithEagerTools 形态消费
) -> McpRegistration;

/// 登记状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpRegistered {
    Registered,        // 服务键存在（与 uninstall 的 remove(SERVICE) 同键判定）
    Absent,            // 文件缺失 / 空文件 / 无 forge 键
    RegistryForm,      // 注册表形态：不读盘，状态在 Claude Code 内查看
    Invalid(String),   // 非法 JSON / 顶层非对象 / 键类型错误：带文件名前缀的原因
}

pub fn mcp_registered(agent: Agent, scope: Scope, root: &Path) -> io::Result<McpRegistered>;
```

### 1.2 返回类型裁决：Result 还是状态进结构

- **`mcp_registration` 裸返回 `McpRegistration`，无 `Result`**：它是纯描述函数，全部输入来自 definition 常量与参数，唯一的「失败」是文件形态缺 `mcp_file`——当前 AGENTS 三个定义在每个作用域都有 `mcp_file` 或是 Registry 形态（`layout.rs:74-151`），不为其预留错误臂（最小必要）。
- **`mcp_registered` 返回 `io::Result<McpRegistered>`**：核对结论与题目预判一致——capability-views 的裁决（`capability-views/design/architecture.md:5-8`）是「视图层状态进结构、视图函数零 Result」；而**读面层**对齐的是 `hooks::validate` 的 `io::Error` 口径（`install/hooks.rs`）。四态中 `Registered / Absent / RegistryForm / Invalid` 是规格内状态进枚举（spec.md:68）；`InvalidData` 之外的真实 IO 失败（权限、读盘中断）不是页面语义能表达的状态，保持 `Err(io::Error)` 上抛。capability-views 的 `mcp_view` 消费时：`Ok(t)` 四态一一映射进其 `McpRegistered`（其设计文档 §2.2 已按此假设写），`Err(e)` 由该 spec 映射进自己的 `ViewStatus::Unavailable`（琥珀），一行 `format!("{e}")`，无死路。
- 结构体全部 owned（`String`/`PathBuf`），无生命周期参数——与 capability-views 的 owned 裁决同理由：页面跨 GPUI 帧持有（`studio-shell-skills-experts/design/architecture.md:33-38`）。`McpFormat / DuplicatePolicy` 是 `Copy` 常量枚举，原样带值（`format.rs:20-25`、`layout.rs:28-31`）。
- **lint 子规则 g 合规**：两个 pub fn 首参都是 `Agent`，精确命中类型白名单（`lints/rules/forge-agent-single-source.yml:202-246`），不在白名单外，无需改 lint 登记面。`McpManualCommands / McpTarget / McpRegistration / McpRegistered` 经 `install/mod.rs` 的 `pub use mcp_read::{...}` 从 `forge_agents::install` 门面出去。

### 1.3 错误口径对齐 validate 的两处落点

- 缺失/空文件 → 未登记：`mcpjson::read_servers` 对 NotFound 与纯空白文件返回空 Map（`mcpjson.rs:91-97`）；`mcptoml::read_doc` 对 NotFound 与空白返回 `None`（`mcptoml.rs:102-108`）——复用即可，不新增判定。
- 非法 JSON → `InvalidData` + 文件名前缀：`mcptoml::read_doc` 已走 `invalid(file, ...)`（`mcptoml.rs:110-112`）；**`mcpjson::read_servers` 的 `serde_json` 解析错误目前不带文件名前缀**（`mcpjson.rs:99-100` 直接 `io::Error::new(InvalidData, e.to_string())`），与「顶层非对象/键类型错误」的 `invalid(file, ...)`（`mcpjson.rs:82-88、101-109`）不一致。设计内改动点：把 `mcpjson.rs:99-100` 改走 `invalid(file, &format!("JSON 解析失败：{e}"))`——安装路径的错误消息同步获得文件名前缀，错误类别 `InvalidData` 不变，`mcpjson.rs` 既有断言只查 kind（`mcpjson.rs:327`），不破坏。

---

## 2. 复用路径：放哪、怎么调用、怎么不写盘

### 2.1 位置：新文件 `install/mcp_read.rs`

- `install/mod.rs` 是编排层（`install/mod.rs:1-2`、`run` 在 :103-206）；读面是查询层，混入会让编排文件继续膨胀。新文件 `mcp_read.rs`，`mod.rs` 只加 `mod mcp_read;` + `pub use mcp_read::{McpManualCommands, McpRegistered, McpRegistration, McpTarget, mcp_registered, mcp_registration};`——兄弟模块经 `super::` 访问 `mcpjson / mcptoml / registry` 的 `pub(crate)` 项，无循环。
- 集成测试落 `crates/forge-agents/tests/mcp_read.rs`（spec 改动范围表，spec.md:52），路径级豁免 lint（`forge-agent-single-source.yml:8-9`）。

### 2.2 条目文本：同一渲染与序列化函数

| 形态 | 条目值来源（复用） | 文本化（新增一层薄函数，不复制值构造） |
|---|---|---|
| `JsonEntry` | `mcpjson::service_entry(exe)`（`mcpjson.rs:39-44`，`pub(crate)`） | `mcpjson::entry_text(&entry) -> String` = `serde_json::to_string_pretty(entry)` + `'\n'`——与 `write_root` 的整文序列化同口径（`mcpjson.rs:119-121`） |
| `JsonEntryWithEagerTools` | `mcpjson::eager_tools_entry(exe, tool_names)`（`mcpjson.rs:47-57`，`pub(crate)`） | 同上 |
| `Toml` | `mcptoml::service_table(exe)`（`mcptoml.rs:77-85`，**现为私有，提 `pub(crate)`**；纯函数，只构造 `Table`，不触盘） | `mcptoml::forge_table_text(exe) -> String`：新建 `DocumentMut`，插入隐式 `mcp_servers` 表 + `service_table(exe)`（复用 `ensure_servers_table` 的插入形状，`mcptoml.rs:87-99`），`doc.to_string()` 补尾换行（与 `write_doc` 同口径，`mcptoml.rs:116-122`）。产出即 `[mcp_servers.forge]\ncommand = …\nargs = ["mcp"]\ndefault_tools_approval_mode = "approve"` |
| `Registry` | 不构造条目；`manual` = `registry::add_command(exe)`（`registry.rs:40-45`）+ `registry::remove_command()`（`registry.rs:48-50`），已是 `pub(crate)`，直接调用，文本与 `dispatch` 缺席分支给出的手工命令同源（`registry.rs:86-89`） | — |

「测试口径：文件里的 forge 条目与读面条目文本解析后相等」（spec.md:38）成立的关键是**值构造只有一份**：JSON 侧两边都出自 `service_entry / eager_tools_entry`；TOML 侧读面文本与 `install()` 写入用的是同一个 `service_table`（`mcptoml.rs:49`），解析回 `DocumentMut` 后 `mcp_servers.forge` 等值。

### 2.3 「已登记」判定与不写盘

- 文件形态：提 `pub(crate)` 的 `mcpjson::read_servers`（`mcpjson.rs:90-112`）与 `mcptoml::read_doc`（`mcptoml.rs:101-114`）供 `mcp_registered` 调用——两者只读文件不写；判定 `servers.contains_key(SERVICE)`（JSON，`mcpjson.rs:15`）/ `servers.contains_key(SERVICE)`（TOML 表，`mcptoml.rs:12`），与 `uninstall` 的 `servers.remove(SERVICE)`（`mcpjson.rs:75`、`mcptoml.rs:65`）是同一个 `SERVICE` 常量、同一层键——口径天然一致，卸载后必为 `Absent`。
- 不校验 command 与当前 exe 一致：读面不取 `exe` 参数（签名见 §1.1），结构上就做不了这件事，裁决落地为类型约束。
- **注册表形态不发起外部命令**：`mcp_registered` 对 `McpFormat::Registry` 第一步直接返回 `Ok(RegistryForm)`，不碰 `registry::install/uninstall`；`mcp_registration` 只调用无 runner 参数的 `add_command / remove_command` 纯文本函数。集成测试的「拒绝执行的替身命令执行器」因此是**签名级证明**：两个读面签名里根本没有 `CommandRunner` 位——替身测试改为「读面调用前后无任何进程创建面」断言 + 手工命令文本与 `registry::add_command(exe) / remove_command()` 逐字相等（spec.md:69 的替身措辞按此落法，不建多余注入口）。
- `mcp_registration` 也不读盘：`target` 的 `File(PathBuf)` 由 `definition.install.layout(scope).mcp_file.resolve(root)` 算出（`layout.rs:14-19`、`definition.rs:157-165`），不存在即该形态本就无文件（Registry）。

---

## 3. 与 `InstallRequest` 的关系：散参，不建请求结构体

- `InstallRequest`（`install/mod.rs:74-100`）含 `uninstall / runner / claude / now_utc` 与双根（home/project），是**执行**的完整环境；读面只需要**查询**子集（agent + scope + 单根 + exe + eager 清单）。入 `InstallRequest` 会强迫调用方造 runner 与时钟，等于把「不发起外部命令」裁决做假。
- 参数收法：**散参**。`mcp_registration` 5 参、`mcp_registered` 3 参，均 ≤ 7；`McpReadRequest` 结构体只为一个函数省参，无第二个消费者，按最小必要不建。
- 首参 `Agent` 与 `install::run`（`install/mod.rs:103-107`）、capability-views 的 `mcp_view`（`capability-views/design/architecture.md:218-226`）同款；capability-views 的 `mcp_view(home_root, project_root, …)` 按其 scope 传对应根给本读面即可（单根是本 spec 裁决，capability-views 侧一行选根，非冲突）。
- `eager_tool_names` 取 `forge_mcp::tools::TOOL_NAMES`（`forge-mcp/src/tools/mod.rs:70-80`，`LazyLock<Vec<&'static str>>`），与 `install::run` 的注入同源（`studio-shell-skills-experts` G6 口径）；非 eager 形态传空切片即被忽略。

---

## 4. 页面侧：`mcp_page.rs` 与登记

### 4.1 业务状态与迁移（纯数据，可单测）

```rust
// crates/forge-ui/src/mcp_page.rs
#[derive(Clone, Default, PartialEq, Eq)]
pub struct McpState {
    selected_ix: usize,          // 索引 AGENTS（definition.rs:11），不用 Agent 值比较（lint 子规则 e）
    error: Option<String>,       // 读面 Err 的人话原因（琥珀行）
}
impl McpState {
    pub fn select(&self, ix: usize) -> Self;          // 纯迁移
    pub fn set_error(&self, e: Option<String>) -> Self;
}
```

- 渲染数据不进状态、渲染时现算：左栏遍历 `AGENTS`，每条显示 `identity.display_name` + `McpFormat` 落点形态 + 状态徽标；徽标来自 `mcp_registered`（页选中时逐个查询，3 个 Agent × 一次读文件，UI 线程同步可承受，口径同 catalog 重扫裁决 `studio-shell-skills-experts/design/architecture.md:109`）。`Invalid / Err` 统一标琥珀并显示原因（spec.md:29）。
- 右栏：`mcp_registration(agent, Scope::User, &env.home_root, &exe, &TOOL_NAMES)` 一次取全——形态、`McpTarget`（文件路径或注册表说明）、重复策略、条目预览（等宽文本块 `widgets::mono_block`）、Registry 形态的手工命令（可复制）、hints（`McpState` 页只看用户级，读面已按 scope 过滤 `ProjectOnly`）。
- **exe 未定位**：`catalog::locate` 返回 `None` 时（`studio-shell-skills-experts/design/architecture.md:107`），`mcp_registration` 仍照调，`exe` 传占位路径常量 `<forge 可执行文件路径>`；条目预览与手工命令以占位文本渲染，右栏另加一行说明原因。与 Hooks 页口径逐字对齐（`studio-hooks-page/spec.md:43、76`）——本页只读，无按钮可禁用。
- 分层：页 layout（页头 + resizable 分栏）→ 区块 → `widgets`（页头、徽标行、等宽文本块复用，`studio-shell-skills-experts/design/architecture.md:198`）；数据经参数下传，页内无 `Agent::` 变体臂、无 `.claude/.gemini/.codex` 字面量（路径一律走读面返回的 owned `PathBuf`）。

### 4.2 登记与 catalog

- `pages.rs` 加一条 `PageEntry { meta: PageMeta { id: PageId::Mcp, … }, build, apply }`——`PageId` 加 `Mcp` 变体、`PAGES` 数组加一条，建页函数内建实体 + 订阅 `NavEvent`（`studio-shell-skills-experts/design/architecture.md:9-32` 的既定机制），应用壳代码零改动（spec.md:71）。
- `catalog.rs` 加读盘封装：`fn mcp_registered_state(agent_ix: usize, home_root: &Path) -> Result<McpRegistered, String>`——包一层 `forge_agents::install::mcp_registered`，`Err(e)` 转 `String`；供左栏徽标复用，不在页面里散落 io 处理。

---

## 5. 模块清单、依赖方向、跨 spec 冲突

### 5.1 模块清单

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-agents/src/install/mcp_read.rs` | 新增 | 两个读面 + 4 个 owned 类型；纯查询，无 runner/时钟 |
| `crates/forge-agents/src/install/mod.rs` | 一行级 | `mod mcp_read;` + `pub use mcp_read::{…}`（无新签名） |
| `crates/forge-agents/src/install/mcpjson.rs` | 可见性 + 1 行错误修正 | `read_servers`、新增 `entry_text` 提 `pub(crate)`；`mcpjson.rs:99-100` 解析错误改带文件名前缀（§1.3） |
| `crates/forge-agents/src/install/mcptoml.rs` | 可见性 + 新增 | `service_table`、`read_doc` 提 `pub(crate)`；新增 `forge_table_text` |
| `crates/forge-agents/tests/mcp_read.rs` | 新增 | 四形态写入后读回一致；卸载后 Absent；非法文件 Invalid 带前缀且零写入；Registry 手工命令逐字断言 |
| `crates/forge-ui/src/mcp_page.rs` | 新增 | `McpState` + 迁移 + 页 layout（function + ui 两档） |
| `crates/forge-ui/src/pages.rs` | 加一条 | `PageId::Mcp` + `PAGES` 登记 |
| `crates/forge-ui/src/catalog.rs` | 加封装 | `mcp_registered_state` 徽标读盘封装 |

依赖方向：`mcp_read → {mcpjson, mcptoml, registry, definition, layout, format}`（forge-agents 内部）；`mcp_page → forge_agents::install（读面）+ catalog + widgets + pages`；`catalog → forge-agents（+ forge-mcp 仅 TOOL_NAMES）`。forge-ui 外部依赖不变：仍只有 forge-agents 与 forge-mcp（spec.md:77）。

### 5.2 读面 ↔ 写入函数复用关系

```mermaid
flowchart LR
    subgraph WRITE["安装写入路径（现状，不动）"]
        RUN["install::run<br/>install/mod.rs:103-206"]
        MJ_W["mcpjson::install<br/>service_entry / eager_tools_entry<br/>write_root pretty+\\n"]
        MT_W["mcptoml::install<br/>service_table → write_doc"]
        RG_W["registry::install/uninstall<br/>dispatch → add/remove_command"]
    end
    subgraph READ["读面（本 spec 新增，mcp_read.rs）"]
        REG["mcp_registration<br/>→ McpRegistration"]
        RGD["mcp_registered<br/>→ io::Result&lt;McpRegistered&gt;"]
        ET["mcpjson::entry_text<br/>（新增，同 write_root 序列化口径）"]
        FTT["mcptoml::forge_table_text<br/>（新增，同 service_table / write_doc 口径）"]
        RS["mcpjson::read_servers (pub(crate))<br/>mcptoml::read_doc (pub(crate))"]
    end
    SE["mcpjson::service_entry / eager_tools_entry"] -.同一值构造.-> MJ_W
    SE -.同一值构造.-> ET
    ST["mcptoml::service_table (提 pub(crate))"] -.同一表构造.-> MT_W
    ST -.同一表构造.-> FTT
    AC["registry::add_command / remove_command"] -.原文复用.-> RG_W
    AC -.原文复用.-> REG
    RUN --> MJ_W & MT_W & RG_W
    REG --> SE & ST & AC
    RGD --> RS
    UI["forge-ui mcp_page / capability-views mcp_view"] --> REG & RGD
```

### 5.3 跨 spec 冲突核对

| 在途 spec | 触点 | 本 spec 触点 | 冲突面与时序 |
|---|---|---|---|
| `session-identity-boundary`（改 forge-mcp 依赖） | 删 forge-mcp → forge-agents 依赖与 lint 白名单（其 spec.md:41）、删子规则 g 白名单的 `from_session_prefix\|agent_index` | 本 spec 对 forge-mcp 的依赖仅 `TOOL_NAMES`（forge-mcp 自有常量，`tools/mod.rs:70`），不依赖 forge-mcp → forge-agents 的任何面；本 spec 不改子规则 g 白名单（读面首参 `Agent` 天然合规） | **无冲突**。时序无所谓；若它先落地，白名单收窄不影响本 spec 的两个函数名 |
| `domain-api-leak-paydown`（改 install/mod.rs 的 ignores 与 InstallRequest） | 在 `studio-shell-skills-experts` 的 `InstallRequest::system` 落地后摘 `install/mod.rs:80` 的 ignores 条目（其 spec.md:32、60） | 本 spec 在 `install/mod.rs` 只加 `mod mcp_read;` + `pub use`，不新增带签名的 pub fn、不碰 `InstallRequest`（:74-100）与 `run` | **同文件零重叠**（仅 mod 声明区追加）。读面签名与结构无 forge-infra 类型，规则 B 收窄后的新基线对本文件零新增命中。时序：本 spec 已声明排在 `studio-shell-skills-experts` 之后（spec.md:7），`InstallRequest::system` 先于本读面落地即可，摘 ignores 由 `domain-api-leak-paydown` G2 执行，互不阻塞 |
| `capability-views`（`mcp_view` 组合本读面） | 其设计已假定 `install::{mcp_registration, mcp_registered}` 存在（其 architecture.md:11、239） | 本 spec 交付这两个函数 | 命名/四态与 `McpRegistered` 逐一映射成立；其 `Err(e)` 分支由它映射进 `ViewStatus::Unavailable`——需在其实施任务里补一行映射登记（非死路，其 `McpView.registered` 无 Err 臂，琥珀语义归 `status` 字段） |

### 5.4 G1–G3 对齐表

| Goal / AC | 承载模块 | 设计落点 |
|---|---|---|
| G1·AC1 `mcp_registration` 读面 | `install/mcp_read.rs` + `mcpjson.rs` + `mcptoml.rs` | §1.1 签名与字段、§2.2 复用表（`entry_text` / `forge_table_text` / `add_command`）；条目文本与写入同源 |
| G1·AC2 `mcp_registered` 读面 | `install/mcp_read.rs` | §1.2 四态枚举 + `io::Result` 裁决；键判定复用 `read_servers / read_doc` 与 `uninstall` 同口径（§2.3）；不取 `exe` 参数使「不校验 command」成为类型约束 |
| G1·AC3 读面集成测试 | `crates/forge-agents/tests/mcp_read.rs` | 三种文件形态写后读回解析相等（§2.2）；Registry 手工命令与 `registry::add_command/remove_command` 逐字相等；无外部命令为签名级证明 + 替身断言（§2.3）；卸载后 Absent；非法文件 Invalid 带前缀且零写入（§1.3） |
| G2·AC1 页面注册与纯状态 | `mcp_page.rs`、`pages.rs` | §4.1 `McpState` 纯迁移单测；§4.2 `PageId::Mcp` 一条登记，壳零改动 |
| G2·AC2–AC5 左栏/右栏/预览/提示 | `mcp_page.rs`、`catalog.rs`、`widgets` | §4.1 徽标经 `catalog::mcp_registered_state`；右栏一次 `mcp_registration` 取全；exe 占位路径口径（`studio-hooks-page/spec.md:43`）；hints 由读面按 scope 过滤 |
| G3·AC1 质量门与依赖 | `Cargo.toml`、lints | forge-ui 依赖面不变（forge-agents + forge-mcp 仅 TOOL_NAMES）；读面首参合规免改 lint 登记面（§1.2）；mod.rs 无新签名免触发规则 B（§5.3） |
| G3·AC2 release 截图走查 | forge-ui | 沿用壳 spec 的走查取证口径 |

### 5.5 留给实现的三条检查点

1. `mcpjson.rs:99-100` 的解析错误改走 `invalid(file, …)` 时，同步核对 `mcpjson.rs:327` 既有断言（只查 kind，应保持绿）。
2. `mcptoml::forge_table_text` 的插入形状必须与 `install()` 的 `ensure_servers_table + insert(SERVICE, Item::Table(service_table(exe)))`（`mcptoml.rs:45-49`）完全同构，否则「解析后相等」口径失守。
3. 左栏徽标的读盘发生在 UI 线程，`mcp_registered` 每次调用只读一个文件（Registry 形态零读盘），3 Agent 合计 ≤ 3 次——不做缓存，若 `studio-mcp-manage` 后续加写路径再评估进 catalog 快照。
