# forge-cli-discovery 架构与结构设计

> Spec：[../spec.md](../spec.md)。分层与 crate 边界以根目录 `AGENTS.md` 与 `.forge/docs/architecture.md` 为准；本文只回答「结构怎么改」，判据以 Spec 的 Goals 与 AC 为准。
> 覆盖 `internal-api` 面（forge-infra `forge_home`、forge-agents `install` 写径与读面、forge-ui 消费）与 `public-api` 契约侧（`forge-cli install`，使用契约见 [api-usage.md](api-usage.md)）。`ui` 档位只写数据通路与注入点，不写页面布局。

## 0. 模块图

```mermaid
flowchart TB
    subgraph infra["forge-infra · forge_home"]
        direction TB
        mod["mod.rs<br/>discover_forge_home · ForgeHome · FoundLevel<br/>re-export cli_locate / placement"]
        loc["cli_locate.rs<br/>forge_cli_path · forge_cli_sibling<br/>locate_forge_cli · ForgeCliLocation · ForgeCliLevel"]
        place["placement.rs<br/>place_forge_cli · Placement · PlaceError"]
        set["settings.rs<br/>StudioSettings · load · store"]
        zsh["zshrc.rs<br/>is_enabled · enable · disable · ZshrcError"]
        place -->|目标路径 forge_cli_path| loc
    end
    ports["ports.rs<br/>EnvProbe：env_var · path_exists · path_is_executable（默认实现）"]
    ports --> loc
    ports --> zsh
    cli["forge-cli<br/>main.rs install_exit_code<br/>install/mod.rs run_with_reporter_at"]
    agents["forge-agents · install<br/>InstallRequest.forge_home → McpStep<br/>→ registry / mcpjson / mcptoml<br/>mcp_read：McpRegistered::Stale"]
    ui["forge-ui<br/>catalog::forge_cli_location · IntegrationPageEnv.forge_home<br/>shell 落位后台 Task · mcp_entry_status / McpStatus"]
    cli -->|discover_forge_home + current_exe → InstallRequest| agents
    ui -->|locate / place / settings / zshrc| infra
    ui -->|InstallRequest::system · McpEnv · views::mcp_view| agents
```

- 依赖方向不变：`forge-cli` / `forge-ui` → `forge-agents` → `forge-infra`（`lints/src/lib.rs:122-159` 白名单）。
- forge-agents 的公开面只收 `&Path`，不出现 `forge_infra::` 类型（ADR `2026-12-16-domain-api-self-contained`，lint `forge-domain-api-no-infra-leak`）；`forge_home` 的类型只在 forge-infra 与两个组装层（forge-cli、forge-ui）出现。
- forge-ui 的 MCP 读面仍只经 `forge_agents::views`（lint `forge-ui-no-install-mcp`），`McpRegistered` 新变体随 `views` 再导出。

## 1. Goal 1 解析器单源

对齐 AC：「`forge-infra::forge_home` 公开 `forge_cli_path(forge_home)`」「公开 `locate_forge_cli(explicit, forge_home, probe, studio_dir) -> Option<ForgeCliLocation { path, level }>`」「签名与返回类型无平台分支」「Unix 候选有可执行位才算命中」「Windows 仅第 1、2 级按 PATHEXT 补全」。

### 1.1 `forge_home` 四个子模块：公开面、依赖方向、`mod.rs` 放什么

| 模块 | 公开面 | 依赖 |
|---|---|---|
| `mod.rs` | 既有根发现一族（`forge_home/mod.rs:9-124`：`FoundLevel` / `ForgeHome` / `user_default_root` / `discover_forge_home` / `forge_db_path`）；`pub use cli_locate::*`、`pub use placement::*`；`pub mod settings`、`pub mod zshrc` | `ports::EnvProbe` |
| `cli_locate.rs` | `forge_cli_path(forge_home) -> PathBuf`（`<根>/bin/forge{EXE_SUFFIX}`）、`forge_cli_sibling(dir) -> PathBuf`（`<dir>/forge{EXE_SUFFIX}`，落位 source 与第 4 级共用）、`locate_forge_cli(explicit: Option<&Path>, forge_home: &Path, probe: &impl EnvProbe, studio_dir: Option<&Path>) -> Option<ForgeCliLocation>`；类型 `ForgeCliLocation { path: PathBuf, level: ForgeCliLevel }`、`ForgeCliLevel { Explicit, EnvForgeCliPath, ForgeRootBin, StudioDir, ProcessPath }` + `label()` | `ports::EnvProbe` |
| `placement.rs` | `place_forge_cli(source: &Path, forge_home: &Path) -> Result<Option<Placement>, PlaceError>`；类型 `Placement { state: PlacementState, path: PathBuf }`、`PlacementState { Placed, UpToDate, Refreshed }`、`PlaceError { code, path, source }`、`PlaceErrorCode { RootNotWritable, SourceRead, Digest, Replace }` + `as_str()` | `cli_locate::forge_cli_path`（目标路径）、`sha2` |
| `settings.rs` | `StudioSettings { forge_cli_path: Option<PathBuf> }`、`load(forge_home) -> (StudioSettings, Option<String>)`、`store(forge_home, &StudioSettings) -> io::Result<()>`、文件名常量 `studio-settings.json` | `serde` / `serde_json`、模块私有原子写 |
| `zshrc.rs` | `MARKER = "# forge-studio"`、`path_line(forge_home) -> String`、`is_enabled(probe) -> Result<bool, ZshrcError>`、`enable(probe, forge_home) -> Result<(), ZshrcError>`、`disable(probe) -> Result<(), ZshrcError>`；`ZshrcError { HomeMissing, Missing, ReadOnly, Symlinked, Io(io::Error) }` | `ports::EnvProbe`（只取 `HOME`） |

