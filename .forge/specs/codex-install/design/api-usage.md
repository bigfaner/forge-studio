# CLI 与配置契约（public-api）：`forge install --agent codex`、`forge codex` 与项目级技能备份

> 面向终端调用方、脚本接入方与排障读者的完整契约。
> 判据来源：[../spec.md](../spec.md) §2、§6。结构口径参照 [../../agy-install/design/api-usage.md](../../agy-install/design/api-usage.md)。

## 1. 命令总览

```text
forge install --agent codex [--scope user|project]
forge uninstall --agent codex [--scope user|project]
forge codex [--dir <path>] [--] [codex 参数...]
forge hook <pre-tool-use|worker-start|worker-stop|stop> --agent codex
```

```mermaid
flowchart LR
    CALLER["调用方 / 脚本"] --> I["install / uninstall --agent codex"]
    I -->|"user"| U["~/.codex/<br/>config.toml · AGENTS.md · skills · agents"]
    I -->|"project"| P["<项目>/.codex/ 与 <项目>/.agents/skills/<br/>冲突技能先备份至 .forge/backup/"]

    CALLER --> C["forge codex"]
    C -->|"--dir / --help"| V{"--dir 校验通过?"}
    V -->|"否"| E1["stderr 报错，退出码 2<br/>不启动进程"]
    V -->|"是"| R{"PATH/PATHEXT 有 codex?"}
    R -->|"无"| E2["stderr 提示安装 Codex CLI<br/>退出码 2"]
    R -->|"有"| S["前景启动 codex，原样透传参数<br/>不注入权限跳过标志"]

    CALLER --> H["forge hook <entry> --agent codex"]
    H -->|"前置短路"| HS["不开库、不读 stdin<br/>stderr 报未接入 · stdout 空 · 退出码 0"]
```

## 2. `forge install --agent codex` 与 `forge uninstall --agent codex`

### 2.1 选项

| 选项 | 取值 | 语义 |
|---|---|---|
| `--agent codex` | 必选 | 选择 OpenAI Codex 宿主（CLI 与 App 共享 `~/.codex/`，装一次两边生效） |
| `--scope user` | 缺省值 | 用户级：写入 `~/.codex/` |
| `--scope project` | — | 项目级：写入 `<项目>/.codex/` 与 `<项目>/.agents/skills/` |

卸载由独立子命令 `forge uninstall --agent codex [--scope user|project]` 承担，`install` 不接受 `--uninstall`。

### 2.2 逐项写入清单

用户级（`--scope user`，`~` 指用户目录）：

| # | 落点路径 | 内容要点 |
|---|---|---|
| 1 | `~/.codex/config.toml` | 无损保格式增改 `[mcp_servers.forge]` 表；其余表、键序与注释逐字节保留 |
| 2 | `~/.codex/AGENTS.md` | 信条托管块（`<!-- forge-studio:tenets v0 -->` … `<!-- /forge-studio:tenets -->`）；标记之外逐字节不变 |
| 3 | `~/.codex/skills/<name>/SKILL.md` | 6 项技能（`grilling`、`to-spec`、`to-design`、`to-tasks`、`run-tasks`、`submit-task`），按 Codex 适配表渲染 |
| 4 | `~/.codex/skills/<name>/agents/openai.yaml` | 仅当技能正本 frontmatter 含 `disable-model-invocation: true`（当前为 `grilling`）时生成 |
| 5 | `~/.codex/agents/<name>.toml` | 全部内嵌专家档案（按 `EXPERTS` 常量，当前 18 份），以合法 TOML 序列化并附尾注释归属标记 |

项目级（`--scope project`，`<项目>` 指当前工作目录）：

| # | 落点路径 | 内容要点 |
|---|---|---|
| 1 | `<项目>/.codex/config.toml` | 同用户级 #1 |
| 2 | `<项目>/.agents/skills/<name>/SKILL.md` | 同用户级 #3；若旧目录已存在且递归目录树有差异，先整树备份至 `.forge/backup/codex/<UTC>/skills/<name>/` 再覆盖 |
| 3 | `<项目>/.agents/skills/<name>/agents/openai.yaml` | 同用户级 #4 |
| 4 | `<项目>/.codex/agents/<name>.toml` | 同用户级 #5 |

