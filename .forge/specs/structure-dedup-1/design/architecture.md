# structure-dedup-1 结构设计

```yaml
spec: structure-dedup-1
面: 结构与边界（G1 shim / G2 helper 与 forge 定位 / G3 SettleContext）
```

## G1 — forge-cli 测试装配 shim（tests/support/mod.rs）

### 目标形态

新增 `crates/forge-cli/tests/support/mod.rs`，承载唯一一份安装装配 shim。模块骨架照 forge-spec / forge-task / forge-dispatch / forge-mcp 四个 `tests/support/mod.rs` 的既有写法（如 [forge-dispatch/tests/support/mod.rs](../../../../../../dsh/forge-studio/crates/forge-dispatch/tests/support/mod.rs#L1)）：

- 测试文件顶层裸 `mod support;`，条目 `pub(crate)`，模块内不含 `#[test]`；
- 顶层 fn 标 `#[cfg(test)]`（现行四兄弟文件的实际写法：fn 带 `#[cfg(test)]`，struct/const/trait-impl 不带，与任务简报「impl 也标」的说法略有出入——以实存约定为准）；
- 模块顶保留 `#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]`（四兄弟同款），兜住「某测试文件只用三个入口之一」造成的残差 dead_code——详见文末未决事项 3。

```rust
#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

use std::path::Path;

pub(crate) use forge_agents::install::{InstallError, InstallRequest};
pub(crate) use forge_infra::ports::CommandRunner;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentArg { Claude, Antigravity, Codex }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scope { #[default] User, Project }

impl std::fmt::Display for Scope { /* user / project，逐臂 */ }

pub(crate) mod args {
    pub(crate) use super::{AgentArg, Scope};
}

#[derive(Debug)]
pub(crate) struct InstallArgs {
    pub(crate) agent: AgentArg,
    pub(crate) scope: Scope,
    pub(crate) uninstall: bool,
}

// 映射独立成函数：穷尽 match、无通配臂，供映射钉住测试逐变体断言。
#[cfg(test)]
pub(crate) fn agent_of(arg: AgentArg) -> forge_agents::Agent { /* 逐臂 */ }
#[cfg(test)]
pub(crate) fn scope_of(scope: Scope) -> forge_agents::Scope { /* 逐臂 */ }

#[cfg(test)]
pub(crate) fn dispatch(
    args: &InstallArgs,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
    claude: Option<&str>,
    now_utc: chrono::DateTime<chrono::Utc>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let agent = agent_of(args.agent);
    let scope = scope_of(args.scope);
    let exe = std::env::current_exe().map_err(InstallError::Io)?;
    let request = InstallRequest {
        scope, uninstall: args.uninstall, home_root, project_root,
        exe: &exe, runner, claude, now_utc,
        eager_tool_names: &forge_mcp::tools::TOOL_NAMES,
    };
    forge_agents::install::run(agent, &request, emit)
}

#[cfg(test)]
pub(crate) fn run(args, home_root, project_root, runner, claude) -> Result<(), InstallError> { /* dispatch + now=Utc::now() + println/eprintln */ }

#[cfg(test)]
pub(crate) fn run_with_reporter(args, home_root, project_root, runner, claude, emit) -> Result<(), InstallError> { /* dispatch + now=Utc::now() */ }

#[cfg(test)]
pub(crate) fn run_with_reporter_at(args, home_root, project_root, runner, claude, now_utc, emit) -> Result<(), InstallError> { /* dispatch 直通 */ }
```

签名依据：`InstallArgs`/`AgentArg`/`Scope` 与 CLI 真实 clap 参数同形（[crates/forge-cli/src/install/args.rs](../../../../../../dsh/forge-studio/crates/forge-cli/src/install/args.rs#L4-L55)）；`dispatch` 现状签名取自 13 个文件内联 shim 的共同形态（如 install_hooks.rs:44-75、install_codex.rs:51-82）；三个入口的差异只在 now_utc 与 emit 两参（install_hooks.rs:78-100 / install_codex.rs:85-102 / install_skill_backup.rs:77-87）。

### 13 个测试文件的迁移

- 删各文件内联 `mod install { ... }`，改为顶层 `mod support;`。
- use 确定方式：把原 `use install::{...}` 改为 `use support::{...}`；support 保留对 `InstallError`/`InstallRequest`/`CommandRunner` 的 `pub(crate) use` 再导出，文件侧 use 清单形状不变。三个入口函数按各文件 grep 现引用（`install::run` / `run_with_reporter` / `run_with_reporter_at`）逐一引入，只引本文件用到的。
- 各文件 `arg_of` / `install_args` / `uninstall_args` 等本地小夹具不动（文件私有，不属 shim）。
- 文件清单即 spec 改动范围表所列 13 个；`hook_codex.rs` 也有同形 `mod install`，但不在 spec 范围，保持原样。

### 防两道收口与钉住测试

- **收口①（映射钉住）**：`AgentArg→Agent`、`Scope→内核 Scope` 的映射从 dispatch 抽成 `agent_of` / `scope_of` 两个穷尽无通配臂的 match，映射钉住测试逐变体断言。
- **收口②（入口函数引用表）**：三个入口签名互不相同（emit / now_utc 各差一参），单一 fn 指针表装不下——这正是 stash 现场「ENTRY_POINTS_USED fn 指针类型与 run 签名不符」的根因。化解：不建异构指针表，改为在钉住测试里对三个入口各做一次**类型逐一显式标注的 let 绑定**，绑定错签名即编译失败：

```rust
// 放在 install_hooks.rs（引入 support 的测试文件之一，且是 run 入口的最大消费者）
#[test]
fn support_shim_pins_arg_mapping_and_entry_points() {
    assert_eq!(agent_of(AgentArg::Claude), forge_agents::Agent::ClaudeCode);
    assert_eq!(agent_of(AgentArg::Antigravity), forge_agents::Agent::Antigravity);
    assert_eq!(agent_of(AgentArg::Codex), forge_agents::Agent::Codex);
    assert_eq!(scope_of(Scope::User), forge_agents::Scope::User);
    assert_eq!(scope_of(Scope::Project), forge_agents::Scope::Project);

    let run: fn(&InstallArgs, &Path, &Path, &dyn CommandRunner, Option<&str>)
        -> Result<(), InstallError> = run;
    let with_reporter: fn(&InstallArgs, &Path, &Path, &dyn CommandRunner, Option<&str>,
        &mut dyn FnMut(bool, &str)) -> Result<(), InstallError> = run_with_reporter;
    let with_at: fn(&InstallArgs, &Path, &Path, &dyn CommandRunner, Option<&str>,
        chrono::DateTime<chrono::Utc>, &mut dyn FnMut(bool, &str)) -> Result<(), InstallError>
        = run_with_reporter_at;
    let _ = (run, with_reporter, with_at);
}
```

- 映射钉住测试放 `install_hooks.rs`（13 文件中覆盖两宿主、用例最多的 run 消费者）；其它文件不再各自写映射断言。

## G2 — 页面 helper 与 forge 定位

### 四个共享 helper（crates/forge-ui/src/widgets.rs）

签名取 hooks_page.rs:341-455 与 mcp_page.rs:194-295 两版现存的超集：

```rust
#[must_use]
pub fn kv_row(cx: &App, key: &str, value: impl IntoElement) -> AnyElement { /* 同现版两份实现（完全一致） */ }

#[must_use]
pub fn copy_button(id: impl Into<ElementId>, text: String) -> impl IntoElement { /* 两页现版逐字一致 */ }

#[must_use]
pub fn command_row(cx: &App, label: &str, id: impl Into<ElementId>, command: &str, amber: bool) -> AnyElement { /* hooks 版（348-382） */ }

#[must_use]
pub fn section_block(cx: &App, title: &str, tools: impl IntoElement, body: impl IntoElement) -> AnyElement { /* 结构取两版并集 */ }
```

关键取舍：

- `kv_row` 的 value 用 `impl IntoElement` 泛型（mcp_page.rs:229 现形），不固化 `AnyElement`；返回 `AnyElement`，使 hooks_page 各 render 的 `impl IntoElement + use<>` 签名无须为 helper 的不透明类型补生命周期捕获。
- `command_row` 带 `amber: bool`（hooks 版行为），内部复用共享 `copy_button`。
- `section_block` 的工具区为通用元素 `tools: impl IntoElement`（hooks 版参数面）；两版头栏布局有一处分歧——hooks（439-452）`justify_between`（工具区右对齐）、mcp（209-224）`gap_2`（计数紧跟标题）——共享版只能取一种，见未决事项 1。
- `kv_value`（hooks 384-395，amber 值元素）与 `mono_value`（mcp 257-263）是页面私有样式，不进 widgets，留在各自页面。
- widgets.rs 新增 import：`gpui_kit::component::button::Button`、`ClipboardItem`、`ElementId`（均已在 hooks_page 现行 import 面验证存在）。

### 调用点改写

hooks_page.rs（删本地 4 个 helper，341-455）：

- 583-584：`widgets::kv_row(cx, "事件", kv_value(cx, &event_value, amber))` —— value 是 `AnyElement`，满足 `impl IntoElement`，调用形态不变。
- 585-586：`widgets::command_row(cx, "执行命令", command_id, &command, amber)`。
- 638：`widgets::copy_button("hooks-copy-preview", preview)`。
- 658：`widgets::section_block(cx, "JSON 配置片段预览", tools, body)`（共享版已返回 `AnyElement`，去掉调用点 `.into_any_element()`）。

mcp_page.rs（删本地 4 个 helper，194-295）：

- `kv_row`（432/437/442/448）：调用形态不变，value 传现元素（448 处去掉尾缀 `.into_any_element()`）。
- `command_row`（491/497）：尾参补 `false`，与现版无 amber 渲染等价。
- `copy_button`：本页无独立调用点（只在 command_row 内部），无改写。
- `section_block` 三处（427/475/511）：计数字样改为渲染成元素传入。本页保留一个私有 `count_text` 包装保持原样式（text_size 11.5、muted，同现 222-224）：

```rust
fn count_text(text: impl Into<SharedString>) -> AnyElement {
    div().text_size(px(11.5)).text_color(/* muted */).child(text.into()).into_any_element()
}
// description_block：tools = div()（原 None）
// preview_block：tools = count_text(file_target_text(&registration.target))
// hints_block：tools = count_text(format!("{} 条", registration.hints.len()))
```

- mcp_page 的 amber 取 `false`、计数字样内容不变，渲染内容与 HEAD 等价（头部对齐方式除外，见未决事项 1）。

### forge 定位（crates/forge-ui/src/catalog.rs）

```rust
fn forge_exe() -> PathBuf {
    static FORGE_EXE: OnceLock<PathBuf> = OnceLock::new();
    FORGE_EXE
        .get_or_init(|| {
            let base_dir = std::env::current_exe()
                .ok()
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

- 纯函数 `locate_forge(base_dir: &Path, path_entries: &[PathBuf]) -> Option<PathBuf>`（catalog.rs:201-207）不变，其单测（catalog.rs:540-583）继续作为定位逻辑的判据面。
- `forge_exe_located()`（53-55）行为变化：进程内首次定位后结果固化——未定位则整个进程恒返回 false，即使 forge 后来装上；这正是 spec「可感知取舍」条款。
- `hook_view` / `mcp_view`（47、67）经 `forge_exe()` 取路径，签名不动。
- `integration_page::forge_exe(env: &InstallEnv) -> Option<PathBuf>`（integration_page.rs:135-136，安装写径）不进缓存，结构性保证不再被「顺手统一」：
  - 签名带 `InstallEnv` 注入缝（base_dir / path_entries 由调用方给），与 `catalog::forge_exe()` 的无参读径形态天然不同——统一必然先改签名，改动面可见；
  - `catalog::forge_exe()` 保持私有 `fn`，模块外不可达，其它路径拿不到缓存版；
  - integration_page 现有单测（1259-1276）断言不同 env 各自实时定位、找不到返回 None 不回退——若有人给写径套缓存，这两个测试先红。

## G3 — SettleContext 入参结构体（crates/forge-dispatch/src/settle.rs）

### 结构体与构造签名

结构体名取 `SettleInput`，对齐工作区既有入参命名（`AddTaskInput` / `TransitionInput` / `EscalationOpenInput` / `AppendCheckpointInput`）。字段即现 `SettleContext` 的 9 个入参快照字段（settle.rs:90-99），派生 `Debug, Clone`（字段全部可派生：`SubmitResult` 已 derive Debug/Clone，`DebtDeclaration`、`ReportRecoveryPaths` 亦然）：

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

#[derive(Clone)]
pub struct SettleContext {
    pub input: SettleInput,
    conn_factory: SettleConnFactory,
    clock: Arc<dyn Clock>,
    runner: Arc<dyn CommandRunner>,
}

impl SettleContext {
    #[must_use]
    pub fn new(conn_factory: SettleConnFactory, input: SettleInput) -> Self {
        Self::with_clock_and_runner(Arc::new(SystemClock), Arc::new(SystemRunner), conn_factory, input)
    }

    #[must_use]
    pub fn with_clock_and_runner(
        clock: Arc<dyn Clock>,
        runner: Arc<dyn CommandRunner>,
        conn_factory: SettleConnFactory,
        input: SettleInput,
    ) -> Self { /* 字段直装 */ }
}
```

关键取舍：

- 连接工厂、时钟、执行器同属注入缝，留构造器参数、不进公开结构体字段；`conn_factory` 从 `pub` 字段降为私有字段。
- grep 全仓确认 `SettleContext.conn_factory` 无外部读者（唯一读点是 settle.rs:230 的 `(ctx.conn_factory)()`），改私有字段不破坏任何调用方。
- 两处 `#[expect(clippy::too_many_arguments)]`（108-111、142-145）随构造签名收缩删除。
- `SettleContext` 手写 Debug（177-185）保留非穷尽形式（注入缝不入 Debug）。
- settle.rs 内部各 step 的 `ctx.project_key` 等一律改 `ctx.input.project_key`（机械替换，settle.rs:230-858）。

### 6 个调用点改写

| 调用点 | 改写 |
|---|---|
| forge-mcp/src/tools/task_settle_tools.rs:230-257 | `with_clock_and_runner(clock, runner, shared_conn_factory(...), SettleInput { project_key, slug, local_id, result, commit_hash, files, evidence_debt, report_paths, project_root })`——字段名逐项对应原位置参数 |
| forge-dispatch/tests/hooks.rs:160-173 | 同上形态，字面量改 `SettleInput { .. }` |
| forge-dispatch/tests/settle.rs:254-267（submit 夹具） | 同上 |
| forge-dispatch/tests/settle.rs:539-552 | 同上 |
| forge-dispatch/tests/settle.rs:1227-1238 | `SettleContext::new(shared_conn_factory(fx.db_path.clone()), SettleInput { .. })` |
| forge-dispatch/tests/stop.rs:152-165 | `with_clock_and_runner` + 字面量，同 hooks.rs |

三个同为 `String` 的字段（project_key/slug/local_id）改按名传参后错位有编译保护，这是本 Goal 的用例。

### tests/settle.rs 夹具 `add` 改收 AddTaskInput

现签名（settle.rs:148-185）8 参 + 两处豁免。目标形态：

```rust
fn add(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    input: AddTaskInput<'_>,
) -> forge_task::add::AddTaskResult {
    add_task(conn, clock, &input).expect("add fixture task")
}
// 调用点：
add(&lock(&fx.shared), &clock, AddTaskInput {
    project_key: PROJECT_KEY,
    slug: "settle-spec",
    title: "生产构造结算",
    brief: Some("切片简报"),
    acceptance_criteria_json: ac_json.as_deref(),
    priority: None, tiers_json: None, scope_json: None, context_json: None,
    depends_on: &[],
    source_task: None,
    block_source: false,
});
```

`AddTaskInput<'a>` 为借用字段结构（forge-task/src/add.rs:46-60），字面量直传 `&str`；`#[expect(too_many_arguments)]` 与 `#[expect(needless_pass_by_value)]` 一并删除。

## G5 — 依赖图核验

- G1：forge-cli tests 只用 `forge_agents` / `forge_mcp` / `forge_infra` / `chrono`——均在 forge-cli 既有依赖与白名单内（lints/src/lib.rs:75-82）。
- G2：widgets.rs 只用 gpui-kit 与 crate 内项，forge-ui 不新增依赖；白名单 forge-ui 行（103-105）不动。
- G3：SettleInput 复用 settle.rs 已 import 的类型，forge-dispatch 不新增依赖；白名单 forge-dispatch 行（86-87）不动。
- 结论：所有触点均不引入新 crate 依赖，lints/src/lib.rs 的 `internal_allowed()` 与受控外部库表无需改动。

## 未决事项

1. **section_block 头栏布局二选一**：hooks 现版 `justify_between`（工具区右对齐，hooks_page.rs:440-441）vs mcp 现版 `gap_2`（计数紧跟标题，mcp_page.rs:210-211）。共享版只能取一种，必有一页头部微移。倾向 `justify_between`（工具区语义为 trailing 区，mcp 计数字样改右侧展示）；若按 spec「mcp_page 渲染结果不变」从严执行则取 `gap_2`，hooks 工具区不再右对齐。需主会话裁决。
2. **spec 的两道 dead_code 收口与残差**：映射测试与入口引用表只在承载钉住测试的文件（install_hooks.rs）内成立；其余 12 个文件各自是独立测试 crate，未用到的入口/枚举变体仍会产生 dead_code。推荐照四兄弟 support 约定在 support/mod.rs 顶部保留 `#![allow(dead_code)]` 兜底（spec 文字未提此层），请确认。
3. **support/mod.rs 的 `#[cfg(test)]` 颗粒度**：实存四兄弟约定是「fn 带 `#[cfg(test)]`，struct/const/trait-impl 不带」，与任务简报「顶层 fn/impl 标 `#[cfg(test)]`」不一致；设计按实存约定书写，请确认或指出另有所指。
4. **映射钉住测试落点**：spec 只说「其中一个承载」，未指定文件；设计选 `install_hooks.rs`（run 入口的最大消费者、覆盖两宿主）。若主会话另有偏好（如 install_golden.rs），改动为零成本。
