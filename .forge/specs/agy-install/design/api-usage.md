# CLI 使用契约（public-api）：`forge-cli install --agent agy` 与 `forge-cli agy`

> 面向终端调用方与脚本接入方的完整契约。本文是唯一接入依据：调用方只凭本文即可完成接入与排查。
> 判据来源：[../spec.md](../spec.md) §2.1、§2.2、§2.5、目标 1/2/5/6。结构口径参照 [../../cli-aux-commands/design/api-usage.md](../../cli-aux-commands/design/api-usage.md)（`forge-cli claude` 同构）。

## 1. 命令总览

```text
forge-cli install --agent agy [--scope user|project] [--uninstall]
forge-cli agy [--dir <path>] [--] [agy 参数...]
```

```mermaid
flowchart LR
    CALLER["调用方 / 脚本"] --> I["install --agent agy"]
    I -->|"user"| U["~/.gemini/config 与 ~/.gemini/antigravity-cli"]
    I -->|"project"| P["项目 .agents/"]
    CALLER --> A["forge-cli agy"]
    A -->|"解析自有选项<br/>--dir / --help"| V{"--dir 校验通过?"}
    V -->|"否"| ERR["stderr 报错，非零退出<br/>不启动进程"]
    V -->|"是"| R{"PATH/PATHEXT 上有 agy?"}
    R -->|"无"| ERR2["stderr 报错并提示 agy install<br/>非零退出"]
    R -->|"有"| S["前景启动 agy，原样透传参数<br/>继承 stdio"]
```

## 2. `forge-cli install --agent agy`

### 2.1 自有选项

| 选项 | 取值 | 语义 |
|---|---|---|
| `--agent agy` | 必选 | 选择 Antigravity 宿主；App 与 CLI 读同一套目录，装一次两边生效 |
| `--scope user` | 缺省语义见下 | 用户级：写入 `~/.gemini/config/` 与 `~/.gemini/antigravity-cli/` |
| `--scope project` | — | 项目级：写入 `<项目>/.agents/` |
| `--uninstall` | 布尔开关 | 撤回安装（见 §2.4） |

### 2.2 逐项写入清单

用户级（`~` 指用户目录）：

| # | 绝对路径形态 | 内容要点 |
|---|---|---|
| 1 | `~/.gemini/config/mcp_config.json` | `mcpServers` 下增改 `forge` 键：`command` 为 forge-cli 自身绝对路径，`args` 为 `["mcp"]`，`tools` 为 forge-mcp 工具注册表里每个工具各一条 `{ "eager": true }`（清单取自注册表，不硬编码） |
| 2 | `~/.gemini/config/AGENTS.md` | 信条托管块（带标记）；只动标记之间的内容，标记之外逐字节不变 |
| 3 | `~/.gemini/config/skills/grilling/SKILL.md` | grilling 技能（frontmatter 含 `disable-model-invocation: true`——技能只由用户显式输入 `/grilling` 触发，agent 不主动调用；工具名与能力按 Antigravity 适配表渲染） |
| 4 | `~/.gemini/config/agents/<name>.md` | 六份专家文件（frontmatter 渲染：`subagent: true`、`mainAgent: false`、`model: inherit`、`commandExecutionPolicy: sandbox`，`tools` 为 Antigravity 原生工具名的 YAML 字符串数组） |
| 5 | `~/.gemini/antigravity-cli/settings.json` | `permissions.allow` 增一条 `mcp(forge/*)`；其余键在 JSON 语义上不变 |

项目级（`<项目>` 指项目根）：

| # | 绝对路径形态 | 内容要点 |
|---|---|---|
| 1 | `<项目>/.agents/mcp_config.json` | 同用户级 #1 的 `forge` 键 |
| 2 | `<项目>/.agents/skills/grilling/SKILL.md` | 同用户级 #3 |
| 3 | `<项目>/.agents/agents/<name>.md` | 同用户级 #4 |

明确**不写**的落点（调用方可据此断言副作用边界）：

- 不写 `~/.gemini/AGENTS.md`（App 不读该落点的托管块口径之外内容）。
- 不写 `~/.gemini/skills/` 与 `~/.gemini/antigravity-cli/skills/`（只有 CLI 读，App 不读）。
- 项目级不写项目的 `AGENTS.md`，不写 `settings.json`。
- 不调用 `agy` 命令（直接写文件，无 `agy mcp add`），也不调用 `claude` 命令。

重复安装与冲突行为：