明确**不写**的落点（副作用边界）：

- 不写 `~/.codex/hooks.json` 或 `<项目>/.codex/hooks.json`（归属 `codex-dispatch`）。
- 不写 `~/.agents/skills/`（用户级隔离在 `~/.codex/skills/`，避免污染其他宿主）。
- 项目级不写项目的 `AGENTS.md`。
- 不调用 `codex`、`claude` 或 `agy` 外部命令（无 `codex` 二进制也可完成安装/卸载）。

### 2.3 落盘配置文件格式契约

#### 1) `config.toml` 的 `[mcp_servers.forge]`

```toml
[mcp_servers.forge]
command = "/abs/path/to/forge"
args = ["mcp"]
default_tools_approval_mode = "approve"
```

- `command`：当前 `forge` 可执行文件的绝对路径。
- `args`：固定为 `["mcp"]`。
- `default_tools_approval_mode`：固定为 `"approve"`（自动放行 Forge MCP 工具调用）。
- `config.toml` 其余表、键值、空白与注释原样保留。

#### 2) 技能附加文件 `agents/openai.yaml`

仅对正本 frontmatter 含 `disable-model-invocation: true` 的技能生成：

```yaml
policy:
  allow_implicit_invocation: false
```

其余技能不生成 `agents/openai.yaml`。

#### 3) 专家文件 `agents/<name>.toml`

```toml
name = "task-reviewer"
description = "..."
sandbox_mode = "read-only"
developer_instructions = "..."
# forge-studio:expert
```

- `name`、`description`：与正本一致。
- `sandbox_mode`：正本 `tools` 不含 `write`、`edit`、`pwsh`（含省略 `tools`）的只读专家输出 `sandbox_mode = "read-only"`（`task-reviewer`、`triage-analyst`、`test-master`）；其余专家省略该键，继承父会话沙箱策略。
- `developer_instructions`：经 `toml_edit` 合法转义的正本正文，已剥离正本尾部的 `<!-- forge-studio:expert -->`。
- 文件尾附独立 TOML 注释行 `# forge-studio:expert` 作为归属标记。

### 2.4 重复安装、冲突与卸载契约

| 场景 | 安装行为 | 卸载行为 |
|---|---|---|
| `config.toml` 已有 `[mcp_servers.forge]` | 覆盖 `[mcp_servers.forge]` 表，其余表与注释不变 | 移除 `[mcp_servers.forge]`；若 `[mcp_servers]` 变空则一并清理空表头 |
| `config.toml` 不存在 | 创建并写入 `[mcp_servers.forge]` | 返回 Absent，不创建文件 |
| `config.toml` 为空或纯空白 | 按空文档处理，写入 `[mcp_servers.forge]` | 返回 Absent，不写盘 |
| `AGENTS.md` 已有托管块 | 原位替换标记之间内容，标记之外逐字节不变 | 移除托管块及紧随换行；文件变空则删文件，否则标记外逐字节不变 |
| 技能目录已有用户自放文件 | 用户级直接覆写托管文件；项目级触发整树差异备份后再重建写入 | 仅删除 `SKILL.md` 与 `agents/openai.yaml`，逐级清理变空的 `agents/` → `<name>/` → `skills/`，不误删用户自放文件 |
| 专家目录已有同名 `.toml` 且**不含** `# forge-studio:expert` | **跳过**该文件、向 stderr 报出冲突路径，继续安装其余专家 | **不删除**该文件 |
| 专家目录已有同名 `.toml` 且**含** `# forge-studio:expert` | 覆盖写入最新渲染内容 | 删除该文件，空时清理 `agents/` 目录 |

### 2.5 项目级 Skill 冲突备份契约（三宿主统一）

`--scope project` 下 `claude`、`agy`、`codex` 三个宿主统一启用：

