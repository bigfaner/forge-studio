# CLI 辅助子命令（version / claude）

> 关联总纲：[forge-studio/spec.md](../forge-studio/spec.md)（已同步修订第 52 行，放行辅助子命令 `version` 与交互式启动器 `claude`）；与 [forge-cli-absorption/spec.md](../forge-cli-absorption/spec.md) 拆离，可独立交付与验收。
> `upgrade` 子命令因发布源依赖节点 12（Windows 打包）且涉及 HTTP/TLS 与运行中二进制自替换机制，按裁决 Q17 延后至节点 12 立项，不在本 Spec 范围。

## 用户旅程

外部使用者为终端开发者，用例图如下：

```mermaid
flowchart LR
    DEV(("开发者")) -->|"查看版本号"| V["forge version"]
    DEV -->|"启动 Claude 会话<br/>（可选 --dir / --no-skip-permissions / 透传参数）"| C["forge claude"]
    C -->|"PATH/PATHEXT 预检并继承 stdio 拉起"| CLAUDE["外部 claude 进程"]
```

**根本需求界定**：在现有 `forge-cli`（已提供 `mcp` 与 `install` 两个子命令）上补齐两个职责纯粹的命令行出口——`version`（查版本）与 `claude`（在当前目录或指定目录启动 Claude Code 会话，默认跳过权限确认且允许关闭）；与 worktree 创建彻底解耦，只管版本输出与会话拉起。

