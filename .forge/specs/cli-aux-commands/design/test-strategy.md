# 测试策略：CLI 辅助子命令（version / claude）

> Spec：[cli-aux-commands/spec.md](../spec.md)（已批准，1 Goal / 14 AC，交付档位 `function` + `public-api`）。
> 本文档只定策略：分层选型、AC 验证矩阵、进程外替身规格、防假绿门禁；不产出测试脚本，不执行测试。

## 0. 被测面与依赖事实（只读侦查结论）

- `crates/forge-cli/src/install/resolve.rs`：现有 `SearchEnv::new`（L51-61）硬编码 `split(';')`，`parse_extensions`（L64-90）与 `find_in_dir`（L105-120）按 PATHEXT 解析，`locate`（L124-149）已含 `#[cfg(not(windows))]` 分支但受分隔符缺陷拖累。Spec 收口后物理上提到 `src/resolve.rs`，`main.rs` 改普通 `mod resolve;`。
- `crates/forge-cli/src/version.rs`、`crates/forge-cli/src/claude.rs`：新增，其中 argv 构造、目录校验、退出码映射须为**纯函数**（这是本策略全部 function 层单测的注入缝前提）。
- 既有 `crates/forge-cli/tests/resolve_windows.rs` 用 `#[path = "../src/install/resolve.rs"]` 挂载，迁移后需同步改为 `#[path = "../src/resolve.rs"]` 或直接引用 crate 公开测试入口（视可见性设计，见 §5 取舍确认）。
- lint 守卫：`lints/rules/test-no-real-environment.yml`（scope `crates/*/tests/**/*.rs`）与 `test-unit-no-real-environment.yml`（scope `crates/*/src/**/*.rs`）——禁生产缝标识符、禁读 `FORGE_HOME/DSH_HOME/APPDATA/HOME/USERPROFILE` 等真实环境变量。

## 1. 分层选型总览

判据从装配位置出发：argv 构造/退出码映射/PATH 切分全部是**测试进程内可直接触达的纯逻辑**，归 `function` 白盒单测；`version`/`claude` 的命令行契约（含真实 clap 解析、真实 spawn 链、退出码、stdio）只有在**产物二进制装配后**才存在，归 `public-api` 黑盒 e2e。无集成层：本 Spec 没有需要进程内组装的跨模块契约——`claude` 对 `resolve::locate` 是同 crate 函数调用，e2e 经真实装配链天然覆盖；强行加集成层属越级，不设。

```mermaid
flowchart LR
    A["function 白盒单测<br/>resolve 分隔符 / claude argv 纯函数<br/>测试进程内，零子进程"] -->|"覆盖不了的：真实 clap 解析 + spawn 链"| B["public-api 黑盒 e2e<br/>CARGO_BIN_EXE 驱动产物二进制<br/>进程外假 claude 脚本"]
    B -->|"物理不可观察的：<br/>cmd.exe 二次解析丢弃空参数/元字符"| C["人工真机抽验<br/>真实 claude.cmd + Ctrl+C"]
    C -.->|"豁免理由回填"| B
```

**预算配比**：

- function 单测：改动面 = 执行面（`resolve.rs`、`claude.rs`），全部进提交门禁（`cargo test --lib` 快层），预算主力，约 25-30 个用例。
- public-api e2e：全量仅属回归面收口（两个子命令即本 Spec 全部交付），用例数压在 12-15 个，每次 `cargo test` 均跑（spawn 一个假脚本秒级，成本可接受，无需拆分 CI 轮次）。
- 人工真机抽验：仅交付前一次，不进任何自动化轮次。

## 2. 14 条 AC 验证矩阵

「可红断言（撤哪行必红）」以 Spec 收口后的目标实现为锚点；实现落位后由作者把行号补齐。