- **触发条件**：目标技能目录 `<skill_dir>/<name>/` 已存在，且其递归目录树（含 `agents/openai.yaml` 等子目录文件）与本次待写入文件集合存在任一差异（文件内容不同、多余文件/目录、或缺失文件）。
- **幂等不备份**：递归目录树与本次待写入集合完全一致时，不创建任何备份目录。
- **备份路径**：
  ```text
  <项目>/.forge/backup/<agent>/<YYYY-MM-DDTHH-MM-SSZ>/skills/<skill-name>/
  ```
  - `<agent>`：当前执行安装的宿主名（`claude`、`agy` 或 `codex`）。
  - `<YYYY-MM-DDTHH-MM-SSZ>`：UTC 时间戳，不含 `:`，兼容三平台；同一次安装批次共用同一目录；同秒碰撞时追加序号后缀 `-1`、`-2`…。
- **跨宿主残留清理**：备份全部成功后清理旧技能目录再写入本次文件集合，避免从 `codex` 切到 `agy` 时残留 `agents/openai.yaml`。
- **失败保护（fail-closed）**：备份过程任一步失败时报错并中止覆盖，旧技能目录原样保留。
- **git 忽略**：仓库 `.gitignore` 忽略 `/.forge/backup/`。

### 2.6 输出、提示与失败零写入保证

- **stdout**：逐项安装/卸载状态；触发备份时输出备份目录路径；Codex 安装尾部追加提示：
  1. 提示用户级与项目级同时定义同名 `forge` 服务时的冲突风险（user 与 project 均输出）；
  2. 提示 `.codex/config.toml` 仅在 Codex 受信任项目中生效（仅 project 输出）；
  3. 提示 `.agents/skills/` 与 Antigravity 项目级技能路径重合的冲突风险（仅 project 输出）。
- **stderr**：跳过的无归属标记专家文件路径，以及任何失败原因。
- **退出码**：成功为 `0`，失败为非零（当前 `2`）。
- **零写入失败契约**：以下失败均在任何资产写入前中止且零落盘：
  - `config.toml` 非空且不是合法 TOML；
  - `config.toml` 中 `mcp_servers` 不是 Table（如字符串、数组等）；
  - `AGENTS.md` 托管块标记不成对；
  - `current_exe()` 获取自身绝对路径失败。

### 2.7 示例

```text
$ forge install --agent codex --scope project
config.toml：已写入 forge 条目
已备份冲突技能至：/path/to/project/.forge/backup/codex/2026-12-15T10-30-00Z
提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。
提示：项目级 .codex/config.toml 仅在 Codex 受信任项目中生效。
提示：项目级 .agents/skills/ 与 Antigravity 项目级技能路径重合，跨宿主切换时已自动备份冲突技能。
$ echo $?
0
```

（文案为方向示意，不 pin 逐字；三条项目级提示与备份路径打印的形态是契约。）

## 3. `forge codex` 启动器

### 3.1 自有选项

| 选项 | 取值 | 语义 |
|---|---|---|
| `--dir <path>` | 路径 | 以该路径为工作目录启动 `codex`；缺省沿用当前工作目录 |
| `-h` / `--help` | 布尔 | 输出 `forge codex` 自身用法并以退出码 `0` 退出，**不启动 `codex`** |

### 3.2 透传边界与定位规则

与 `forge agy` 完全同构：

1. **无 `--` 尾随透传**：自有选项之后首个非自有参数起全部按原顺序透传。
2. **`--` 显式截断**：`--` 之后全部参数（含 `--help`、`--dir`）按原顺序透传，`--` 本身不传入子进程。
3. **参数保真**：以 argv 向量直传子进程，不经 shell 拼接，保留空串与元字符。
4. **不注入权限跳过标志**：argv 中绝不注入 `--dangerously-bypass-approvals-and-sandbox`，沿用 `codex` 默认安全策略。
5. **目录与定位**：
   - `--dir` 启动前校验存在且为目录；失败时 stderr 写明原因、退出码 `2`、不启动进程。
   - 仅按 `PATH` 与 `PATHEXT` 定位 `codex`；找不到时 stderr 报错并提示安装 Codex CLI、退出码 `2`、不启动进程。
   - 找到但 spawn 失败时 stderr 写明原因、退出码 `2`。

