# structure-dedup-1 设计

```yaml
spec: structure-dedup-1
面: 结构与边界、单元层测试策略
依据: design/architecture.md（architect）、design/test-strategy.md（test-master）
```

纯结构重构，外部行为不变；唯一有意的行为变化是 forge 可执行文件改为进程内定位一次。全部验证落单元层与代码走查，不设集成与 e2e。

## 裁决记录

| 事项 | 裁决 |
|---|---|
| `section_block` 头栏布局 | 取 `gap_2`：工具区紧跟标题。MCP 页渲染不变；Hooks 页工具区由右对齐改为紧跟标题 |
| support 模块防 dead_code | 顶部 `#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]`，与四个兄弟 crate 的 `tests/support/mod.rs` 同款；13 个测试文件不再逐文件标注 |
| `#[cfg(test)]` 颗粒度 | 按规约：模块内顶层函数与 impl 均标 `#[cfg(test)]`（`lints/README.md` 的集成测试豁免机制），模块内不含 `#[test]` |
| 映射钉住测试落位 | `crates/forge-cli/tests/install_hooks.rs` |
| 入口函数 dead_code 收口 | 不建 fn 指针表（三入口签名互不相同，装不进一张同型表）；改为钉住测试里对三个入口各做一次类型显式标注的 `let` 绑定 |
| 入参结构体 | 命名 `SettleInput`，`pub`，派生 `Debug, Clone`；不单设 `Debug` 消费点 |
| mcp_page 等价取证基准 | HEAD 现状；stash 半成品不作基线 |

## G1 CLI 测试装配 shim

### 目标形态

`crates/forge-cli/tests/support/mod.rs` 承载唯一一份安装装配 shim；13 个测试文件以顶层 `mod support;` 引入，条目 `pub(crate)`。

```rust
#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

pub(crate) use forge_agents::install::{InstallError, InstallRequest};
pub(crate) use forge_infra::ports::CommandRunner;

pub(crate) enum AgentArg { Claude, Antigravity, Codex }
pub(crate) enum Scope { User, Project }
pub(crate) struct InstallArgs { agent, scope, uninstall }

#[cfg(test)] pub(crate) fn agent_of(arg: AgentArg) -> forge_agents::Agent   // 无通配臂的穷尽 match
#[cfg(test)] pub(crate) fn scope_of(scope: Scope) -> forge_agents::Scope   // 无通配臂的穷尽 match

#[cfg(test)] pub(crate) fn dispatch(args, home_root, project_root, runner, claude, now_utc, emit) -> Result<(), InstallError>
#[cfg(test)] pub(crate) fn run(args, home_root, project_root, runner, claude) -> Result<(), InstallError>
#[cfg(test)] pub(crate) fn run_with_reporter(args, home_root, project_root, runner, claude, emit) -> Result<(), InstallError>
#[cfg(test)] pub(crate) fn run_with_reporter_at(args, home_root, project_root, runner, claude, now_utc, emit) -> Result<(), InstallError>
```

- `AgentArg` / `Scope` / `InstallArgs` 与 CLI 真实 clap 参数同形；三个入口的差异只在 `now_utc` 与 `emit` 两参。
- `dispatch` 的 `exe` 取 `std::env::current_exe()`，`eager_tool_names` 取 `forge_mcp::tools::TOOL_NAMES`。
- `hook_codex.rs` 的同形 `mod install` 不在范围，保持原样。

### 调用点改写

- 13 个文件删内联 `mod install { … }`，`use install::{…}` 改为 `use support::{…}`；support 再导出 `InstallError` / `InstallRequest` / `CommandRunner`，文件侧 use 清单形状不变。
- 各文件的 `arg_of` / `install_args` / `uninstall_args` 等本地小夹具不动。

### 验证

| AC | 验证方式 |
|---|---|
| 新增变体必编译失败 | 编译期：`agent_of` / `scope_of` 为无通配臂的穷尽 `match` |
| 逐变体映射值正确 | 单测 `support_shim_pins_arg_mapping_and_entry_points`（`install_hooks.rs`），逐变体 `assert_eq`；同测试内对 `run` / `run_with_reporter` / `run_with_reporter_at` 各做一次类型显式标注的 `let` 绑定，签名漂移即编译失败 |
| 外部行为不变 | 13 个测试文件迁移后断言零改动，`cargo test -p forge-cli` 回归 |
| shim 唯一、13 文件引入、模块无 `#[test]`、无逐文件 `#[expect(dead_code)]` | 走查：`grep -rn "enum AgentArg" crates/forge-cli/tests` 仅 support；`grep -rL "mod support;" crates/forge-cli/tests/*.rs` 为空 |