- 子模块之间只有一条边：`placement → cli_locate`（复用 `forge_cli_path` 算目标，不另写一份 `bin/forge` 拼接）。`settings` 与 `zshrc` 不依赖其它子模块、互不依赖；无环。
- `mod.rs` 只放「forge 根在哪」的事实与 re-export，不放文件格式、错误码族、shell 文件名。
- 扁平与子模块的分工：页面直接消费的单值入口（定位、落位）re-export 到 `forge_home` 根，调用方写 `forge_infra::forge_home::locate_forge_cli`；带持久化文件格式与错误码族的（`settings`、`zshrc`）以子模块路径暴露（`forge_infra::forge_home::settings::load`），与 Spec AC 的命名一致。

### 1.2 `zshrc` 挂在 `forge_home` 下：结论与理由

结论：挂在 `forge_home::zshrc`。

- 它的输入只有 forge 根（写出的行引用 `<forge 根>/bin`）与 `$HOME`，与 `cli_locate`（根下 bin 正位）同属「forge 根在本机怎么被找到、怎么被 shell 达到」这一件事；拆成 `forge_infra::shell_rc` 顶层模块只有一个消费者、没有第二个抽象可共享，违反「能被现有边界承载的不新划模块」。
- `lints/rules/forge-ui-std-fs-read-allowlist.yml` 不放行 forge-ui 读 `std::fs`，`~/.zshrc` 的读写只能在 forge-ui 以下；forge-infra 是唯一归属。
- 边界约束：`zshrc` 操作的是用户 dotfile 而非 forge 根，`$HOME` 一律取自 `EnvProbe::env_var("HOME")`，不从 `forge_home` 推导；只认标记行格式，不读 `settings`、不碰 `placement`。
- 改名触发：出现第二个 shell（bashrc / fish）时提升为 `forge_home::shell_rc`，按 shell 分子模块；本 spec 只有 zsh，不预留。

### 1.3 `locate_forge_cli` 对 `EnvProbe` 的用法

- 环境变量：`FORGE_CLI_PATH`、`PATH`（`std::env::split_paths` 切分）、`PATHEXT` 全走现有 `env_var`（`ports.rs:27-31`）；`SystemProbe::env_var` 已过滤空白值（`ports.rs:147-151`）。
- 文件判定：扩一个带默认实现的方法，不新增第二个探针 trait：

```rust
// crates/forge-infra/src/ports.rs —— EnvProbe 增一方法，其余三方法不动
pub trait EnvProbe: Send + Sync {
    fn env_var(&self, name: &str) -> Option<String>;
    fn path_exists(&self, path: &Path) -> bool;
    fn path_is_executable(&self, path: &Path) -> bool {
        self.path_exists(path)
    }
    fn cwd(&self) -> PathBuf;
}
```

`SystemProbe` 在 `#[cfg(unix)]` 覆写为 `metadata(path).permissions().mode() & 0o111 != 0`；Windows 沿用默认（存在即可执行）。其余 7 处实现零改动（forge-mcp 4 处、测试夹具 3 处），只有 `SystemProbe` 在 Unix 覆写。

不扩的代价：`cli_locate` 直接 `std::fs::metadata`，与 `discover_forge_home` 经探针判存在形成两套存在性来源；测试无法用假探针钉「存在但无可执行位」。扩一个默认方法是两条纪律（探针即外部世界、测试替身经构造参数注入）下的最小改动。

- PATHEXT 补全只对第 1、2 级（用户给的路径）：`#[cfg(windows)] fn user_candidate(probe, path) -> Option<PathBuf>`——原样 `path_is_executable` 命中即返回，否则按 `PATHEXT`（缺省 `.COM;.EXE;.BAT;.CMD`）逐个追加后缀再判；第 3、4、5 级固定拼 `forge{EXE_SUFFIX}`，第 5 级只认 `forge.exe`。
- 五级按序短路：候选数组按等级顺序求值，首个 `Some` 即返回；`explicit` 为 `Some` 但不可执行时**不**落级（设置页保存前已校验存在性，§3.3）。

## 2. Goal 2 随 Studio 落位

对齐 AC：「source 不存在 → `Ok(None)`」「目标不存在 → `Placed`；摘要相同 → `UpToDate`；不同 → 原子替换 `Refreshed`」「替换中途失败返回 `PlaceError::Replace`，目标保持原文件」「Unix 保留可执行位」「`<forge 根>/bin/` 不存在时创建」「不打开库、不建 `db/`」「`PlaceError` 含四个错误码与出错路径」「Studio 启动后后台 Task 调用；失败经 `report_degraded(stderr_diag_sink(), "forge-cli-placement", …)`，不影响启动」。

### 2.1 落位流程

```text
source 不存在 ──────────────────────────────► Ok(None)，不进诊断
create_dir_all(<根>/bin) 失败 ─────────────► Err(RootNotWritable { path: <根>/bin })
读 source 摘要失败 ────────────────────────► Err(SourceRead { path: source })
目标不存在 ──► fs::copy(source → <bin>/.forge-<pid>.tmp) → rename ──► Ok(Some(Placement { state: Placed, path }))
读目标摘要失败 ────────────────────────────► Err(Digest { path: 目标 })
摘要相同 ──────────────────────────────────► Ok(Some(Placement { state: UpToDate, path }))，目标不改
摘要不同 ──► copy → rename；rename 失败删 tmp ──► Err(Replace { path: 目标 })；成功 ──► Ok(Some(Placement { state: Refreshed, path }))
```

