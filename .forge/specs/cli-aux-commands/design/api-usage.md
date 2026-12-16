# CLI 使用契约（public-api）：`forge version` 与 `forge claude`

> 面向终端调用方与脚本接入方的完整契约。本文是唯一接入依据：调用方只凭本文即可完成接入与排查。
> 实现结构与代码拆分见 [architecture.md](architecture.md)。

## 1. 命令总览

```text
forge version
forge claude [--dir <path>] [--no-skip-permissions] [--] [claude 参数...]
```

```mermaid
flowchart LR
    CALLER["调用方 / 脚本"] --> V["forge version"]
    CALLER --> C["forge claude"]
    C -->|"自身选项解析<br/>--dir / --no-skip-permissions / --help"| P{"遇到 -- 或未知参数?"}
    P -->|"否"| SELF["按自身选项处理"]
    P -->|"是"| TAIL["其余参数原样进 argv 尾部"]
    SELF & TAIL --> BUILD["构造 claude argv<br/>默认前置 --dangerously-skip-permissions"]
    BUILD --> PRE["resolve 预检 claude 可执行文件"]
    PRE -->|"命中"| SPAWN["前景启动，继承 stdio"]
    PRE -->|"未命中"| ERR["stderr 报错，退出码非零"]
```

## 2. `forge version`

### 契约

| 项 | 约定 |
|---|---|
| 参数 | 无（不接受任何选项；多余参数按 clap 解析错误处理） |
| stdout | 恰好一行 semver 版本号（编译期 `CARGO_PKG_VERSION`，当前 `0.1.0`），结尾换行 |
| stderr | 正常路径无输出 |
| 退出码 | `0` |
| 副作用 | 无（不写文件、不读用户目录、不访问网络） |

### 示例

```text
$ forge version
0.1.0
$ echo $?
0
```

脚本接入：

```sh
FORGE_CLI_VERSION="$(forge version)" || { echo "forge-cli 不可用" >&2; exit 1; }
```

## 3. `forge claude`

### 3.1 自有选项

| 选项 | 取值 | 语义 |
|---|---|---|
| `--dir <path>` | 一个路径 | 以该路径为工作目录启动 `claude`；缺省沿用 `forge-cli` 的当前工作目录 |
| `--no-skip-permissions` | 布尔开关 | 不向 `claude` 前置 `--dangerously-skip-permissions`；缺省时**恒注入**该标志 |
| `-h` / `--help` | 布尔 | 打印 `forge claude` 自身用法，退出码 `0`，**不启动外部 `claude`** |

### 3.2 透传边界（关键规则）

`forge claude` 只识别上表三个自有选项，其余一切参数原样透传给外部 `claude`：

1. **无 `--` 尾随透传**：自有选项之后出现的第一个非自有参数（含 `-p`、`--model` 等以 `-` 开头的参数）即进入透传区，其后**全部**参数按原顺序透传。例如：
   - `forge claude -p "hello"` → `claude --dangerously-skip-permissions -p hello`
2. **`--` 显式截断**：`forge` 自身遇到 `--` 即停止自有选项解析；`--` 之后的全部参数（含与 forge 同名的 `--help`、`--dir`、`--no-skip-permissions`）按原顺序透传，`--` 本身**不**出现在透传 argv 中。例如：
   - `forge claude -- --help` → `claude --dangerously-skip-permissions --help`（help 交给 `claude`）
   - `forge claude -- --dir /tmp x` → `claude --dangerously-skip-permissions --dir /tmp x`
3. **帮助归属**：未加 `--` 时 `--help` 归 `forge-cli`；要给 `claude` 传 help 必须 `forge claude -- --help`。
4. **参数保真**：透传参数以参数数组（argv 向量）直传子进程，不经手写 shell 拼接；空字符串参数与 `%`、`&`、`^`、内嵌引号等元字符在 argv 层原样保留。（Windows 上批处理 shim 的物理限制见 §6.4。）

### 3.3 目录与预检

- `--dir <path>`：启动前校验路径**存在且为目录**；不满足则 stderr 报明确原因，非零退出，不启动子进程。
- 可执行文件预检：启动前按跨平台 PATH 规则定位 `claude`——
  - Windows：按 `;` 切分 `PATH`，按 `PATHEXT`（缺省 `.COM;.EXE;.BAT;.CMD`）解析 `.exe`/`.cmd` 等 shim，忽略 `.ps1`；
  - Unix：按 `:` 切分 `PATH`，直接按可执行位判定，不依赖 `PATHEXT`；
  - 定位失败（含 Windows 下 `PATHEXT` 无可启动扩展名）时 stderr 显式报错，非零退出，不静默降级。
- 定位成功后对解析到的真实路径（含 `.cmd` shim）以 `Command::new(resolved).args(argv)` 直起，由 Rust std 处理 BatBadBut 转义，无手写 `cmd /c` 包装。

### 3.4 运行形态与退出码

- **前景交互**：子进程继承 `stdin`/`stdout`/`stderr`，不捕获输出，不设 `CREATE_NO_WINDOW`；可在终端内正常交互与 `Ctrl+C`。
- **退出码映射**（`forge` 自身永不调用 `std::process::exit`，由 `main` 返回 `std::process::ExitCode`）：