| # | AC（缩写） | 层 | 被测入口 | 构造输入 | 可红断言（撤哪行必红） |
|---|---|---|---|---|---|
| 1 | version 打印 semver、退出码 0 | e2e | `forge version`（黑盒） | 无参数，捕获 stdout+exit | 撤 `version.rs` 中 `println!("{}", env!("CARGO_PKG_VERSION"))` 或退出 `ExitCode::SUCCESS` → stdout/退出码断言红 |
| 2 | PATH 按平台分隔符切分；Unix 无 PATHEXT 可定位 | function | `resolve::SearchEnv::new` + `locate` | `"a:b"`（Unix）/`"a;b"`（Windows）构造 | 撤 `SearchEnv::new` 中按 `cfg` 选分隔符（恢复恒 `split(';')`）→ Unix 用例红；撤 `locate` 的 `#[cfg(not(windows))]` 无 PATHEXT 分支 → Unix 用例红 |
| 3 | argv 构造默认前置注入 + 空参数/元字符原样保留 | function | `claude::build_claude_argv`（纯函数） | `["--dir", d, "-p", "", "100%&x", "a^b", "\"q\""]` | 撤 `build_claude_argv` 中前置 `--dangerously-skip-permissions` 的 push → 注入断言红；撤参数原序拷贝循环（或加任何过滤/转义）→ 元字符/空串相等断言红 |
| 4 | `--no-skip-permissions` 不注入 | function | `claude::build_claude_argv` | 带 `--no-skip-permissions` 的解析结果 | 撤 `build_claude_argv` 中按该标志跳过注入的条件分支 → argv 含禁注入项 → 红 |
| 5 | 缺失预检：stderr 显式报错、非零退出 | e2e | `forge claude`（PATH 空） | 子进程 PATH=空临时目录 | 撤 `claude.rs` 中 `locate` 返回 `None` 时的报错+早退分支 → 进程零退出或 stderr 空 → 红 |
| 6 | 无 `--` 尾随透传保序 | e2e | `forge claude -p hello --foo=bar` | 假脚本记录参数 | 撤 clap `trailing_var_arg`/`allow_hyphen_values` 声明 → 解析报错或参数丢失 → 红；撤 argv 透传段 → 结果文件缺行红 |
| 7 | `--` 截断（含同名 `--help`/`--dir`/`--no-skip-permissions` 透传） | e2e | `forge claude -- --dir x --help --no-skip-permissions` | 假脚本记录参数 | 撤 clap `--` 截断处理（或自实现过滤逻辑）→ 同名参数被自身选项吞掉 → 结果文件缺 `--dir`/`--help` 行红 |
| 8 | `claude --help` 输出自身用法、退出 0、不启动外部进程 | e2e | `forge claude --help`（PATH 上有假脚本作哨兵） | PATH 含假脚本 + 哨兵结果文件 | 撤 clap help 自动行为（`disable_help_flag` 误开）→ `--help` 被透传、哨兵文件被写 → 红；退出行断言红于退出码变化 |
| 9 | 默认注入 `--dangerously-skip-permissions`（黑盒观察面） | e2e | `forge claude -p hi` | 假脚本记录参数 | 撤注入 push（同 AC3）→ 结果文件首行非注入标志 → 红；e2e 与 function 双层同守，e2e 防纯函数与真实 clap 解析脱节 |
| 10 | `--no-skip-permissions` 黑盒不注入 | e2e | `forge claude --no-skip-permissions -p hi` | 假脚本记录参数 | 同 AC4 撤点 + e2e 结果文件含注入行 → 红 |
| 11 | `--dir` 以该路径为 cwd 启动 | e2e | `forge claude --dir <tmp>` | 假脚本记录 cwd | 撤 `Command::current_dir(...)` 调用 → 假脚本记录的 cwd ≠ tmp → 红 |
| 12 | 缺省 `--dir` 沿用当前工作目录 | e2e | `forge claude` + 显式 `current_dir(<A>)` | 假脚本记录 cwd | 撤缺省分支（current_dir 不设或误设）→ 记录 cwd ≠ A → 红 |
| 13 | 非法 `--dir`：stderr 报错、非零退出、不启动子进程 | e2e | `forge claude --dir <不存在路径>`（PATH 上有假脚本作哨兵） | 哨兵结果文件 | 撤目录校验早退分支 → 子进程被启动（哨兵文件被写）或退出码为 0 → 红 |
| 14 | 退出码 0..=255 原样透传（超范围/信号按约定映射） | e2e + function | e2e：假脚本返回 42；function：`claude::map_exit_code` 纯函数 | e2e 设 `CLAUDE_FAKE_EXIT=42`；function 直接喂 `Some(42)`/`Some(300)`/`None` | e2e：撤 `main` 的子进程退出码返回分支 → 退出码恒 0/1 → 红；function：撤 NTSTATUS→FAILURE 与信号 `128+signal` 映射 → 边界用例红 |

**覆盖声明（放弃覆盖处留痕）**：

- e2e 不覆盖 Unix 信号终止映射（无法在 Windows CI 观察且假脚本不能被真实信号终止于 Windows）——由 function 层 `map_exit_code` 单测以 `None` 输入覆盖，豁免理由：物理不可观察。
- e2e 不覆盖超范围退出码（Windows `exit /b` 只能表达 0..=32767 且 0..=255 之外的值经 `cmd.exe` 已变形）——由 function 层单测覆盖，豁免理由：假脚本物理无法稳定产出超范围码。
- 不写 `real_*.rs`：本 Spec 无需触达真实数据库/生产环境，全部替身均进程外自建。