- 摘要用 `sha2::Sha256`（forge-infra 已依赖，`project_key/mod.rs:4` 同库），source 与目标各读一次；只有摘要不同才第二次读 source 做 `fs::copy`。
- Unix 可执行位：`fs::copy` 按 std 语义复制权限位，不另 chmod；Windows 目标被宿主 `forge mcp` 占用时 `rename` 失败即 `Replace`，tmp 已删，下次启动重试。
- 不触 `db/`：只 `create_dir_all(<根>/bin)`，不调用 `discover_forge_home`、不 `forge_db_path`。

### 2.2 `PlaceError` 形状

```rust
// crates/forge-infra/src/forge_home/placement.rs
#[derive(Debug, Error)]
#[error("{}：{}（{source}）", code.as_str(), path.display())]
pub struct PlaceError {
    pub code: PlaceErrorCode,
    pub path: PathBuf,
    #[source]
    pub source: io::Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceErrorCode {
    RootNotWritable,
    SourceRead,
    Digest,
    Replace,
}

impl PlaceErrorCode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RootNotWritable => "root-not-writable",
            Self::SourceRead => "source-read",
            Self::Digest => "digest",
            Self::Replace => "replace",
        }
    }
}
```

- Spec 形状 `{ code, path }` 之外只加 `source: io::Error`：诊断 `detail` 需要操作系统原因（Windows 共享违反 vs 权限拒绝），没有它 `detail` 只剩路径。`thiserror` 已是 forge-infra 依赖。
- `code.as_str()` 是稳定机器码，供 UI `code=` 字段；错误一律按 `code` 变体分支，不匹配文本（`docs/conventions/coding.md` 错误码契约）。

### 2.3 UI 侧映射与依赖方向

- forge-infra 不认识 forge-ui；映射只在 forge-ui 一处，放在落位的调用方 `shell.rs`：

```rust
// crates/forge-ui/src/shell.rs —— 私有；sink 可注入供测试捕获
fn report_placement_failure(sink: &ReadDiagSink, error: &PlaceError) {
    report_degraded(
        sink,
        "forge-cli-placement",
        "-",
        error.code.as_str(),
        &format!("{}：{}", error.path.display(), error.source),
    );
}
```

- `report_degraded` 与 `ReadDiagSink` 来自 `common/bug_read.rs:20-30`，`stderr_diag_sink()` 在 `studio_read.rs:359`；`project_key = "-"` 沿用无项目面的既有口径（`studio_read.rs:1123`）。`detail` 形如 `<forge 根>/bin/forge.exe：另一个程序正在使用此文件`。
- 调用点：`Studio::new`（`shell.rs:185`）在 `with_loaders` 之后 `cx.background_spawn` 一次落位——source = `forge_cli_sibling(current_exe 同目录)`，forge_home = `studio.forge_root`（`shell.rs:266` 装配值）。`Ok(None)` 与 `Ok(Some(_))` 不记诊断；只有 `Err` 经 `report_placement_failure(stderr_diag_sink(), …)`。首屏不等待该 Task。
- 测试组合根 `with_loaders_at`（`shell.rs:221`）不装配落位；`report_placement_failure` 用捕获 sink 单测（先例 `pages/project/ledger.rs:370`）。

## 3. Goal 3 设置与 PATH

对齐 AC：「`forge_infra::forge_home::settings` 从 `<forge 根>/studio-settings.json` 读出 `forge_cli_path`」「结构仅含 `forge_cli_path: Option<PathBuf>`，字段带 `#[serde(default)]`」「缺失读回 `None`；损坏回默认不 panic」「写入为原子替换」「`~/.zshrc` 缺失 / 只读 / dotfiles 软链 / `$HOME` 缺席返回 typed 错误且不创建不改写」「开启追加标记行、重复开启不重复追加、关闭移除」「开启态由标记行是否存在决定」。

### 3.1 `settings` 读写对齐 `capabilities/manifest.rs` 先例

| 口径 | 先例 `crates/forge-agents/src/capabilities/manifest.rs` | `forge_home/settings.rs` |
|---|---|---|
| 结构 | `ManifestFile`，每字段 `#[serde(default)]`（`:10-17`），未知键忽略 | `StudioSettings { #[serde(default)] forge_cli_path: Option<PathBuf> }`，`Default`；未知键忽略（serde 默认行为） |
| 读 | `NotFound → default`；非法 JSON / 类型不符 → `default + 警告文本`（`:19-34`） | `load(forge_home) -> (StudioSettings, Option<String>)`，同三臂；警告供设置页提示「已损坏，回默认」 |
| 写 | `to_string_pretty` + 原子写（`:36-41`） | `store(forge_home, &settings)`：`to_string_pretty` + 原子写，只写 `forge_cli_path` 一个键 |
| 原子写 | `crate::install::write_atomic`（文本，`install/block.rs:93-105`） | forge-infra 自带模块私有 `write_atomic(path, &[u8])`，`settings` 与 `placement` 共用「tmp → rename → 失败删 tmp」 |

`write_atomic` 结论：**forge-infra 自带一份**。

- 复用不可能：forge-agents → forge-infra 单向，forge-infra 不能引用 `install/block.rs`。
- 下沉（挪到 forge-infra，forge-agents 的 `block.rs:93` 与 `hooks_config.rs:150` 两份改为委托）是去重的终态，但要动 forge-agents 两个不在本 spec 改动范围里的文件；`placement` 需要的是「copy 到 tmp 再 rename」而不是文本写，与 `block::write_atomic` 本就不是同一个函数。
- 自带的代价是仓库里第三份 tmp→rename 惯用法（`block.rs`、`hooks_config.rs` 已是两份）；合并时机与触发条件见 §6 未决事项。

### 3.2 `zshrc` API 与四条边界