## G2 页面 helper 与 forge 定位

### 四个共享 helper（`crates/forge-ui/src/widgets.rs`）

```rust
pub fn kv_row(cx: &App, key: &str, value: impl IntoElement) -> AnyElement
pub fn copy_button(id: impl Into<ElementId>, text: String) -> impl IntoElement
pub fn command_row(cx: &App, label: &str, id: impl Into<ElementId>, command: &str, amber: bool) -> AnyElement
pub fn section_block(cx: &App, title: &str, tools: impl IntoElement, body: impl IntoElement) -> AnyElement
```

- `kv_row` 的 value 取 `impl IntoElement` 泛型，返回 `AnyElement`，调用点的 `impl IntoElement + use<>` 签名无须补生命周期捕获。
- `section_block` 头栏为 `gap_2`：标题与工具区同排、工具区紧跟标题。
- `kv_value`（Hooks 页）与 `mono_value`（MCP 页）是页面私有样式，不进 widgets。
- `catalog.rs` 的 `skill_note_fields` 等是「视图 → 展示数据」的装配，与纯渲染 helper 分属两层，不迁移。

### 调用点改写

Hooks 页（删本地四个 helper）：

- `kv_row`、`command_row`、`copy_button` 调用形态不变，改走 `widgets::`。
- `section_block` 去掉调用点的 `.into_any_element()`；工具区由右对齐变为紧跟标题。

MCP 页（删本地四个 helper）：

- `kv_row` 调用形态不变，一处去掉尾缀 `.into_any_element()`。
- `command_row` 尾参补 `false`，与现版无 amber 渲染等价。
- `section_block` 三处的计数字样改为元素传入，页内保留私有 `count_text`（原 `text_size 11.5`、muted 样式不变）：`description_block` 传空 `div()`，`preview_block` 传 `count_text(file_target_text(&registration.target))`，`hints_block` 传 `count_text(format!("{} 条", registration.hints.len()))`。

### forge 定位（`crates/forge-ui/src/catalog.rs`）

```rust
fn forge_exe() -> PathBuf {
    static FORGE_EXE: OnceLock<PathBuf> = OnceLock::new();
    FORGE_EXE
        .get_or_init(|| {
            let base_dir = std::env::current_exe().ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf))
                .unwrap_or_default();
            let path_entries: Vec<PathBuf> =
                std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
            locate_forge(&base_dir, &path_entries)
                .unwrap_or_else(|| PathBuf::from(FORGE_EXE_PLACEHOLDER))
        })
        .clone()
}
```

- 纯函数 `locate_forge(base_dir, path_entries) -> Option<PathBuf>` 与其既有单测不变。
- `hook_view` / `mcp_view` 经 `forge_exe()` 取路径。
- `forge_exe_located()` 在进程内首次定位后固化；未定位则恒为 false，重启后才反映新安装——spec 的可感知取舍。
- 安装写径 `integration_page::forge_exe(env: &InstallEnv)` 不进缓存，结构性保证：签名带 `InstallEnv` 注入缝，与无参的 `catalog::forge_exe()` 形态不同；`catalog::forge_exe()` 保持私有；`integration_page.rs` 现有两个「不同 env 各自实时定位」单测在被套缓存时先红。

### 验证

| AC | 验证方式 |
|---|---|
| `locate_forge` 命中与未命中 | 既有四个单测（`locate_forge_prefers_sibling_of_base_dir`、`locate_forge_falls_back_to_path_in_order`、`locate_forge_without_any_hit_is_none`、`locate_forge_ignores_directories_named_like_the_executable`）断言不改；替身为临时目录造 `forge{EXE_SUFFIX}` 实件，`base_dir` 与 PATH 条目以参数传入 |
| 四 helper 签名覆盖两页调用点 | 编译期：`cargo clippy -p forge-ui` 通过 |
| mcp_page 传参等价 | 以 HEAD 为 diff 基准逐调用点核对 |
| 一次性定位与写径不缓存 | 走查：`grep -n "OnceLock" crates/forge-ui/src/catalog.rs` 仅在 `forge_exe()`；`integration_page.rs` 的 `forge_exe` 直调 `locate_forge` |
| 不缓存落点文件内容 | 走查：`hook_view` / `mcp_view` 体内无缓存字段与状态层 |