**意图推断**：**enhancement**——不新增产品域，仅在既有 `crates/forge-cli` 入口增加两个薄子命令，并顺手把既有 `resolve.rs` 的 PATH 分隔符补齐跨平台支持；总纲 [forge-studio/spec.md:52](../forge-studio/spec.md#L52) 已同步放行。

## 方案

### 1. 命令契约

```text
forge version
forge claude [--dir <path>] [--no-skip-permissions] [--] [claude 参数...]
```

- **`forge version`**：
  - 版本来源：编译期 `env!("CARGO_PKG_VERSION")`（semver 格式，如 `0.1.0`），向标准输出打印单行版本号，退出码 `0`。
- **`forge claude`**：
  - **参数解析与透传边界**：
    - `forge claude` 自身识别 `--dir <path>`、`--no-skip-permissions` 与 `-h`/`--help`；
    - **无 `--` 尾随透传**：开启 clap 尾随参数透传（`trailing_var_arg` + `allow_hyphen_values`），紧跟在自有选项之后的未知参数及后续全部参数（例如 `forge claude -p "hello"`）按原顺序直接透传给 `claude`；
    - **`--` 显式截断**：遇到 `--` 时立即停止 `forge` 自身选项解析，`--` 之后的全部参数（含与 `forge-cli` 同名的 `--help`、`--dir`、`--no-skip-permissions`）按原顺序原样透传给 `claude`；
    - **帮助归属**：未加 `--` 时，`forge claude --help` 打印 `forge claude` 自身用法说明并以退出码 `0` 退出，不启动外部 `claude`；向 `claude` 传递 `--help` 时使用 `forge claude -- --help`。
  - **目录处理**：传入 `--dir <path>` 时先校验路径存在且为目录；不存在或非目录时向标准错误写明确原因并以非零退出码退出，不启动子进程；缺省时沿用当前工作目录。
  - **可执行文件预检**：启动前复用 `resolve`（跨平台 PATH 解析，Windows 另按 PATHEXT 识别 `.cmd`/`.exe`/`.bat`/`.com` 并忽略 `.ps1`）定位 `claude`；缺失或 Windows 下 `PATHEXT` 无可启动扩展名时向标准错误显式报错并以非零退出码退出，不静默降级。
  - **权限标志注入**：默认在透传参数前前置 `--dangerously-skip-permissions`；传入 `--no-skip-permissions` 时不前置；全程参数数组构造并直起，不经手写 shell 拼接。
  - **交互式前景运行与平台机制**：
    - `claude` 是交互式终端启动器，运行于带控制台的终端会话（不在 `AGENTS.md` 第 6 条「无控制台/桌面父进程」隐藏窗口范畴），子进程继承父进程的 `stdin` / `stdout` / `stderr`（`Stdio::inherit()`），**不设置 `CREATE_NO_WINDOW`**，且**不捕获输出**；
    - Windows 上对定位到的 `.cmd` shim（如 npm 安装的 `claude.cmd`）仍以 `Command::new(&resolved).args(&argv)` 直接启动，由 Rust std 内部完成 BatBadBut 安全转义，不属于手写 `cmd /c` 壳包装；
    - **退出码映射**（遵循本仓 `clippy::exit = "deny"`，由 `main` 返回 `std::process::ExitCode`）：子进程退出码在 `0..=255` 内原样返回；超出 `0..=255`（如 Windows 异常 NTSTATUS）映射为 `ExitCode::FAILURE`（`1`）；Unix 子进程被信号终止（`status.code() == None`）映射为 `128 + signal`（若越界或取不到信号号则回退 `1`）。
  - **职责边界**：绝不创建或修改 worktree、不写数据库、不修改 Claude 配置。

### 2. `resolve.rs` 物理上提与跨平台修复

当前 `crates/forge-cli/src/install/resolve.rs` 已通过 `main.rs:4` 的 `#[path = "install/resolve.rs"] mod resolve;` 挂成顶层模块，但 `SearchEnv::new`（`resolve.rs:53`）硬编码按 `;` 切分 `PATH`，导致 Unix 下 `locate` 失效，且文件顶部注释写成 Windows-only。本 Spec 执行两项收口：

1. 将 `crates/forge-cli/src/install/resolve.rs` **物理移动**至 `crates/forge-cli/src/resolve.rs`，消除 `main.rs:4` 的 `#[path]` 挂载，更新模块顶部文档注释为跨平台口径；
2. 修复 `SearchEnv`：按运行平台分隔符切分 `PATH`（Windows 按 `;` / Unix 按 `:`，或由 `std::env::split_paths` 解析进程 `PATH`），并将 `PATHEXT` 扩展名校验收敛到 `#[cfg(windows)]`（非 Windows 平台不因 `PATHEXT` 缺席或为空而受影响）；`install` 继续使用带 `CREATE_NO_WINDOW` 的捕获式 `spawn_from_process`，`claude` 复用 `SearchEnv` + `locate` 后以前景继承 stdio 方式启动。

## 改动范围

**文件级触点**：
- `crates/forge-cli/src/main.rs`：移除 `#[path]` 改为普通 `mod resolve;`，注册 `Version` 与 `Claude` 子命令分支（遵循 `clippy::print_stdout`/`print_stderr` 带 `reason` 的 `#[expect]` 纪律）
- `crates/forge-cli/src/resolve.rs`（由 `crates/forge-cli/src/install/resolve.rs` 物理移入）：补跨平台 `PATH` 分隔符与 `#[cfg(windows)]` `PATHEXT` 隔离，修正顶部文档注释
- `crates/forge-cli/src/version.rs`（新增）：`version` 子命令实现
- `crates/forge-cli/src/claude.rs`（新增）：`claude` 参数定义、argv 构造纯函数、目录校验、复用 `resolve::locate` 预检、前景透传启动与退出码映射
- `crates/forge-cli/tests/resolve_windows.rs`：随 `resolve.rs` 路径迁移更新导入（如有路径引用）
- `crates/forge-cli/tests/` 下新增 `version` 与 `claude` 黑盒契约测试

**复用核销**：
- `claude` PATH/PATHEXT 预检直接复用上提并补齐跨平台分隔符后的 `crates/forge-cli/src/resolve.rs`（`SearchEnv::from_process` + `locate`），不另造 PATH 查找逻辑；与 `crates/forge-infra/src/ports.rs` 的区别在于 `ports::SystemRunner` 是捕获输出且隐藏窗口的后台执行缝，而 `claude` 需前景交互继承 stdio，故复用 `locate` 而不复用捕获式 `spawn`。
- Rust `forge-cli` 现有 `Cli` 枚举仅含 `Mcp`、`Install`，无任何 `version` 或 `claude` 出口，属净增能力。
- 参照实现（Go `forge-cli`）：`internal/cmd/version.go`、`internal/cmd/claude.go`（Go 原 `claude` 子命令本身独立且同样参数数组直起、恒注入 `--dangerously-skip-permissions`，另有 `worktree start` 单向调用它；本方案差异为新增 `--no-skip-permissions` 与 `--dir`、输出单行纯 semver 版本号、以及 Windows 下显式按 PATHEXT 解析 `.cmd` shim）。

**测试隔离与进程外替身声明**：
- `function` 档单测：
  - `resolve`：`SearchEnv` 在 Windows（`;`）与 Unix（`:`）分隔符下的目录切分与非 Windows 无 `PATHEXT` 定位逻辑；
  - `claude`：参数解析与 argv 构造纯函数（默认前置 `--dangerously-skip-permissions`、`--no-skip-permissions` 关闭注入、无 `--` 尾随透传、`--` 截断同名参数、**以及空字符串参数与 `%`/`&`/`^`/内嵌引号等 cmd 元字符的原样保留**），零子进程。
- `public-api` 档黑盒 e2e 测试（直接运行 `env!("CARGO_BIN_EXE_forge")` 产物二进制，不触碰 `lints/rules/test-no-real-environment.yml` 守卫项）：
  - `version`：调用产物二进制断言 stdout 等于 `CARGO_PKG_VERSION` 且退出码为 `0`。
  - `claude` 假脚本测试：在 `tempfile::tempdir()` 放置**进程外临时假脚本**（Windows 为 `claude.cmd`、Unix 为带可执行位的 `claude`），子进程 `PATH` 仅设为该临时目录（Windows 另显式设 `PATHEXT=.CMD` 消除宿主机环境波动）；假脚本把自身当前工作目录与逐个收到的参数按约定格式写入临时结果文件，并按测试需要返回指定退出码（如 `0`、`42`）。测试覆盖含空格参数、`--foo=bar`、多参数保序、无 `--` 尾随透传、`--` 截断同名标志、`--dir` 切换与缺省沿用（缺省测试显式设置 `forge-cli` 的 `current_dir`），以及 `0..=255` 退出码原样透传。
  - **Windows `.cmd` 替身物理边界豁免声明**：Windows 批处理解释器物理上会丢弃空字符串参数并对 `%`/`&`/`^`/引号做二次解析，因此空参数与 cmd 元字符的透传保真由上述 `function` 层 argv 向量单测承担，不强求假 `.cmd` 脚本断言物理上不可观察的输入（非被测代码缺陷）。
  - `claude` 缺失预检测试：子进程 `PATH` 设为无 `claude` 的空临时目录（Windows 显式设 `PATHEXT=.CMD`），断言非零退出且 stderr 非空并含 `claude` 字样（不 pin 完整错误文案）；说明：`forge-cli` 经 `CARGO_BIN_EXE` 绝对路径启动、假 `.cmd` 经系统 `cmd.exe` 执行，二者均不依赖子进程 `PATH`，无需把 `System32` 放进测试 `PATH`。
  - 绝不调用宿主机真实 `claude` 二进制，不读用户目录环境变量，正式路径零测试开关；不需要 `tests/real_*.rs`。
- **交付前人工真机抽验点**（`public-api` 装配面核对）：Windows 真实终端下经 `forge claude` 启动真实 `claude.cmd` 验证含引号参数与 `Ctrl+C` 退出行为。

## 交付档位

- `function`：跨平台 `PATH` 解析、`claude` 子命令参数解析与 argv 构造纯逻辑（含空参数与元字符保真），白盒单测验证。
- `public-api`：`forge version` 与 `forge claude` 命令行契约（版本输出、帮助归属、目录切换与非法目录拒绝、缺失预检、无 `--` 与带 `--` 透传、权限标志开关、退出码透传），黑盒驱动真实 `forge-cli` 二进制验证。

## Goals 与 AC 全集

### 目标 1：辅助子命令（version / claude）

在 `forge-cli` 提供职责纯粹的 `version` 与 `claude` 两个子命令，上提并补齐跨平台 `resolve` 预检，不耦合 worktree 管理。

- forge version 打印来自 CARGO_PKG_VERSION 的 semver 版本号并以退出码 0 退出。〔public-api〕
- PATH 解析按运行平台分隔符切分目录（Windows 按分号、Unix 按冒号），非 Windows 平台不依赖 PATHEXT 即可定位可执行文件。〔function〕
- claude 子命令的参数解析按约定的 --dir、--no-skip-permissions 与尾随透传参数构造子进程 argv，默认前置 --dangerously-skip-permissions（含空参数与元字符原样保留）。〔function〕
- 传入 --no-skip-permissions 时，构造出的子进程 argv 不含 --dangerously-skip-permissions。〔function〕
- claude 子命令启动前经既有 PATH/PATHEXT 解析预检 claude 可执行文件，缺失时向标准错误显式报错并以非零退出码退出。〔public-api〕
- 不带 -- 直接跟尾随参数（如 -p hello）时，claude 子命令将尾随参数按原顺序透传给 claude 进程。〔public-api〕
- 传入 -- 之后的全部用户参数（含与 forge 同名的 --help、--dir、--no-skip-permissions）按原顺序透传给 claude 进程。〔public-api〕
- 未加 -- 时，forge claude --help 输出 forge claude 自身的用法说明并以退出码 0 退出，不启动外部 claude 进程。〔public-api〕
- claude 子命令默认向 claude 进程注入 --dangerously-skip-permissions。〔public-api〕
- 传入 --no-skip-permissions 时，claude 子命令不向 claude 进程注入 --dangerously-skip-permissions。〔public-api〕
- 传入 --dir <path> 时，claude 子命令以该路径为工作目录启动 claude 进程。〔public-api〕
- 未传 --dir 时，claude 子命令在当前工作目录启动 claude 进程。〔public-api〕
- 传入的 --dir 路径不存在或不是目录时，claude 子命令向标准错误显式报错并以非零退出码退出，不启动子进程。〔public-api〕
- claude 子命令把子进程 0..=255 范围内的退出码原样返回（超范围或信号终止按约定映射为非零退出码）。〔public-api〕