| 子进程结局 | `forge claude` 退出码 |
|---|---|
| 正常退出，code ∈ `0..=255` | 原样返回 |
| 正常退出，code ∉ `0..=255`（如 Windows NTSTATUS 异常码） | `1`（`ExitCode::FAILURE`） |
| Unix 被信号终止 | `128 + 信号号`；信号号越界或取不到时回退 `1` |

| forge 自身失败 | 退出码 |
|---|---|
| clap 参数解析错误（如 `--dir` 缺值、未知自有选项出现在选项区） | `2`（clap 默认） |
| `--dir` 不存在或非目录 | `2` |
| `claude` 未找到 / PATHEXT 无可启动扩展名 | `2` |
| `--help`（forge-cli 侧） | `0` |

> 注意：子进程退出码 `2` 与 forge 自身失败的 `2` 数值相同，脚本判别须结合 stderr（子进程的 stderr 原样透传，forge 自身报错也走 stderr 且以中文说明 + 失败对象命名开头）。子进程成功（退出码 0）时 forge 不向 stderr 追加任何内容。

### 3.5 完整示例（入参 → 实际 argv → 退出码）

| 调用 | 子进程 argv | 备注 |
|---|---|---|
| `forge claude` | `claude --dangerously-skip-permissions` | 当前目录，恒注入 |
| `forge claude --dir D:\work\proj` | `claude --dangerously-skip-permissions`，cwd=`D:\work\proj` | |
| `forge claude --no-skip-permissions` | `claude` | 不注入 |
| `forge claude -p "hello world"` | `claude --dangerously-skip-permissions -p "hello world"` | 无 `--` 尾随透传 |
| `forge claude --dir /tmp -- -p hi` | `claude --dangerously-skip-permissions -p hi`，cwd=`/tmp` | `--` 截断 |
| `forge claude -- --dir x` | `claude --dangerously-skip-permissions --dir x` | 同名选项透传 |
| `forge claude --help` | （不启动） | forge 用法，退出 0 |
| `forge claude -- --help` | `claude --dangerously-skip-permissions --help` | help 交给 claude |

### 3.6 典型失败场景与报错约定

约定：forge 自身失败时向 **stderr** 输出一行明确原因（说明「哪个对象、为何失败」），退出码非零；不做静默降级。

| 场景 | stderr 表现（示意，不 pin 完整文案） | 退出码 |
|---|---|---|
| `--dir /no/such/path` | 指出路径不存在或不是目录 | 2 |
| PATH 上无 `claude` | 报 `claude` 未在 PATH/PATHEXT 上解析到 | 2 |
| Windows `PATHEXT` 只含 `.ps1` 等不可启动扩展名 | 报 `PATHEXT` 无可启动扩展名并给出口径 | 2 |
| `--dir` 缺值 / 未知自有选项（未加 `--`） | clap 用法错误提示 | 2 |
| 子进程非零退出 | 无附加输出（子进程输出原样透传） | 按映射表 |

### 3.7 脚本接入模板

```sh
# 带权限确认地在指定目录启动
forge claude --dir "$PROJECT" --no-skip-permissions
rc=$?
# rc ∈ 0..=255 原样是 claude 的退出码；1 也可能是越界/信号映射回退值，判别看终端输出
```

Windows 批处理：

```bat
forge claude --dir C:\work -- --help
if errorlevel 1 echo claude 调用失败
```

## 4. 平台差异速查

| 项 | Windows | Unix |
|---|---|---|
| `PATH` 分隔符 | `;` | `:` |
| 可执行判定 | `PATHEXT`（`.com/.exe/.bat/.cmd`，忽略 `.ps1`） | 可执行位 |
| `.cmd` shim 启动 | `Command::new(resolved.cmd)` 直起（std 内部转义） | 不适用 |
| 信号退出码 | 不出现（NTSTATUS 越界映射为 `1`） | `128 + 信号号` |

## 5. 与其它子命令的关系

- `version`、`claude` 与 `install`、`mcp` 互相独立，不耦合 worktree 管理、数据库与 Claude 配置。
- `forge claude` 对 `claude` 的注入标志仅 `--dangerously-skip-permissions` 前置一项；其余全部由透传参数决定。

## 6. 边界与免责说明

1. `forge-cli` 不校验透传参数的合法性，透传区内容由外部 `claude` 自行解释。
2. Windows 批处理解释器的物理限制：空字符串参数会被 `.cmd` shim 丢弃，`%`/`&`/`^`/引号经 cmd 二次解析后可能与 argv 层不同——该层失真属于 cmd.exe 物理行为，非 forge-cli 缺陷；argv 层保真由单元测试保证。
3. 交互式使用要求带控制台的终端会话；在无控制台的桌面父进程（隐藏窗口范畴，见 AGENTS.md 第 6 条）下启动不属本命令支持形态。
4. 退出码 `1` 存在双义（子进程真实返回 1 / 越界映射回退 1），脚本侧不应依赖 `1` 的语义。
