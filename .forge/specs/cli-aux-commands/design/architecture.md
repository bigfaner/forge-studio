# 架构设计：CLI 辅助子命令（version / claude）与 resolve 上提

> 对应 Spec：[cli-aux-commands/spec.md](../spec.md)；使用契约见 [api-usage.md](api-usage.md)。
> 本文只覆盖本次 Spec 的 AC 所需结构，不预留扩展点。

## 1. 模块结构与依赖方向

```mermaid
flowchart TD
    MAIN["main.rs<br/>Cli 枚举 + 装配 + ExitCode 出口"]
    VER["version.rs（新增）"]
    CLA["claude.rs（新增）"]
    RES["resolve.rs<br/>（install/resolve.rs 物理上提）"]
    INST["install/mod.rs"]
    PORTS["forge-infra::ports<br/>SystemRunner（捕获式 + CREATE_NO_WINDOW）"]

    MAIN --> VER
    MAIN --> CLA
    MAIN --> INST
    MAIN --> RES
    CLA --> RES
    INST --> RES
    PORTS -.->|"main.rs 仅 mcp 分支引用"| MAIN
```

依赖规则：

- `claude.rs` 只依赖 `resolve`（预检定位）与 `std`，**不依赖** `forge-infra`、`forge-mcp`。
- `resolve.rs` 上提后成为 `crates/forge-cli/src/resolve.rs` 顶层普通模块（`main.rs` 改 `#[path = "install/resolve.rs"] mod resolve;` 为 `mod resolve;`），install 与 claude 共用，不再有「逻辑在 install 下、挂在顶层」的错位。
- 测试侧 `crates/forge-cli/tests/resolve_windows.rs` 的 `#[path = "../src/install/resolve.rs"]` 同步改为 `#[path = "../src/resolve.rs"]`（`forge-cli` 是纯 bin crate，无 `lib.rs`，集成测试本就只能经 `#[path]` 引入模块源文件，路径随迁即可；该文件整体 `#![cfg(windows)]`，用例与断言零改动）。

## 2. `resolve.rs` 跨平台修复（问题 2）

### 2.1 现状问题

- `SearchEnv::new`（现 [install/resolve.rs:35](../../../../crates/forge-cli/src/install/resolve.rs)）硬编码 `split(';')`，Unix 下 `PATH` 切成单个整串目录，`locate` 失效。
- `PATHEXT` 解析（`parse_extensions`）对非 Windows 平台无意义却参与构造。
- 顶部文档注释写成 Windows-only。

### 2.2 目标形态

保持 `SearchEnv` 为**纯数据 + 纯构造函数**（不读真实环境变量，测试注入 `path`/`pathext` 字符串），改动收敛为三处：

```rust
//! 跨平台 PATH 解析：Windows 按 `;` + PATHEXT 识别 .cmd/.exe/.bat/.com shim；
//! Unix 按 `:` + 可执行位判定，不依赖 PATHEXT。

impl SearchEnv {
    pub(crate) fn new(path: &str, pathext: &str) -> Result<Self, String> {
        let dirs = path
            .split(if cfg!(windows) { ';' } else { ':' })
            .filter(|entry| !entry.trim().is_empty())
            .map(PathBuf::from)
            .collect();
        #[cfg(windows)]
        let extensions = parse_extensions(pathext)?;
        #[cfg(not(windows))]
        let extensions = { let _ = pathext; Vec::new() };
        Ok(Self { dirs, extensions })
    }

    pub(crate) fn from_process() -> Result<Self, String> {
        let path = env::var_os("PATH").unwrap_or_default();
        // Windows 保留现有 PATHEXT 缺省序逻辑；Unix 传空串即可
        #[cfg(windows)]
        let pathext = env::var_os("PATHEXT").map_or_else(
            || DEFAULT_PATHEXT.to_owned(),
            |v| v.to_string_lossy().into_owned(),
        );
        #[cfg(not(windows))]
        let pathext = String::new();
        Self::new(&path.to_string_lossy(), &pathext)
    }
}
```

配套三处小改：

1. `find_in_dir`：扩展名探测循环自然失效（`extensions` 为空 vec），另把「带扩展名即 spawnable」的门槛判定与 `SPAWNABLE_EXTENSIONS` 一并收进 `#[cfg(windows)]`；Unix 分支只做「文件存在 + 可执行位（`mode & 0o111`）」。
2. `locate`：现有 `#[cfg(windows)]` / `#[cfg(not(windows))]` 双分支结构保留，Unix 分支即为上述判定。
3. `spawn` / `spawn_from_process`：签名与 `CREATE_NO_WINDOW` 行为不变（install 继续捕获式后台执行）；`claude` 不经 `spawn`，自行 `Command::status()`。

### 2.3 兼容性核对

