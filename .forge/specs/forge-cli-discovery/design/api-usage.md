# CLI 使用契约（public-api）：`forge install` / `forge uninstall`

> 面向终端调用方与脚本接入方。本文是唯一接入依据：调用方只凭本文即可完成接入与排查；实现结构见 [architecture.md](architecture.md)。
> 范围：MCP 登记的 `command` / `env.FORGE_HOME` 取值、各宿主落点形态、失败分支与 Claude 用户级手工命令。技能、专家、托管块与 hooks 的落点不在本文展开，见 `.forge/docs/guide.md` 第六节。

## 1. 命令总览

```text
forge install   --agent <claude|agy|codex> [--scope <user|project>]
forge uninstall --agent <claude|agy|codex> [--scope <user|project>]
```

```mermaid
flowchart LR
    RUN["forge install"] --> ROOT["discover_forge_home<br/>FORGE_HOME → DSH_HOME/forge → AppData → ~/.dsh/forge"]
    RUN --> EXE["current_exe()<br/>进程自身的绝对路径"]
    ROOT -->|"root"| ENV["env.FORGE_HOME = root"]
    EXE -->|"command"| CFG["宿主 MCP 配置"]
    ENV --> CFG
    CFG --> C1["Codex config.toml"]
    CFG --> C2["Claude 项目级 .mcp.json"]
    CFG --> C3["Antigravity mcp_config.json"]
    CFG --> C4["claude mcp add … -e FORGE_HOME=root"]
```

## 2. 契约

| 项 | 约定 |
|---|---|
| `--agent` | 必填，只接受 `claude`、`agy`（Antigravity 缩写）、`codex`；其余值按 clap 解析错误退出 |
| `--scope` | `user`（缺省）或 `project` |
| 退出码 | `0` 成功；`2` 一切失败（参数错误、根发现失败、写入失败、外部命令失败） |
| stdout | 每个落点一行报告（写入 / 移除 / 补写）与宿主提示行 |
| stderr | 跳过 / 无条目的报告行；失败时最后一行 `install failed: <原因>` |
| 执行顺序 | 先发现 forge 根 → MCP 登记最先 → 托管块 → 技能 → 专家档案；MCP 登记失败时任何文件尚未写入 |
| 首次副作用 | `discover_forge_home` 的既有回退：前三级所指路径下**没有** `db/forge/forge.db` 时回落 `~/.dsh/forge` 并新建 `db/forge/` 目录（不开库、不迁移）。`install` 与 `uninstall` 此后都会触发这一步 |
| `uninstall` | 同样先发现 forge 根；整条移除 `forge` 条目（含 `env`），不读条目内容 |

## 3. 两个写入值的来源（关键规则）

| 字段 | 取值 | 不受什么影响 |
|---|---|---|
| `command` | 运行 `forge` 的进程自身可执行文件绝对路径（`current_exe()`） | 不读 `studio-settings.json` 的 `forge_cli_path`；不看 `FORGE_CLI_PATH`；不走 Studio 的五级解析器 |
| `env.FORGE_HOME` | `discover_forge_home` 返回的根（四级顺序见 `.forge/docs/guide.md` 第八节，只在该路径下已有库时命中，否则回落 `~/.dsh/forge`） | 不受当前工作目录影响；与 Studio 的 `studio.forge_root` 用同一函数、同一环境变量，所以同机同环境下二者写出的根一致 |
| `args` | `["mcp"]` | — |
| 重复策略 | 宿主默认（`duplicate_override = None`）；Studio 集成总览的显式「更新」与含待更新行的「整体安装」传 `Overwrite` | 不影响 `command` / `env` 取值 |

三条推论：

1. 设置页把 Forge CLI 路径指到别处，或设了 `FORGE_CLI_PATH`，`forge install` 写进宿主的 `command` 仍是这个 `forge` 自己——**谁执行 install，谁被登记**。
2. `current_exe()` 失败（极少数平台 / 容器环境）直接报 `install failed: 安装写入失败：…`，不回退到解析器。
3. 宿主拉起的 `forge mcp` 以条目 `env` 里的 `FORGE_HOME` 为准（覆盖宿主进程继承的同名变量），与 Studio 看同一个库。