| 场景 | 行为 |
|---|---|
| 托管块已存在 | 标记之间被替换为当前内容（原位替换）；标记之外不变 |
| `mcp_config.json` 已有其它服务条目 | 只增改 `forge` 键，其余条目不动 |
| `mcp_config.json` 已有 `forge` 键 | 覆盖该键（补上 `tools.eager`）——与 Claude Code 侧「跳过并报告」不同 |
| `settings.json` 已有 `mcp(forge/*)` 规则 | 不产生重复条目 |
| 目标目录已有同名专家文件且不含本应用归属标记 | **不覆盖**，并在输出中报出该文件 |

### 2.3 输出与退出码

- **stdout**：逐项写入报告——每个写入对象一行，说明哪个文件、做了什么（写入 / 移除 / 覆盖 `forge` 键等）。
- **stderr**：跳过与失败类报告——专家文件同名冲突（无标记文件被跳过）、以及任何安装失败的原因。正常路径下 stderr 无输出。
- **提示（stdout，随安装输出）**：
  1. **App 侧放行**：提示人需在 Antigravity App 的界面上放行 forge 的 MCP 工具（App 侧权限配置落点官方未给出，CLI 写入的放行规则只覆盖 CLI 侧）。
  2. **同名冲突**：提示全局与项目级同时定义 `forge` 时的冲突——先运行的服务会占住名字；`install` 两级都写会埋下这个冲突。
- **退出码**：全部写入完成且无失败 → `0`；任一失败（见 §2.5）→ 非零退出。Spec 对 install 失败的退出码未 pin 具体数值，脚本判别不应假设固定值，应结合 stderr。

### 2.4 卸载（`--uninstall`）

撤回什么：

- 移除 `mcp_config.json` 里的 `forge` 键，其余服务条目不动。
- 移除 `AGENTS.md` 里的托管块（标记之外的内容不变）。
- 移除技能目录（`skills/grilling/`）。
- 移除带本应用归属标记的专家文件。
- 从 `settings.json` 移除 `mcp(forge/*)` 这一条规则。

保留什么：

- **`settings.json` 保留空的 `permissions.allow` 数组**——宿主启动时会自行归一化重写该文件，这是刻意行为。
- **不带本应用标记的同名专家文件不动**（不是本应用写入的，不碰）。
- 其余键与文件（`mcp_config.json` 的其它服务、`AGENTS.md` 标记外的内容）原样保留。

### 2.5 失败场景与零写入保证

约定：安装失败时向 **stderr** 输出明确原因（说明哪个文件、为何失败），退出码非零；不做静默降级。

三类失败均保证**零写入**——文件保持失败前的原状：

| 场景 | 行为 | 对使用者的含义 |
|---|---|---|
| `settings.json` 不是合法 JSON | 报错且不动该文件 | 你的手写设置不会被破坏；先修好 JSON 再装 |
| 托管块标记不成对（缺开头或结尾标记） | 报错且不动文件 | 无法安全界定「只动标记之间」的边界，宁可整体失败；手工补齐标记后重装 |
| forge-cli 取不到自身绝对路径（`current_exe` 失败） | 报错，不写任何文件 | `forge` 条目的 `command` 需要可执行文件的绝对路径；取不到时不落半成品条目 |

> 零写入保证对使用者是一条硬契约：这三类失败发生后，重跑安装即是完整重试，无需先做清理。

### 2.6 示例

```text
$ forge-cli install --agent agy --scope user
mcp_config.json：forge 键已写入（… 个工具 eager 注册）
AGENTS.md：托管块已写入
skills/grilling/SKILL.md：已写入
agents/<name>.md：六份专家文件已写入
settings.json：permissions.allow 已增 mcp(forge/*)
提示：请在 Antigravity App 界面上放行 forge 的 MCP 工具（CLI 侧已自动放行）
提示：全局与项目级同时定义 forge 时，先运行的服务占住名字；避免两级都装
$ echo $?
0
```

（文案为方向示意，不 pin 逐字；逐项一行、提示两条的形态是契约。）

```sh
# 脚本接入：失败即中止
forge-cli install --agent agy --scope project || { echo "antigravity 安装失败" >&2; exit 1; }
```

## 3. `forge-cli agy`

### 3.1 自有选项

| 选项 | 取值 | 语义 |
|---|---|---|
| `--dir <path>` | 一个路径 | 以该路径为工作目录启动 `agy`；缺省沿用 forge-cli 的当前工作目录 |
| `-h` / `--help` | 布尔 | 打印 `forge-cli agy` 自身用法，退出码 `0`，**不启动 agy** |