| 既有面 | 影响 |
|---|---|
| `tests/resolve_windows.rs`（`#![cfg(windows)]`，`SearchEnv::new(path, pathext)` 用 `;` 串） | 仅改 `#[path]` 指向，全部用例在 Windows 语义下不变 |
| `install` 路径（`InstallRunner` → `spawn_from_process`） | 调用链不变，Windows 行为不变 |
| 纯函数可测性 | `new` 仍是 `(path, pathext) -> Result<Self, String>`，函数档单测按平台注入 `;`/`:` 串即可，无需读真实环境变量 |
| 非 Windows | `PATHEXT` 缺席/为空/含 `.ps1` 均无影响（`extensions` 恒空，不进 `parse_extensions`） |

## 3. 子命令模块设计（问题 3）

### 3.1 `main.rs`

```rust
mod claude;
mod install;
mod resolve;
mod version;

#[derive(Debug, Parser)]
#[command(name = "forge-cli")]
enum Cli {
    #[command(about = "MCP 服务（stdio 传输）")]
    Mcp,
    #[command(about = "安装或卸载方法文本与托管块")]
    Install(install::InstallArgs),
    #[command(about = "打印 forge-cli 版本号")]
    Version(version::VersionArgs),
    #[command(about = "在指定目录启动 Claude Code 会话")]
    Claude(claude::ClaudeArgs),
}

fn main() -> ExitCode {
    match Cli::parse() {
        Cli::Mcp => { /* 现状不变 */ }
        Cli::Install(args) => install_exit_code(&args),
        Cli::Version(args) => version::run(&args),
        Cli::Claude(args) => claude::run(&args),
    }
}
```

每个分支返回 `ExitCode`，`main` 聚合——全程不出现 `std::process::exit`，`clippy::exit` 自然满足，无需豁免。

### 3.2 `version.rs`

```rust
#[derive(Debug, Parser)]
pub(crate) struct VersionArgs;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

#[expect(clippy::print_stdout, reason = "version 子命令的唯一出口就是向 stdout 打一行版本号")]
pub(crate) fn run(_args: &VersionArgs) -> ExitCode {
    println!("{VERSION}");
    ExitCode::SUCCESS
}
```

### 3.3 `claude.rs`

`ClaudeArgs` 的 clap 属性精确组合：

```rust
#[derive(Debug, Parser)]
#[command(name = "claude")]
pub(crate) struct ClaudeArgs {
    /// claude 会话的工作目录（缺省沿用当前目录）
    #[arg(long, value_name = "PATH")]
    dir: Option<PathBuf>,

    /// 不向 claude 注入 --dangerously-skip-permissions
    #[arg(long)]
    no_skip_permissions: bool,

    /// 透传给 claude 的参数（含以 - 开头的参数）
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    claude_args: Vec<OsString>,
}
```

**无歧义性确认**：

- `trailing_var_arg = true` 使 `claude_args` 成为尾随兜底位；`allow_hyphen_values = true` 使以 `-` 开头的未知参数（如 `-p`）进入兜底而非报错——两者必须同时开启，缺一即把 `-p hello` 判成解析错误。
- `--help` 归属由 clap 逃逸语义自然达成：未加 `--` 时 `--help` 在自有选项区命中 clap 内置 help（退出 0）；加了 `--` 后 `--help` 落入尾随区原样透传。无需自定义 help 处理。
- `--dir` 未开 `allow_hyphen_values`：`--dir --no-skip-permissions` 会报「requires a value」并退出 2（clap 默认），属预期契约（见 api-usage §3.6）。
- `--` 本身被 clap 消费，不出现在 `claude_args` 中；之后同名标志（`--dir` 等）全落尾随区。与 Spec AC「`--` 截断」逐条吻合。
- `no_skip_permissions` 为布尔 `ArgAction::SetTrue`（默认），与尾随兜底不冲突：自有布尔选项仅在其后**紧跟** `--` 或未知参数前生效。

模块内函数（纯函数与副作用分离，零子进程可测）：

```rust
/// argv 构造纯函数：skip=false 时前置 --dangerously-skip-permissions，其余原样保序保留。
pub(crate) fn build_claude_argv(skip_permissions: bool, passthrough: &[OsString]) -> Vec<OsString>;

/// 目录校验纯函数：存在且为目录返回 Ok，否则 Err(原因)。
fn validate_dir(dir: &Path) -> Result<(), String>;

/// 退出码映射纯函数（见 §3.4）。
fn exit_code_from_status(status: &ExitStatus) -> ExitCode;

/// 副作用入口：校验 dir → SearchEnv::from_process + locate 预检 → Command::status() 前景启动。
pub(crate) fn run(args: &ClaudeArgs) -> ExitCode;
```

前景启动（关键点：`status()` 默认继承三路 stdio，**不**设 `creation_flags`）：

```rust
let mut cmd = Command::new(&resolved);
cmd.args(argv);
if let Some(dir) = &args.dir { cmd.current_dir(dir); }
let status = cmd.status(); // Stdio::inherit() × 3，无 CREATE_NO_WINDOW，无输出捕获
```

Windows 上对 `.cmd` shim 仍以解析到的真实路径 `Command::new` 直起，BatBadBut 转义由 std 承担；`claude.rs` 不引入任何 `cmd /c` 包装。

### 3.4 `ExitCode` 映射