```rust
// crates/forge-infra/src/forge_home/zshrc.rs
pub const MARKER: &str = "# forge-studio";

pub fn path_line(forge_home: &Path) -> String;   // export PATH="<根>/bin:$PATH" # forge-studio
pub fn is_enabled(probe: &impl EnvProbe) -> Result<bool, ZshrcError>;
pub fn enable(probe: &impl EnvProbe, forge_home: &Path) -> Result<(), ZshrcError>;
pub fn disable(probe: &impl EnvProbe) -> Result<(), ZshrcError>;

pub enum ZshrcError {
    HomeMissing,
    Missing,
    ReadOnly,
    Symlinked,
    Io(io::Error),
}
```

| 边界 | 判定 | `is_enabled` | `enable` / `disable` |
|---|---|---|---|
| `$HOME` 缺席 | `env_var("HOME")` 为空 | `Err(HomeMissing)` | `Err(HomeMissing)` |
| `~/.zshrc` 缺失 | `read_to_string` 返回 `NotFound` | `Ok(false)`（没有标记行即关） | `Err(Missing)`，不创建 |
| 只读 | `metadata.permissions().readonly()` | `Ok(按内容)` | `Err(ReadOnly)`，不改写 |
| dotfiles 软链 | `symlink_metadata().file_type().is_symlink()` | `Err(Symlinked)` | `Err(Symlinked)`，不改写 |
| 其它 IO | 原样 | `Err(Io)` | `Err(Io)` |

- 读写不对称是刻意的：没有 `.zshrc` 是常见状态，开关应显示「关」而不是错误态；只有用户动手开启时才因缺失报错。软链在读路径也报错，让开关能以同一错误码显示「不可用」并给出原因。
- 行格式单源 `path_line`：设置页手抄行、`enable` 追加行、`is_enabled` / `disable` 的匹配行（按 `# forge-studio` 标记定位）共用；`enable` 幂等：已有标记行则不动；`disable` 移除标记行（含行尾换行）。
- 模块不 `cfg` 门控到 macOS：任何有 `HOME` 的平台都可测；macOS 专属的是设置页是否显示开关（`ui` 档）。

### 3.3 UI 侧数据通路

- 设置页（`pages/settings.rs:16`，今天是无状态 `SettingsPage`）持有输入与开关状态；`settings::load` / `store` 与 `zshrc::*` 全部在 `cx.background_spawn` 内执行，render 只读快照（lint `forge-ui-no-disk-scan-in-render`）。forge 根取 `studio_forge_root(cx)`（`studio_read.rs:326`）。
- 「输入非空且不存在 → 不写入、保留旧值」是 UI 侧校验：`SystemProbe.path_exists` 为假时提示并跳过 `store`；`store` 本身是纯写入。
- 保存后重扫：设置页 emit `ShellStatus::ForgeCliChanged`（`shell_counts.rs:4` 增一变体），Studio 按 `invalidate_bug_views` 先例（`shell.rs:345`）downcast 已挂载的 `IntegrationPage` 调 `spawn_rescan`、`HooksPage` / `McpPage` 调各自 `reload`；重扫内重新 `locate_forge_cli`，新路径即时生效。
- 集成页 forge 根注入：`build`（`integration_page.rs:1564`）把 `studio_forge_root(cx)` 存进页面，`spawn_rescan`（`:1842-1854`）以 `IntegrationPageEnv::system(&forge_root)` 装配；`system()` 不再调用 `discover_forge_home`，`exe` 由 `catalog::forge_cli_location(&forge_root)` 得出。测试经 `build_with_env` 注入 `IntegrationPageEnv`，`exe: Option<PathBuf>` 仍是注入位。
- `catalog.rs` 的 `locate_forge`（`:756`）与 `forge_exe`（`:489`）删除；替代为单一个 `forge_cli_location(forge_home) -> Option<ForgeCliLocation>`：`settings::load(forge_home)` 取 `forge_cli_path` 作 `explicit`，`studio_dir` 取 `current_exe()` 同目录。集成页、Hooks 页、MCP 页都经它取路径。

## 4. Goal 4 MCP 登记钉根

对齐 AC：「`InstallRequest` 与 `McpEnv` 增 `forge_home: &Path`，`InstallRequest::system` 同步增参」「`forge-cli install` 把 `discover_forge_home` 成功返回的根填入；`Err` 以 `InstallError` typed 变体报错」「按写径枚举写 `env.FORGE_HOME`」「Skip 窄口径补齐」「补写不改条目其余键与同级其他条目」「读面暴露 `command` 与 `env.FORGE_HOME`；不一致返回『已登记但内容过期』；注册表形态不比对」「集成页 MCP 行与 MCP 页显示『待更新』」。

### 4.1 `InstallRequest` / `McpEnv` / `McpStep` 增 `forge_home` 的构造链

```mermaid
flowchart LR
    subgraph cli["forge-cli"]
        main["main.rs:88 install_exit_code<br/>install::forge_root() = discover_forge_home(&SystemProbe)"]
        adapter["install/mod.rs:19 run_with_reporter_at<br/>exe = current_exe()；forge_home 形参"]
        main -->|"Ok(root) → forge_home；Err → InstallError::ForgeHome"| adapter
    end
    subgraph ui["forge-ui · integration_page.rs"]
        overall[":151 run_overall → InstallRequest::system(scope, &env.forge_home, …)"]
        single[":752 McpEnv { forge_home: &ctx.forge_home, … } → install_mcp"]
        unmcp[":766 uninstall_mcp(…) 签名不变<br/>内部 McpStep { forge_home: 空串占位，与 exe 同口径 }"]
    end
    subgraph agents["forge-agents · install"]
        req["InstallRequest { forge_home, … }"]
        step["McpStep { runner, exe, forge_home, claude_command, eager_tool_names }"]
        reg["register_mcp"]
        req --> step
        single --> step
        unmcp --> step
        step --> reg
        reg --> r["registry::install(runner, exe, claude, forge_home)"]
        reg --> j["mcpjson::install(file, entry(exe, forge_home), forge_home, policy)"]
        reg --> t["mcptoml::install(file, exe, forge_home, policy)"]
    end
    adapter --> req
    overall -->|"perform_request :240 经 capabilities::run_with_enabled_custom"| req
```