## 4. 各宿主落点与形态

| 宿主 × 范围 | 落点 | 形态 |
|---|---|---|
| `codex` × `user` | `~/.codex/config.toml` | TOML 表 `[mcp_servers.forge]` + 子表 `[mcp_servers.forge.env]` |
| `codex` × `project` | `<project>/.codex/config.toml` | 同上 |
| `claude` × `user` | Claude MCP 注册表（无文件） | `claude mcp add --scope user forge -e FORGE_HOME=<forge 根> -- <exe> mcp` |
| `claude` × `project` | `<project>/.mcp.json` | JSON `mcpServers.forge` 对象，`env` 为对象 |
| `agy` × `user` | `~/.gemini/config/mcp_config.json` | JSON，同上，另含 `tools` 清单 |
| `agy` × `project` | `<project>/.agents/mcp_config.json` | 同上 |

Codex（`config.toml`）：

```toml
[mcp_servers.forge]
command = '<exe 绝对路径>'
args = ["mcp"]
default_tools_approval_mode = "approve"

[mcp_servers.forge.env]
FORGE_HOME = "<forge 根>"
```

Claude 项目级与 Antigravity（`.mcp.json` / `mcp_config.json`）：

```json
{
  "mcpServers": {
    "forge": {
      "command": "<exe 绝对路径>",
      "args": ["mcp"],
      "env": { "FORGE_HOME": "<forge 根>" }
    }
  }
}
```