### 3.2 透传边界（关键规则）

与 `forge-cli claude` 同构，`forge-cli agy` 只识别上表自有选项，其余一切参数原样透传给外部 `agy`：

1. **无 `--` 尾随透传**：自有选项之后出现的第一个非自有参数（含以 `-` 开头的）即进入透传区，其后全部参数按原顺序透传。
   - `forge-cli agy -p "hello"` → `agy -p hello`
2. **`--` 显式截断**：`forge-cli` 自身遇到 `--` 即停止自有选项解析；`--` 之后的全部参数（含与 forge-cli 同名的 `--help`、`--dir`）按原顺序透传，`--` 本身**不**出现在透传 argv 中。
   - `forge-cli agy -- --help` → `agy --help`（help 交给 `agy`）
   - `forge-cli agy -- --dir /tmp x` → `agy --dir /tmp x`
3. **帮助归属**：未加 `--` 时 `--help` 归 `forge-cli`；要给 `agy` 传 help 必须 `forge-cli agy -- --help`。
4. **参数保真**：透传参数以 argv 向量直传子进程，不经 shell 拼接；空字符串与 `%`、`&`、`^`、内嵌引号等元字符在 argv 层原样保留。
5. **不注入任何权限标志**：构造出的 agy argv 不含 `--dangerously-skip-permissions` 等权限类标志；执行模式完全由 `agy` 自身默认与透传参数决定。这与 `forge-cli claude`（缺省恒前置跳过权限标志）是刻意差异。

### 3.3 目录与可执行文件定位

- `--dir <path>`：启动前校验路径**存在且为目录**；路径不存在、非目录或不可访问时 stderr 报明确原因，非零退出，**不启动进程**。
- 定位 `agy`：**只查 `PATH` 与 `PATHEXT`**（Windows 按 `;` 切分 PATH、按 `PATHEXT` 解析扩展名并忽略 `.ps1`；Unix 按 `:` 切分、按可执行位判定）。
- **找不到时**：stderr 显式报错，非零退出，不启动任何进程；错误输出**提示运行 `agy install`** 把 `agy` 加进 PATH。
- 定位成功后以解析到的真实路径直起子进程，前景继承 stdio，可在终端内正常交互与 `Ctrl+C`。
- `forge-cli agy` 不写数据库、不碰配置。

### 3.4 退出码映射

| 子进程结局 | `forge-cli agy` 退出码 |
|---|---|
| 正常退出，code ∈ `0..=255` | 原样返回 |
| 正常退出，code ∉ `0..=255`（如 Windows NTSTATUS 异常码） | `1` |
| Unix 被信号终止 | `128 + 信号号`；越界或取不到时回退 `1` |
| 子进程启动失败（spawn 错误） | 非零（`2`），stderr 写明原因 |

| forge-cli 自身失败 | 退出码 |
|---|---|
| clap 参数解析错误（`--dir` 缺值等） | `2` |
| `--dir` 不存在或非目录 | `2` |
| `agy` 未在 PATH/PATHEXT 上解析到 | `2` |
| `--help`（forge-cli 侧） | `0` |

> 与 `forge-cli claude` 相同的注意点：子进程退出码 `2` 与 forge-cli 自身失败的 `2` 数值相同，脚本判别须结合 stderr（子进程 stderr 原样透传，forge-cli 自身报错走中文说明）。子进程成功时 forge-cli 不向 stderr 追加内容。

### 3.5 完整示例（入参 → 实际 argv → 退出码）

| 调用 | 子进程 argv | 备注 |
|---|---|---|
| `forge-cli agy` | `agy` | 当前目录，无注入标志 |
| `forge-cli agy --dir D:\work\proj` | `agy`，cwd=`D:\work\proj` | |
| `forge-cli agy -m gemini-3-pro` | `agy -m gemini-3-pro` | 尾随透传 |
| `forge-cli agy --dir /tmp -- -p hi` | `agy -p hi`，cwd=`/tmp` | `--` 截断 |
| `forge-cli agy -- --dir x` | `agy --dir x` | 同名选项透传 |
| `forge-cli agy --help` | （不启动） | forge-cli 用法，退出 0 |
| `forge-cli agy -- --help` | `agy --help` | help 交给 agy |

### 3.6 典型失败场景