```rust
// crates/forge-agents/src/install/mod.rs —— 三个结构各增一个 &Path 字段，其余不动
pub struct InstallRequest<'a> {
    pub scope: Scope,
    pub uninstall: bool,
    pub forge_home: &'a Path,   // 新
    pub home_root: &'a Path,
    pub project_root: &'a Path,
    pub exe: &'a Path,
    // …其余字段同现状（mod.rs:92-107）
}

impl<'a> InstallRequest<'a> {
    pub fn system(
        scope: Scope,
        forge_home: &'a Path,   // 新
        home_root: &'a Path,
        project_root: &'a Path,
        exe: &'a Path,
        claude_command: Option<&'a str>,
        now_utc: DateTime<Utc>,
        eager_tool_names: &'a [&'a str],
    ) -> Self { /* 同现状 mod.rs:128-153，多填一个字段 */ }
}

pub struct McpEnv<'a> {
    pub scope: Scope,
    pub root: &'a Path,
    pub exe: &'a Path,
    pub forge_home: &'a Path,   // 新
    pub claude_command: Option<&'a str>,
    pub eager_tool_names: &'a [&'a str],
}

struct McpStep<'a> {
    runner: &'a dyn CommandRunner,
    exe: &'a Path,
    forge_home: &'a Path,   // 新
    claude_command: Option<&'a str>,
    eager_tool_names: &'a [&'a str],
}
```

| 调用方 | 现状 | 供根方式 |
|---|---|---|
| CLI `main.rs:102` → `install/mod.rs:19` | `run_with_reporter_at(args, home_root, project_root, runner, …)` | 增第二形参 `forge_home: &Path`；`install_exit_code` 先调 `install::forge_root()`（§4.2） |
| UI 整体安装/卸载 `integration_page.rs:151` | `InstallRequest::system(scope, &self.user_root, root, exe, …)` | `system(scope, &self.forge_home, &self.user_root, root, exe, …)`；`forge_home` 来自 `IntegrationPageEnv`（§3.3 注入，即 `studio.forge_root`） |
| UI 单项 MCP 登记 `integration_page.rs:752` | `McpEnv { scope, root, exe, claude_command, eager_tool_names }` | 增 `forge_home: &ctx.forge_home`（`SingleActionContext` 已持有，`:482`） |
| UI 单项 MCP 卸载 `integration_page.rs:766` | `uninstall_mcp(agent, scope, root, runner, claude, emit)` | 签名不变；`uninstall_mcp` 内 `McpStep` 以 `forge_home: Path::new("")` 构造，与同行 `exe: Path::new("")` 同口径（`install/mod.rs:424-429`）——卸载臂不读这两个字段 |
| 测试夹具 `forge-agents/tests/common/mod.rs:31-52` `drive` | 字面量 | 增 `forge_home: &Path` 形参，调用处传 tempdir |
| 其余 `InstallRequest { … }` 字面量 | 25 处（清单 §4.6） | 每处补一行 `forge_home:` |

- `McpEnv.root` 是落点根（用户目录 / 项目根），`forge_home` 是 forge 根，两者并存、含义不同；写径只用 `root` 解析落点、只用 `forge_home` 填 `env.FORGE_HOME`。
- UI 整体安装经 `perform_request`（`integration_page.rs:240-255`）走 `capabilities::run_with_enabled_custom(agent, request, forge_home, emit)`（并行 spec 已把它从 `install` 迁到 `capabilities`，工作树未提交）。该函数自带 `forge_home` 形参供自定义条目读写安装记录，本 spec 之后再从 `request.forge_home` 取 MCP 的根——调用方两处传同一个 `studio.forge_root`；两参合一归该 spec 收口，本 spec 不改其签名。

`uninstall_mcp` 不加参的理由：加参要改 UI 1 处、测试 3 处，传进去的值在卸载臂从不被读；既有 `exe: Path::new("")` 已是「仅安装读取的输入」的既定写法。风险与护栏：将来卸载臂若需读 `forge_home`，必须改为显式参数——这是评审项，lint 判不了。

### 4.2 CLI 侧：`discover_forge_home` 与 `InstallError::ForgeHome`

```rust
// crates/forge-cli/src/install/mod.rs —— 组合根调用的唯一入口
pub(crate) fn forge_root() -> Result<PathBuf, InstallError> {
    forge_infra::forge_home::discover_forge_home(&SystemProbe)
        .map(|home| home.root)
        .map_err(InstallError::ForgeHome)
}

// crates/forge-agents/src/install/mod.rs —— InstallError 增一变体（mod.rs:45-62）
InstallError::ForgeHome(io::Error)   // Display：forge 根目录定位失败：{e}
```

- 为什么是新变体而不是复用 `Io`：`Io` 的文案是「安装写入失败」，处置方向是落点权限；根发现失败的处置方向是 `~/.dsh/forge/db/forge/` 能否创建。两者在 api-usage 的错误表里必须是两行，测试也要 `matches!(err, InstallError::ForgeHome(_))` 可判。
- 为什么在 `main.rs::install_exit_code` 发现而不在 `run_with_reporter_at` 内：适配层的单测（`install/mod.rs:149-166`）用 tempdir 调它，若适配层自行发现，单测会在开发者真机创建 `~/.dsh/forge/db/forge/`。组合根发现、根以参数注入，与 `hook/mod.rs:83-97` 的 `assemble()` 同一口径。
- `uninstall` 走同一适配层，同样先发现根；卸载臂不读 `forge_home`，行为与今天一致（整条移除含 env）。
- 首次副作用：`install` / `uninstall` 此后都会触发 `discover_forge_home` 的既有回退——根无库时新建 `~/.dsh/forge/db/forge/` 目录（不开库、不迁移）。