```rust
fn exit_code_from_status(status: &ExitStatus) -> ExitCode {
    match status.code() {
        Some(code @ 0..=255) => match u8::try_from(code) {
            Ok(code) => ExitCode::from(code),
            Err(_) => ExitCode::FAILURE,
        },
        // Windows NTSTATUS 等越界值统一 FAILURE；Windows 下 code() 恒为 Some，不会走 None 分支
        Some(_) => ExitCode::FAILURE,
        None => {
            // Unix 信号终止：128 + signal，取不到信号号回退 FAILURE
            #[cfg(unix)]
            if let Some(sig) = signal_number(status) {
                if (1..=127).contains(&sig)
                    && let Ok(code) = u8::try_from(128 + sig)
                {
                    return ExitCode::from(code);
                }
            }
            ExitCode::FAILURE
        }
    }
}
```

- 信号号经 `std::os::unix::process::ExitStatusExt::signal()` 读取，`1..=127` 内取 `128 + sig`，越界回退 `1`；128+127=255 恰好封顶 `u8`，天然不越界。
- forge 自身失败（目录非法、claude 缺失）复用 `main.rs::fail` 语义（stderr 一行原因 + 退出码 2）。

### 3.5 clippy 豁免点位（`#[expect]` + reason，遵 `allow_attributes`/`allow_attributes_without_reason` = warn）

| 位置 | lint | 理由 |
|---|---|---|
| `version.rs::run` | `clippy::print_stdout` | 版本号是命令的唯一契约输出 |
| `claude.rs` 错误出口辅助函数 | `clippy::print_stderr` | 预检/目录校验失败的显式报错出口 |
| `main.rs::fail`（既有） | `clippy::print_stderr` | 已有豁免，不变 |

`clippy::exit`：工作区 lints（根 [Cargo.toml:63](../../../../Cargo.toml)）实为 `warn`（Spec 文本写 `deny`，口径以工作区为准，行为无差），且方案全程返回 `ExitCode` 不调 `exit`，无需豁免点位。`print_stdout`/`print_stderr` 同为 `warn`，用 `#[expect]` 精确圈点即可静默且无多余豁免。

## 4. 与 `forge-infra::ports` 的分工边界（问题 4）

| | `ports::SystemRunner` | 本次 `claude` 执行 |
|---|---|---|
| stdio | 捕获（`.output()`） | 继承（`.status()`） |
| Windows 窗口 | `CREATE_NO_WINDOW` | 不设（前景交互） |
| 定位 | 不做（调用方传 program 名） | 复用 `resolve::locate` 预检 |
| 归属 | forge-infra 后台执行缝 | forge-cli 内 `Command` 直起 |

结论：**复用 `locate`/`SearchEnv`，不复用捕获式 `spawn`**；claude 的前景启动是 forge 自身职责，不下沉 forge-infra（ports 的缝是「捕获式后台执行」，前景交互不属于它）。install 分支对 `resolve` 的使用方式不变。

## 5. 依赖增量核对（问题 4）

- 新增外部 crate：**零**。`clap`（derive 已启用）、`std` 均已在 [crates/forge-cli/Cargo.toml](../../../../crates/forge-cli/Cargo.toml)；`tempfile` 仅为既有 dev-dependency，测试继续复用。
- `OsString`/`Command`/`ExitCode`/`ExitStatusExt` 全部来自 std，`unsafe_code = "forbid"` 不受影响。
- 不触碰 `lints` crate 与规则文件；黑盒 e2e 用 `CARGO_BIN_EXE_forge` 驱动，不触真实环境守卫项。

## 6. 需向用户确认的取舍

1. **`--dir` 是否允许 `-` 开头的值**：当前设计 `--dir` 未开 `allow_hyphen_values`，`--dir --foo` 报「缺值」退出 2；若需支持以 `-` 开头的路径需单独开启并接受 `--dir` 后永远吞下一个 token 的歧义，默认不建议。
2. **forge 自身失败退出码取值**：Spec 只约定「非零」，本设计沿用既有 `fail` 的 `2`（与 clap 解析错误默认值一致）；若调用方需要区分「自身失败」与「子进程返回 2」，只能靠 stderr 判别，或改为独立保留码（如 `3`）。
3. **`clippy::exit` 级别口径**：Spec 文本写 `deny`，工作区 Cargo.toml 实为 `warn`；实现上无行为差异（不调 exit），是否同步修订 Spec 措辞由用户裁决。

## 7. 测试落点对照

| 档位 | 位置 | 覆盖 |
|---|---|---|
| function | 模块内单测（resolve/claude 白盒） | 分隔符切分（`;`/`:`）、无 PATHEXT 定位、argv 构造（注入开关/尾随/`--` 截断/空参数与元字符保真）、退出码映射 |
| public-api | `crates/forge-cli/tests/`（黑盒，`CARGO_BIN_EXE_forge`） | version 输出与退出码、help 归属、目录切换/拒绝、缺失预检、透传与退出码透传（假 `.cmd`/假脚本替身，见 spec §测试隔离声明） |
| 迁移 | `tests/resolve_windows.rs` | 仅 `#[path]` 改 `../src/resolve.rs`，用例零改动 |
