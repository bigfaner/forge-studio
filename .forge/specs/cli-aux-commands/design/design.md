# 设计总览：CLI 辅助子命令（version / claude）

> 对应 Spec：[cli-aux-commands/spec.md](../spec.md)（已批准，1 Goal / 14 AC，档位 `public-api` + `function`）。
> 本文由主会话按专家产出汇总成文，设计细则正本分落三份专家文档：
> - 使用契约（`public-api`）：[api-usage.md](api-usage.md)（`architect`）
> - 模块架构与机制：[architecture.md](architecture.md)（`architect`）
> - 测试分层与替身策略：[test-strategy.md](test-strategy.md)（`test-master`）

## 1. 架构与调用链总览

```mermaid
flowchart TD
    MAIN["main.rs<br/>Cli 枚举 + ExitCode 出口"]
    VER["version.rs（新增）<br/>打印 CARGO_PKG_VERSION"]
    CLA["claude.rs（新增）<br/>ClaudeArgs / build_claude_argv / validate_dir / exit_code_from_status"]
    RES["resolve.rs（由 install/resolve.rs 物理上提）<br/>跨平台 PATH + Windows PATHEXT"]
    INST["install/mod.rs（既有，行为不变）"]
    PORTS["forge-infra::ports::SystemRunner（既有，不复用）"]

    MAIN --> VER
    MAIN --> CLA
    MAIN --> INST
    MAIN --> RES
    CLA --> RES
    INST --> RES
    PORTS -.->|"仅 mcp 分支引用"| MAIN
```

核心结构结论（引自 [architecture.md](architecture.md) 与 [api-usage.md](api-usage.md)）：

- **零新增外部依赖**：仅复用既有 `clap`（derive）与 `std`；测试复用既有 dev-dependency `tempfile`。
- **`resolve.rs` 物理上提与跨平台修复**：由 `crates/forge-cli/src/install/resolve.rs` 移至 `crates/forge-cli/src/resolve.rs`（消除 `main.rs` 的 `#[path]`），`SearchEnv::new` 按 `cfg!(windows)` 选 `;` / `:` 切分 `PATH`，`PATHEXT` 与 `SPAWNABLE_EXTENSIONS` 收进 `#[cfg(windows)]`；`crates/forge-cli/tests/resolve_windows.rs`（纯 bin crate，无 `lib.rs`）仅改 `#[path = "../src/resolve.rs"]`，既有用例零改动。
- **前景启动与 `ports::SystemRunner` 边界**：`claude` 复用 `resolve::SearchEnv` / `locate`，不复用捕获式且设 `CREATE_NO_WINDOW` 的 `ports::SystemRunner` 或 `resolve::spawn`；直接以 `Command::new(&resolved).args(argv).status()` 前景继承三路 stdio 启动，Windows `.cmd` shim 由 Rust std 内部完成 BatBadBut 转义。
- **`clap` 参数契约**：`ClaudeArgs` 声明 `--dir`、`--no-skip-permissions` 与 `#[arg(trailing_var_arg = true, allow_hyphen_values = true)] claude_args: Vec<OsString>`；无 `--` 时未知尾随参数直接透传，`--` 显式截断并透传其后全部同名标志，未加 `--` 时 `--help` 归 `forge` 自身。
- **退出码与 lint 纪律**：全程经 `main() -> ExitCode` 返回，不调用 `std::process::exit`；`0..=255` 原样经 `u8::try_from` 返回，越界回退 `ExitCode::FAILURE`（`1`），Unix 信号终止在 `1..=127` 内映射 `128 + signal`；仅在 `version.rs::run`（`clippy::print_stdout`）与 `claude.rs` 错误出口（`clippy::print_stderr`）使用带 `reason` 的 `#[expect]`。

## 2. 已确认契约取舍

| 取舍项 | 裁决结论 | 对应正本 |
|---|---|---|
| `forge claude` 自身失败退出码 | 沿用 `2`（与 `main.rs::fail` 及 clap 解析错误一致），来源通过 stderr 区分 | [api-usage.md](api-usage.md) §3.4 |
| `--dir` 空串与 `-` 开头边界 | 全部 fail-closed 报错拒绝（`--dir ""` 判非法目录退出 2；`--dir --foo` 报缺值退出 2） | [api-usage.md](api-usage.md) §3.6、[architecture.md](architecture.md) §3.3 |
| 交付前人工真机抽验留痕 | 抽验 4 项（真实 `claude.cmd` 引号参数、Ctrl+C、注入开关、PATHEXT 回落），留痕落 `.forge/probes/cli-aux-commands/`（不入 git） | [test-strategy.md](test-strategy.md) §5 |
| Unix 侧 e2e 运行面 | 源码同时提供 Windows `.cmd` 与 Unix `sh` 假脚本分支；当前本机仅 Windows，Unix e2e 待 Unix 环境/CI 覆盖，跨平台 `PATH` 分隔符逻辑在单测中锁死 | [test-strategy.md](test-strategy.md) §4–6 |

## 3. 逐条 AC 对齐矩阵（目标 1：辅助子命令 `version` / `claude`）