### 4.3 四条写径的 env 形态

| 写径 | 构造器改动 | 落盘形态 |
|---|---|---|
| Codex `~/.codex/config.toml`、`<project>/.codex/config.toml` | `mcptoml::service_table(exe, forge_home)`（`mcptoml.rs:77`）增 `env` 子表；`forge_table_text(exe, forge_home)`（`:126`）同构 | `[mcp_servers.forge]` 下 `command` / `args` / `default_tools_approval_mode` 不变，另起子表 `[mcp_servers.forge.env]`，`FORGE_HOME = "<forge 根>"`（子表而非 inline 表） |
| Claude 项目级 `<project>/.mcp.json` | `mcpjson::service_entry(exe, forge_home)`（`mcpjson.rs:40`）增 `"env": { "FORGE_HOME": "<forge 根>" }` | `mcpServers.forge` 对象多一个 `env` 对象，`args` / `command` 不变 |
| Antigravity `~/.gemini/config/mcp_config.json`、`<project>/.agents/mcp_config.json` | `mcpjson::eager_tools_entry(exe, forge_home, tools)`（`mcpjson.rs:48`）同上 | `mcpServers.forge` 对象多 `env`，`tools` 不变 |
| Claude 用户级注册表 | `registry::install(runner, exe, claude_command, forge_home)`（`registry.rs:52`）在 `--` 前插 `"-e", "FORGE_HOME=<forge 根>"`；`add_command(exe, forge_home)`（`:40`）同文本 | 不落文件；`claude mcp add --scope user forge -e FORGE_HOME=<forge 根> -- <exe> mcp` |

- `install_mcpjson`（`install/mod.rs:852`）的条目闭包改收两参：`entry: impl Fn(&Path, &Path) -> Value`，调用 `entry(exe, forge_home)`；`JsonEntry` 与 `JsonEntryWithEagerTools` 两臂的闭包同步。
- env 值单一来源：`forge_home.to_string_lossy()`，即 `discover_forge_home` / `studio.forge_root` 给的根；函数内不二次发现（Spec 术语第二条）。

### 4.4 `DuplicatePolicy::Skip` 窄口径补齐

```mermaid
flowchart TD
    A["install：forge 条目已存在"] --> B{"policy"}
    B -->|"Overwrite"| W["整条重写（含 env）→ Written"]
    B -->|"Skip"| C{"command == exe 且 args == [mcp]？"}
    C -->|"否"| K["不动 → Skipped<br/>读面将标『待更新』"]
    C -->|"是"| D{"env.FORGE_HOME == forge 根？"}
    D -->|"是"| K
    D -->|"缺失或不同"| P["只在 forge 条目 env 下写 FORGE_HOME<br/>其余键、同级条目原样 → EnvPatched"]
```

- 判定在两处共用一份语义，实现分两层：
  - 决策（格式无关，`install/mod.rs`，`McpStep` 旁）：`const ENV_FORGE_HOME: &str = "FORGE_HOME"`；`same_command_args(command: Option<&str>, args: Option<&[&str]>, exe: &Path) -> bool`；`skip_decision(command_matches: bool, env_home: Option<&str>, forge_home: &Path) -> SkipDecision { PatchEnv, Keep }`。
  - 提取与补写（格式原生）：`mcpjson::install`（`mcpjson.rs:60-71`）在 `read_servers` 与 `write_root` 之间，从既有 `forge` 条目取 `command` / `args` / `env.FORGE_HOME`，`PatchEnv` 时在该条目的 `env` 子对象 insert 一个键后 `write_root`；`mcptoml::install`（`mcptoml.rs:36-56`）在 `read_doc` 与 `write_doc` 之间，从 `forge` 表取三个值，`PatchEnv` 时在既有表上 `insert("env", Item::Table(…))`。
- 「与当前一致」是绝对路径直比（`to_string_lossy` 字节相等），不归一：
  - 写径写的就是 `exe.to_string_lossy()`（`mcpjson.rs:46`、`mcptoml.rs:80`），读径与 Skip 拿到的是同一个 `exe`；canonicalize 要触盘、对已不存在的路径无定义，还要把 `Canonicalize` 注入读面。
  - 误判方向取安全侧：路径拼写不同（大小写、分隔符）判「不一致」只是多一次覆盖更新；判「一致」而漏写 env 才是 bug。`args` 只认 `["mcp"]`。
- 「保留其余键与同级条目」的证据链：`read_servers`（`mcpjson.rs:99`）返回整张 `mcpServers` Map，只在 `forge` 条目的 `env` 子对象上操作，`write_root`（`:123`）整张回写；`env` 已存在时只增改 `FORGE_HOME` 一个键。TOML 侧 `toml_edit::DocumentMut` 保真其余文本与注释。
- Codex 今天是 `Overwrite`（`layout.rs:64-67`、`agents/codex.rs`），Skip 臂不可达；仍实现同一契约并用单元测试钉住，使 `DuplicatePolicy` 的语义不随文件格式分叉——策略是 `layout.rs:28-31` 的格式无关概念，切到 Skip 时不该悄悄变语义。
- `block.rs` / `hooks_config.rs` 的文本编辑能力不复用：`block.rs` 是 Markdown 首尾标记块的原位替换（`block.rs:32-72`），`hooks_config.rs` 是 `settings.json` 的 hooks 键形状编辑；Skip 补齐要的是「在一个 JSON/TOML 条目下增一个键」，复用点就是各格式自己的 `read_*` / `write_*` 配对，不新建文本块机制。
- 结果上报：`mcpjson::Outcome` 与 `mcptoml::Outcome` 各增 `EnvPatched`，Display「已补写 forge 条目的 env.FORGE_HOME」，`McpFileOutcome::changed()` 为真（`install/mod.rs:885-900`）→ 走 stdout；`Skipped` 仍走 stderr。