- 文件里只增改 `forge` 这一个条目（及其 `env` 子对象 / 子表），其它服务、顶层键、注释保持原样。
- 文本形态不是契约：TOML 字符串按内容可能是 `"…"` 或 `'…'`，JSON 键序随构建变化。调用方按解析后的结构比对，不按字节比对。
- 路径按发现结果原样写入（Windows 为 `\` 分隔），不做归一。

## 5. 重复执行语义

| 宿主 × 范围 | 策略 | 条目已存在时 |
|---|---|---|
| `codex` 两级、`agy` 两级 | 覆盖 | 整条重写（含 `env`），stdout `<文件名>：已写入 forge 条目` |
| `claude` × `project` | 跳过（窄口径补齐） | `command` 等于当前 `forge` 且 `args` 为 `["mcp"]`、但 `env.FORGE_HOME` 缺失或 ≠ 当前根 → **只补写 `env.FORGE_HOME`**，其余键与同级条目不动，stdout `.mcp.json：已补写 forge 条目的 env.FORGE_HOME`；其余情况（`command` 指向别的 `forge`、`args` 不同、`env.FORGE_HOME` 已一致）→ 不动，stderr `.mcp.json：已存在同名条目 forge，跳过`，退出码仍为 `0` |
| `claude` × `user` | 由 `claude mcp add` 决定 | 同名已存在时 claude 非零退出：stderr `MCP 登记跳过：claude mcp 退出码 <n>`，stdout 给出可复制的手工命令；先 `claude mcp remove forge` 再装 |

- 「一致」是绝对路径字节相等，不归一大小写 / 分隔符 / 符号链接；路径拼写不同按「不一致」处理，结果是多一次覆盖，不会漏写。
- Claude 项目级条目指向旧 `forge` 时，重复 `install` **不会**修复（Skip 不覆盖）：`forge uninstall --agent claude --scope project` 后重装，或在 Studio 集成总览点「更新」——显式更新走覆盖写径（`duplicate_override = Overwrite`），重写后状态回到「已安装」；MCP 页只读，对这种条目显示「待更新」但不提供动作。
- `uninstall` 不受策略影响：有则整条移除（含 `env`），无则 `无 forge 条目，无需处理`。

## 6. 失败分支与错误码

所有失败退出码 `2`，stderr 末行 `install failed: <原因>`；`uninstall` 的前缀同为 `install failed:`（两子命令共用报告口径）。

| stderr 原因 | 触发 | 此刻已写入 |
|---|---|---|
| `找不到用户目录（USERPROFILE/HOME 均未设置）` | 两个环境变量都缺席 | 无 |
| `无法读取进程当前目录：<io>` | `cwd()` 失败 | 无 |
| `forge 根目录定位失败：<io>` | `discover_forge_home` 回落 `~/.dsh/forge` 时无法创建 `db/forge/`（`$HOME` 不可写、路径是文件等） | 无 |
| `安装写入失败：<io>` | `current_exe()` 失败；自定义技能 / 专家正本不可读；任一落点写失败；摘要记录失败 | 按位置：MCP 之前的失败零写入；资产落盘后摘要记录失败 → 文件已落，仅 Studio 显示「未知」，重新 `install` 收敛 |
| `MCP 登记命令执行失败：<message>` | `claude` 子进程无法 spawn（仅 `claude` × `user`） | 无 |
| `claude 不在 PATH 上，MCP 未登记；请手工执行：claude mcp add …` | PATH 上找不到 `claude`（Windows 含 `.cmd` shim 解析） | 无；原因行内含完整手工命令 |
| `托管块标记不成对` / `托管块读写失败：…` / 渲染错误 | `CLAUDE.md` / `AGENTS.md` 标记异常、hooks 配置非法（安装前的只读校验） | 无（校验在 MCP 登记之前） |

错误一律按类型分支，调用方与脚本只依赖退出码与 `install failed:` 前缀，不按原因文本做逻辑判断。

## 7. Claude 用户级手工登记命令

```sh
claude mcp add --scope user forge -e "FORGE_HOME=<forge 根>" -- "<forge 可执行文件绝对路径>" mcp
claude mcp remove forge
```

- `-e KEY=value` 必须在 `--` 之前；`--` 之后是宿主要拉起的命令与参数（`<exe> mcp`）。
- `<forge 根>` 与 `<exe>` 的取法同 §3：根按四级顺序判定，`<exe>` 填要被登记的那个 `forge` 的绝对路径（`which forge` 或 Studio 设置页回显值）。
- Studio MCP 页「复制登记命令」给出的文本与此一致。`forge install` 在 `claude mcp add` 非零退出时把同一文本打到 stdout；`claude` 不在 PATH 时它只出现在 `install failed:` 原因行里。
- 复制文本对 `<exe>` 与 env 值加双引号，路径含空格（如 macOS `Application Support`）时直接可用；`claude` 参数数组本身不含引号。

## 8. 示例

首次安装到 Claude 项目级（根回落默认，命令路径按发现结果原样写入）：

```text
$ forge install --agent claude --scope project
.mcp.json：已写入 forge 条目
…（技能 / 专家 / hooks 的报告行省略）
$ echo $?
0
```

```json
{
  "mcpServers": {
    "forge": {
      "command": "/Users/me/.dsh/forge/bin/forge",
      "args": ["mcp"],
      "env": { "FORGE_HOME": "/Users/me/.dsh/forge" }
    }
  }
}
```

第二次安装：条目 `command` 一致但 `env.FORGE_HOME` 缺失（旧版本写入的条目）→ 只补 env：

```text
$ forge install --agent claude --scope project
.mcp.json：已补写 forge 条目的 env.FORGE_HOME
```

条目 `command` 指向另一份 `forge` → 跳过，需卸载重装：

```text
$ forge install --agent claude --scope project
.mcp.json：已存在同名条目 forge，跳过      # stderr
$ echo $?
0
```

Codex 用户级（覆盖策略，重复执行总是重写）：

```text
$ forge install --agent codex
config.toml：已写入 forge 条目
提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。
```

Claude 用户级、`claude` 不在 PATH：

```text
$ forge install --agent claude
install failed: claude 不在 PATH 上，MCP 未登记；请手工执行：claude mcp add --scope user forge -e "FORGE_HOME=/Users/me/.dsh/forge" -- "/Users/me/.dsh/forge/bin/forge" mcp
$ echo $?
2
```