| # | 验收判据（逐字） | 档位 | 设计落点 | 验证策略与替身（[test-strategy.md](test-strategy.md)） |
|---|---|---|---|---|
| 1 | forge version 打印来自 CARGO_PKG_VERSION 的 semver 版本号并以退出码 0 退出。 | `public-api` | `version.rs::run`（`env!("CARGO_PKG_VERSION")`） | 黑盒运行 `CARGO_BIN_EXE_forge`，断言 stdout 精确匹配且退出 `0` |
| 2 | PATH 解析按运行平台分隔符切分目录（Windows 按分号、Unix 按冒号），非 Windows 平台不依赖 PATHEXT 即可定位可执行文件。 | `function` | `resolve.rs::SearchEnv::new` / `locate` | 单测直接构造 `SearchEnv::new` 注入 `;` / `:` 串，不读真实环境变量 |
| 3 | claude 子命令的参数解析按约定的 --dir、--no-skip-permissions 与尾随透传参数构造子进程 argv，默认前置 --dangerously-skip-permissions（含空参数与元字符原样保留）。 | `function` | `claude.rs::ClaudeArgs` + `build_claude_argv` | 纯函数单测，含 `""` 与 `%`/`&`/`^`/内嵌引号逐元素相等断言 |
| 4 | 传入 --no-skip-permissions 时，构造出的子进程 argv 不含 --dangerously-skip-permissions。 | `function` | `claude.rs::build_claude_argv` | 纯函数单测断言不含注入标志 |
| 5 | claude 子命令启动前经既有 PATH/PATHEXT 解析预检 claude 可执行文件，缺失时向标准错误显式报错并以非零退出码退出。 | `public-api` | `claude.rs::run` → `resolve::locate` | 黑盒 `PATH=[空临时目录]` + 显式 `PATHEXT=.CMD`，断言退出 `2` 且 stderr 非空含 `claude` |
| 6 | 不带 -- 直接跟尾随参数（如 -p hello）时，claude 子命令将尾随参数按原顺序透传给 claude 进程。 | `public-api` | `ClaudeArgs`（`trailing_var_arg` + `allow_hyphen_values`） | 临时假脚本逐行写入 `arg=` 结果文件并断言保序 |
| 7 | 传入 -- 之后的全部用户参数（含与 forge 同名的 --help、--dir、--no-skip-permissions）按原顺序透传给 claude 进程。 | `public-api` | clap `--` 截断消费后落 `claude_args` | 临时假脚本验证同名标志原样进入 `arg=` 列表 |
| 8 | 未加 -- 时，forge claude --help 输出 forge claude 自身的用法说明并以退出码 0 退出，不启动外部 claude 进程。 | `public-api` | clap 默认 help 路由 | `PATH` 放哨兵假脚本，断言退出 `0`、stdout 含用法且哨兵结果文件未创建 |
| 9 | claude 子命令默认向 claude 进程注入 --dangerously-skip-permissions。 | `public-api` | `claude.rs::build_claude_argv` → `Command::args` | 黑盒假脚本断言首个 `arg=` 为 `--dangerously-skip-permissions` |
| 10 | 传入 --no-skip-permissions 时，claude 子命令不向 claude 进程注入 --dangerously-skip-permissions。 | `public-api` | `claude.rs::build_claude_argv` → `Command::args` | 黑盒假脚本断言 `arg=` 不含注入标志 |
| 11 | 传入 --dir <path> 时，claude 子命令以该路径为工作目录启动 claude 进程。 | `public-api` | `claude.rs::validate_dir` + `Command::current_dir` | 黑盒假脚本记录 `cwd=` 并断言等于 `--dir` 目标临时目录 |
| 12 | 未传 --dir 时，claude 子命令在当前工作目录启动 claude 进程。 | `public-api` | `args.dir == None` 不覆盖 `current_dir` | 黑盒显式设子进程 `current_dir(A)`，断言假脚本 `cwd=` 等于 A |
| 13 | 传入的 --dir 路径不存在或不是目录时，claude 子命令向标准错误显式报错并以非零退出码退出，不启动子进程。 | `public-api` | `claude.rs::validate_dir` 早退 | 覆盖不存在路径、普通文件、空串 `""`；哨兵假脚本断言未启动、退出 `2`、stderr 非空 |
| 14 | claude 子命令把子进程 0..=255 范围内的退出码原样返回（超范围或信号终止按约定映射为非零退出码）。 | `public-api` + `function` | `claude.rs::exit_code_from_status`（`u8::try_from`） | e2e 经 `CLAUDE_FAKE_EXIT=42` 断言返回 `42`；function 单测覆盖 `0`/`255`/越界/Unix 信号 |

## 4. 产物清单与核对

- [design.md](design.md)（必出，主会话汇总）
- [api-usage.md](api-usage.md)（必出，`public-api` 档位使用契约，`architect`）
- [architecture.md](architecture.md)（候选，模块结构与机制，`architect`）
- [test-strategy.md](test-strategy.md)（候选，测试分层、替身规格与防假绿门禁，`test-master`）