### 4.5 读面：`McpRegistered::Stale` 与两页消费

```mermaid
flowchart LR
    subgraph read["mcp_read.rs · 文件形态"]
        r0["forge 键不存在"] --> Absent["Absent"]
        r1["forge 键存在<br/>取 command / env.FORGE_HOME"]
        r1 -->|"exe = None（未定位）"| Reg["Registered { command, forge_home }"]
        r1 -->|"command ≠ exe 或 FORGE_HOME ≠ 根"| Stale["Stale { command, forge_home }"]
        r1 -->|"都相等"| Reg
        bad["解析失败"] --> Inv["Invalid(reason)"]
    end
    reg["注册表形态"] --> RF["RegistryForm（不比对）"]
    subgraph ui["forge-ui"]
        es["catalog::mcp_entry_status<br/>Stale → widgets::EntryStatus::Stale"]
        ms["mcp_page::McpStatus::Stale"]
        es -->|"status_word"| l1["「待更新」"]
        ms -->|"status_pill"| l2["「待更新」"]
    end
    Stale --> es
    Stale --> ms
```

```rust
// crates/forge-agents/src/install/mcp_read.rs —— 替换 mcp_read.rs:41-46 的四变体
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpRegisteredEntry {
    pub command: Option<String>,
    pub forge_home: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpRegistered {
    Registered(McpRegisteredEntry),
    Stale(McpRegisteredEntry),
    Absent,
    RegistryForm,
    Invalid(String),
}
```

- 命名 `Stale`：与 `capabilities::EntryStatus::Stale`（`capabilities/mod.rs:1064-1071`）和 `widgets::EntryStatus::Stale`（`common/widgets/tag.rs:30-37`，`status_word` 即「待更新」，`:279`）同一个词，三层一词。
- 两个变体都带事实而不只 `Stale` 带：`exe` 未定位时返回 `Registered { command, forge_home }`，MCP 页展开仍能展示登记的 command；`Stale` 带事实供页内解释「登记的是 /old/forge，当前是 /new/forge」。
- 读面签名：

```rust
// mcp_read.rs
pub fn mcp_registered(
    agent: Agent, scope: Scope, root: &Path,
    exe: Option<&Path>, forge_home: &Path,          // 新增两参
) -> io::Result<McpRegistered>;

pub fn mcp_registration(
    agent: Agent, scope: Scope, root: &Path,
    exe: Option<&Path>, forge_home: &Path, eager_tool_names: &[&str],   // exe 改 Option，增 forge_home
) -> McpRegistration;

// views.rs
pub fn mcp_view(
    agent: Agent, scope: Scope, home_root: &Path, project_root: &Path,
    exe: Option<&Path>, forge_home: &Path, eager_tool_names: &[&str],
) -> McpView;                                       // McpView.command: Option<String>
```

- `exe` 改 `Option` 的原因：未定位 Forge CLI 时不能比对，必须落 `Registered` 而不是把占位路径比成 `Stale`；`McpView.command` 随之变 `Option<String>`，`<Forge CLI 路径>` 占位文案由 UI 渲染（内核不做输出格式化），`entry_text` / `manual` 在 `exe = None` 时为 `None`。
- `mcptoml::service_registered(file) -> bool`（`mcptoml.rs:140`）改为 `service_entry_fields(file) -> io::Result<Option<(Option<String>, Option<String>)>>`（command、`env.FORGE_HOME`）；JSON 侧直接从 `read_servers` 的条目取 `command` 与 `env.FORGE_HOME`。
- 注册表形态为何不可比对：条目内容只在 Claude Code 内部，没有可读的文件契约；读面签名无执行器位、「不发起外部命令」由类型约束（`mcp_read.rs:1-2`），不调 `claude mcp get`。`RegistryForm` 维持，UI 文案「注册表登记」归 `studio-integration-item-actions`。
- `views.rs` 经 `lib.rs:52-57` 再导出 `McpRegisteredEntry`；forge-ui 消费点：
  - `catalog::mcp_entry_status`（`catalog.rs:176-188`）增 `Ok(McpRegistered::Stale { .. }) => EntryStatus::Stale`；`level_installed`（`:139-141`）把 `Stale` 视为已装，两级合并与「批量安装含待更新」（`CellState::is_pending`，`:1256`）自动成立，集成页行内动作随之给「更新」。
  - `catalog::mcp_view(ix, scope, user_root, project_root, exe: Option<&Path>, forge_home)`；`scan_integration_with_exe`（`catalog.rs:1431-1438`）已带 `forge_home` 与 `exe: Option`，透传即可，`FORGE_EXE_PLACEHOLDER`（`:13`）从内核入参退为纯 UI 文案；`managed_mcp_row`（`:1711`）的 `summary` 在 `None` 时取占位文案。
  - MCP 页：`McpStatus`（`mcp_page.rs:26`）增 `Stale`，`status_pill`（`:134-142`）给 `(PillVariant::Amber, "待更新")`，`card_status`（`:145-155`）映射；`McpPage`（`:224`）持 `forge_home`（`studio_forge_root(cx)`），`reload_views` 每次经 `catalog::forge_cli_location` 重定位 `exe`，`two_level_mcp_views`（`:304-316`）增两参。
  - Hooks 页：`reload_hook_views`（`hooks_page.rs:441-457`）同一方式取 `exe`，`exe_located = exe.is_some()`，`catalog::hook_view` 收 `exe: &Path`（仅展示，不写）。