## 3. function 层单测：注入缝与边界用例清单

### 3.1 注入缝声明

| 缝 | 形态 | 替身落点 |
|---|---|---|
| argv 构造 | 纯函数 `build_claude_argv(parsed_args) -> Vec<OsString/String>` | 无外部依赖，测试进程内直调；要求实现侧把解析结果与构造分离（解析归 clap，构造归纯函数）——这是 Spec 改动范围已声明的「argv 构造纯函数」，无需新增 trait |
| 目录校验 | 纯函数或 `path.is_dir()` 直调 | 用 `tempfile` 临时目录构造存在/不存在/是文件三种输入，进程内完成，不触真实用户目录 |
| 退出码映射 | 纯函数 `map_exit_code(Option<i32>, signal: Option<i32>) -> u8` | 直调，零环境依赖 |
| `SearchEnv` | 既有 `SearchEnv::new(path: &str, pathext: &str)` 显式注入构造器 | 测试进程内传入字符串；**不**用 `from_process()` 读进程环境（除既有 `spawn_from_process` 缺失用例，其输入是机器无关的不存在程序名） |

钉死一条纪律：function 单测**零 `env::var/var_os` 调用、零子进程**——既是测试稳定性要求，也直接满足 `test-unit-no-real-environment.yml` 守卫。

### 3.2 `resolve.rs` 边界用例清单

既有 `resolve_windows.rs` 全部保留并随迁移改挂载点；新增跨平台用例：

1. Windows（`#[cfg(windows)]`）：`SearchEnv::new("a;b", ...)` 切出两目录，`:` 不作分隔符（`"a:b"` 视为单目录名，断言不被劈开）。
2. Unix（`#[cfg(unix)]`）：`SearchEnv::new("a:b", ...)` 切出两目录，`;` 视为目录名组成部分；`locate("claude", ...)` 在无任何 PATHEXT 概念下经可执行位命中——撤 L37 `split(';')` 的平台分支即红（AC2）。
3. 双平台：空 PATH 段（`"a;;b"` / `"a::b"`）被过滤不产生空目录项。
4. 双平台：`PATH` 缺席（空串）时 `SearchEnv::new` 不报错、`locate` 返回 `None`。
5. Windows 保留项：PATHEXT 非空但无可启动扩展名显式报错、空 PATHEXT 回落出厂缺省序、`.ps1` 永不解析（既有用例已盖，迁移后必须原样存活，作为结构守卫）。
6. Unix：带相对路径分量（`./claude`）与显式绝对路径的 `locate` 行为（显式路径存在即可执行即命中）。

### 3.3 `claude.rs` 边界用例清单（argv 保真为主战场）

argv 构造纯函数边界：

1. 默认：`[p, args...]` → 输出 `[p, "--dangerously-skip-permissions", args...]`，前插不改变尾随顺序。
2. `--no-skip-permissions`：输出不含注入项。
3. 空字符串参数 `" "` 与 `""` 原样保留在 argv 中（撤过滤逻辑即红——AC3）。
4. cmd 元字符逐个保真：`%VAR%`、`a&b`、`x^y`、`"内嵌引号"`、`|`、`<`、`>`——断言逐元素相等（不是拼接后字符串相等），保真即「argv 向量元素 bit 级不变」。
5. 无 `--` 尾随透传：`-p hello --foo=bar` 保序（function 层已盖，e2e 再观察一次防 clap 装配脱节）。
6. `--` 截断：`--help --dir x --no-skip-permissions` 在 `--` 后全部进入透传段，不触发自身选项语义。
7. 全空 argv（仅 `forge claude`）：输出恰为 `[claude, --dangerously-skip-permissions]`。
8. 目录校验：存在目录 OK；存在文件 → 拒；不存在 → 拒；空串/相对路径 `.` → 沿用缺省分支口径（以 Spec「缺省时沿用当前工作目录」为准，`--dir ""` 视为非法输入，取舍见 §5）。
9. 退出码映射：`Some(0)`→0、`Some(255)`→255、`Some(42)`→42、`Some(256)`/负值（Windows NTSTATUS 语义）→1、`None`+signal→`128+signal`、`None` 无 signal → 1。

## 4. public-api 黑盒 e2e：进程外替身规格

### 4.1 驱动方式