`forge_exe()` 不直接单测：`current_exe()` 与 PATH 不可经参数注入，一次性状态在测试间不可重置。共享 helper 不设渲染单测：GPUI 元素树无进程内可断言的观察面。

## G3 SettleContext 入参结构化

### 结构体与构造签名（`crates/forge-dispatch/src/settle.rs`）

```rust
#[derive(Debug, Clone)]
pub struct SettleInput {
    pub project_key: String,
    pub slug: String,
    pub local_id: String,
    pub result: SubmitResult,
    pub commit_hash: Option<String>,
    pub files: Vec<String>,
    pub evidence_debt: Option<DebtDeclaration>,
    pub report_paths: Option<ReportRecoveryPaths>,
    pub project_root: PathBuf,
}

pub struct SettleContext {
    pub input: SettleInput,
    conn_factory: SettleConnFactory,   // 私有
    clock: Arc<dyn Clock>,
    runner: Arc<dyn CommandRunner>,
}

pub fn new(conn_factory: SettleConnFactory, input: SettleInput) -> Self
pub fn with_clock_and_runner(clock: Arc<dyn Clock>, runner: Arc<dyn CommandRunner>,
                             conn_factory: SettleConnFactory, input: SettleInput) -> Self
```

- 连接工厂、时钟、执行器同属注入缝，留构造器参数；`conn_factory` 的唯一读点在 `settle.rs` 内部，降为私有字段不破坏调用方。
- `SettleContext` 手写的非穷尽 `Debug` 保留。
- `settle.rs` 内部的 `ctx.project_key` 等一律改读 `ctx.input.*`。

### 调用点改写

| 调用点 | 改写 |
|---|---|
| `forge-mcp/src/tools/task_settle_tools.rs` | `with_clock_and_runner(clock, runner, shared_conn_factory(…), SettleInput { … })` |
| `forge-dispatch/tests/hooks.rs`、`tests/stop.rs` | `with_clock_and_runner` + `SettleInput { … }` |
| `forge-dispatch/tests/settle.rs` 两处 `with_clock_and_runner`、一处 `new` | 同上形态 |

字段名逐项对应原位置参数；三个同为 `String` 的字段按名传参后错位有编译保护。

### 夹具 `add` 改收 `AddTaskInput`（`forge-dispatch/tests/settle.rs`）

```rust
fn add(conn: &Connection, clock: &FixedClock, input: AddTaskInput<'_>) -> AddTaskResult
// 调用点：add(&lock(&fx.shared), &clock, AddTaskInput { project_key: PROJECT_KEY, slug: "settle-spec", … })
```

`AddTaskInput<'a>` 为借用字段结构，字面量直传 `&str`；该文件的 `too_many_arguments` 豁免一并删除。

### 验证

| AC | 验证方式 |
|---|---|
| 结算行为不变 | `tests/settle.rs`、`tests/hooks.rs`、`tests/stop.rs` 与 forge-mcp 既有测试断言零改动，仅构造点改字面量；`FixedClock` / `FakeGit` 经 `with_clock_and_runner` 注入不变 |
| 派生、构造签名、按名传参 | 编译期承担，不新增单测 |
| 豁免清理、调用点迁移完整 | 走查：`grep -n "too_many_arguments" crates/forge-dispatch/{src,tests}/settle.rs` 为空；`grep -rn "SettleContext::" crates/` 各调用点为字面量形态 |

## 依赖图

三组触点均不新增 crate 依赖；`lints/src/lib.rs` 的内部依赖白名单不动。

## 在途现场

stash `wip(5399ab3c)` 与 `wip(4c4af224)` 为半成品，恢复后按本设计校正：`tests/common/` 改名 `support/`、`install_hooks.rs` 的模块声明修复、`ENTRY_POINTS_USED` 指针表改为类型标注绑定、映射测试移入 `install_hooks.rs`、`widgets.rs` 的 `kv_row` 改泛型签名、`section_block` 头栏取 `gap_2`。stash 不可得时从零重做。