| 场景 | stderr 表现（方向示意） | 退出码 |
|---|---|---|
| `--dir /no/such/path` | 指出路径不存在或不是目录 | 2 |
| `--dir` 指向普通文件 | 指出路径存在但不是目录 | 2 |
| PATH 上无 `agy` | 报 `agy` 未在 PATH/PATHEXT 上解析到，**并提示运行 `agy install`** | 2 |
| `--dir` 缺值等参数错误 | clap 用法错误提示 | 2 |
| 子进程非零退出 | 无附加输出（原样透传） | 按映射表 |

### 3.7 脚本接入模板

```sh
forge-cli agy --dir "$PROJECT" --resume
rc=$?
# rc ∈ 0..=255 原样是 agy 的退出码；1 存在越界映射回退的双义，判别看终端输出
```

## 4. 与 `forge-cli claude` 的差异表

| 项 | `forge-cli claude` | `forge-cli agy` |
|---|---|---|
| 透传目标可执行文件名 | `claude` | `agy` |
| 权限标志注入 | 缺省**恒前置** `--dangerously-skip-permissions`；`--no-skip-permissions` 关闭 | **无该自有选项、不注入任何权限标志**，执行模式由 `agy` 自身默认决定 |
| 自有选项集 | `--dir`、`--no-skip-permissions`、`--help` | `--dir`、`--help` |
| 透传边界、`--` 截断、退出码映射、定位口径 | — | 与 claude 启动器完全同构 |

## 5. 与 Claude Code 侧安装（`install --agent claude`）的差异表

| 项 | Claude Code | Antigravity |
|---|---|---|
| MCP 登记 | 经 `claude mcp` 命令登记；重复安装**跳过并报告** | 直接写 `mcp_config.json`；重复安装**覆盖 `forge` 键** |
| 用户级落点 | `~/.claude/CLAUDE.md` 等用户目录 | `~/.gemini/config/` 与 `~/.gemini/antigravity-cli/` |
| 项目级落点 | `.mcp.json` + 项目自有目录 | `<项目>/.agents/` |
| 项目级是否登记 MCP | 写 `.mcp.json` | 写 `.agents/mcp_config.json`（同样登记） |
| 权限放行 | Claude Code 侧无 `mcp(forge/*)` 写入 | 用户级写 `settings.json` 的 `permissions.allow`；项目级不写 |
| 托管块文件 | `CLAUDE.md` | `AGENTS.md` |
| 外部命令依赖 | 需要 PATH 上有 `claude`（用户级） | 不调用任何外部命令，无 `agy` 也可安装 |

## 6. 装完之后能做什么

### Antigravity App（对话里）

- **Forge 工具直接可调**：全部工具以 eager 注册为 `mcp_forge_<tool>`（如 `mcp_forge_forge_dirs`、`mcp_forge_create_spec`），模型直接调用，不经中间转发工具。未放行的工具默认每次询问——按安装提示在 App 界面上放行一次。
- **`/grilling` 技能可用**：访谈产出的 spec 落在 Forge 的 spec 库（与 dsh 同一份存储）；该技能只能由用户输入 `/grilling` 触发，agent 不会自动加载。
- **按名委派六位专家**：主 agent 可按名委派 `architect`、`design-reviewer` 等六位子代理（名字与内置 `self`、`browser`、`research` 不重名）；专家的工具白名单已按 Antigravity 原生名渲染。
- 定制列表里能看到 grilling 技能与六位专家；改动下一条消息生效。

### `agy` CLI

- 安装后 `agy mcp list` 能列出 forge 服务；对话里同样可调 `mcp_forge_<tool>`、用 `/grilling`、按名委派六位专家。
- CLI 侧放行规则已由用户级安装写入 `settings.json`（`mcp(forge/*)`）。

### 当前欠账（使用者须知）

- **agy CLI 真机走通申报欠账**：安装、启动器、专家委派三项在 `agy` 真机上的取证尚未完成（本机网络不通，登录与模型调用无法验证）；启动器的参数解析、定位与退出码映射已用进程外假脚本验证。网络恢复后按同一链路补证。

## 7. 边界与免责说明

1. `forge-cli agy` 不校验透传参数的合法性，透传区内容由外部 `agy` 自行解释。
2. `install` 不安装 grilling 之外的技能、六位之外的专家，不写 hook 配置（hook 归 task-dispatch spec，届时在同一命令上加条目交付，无新子命令）。
3. `settings.json`「其余内容不变」指 JSON 语义等价，不比键序与空白。
4. 本机证据：App 侧链路已走真机判据；agy CLI 侧判据见 §6 欠账。