### 4.6 改动面清单（供拆卡）

Spec「改动范围」只列了 3 个 forge-cli 测试文件；`InstallRequest` 是 pub 字面量构造，实际面如下，拆卡须按此清单：

- `InstallRequest { … }` 字面量 25 处：`forge-agents/src/install/{mcpjson,mod,permissions}.rs`、`forge-agents/tests/{common/mod,install_run,install_single,install_traversal}.rs`、`forge-cli/src/install/mod.rs`、`forge-cli/tests/{experts,install_antigravity,install_block_host,install_codex,install_codex_hooks,install_golden,install_hooks,install_project,install_skill_backup,install_uninstall,install_user,skills,uninstall_mixed}.rs`、`forge-ui/tests/{agents_emit_contract,integration_install}.rs`、`forge-ui/tests/visual/scenarios/{integration,skills}.rs`。
- `InstallRequest::system(…)` 4 处：`forge-agents/src/install/mod.rs`、`forge-agents/tests/{install_conflict,install_run}.rs`、`forge-ui/src/integration_page.rs:151,227`。
- `McpEnv { … }` 4 处、`install_mcp` / `uninstall_mcp` 调用 8 处：`forge-ui/src/integration_page.rs:752-774`、`forge-agents/tests/install_single.rs:967-1084`。
- `mcp_registered(` 14 处、`mcp_registration(` 12 处、`mcp_view(` 10 处：`forge-agents/src/{install/mcp_read,views}.rs`、`forge-agents/tests/{mcp_read,views}.rs`、`forge-ui/src/{catalog,mcp_page}.rs`、`forge-ui/tests/visual/scenarios/mcp.rs:74`。
- 金样：`crates/forge-cli/tests/fixture/golden/**` 六格各落点加 `env`；`install_golden.rs` 的归一在 `<EXE>` 之外增 `<FORGE_HOME>`（对实际侧的 tempdir 根做 JSON 转义与原样两种针替换；TOML `FORGE_HOME = '<FORGE_HOME>'` 行同 `command = '<EXE>'` 的引号归一口径，`install_golden.rs:255-262`）。

## 5. 跨 Spec 规则冲突核对

候选：`studio-integration-item-actions`、`capability-page-shared-shell`、`capability-scope-consolidation`、`forge-ui-layering-read-paths`、`bug-paydown-6`（实现中）；`studio-keyboard-ergonomics`（已批准）。逐条对照方案节与 AC：

| 对方 Spec 的规则 | 本设计的规则 | 结论 |
|---|---|---|
| `studio-integration-item-actions`：「Claude Code 用户级 MCP 显『注册表（需手工核对）』不伪报已装」 | 注册表形态读面维持 `RegistryForm`，不比对、不新增变体 | 不冲突：读面状态相同，文案归对方 |
| 同上：「forge-ui 零 hooks_config / install::mcp_* 引用」 | `McpRegisteredEntry` 经 `views` 再导出；forge-ui 不碰 `install::mcp_*` | 一致 |
| `capability-page-shared-shell`：「MCP 页数据只经 forge_agents::views 取得」「内置 MCP 元数据为 `McpView` 字段」 | `McpView.command` 变 `Option<String>`，新增事实走 `McpRegistered` 变体，不加页面侧转换 | 一致 |
| `capability-scope-consolidation`：`mcp_read.rs` / `views.rs` 以 `Agent` 为首参导出外部只读枚举 | 同两文件改 `mcp_registered` / `mcp_registration` 签名，首参仍为 `Agent` | 非规则冲突；两 spec 并行改同文件，合并顺序需对齐 |
| `bug-paydown-6`：`record_rendered` 传真实作用域、`catalog::builtin_entries` 按真实 Scope | 本设计不触 `record_rendered` / `builtin_entries` | 无相交 |
| 并行 spec 对 `.forge/docs/architecture.md` 的新增段落（工作树未提交）写「`McpEnv`（forge 根、可执行文件）由调用方注入」 | 代码里 `McpEnv.root` 是落点根，不是 forge 根；本 spec 给 `McpEnv` 另加 `forge_home` | 文字与代码不符：建议该段落改为「落点根、可执行文件」，并补「forge 根」一项，否则与本 spec 落地后的结构冲突 |

无「两边各自成立、合起来成死路」的冲突。

## 6. 未决事项（需裁决）

1. **CLI `install` 读自定义条目的根**：`install/mod.rs:30,43,48,80` 以用户目录 `home_root` 调 `capabilities::list/read_skill/read_expert/record_rendered`，Studio 侧同组函数用 forge 根（`integration_page.rs:1862`）——CLI 的自定义技能/专家实际从 `~/capabilities` 读，与 Studio 的 `<forge 根>/capabilities` 不是同一目录。`forge_root()` 就在手边，是否随本 spec 改为 forge 根（不在任何 AC 内，但是同一函数、同一根）。
2. **`write_atomic` 自带一份 vs 下沉**：§3.1 取自带；若选下沉，需把 `install/block.rs` 与 `hooks_config.rs` 纳入改动范围。
3. **Claude 用户级手工命令的引号策略**：`add_command` 现状对 `<exe>` 不加引号（`registry.rs:40-43`），`FORGE_HOME` 命中 AppData 级时路径含空格（macOS `Application Support`），手抄命令在 shell 里会断；加引号是行为变更，影响 MCP 页复制文本与金样断言，是否纳入本 spec。