所有 e2e 用 `env!("CARGO_BIN_EXE_forge")` 取产物二进制绝对路径 `Command::new(bin)` 启动。forge-cli 经绝对路径启动、假 `.cmd` 经 Rust std 内部（BatBadBut 安全路径）由系统 `cmd.exe` 执行——两者都不依赖子进程 `PATH` 上的任何条目，因此测试子进程 `PATH` 可以是**仅含临时目录的干净 PATH**。

### 4.2 假脚本替身（capture + exit 双职责）

**Windows `claude.cmd`**（写入 `tempfile::tempdir()`，CRLF 行尾）：

```bat
@echo off
>> "%RESULT_FILE%" echo cwd=%CD%
:loop
if "%~1"=="" goto done
>> "%RESULT_FILE%" echo arg=%~1
shift
goto loop
:done
exit /b %CLAUDE_FAKE_EXIT%
```

**Unix `claude`**（写入临时目录并 `set_permissions(0o755)`）：

```sh
#!/bin/sh
printf 'cwd=%s\n' "$(pwd)" >> "$RESULT_FILE"
for a in "$@"; do
  printf 'arg=%s\n' "$a" >> "$RESULT_FILE"
done
exit "${CLAUDE_FAKE_EXIT:-0}"
```

捕获约定：结果文件每行 `cwd=<工作目录>` 或 `arg=<单参数>`，逐行保序；退出码经环境变量 `CLAUDE_FAKE_EXIT` 注入（测试按需设 `0`/`42`），缺省 0。**结果文件路径与退出码全部经子进程环境变量传递，不落任何固定路径，不读真实环境变量**（满足 `test-no-real-environment.yml`）。

### 4.3 子进程环境构造清单

| 测试族 | `PATH` | `PATHEXT`（Windows） | `current_dir` | 其他 |
|---|---|---|---|---|
| 假脚本透传/注入/退出码族 | 仅临时目录（含假脚本） | 显式 `.CMD`（消除宿主机 PATHEXT 波动） | 缺省族显式设为目录 A（AC12）；`--dir` 族不设 | 必设 `RESULT_FILE`、按需 `CLAUDE_FAKE_EXIT` |
| 缺失预检族 | 仅空临时目录（无 claude） | 显式 `.CMD` | 任意 | 同上；断言非零退出 + stderr 非空且含 `claude`（不 pin 完整文案） |
| `--dir` 有效族 | 仅临时目录 | `.CMD` | 任意；`--dir` 指向第二个临时目录 | 假脚本记录 cwd 应等于第二目录 |
| `--dir` 非法族 | 仅临时目录（假脚本作哨兵） | `.CMD` | 任意 | 断言哨兵结果文件**未被创建**（AC13 不启动子进程） |
| `--help` 归属族 | 仅临时目录（假脚本作哨兵） | `.CMD` | 任意 | 同上哨兵法断言未拉起外部进程 + 退出码 0 |

Windows 保真守卫：`Command` 用 `.envs(...)` 增量构造时必须显式 `env_clear()` 后重建最小环境，再补 `SystemRoot`/`SystemDrive`/`COMSPEC`（`cmd.exe` 缺 `SystemRoot` 会直接失败，属假红源，不属生产环境依赖——这三个变量是系统内部变量而非用户环境变量，不触 lint 守卫）。Unix 侧最小环境补 `HOME=<临时目录>` 以防假脚本内工具回退到真实用户目录。

### 4.4 e2e 用例族 → AC 对应

- version 族：AC1（stdout 逐字节等于 `env!("CARGO_PKG_VERSION")` 编译期同源值 + 退出 0）。
- 假脚本族：AC6/7/9/10/11/12/14（42）。
- 缺失预检族：AC5。
- `--dir` 族：AC11/12/13。
- help 归属族：AC8。

### 4.5 为何不触碰两条 lint 规则

- `test-no-real-environment.yml` 的守卫项是：真实数据目录字符串、`SystemProbe/SystemRunner/FsCanonicalize/SystemClock` 生产缝标识符、读 `FORGE_HOME/DSH_HOME/APPDATA/HOME/USERPROFILE`。本策略的 e2e 替身全部为 `tempfile` 临时目录 + 自设环境变量（`RESULT_FILE`/`CLAUDE_FAKE_EXIT`/干净 `PATH`），天然零命中；假脚本经测试自设的 `RESULT_FILE` 写临时区，不触真实库。**规则无需改动即天然合规，也不应为其放宽**——放宽守卫反而是本策略要防的口子。
- `test-unit-no-real-environment.yml` scope 在 `src/**` 的 `#[cfg(test)]` 模块：function 单测的注入缝是显式参数构造器（`SearchEnv::new`、argv 纯函数），零 `env::var` 直读，天然合规。
- 结论：两条规则原样保留，本 Spec 的测试设计以「合规为默认形态」而非「豁免为代价」——这也是防假绿门禁的一部分：若未来测试代码需要读真实环境变量才能通过，说明替身设计已破，lint 应当拦下。