### 3.3 退出码映射

| 结局 | `forge codex` 退出码 |
|---|---|
| `codex` 正常退出，code ∈ `0..=255` | 原样返回 |
| `codex` 退出码超出 `0..=255` | `1` |
| Unix 被信号终止 | `128 + 信号号`；越界或不可得回退 `1` |
| `--help`（forge 侧） | `0` |
| clap 解析错误 / `--dir` 校验失败 / 找不到 `codex` / spawn 失败 | `2` |

### 3.4 示例

| 调用 | 实际子进程调用 | 备注 |
|---|---|---|
| `forge codex` | `codex` | 当前工作目录，无注入标志 |
| `forge codex --dir /tmp/proj` | `codex`，cwd=`/tmp/proj` | 目录预校验 |
| `forge codex -m o3 "hello"` | `codex -m o3 hello` | 尾随透传 |
| `forge codex -- --help` | `codex --help` | help 交给 `codex` |
| `forge codex --help` | （不启动） | 输出 `forge codex` 用法，退出 0 |

## 4. `forge hook <entry> --agent codex`

在 `codex-dispatch` 接入 Codex hooks 之前，该命令在 `hook::run()` 最前端显式短路：

- **行为**：不开数据库、不读取 stdin、不做任何文件写入。
- **stdout**：为空。
- **stderr**：输出明确不支持诊断（指明 Codex 调度 hooks 尚未接入）。
- **退出码**：`0`（遵循全宿主 hook 失败不阻塞宿主事件的统一退出码约定）。

## 5. 三宿主对比总览

| 项 | Claude Code (`claude`) | Antigravity (`agy`) | Codex (`codex`) |
|---|---|---|---|
| MCP 登记方式 | user 调 `claude mcp`；project 写 `.mcp.json` | 直接写 `mcp_config.json`（含 `tools.eager`） | `toml_edit` 无损写 `config.toml`（`default_tools_approval_mode = "approve"`） |
| 重复安装 MCP 策略 | 跳过并报告 | 覆盖 `forge` 键 | 覆盖 `[mcp_servers.forge]` 表 |
| 托管块文件（仅 user） | `~/.claude/CLAUDE.md` | `~/.gemini/config/AGENTS.md` | `~/.codex/AGENTS.md` |
| 技能落点（user / project） | `~/.claude/skills/` / `.claude/skills/` | `~/.gemini/config/skills/` / `.agents/skills/` | `~/.codex/skills/` / `.agents/skills/` |
| 技能禁止隐式触发 | frontmatter `disable-model-invocation: true` | frontmatter `disable-model-invocation: true` | 额外生成 `agents/openai.yaml` |
| 专家落点与归属标记 | `agents/<name>.md` / `<!-- forge-studio:expert -->` | `agents/<name>/agent.md` / `<!-- forge-studio:expert -->` | `agents/<name>.toml` / `# forge-studio:expert` |
| 项目级技能冲突备份 | 统一启用（`.forge/backup/claude/`） | 统一启用（`.forge/backup/agy/`） | 统一启用（`.forge/backup/codex/`） |
| 启动器权限标志注入 | 默认前置 `--dangerously-skip-permissions` | 不注入 | 不注入 |
| 调度 hooks | 已接入 | 已接入 | 暂未接入（归属 `codex-dispatch`） |

## 6. 边界与免责说明

1. `forge codex` 不校验透传参数的合法性，透传参数由外部 `codex` 自行解释。
2. 项目级 `<项目>/.codex/config.toml` 是否生效受 Codex 自身的项目信任机制约束，本命令不修改 Codex 信任列表。
3. 本版本不写入 Codex `hooks.json` 且不启用 Codex 调度 hooks，相关能力归属后续 `codex-dispatch` spec。