### 4.6 防假绿门禁

1. 哨兵文件法：凡断言「不启动子进程」的用例（AC8/13），PATH 上必须存在假脚本，以结果文件未创建为证据——没有哨兵的「不启动」断言不可红（外部进程本来就不存在时断言空真）。
2. 退出码断言必须双向：AC14 至少含 `CLAUDE_FAKE_EXIT=42`（非 0 非 1）用例——只断言「非零」会放过映射吞码的假绿。
3. 参数捕获逐行断言：禁止对 `%*` 拼接串做 `contains` 断言（Windows 回显自动加引号会造成脆弱假绿/假红），只认逐 `arg=` 行。
4. e2e 与 function 双层重复覆盖 AC3/4 ↔ AC9/10：故意的——防止纯函数单测绿而真实 clap 装配红（分层不降级，但契约面双层守卫）。

## 5. Windows `.cmd` 物理边界豁免矩阵

Windows 批处理解释器（`cmd.exe`）在 Rust std 转义之后仍会做一次自身解析，以下输入物理上不可能经假 `.cmd` 观察到原样到达：

| 输入形态 | `cmd.exe` 物理行为 | 豁免决定 | 承担层 |
|---|---|---|---|
| 空字符串参数 `""` | 批处理 `%1` 展开后丢弃空参数 | e2e 不断言其到达 | function（argv 向量相等断言） |
| `%VAR%` | 被 `cmd.exe` 二次展开/吞掉 | e2e 不断言字面量到达 | function |
| `&` `^` `|` `<` `>` | 触发二次解析或需 std 转义配合，行为非确定性 | e2e 不断言字面量到达 | function |
| 内嵌引号 `a"b` | BatBadBut 转义后 `cmd.exe` 侧形态改变 | e2e 只断言进程被拉起且退出码/计数合理 | function（bit 级 argv）+ 人工真机抽验 |
| 带空格参数、`--foo=bar`、保序多参 | 可被 `%~1` 逐参还原 | **不豁免**，e2e 逐行断言 | e2e |

豁免原则：**豁免的是观察物理边界，不是被测代码缺陷**——argv 向量在 Rust 侧的保真由 function 层全量断言承担；凡 `cmd.exe` 能保真的形态（空格、等号、顺序），e2e 必须断言。此豁免矩阵与 Spec L76 声明一致。

**交付前人工真机抽验清单**（`public-api` 装配面核对，一次性，留走查记录）：

1. Windows 真实终端（Windows Terminal / cmd，非测试进程）经 `forge claude` 启动**真实** `claude.cmd`，传含引号参数（如 `-p "你好 世界"`），确认 Claude 会话收到完整参数。
2. 会话中 `Ctrl+C` 中断：确认 `forge-cli` 进程随子进程终止、退出码非零且无挂起残壳。
3. 确认默认注入生效（真实会话不弹权限确认），`--no-skip-permissions` 后弹确认。
4. 真机 `echo %PATHEXT%` 非默认机器（若有）抽验一次 PATHEXT 缺省序回落路径。

## 6. 需向用户确认的测试取舍

1. **`resolve_windows.rs` 迁移后的挂载方式**：改 `#[path = "../src/resolve.rs"]`（零改动存活）或把 `resolve` 模块经 `#[cfg(test)]` 可见性导出供 tests 引用（更常规但动 src）。默认按前者执行，除非 src 侧希望顺手清理 `#[path]` 风格。
2. **`--dir ""`（空字符串路径）口径**：本策略按「非法输入报错」设计用例；若实现侧把空串归为「缺省沿用 cwd」，AC13 的空串用例改为正向用例——需实现方落位后回签一次。
3. **Windows e2e 是否在非 Windows CI 跳过**：假 `.cmd` 用例 `#[cfg(windows)]` 隔离、假 sh 脚本用例 `#[cfg(unix)]` 隔离；若项目 CI 只有 Windows runner，Unix 分支用例将处于永不执行状态——需确认是否有 Unix CI 轮次，否则 Unix e2e 覆盖声明降级为「本地验证」，豁免理由：CI 装配面缺失。
4. **人工真机抽验的执行人**：按 Spec L79 属交付前人工项，本岗位只定清单不执行——需主会话指定执行人与留痕位置（建议走查记录入 `.forge` 过程文档，不入 git）。
