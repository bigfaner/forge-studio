# agy-install 设计

> Spec：[../spec.md](../spec.md)。本文汇总三份设计产出，按目标对齐判据；细节以各产出为准。
> 架构：[architecture.md](architecture.md) · 命令行契约：[api-usage.md](api-usage.md) · 测试：[test-strategy.md](test-strategy.md)

## 1. 结构

```mermaid
flowchart TB
    main["main.rs"] --> inst["install/mod.rs<br/>注册段 → 资产段"]
    main --> agy["agy.rs"]
    main --> claude["claude.rs"]
    inst --> host["install/host.rs<br/>Layout：宿主 × 范围的落点表"]
    inst --> render["install/render.rs<br/>适配表 · 占位符渲染 · frontmatter 生成"]
    inst --> mcpjson["mcpjson.rs"]
    inst --> perms["permissions.rs"]
    inst --> block["block.rs（不动）"]
    inst --> skill["skill.rs"]
    inst --> expert["expert.rs"]
    inst -.->|"仅 Claude 用户级"| registry["registry.rs（不动）"]
    render -->|"TOOL_NAMES"| fmcp["forge-mcp tools/mod.rs"]
    agy -->|"validate_dir · map_exit_code · locate"| claude
```

- **一个分叉点**：`Agent` 枚举。落点、重复安装语义、MCP 登记通道，全部是 `host.rs` 与 `render.rs` 里的数据表，编排里没有按宿主的分支。
- **编排骨架不变**：注册段全部前置，任何失败都在文件写入之前上抛；随后托管块、技能、专家。
- **Claude Code 路径行为等价**：`Agent::Claude` 的落点与现有硬编码逐一同值，重复安装跳过、无 eager、无 `settings.json`。
- **与 task-dispatch 的衔接**：日后只扩 `Layout` 的字段与 `host.rs`，在同一张表上加 `hooks.json`。

各模块的职责与改动：

| 模块 | 处置 |
|---|---|
| `host.rs`（新） | `layout(agent, scope, home, project) -> Layout`；`DuplicatePolicy::{Skip, Overwrite}`；`McpChannel::{Registry, JsonFile}` |
| `render.rs`（新） | `render_text`、`render_expert`；适配表是常量；残留 `{{` 即报错 |
| `mcpjson.rs` | 改收文件全路径与 `DuplicatePolicy`；`service_entry` 增 eager 清单，键序即清单序；空文件与纯空白文件视同空对象 |
| `permissions.rs`（新） | `apply(file, remove)`：只增删 `mcp(forge/*)`，非法 JSON 零写入，卸载留空数组 |
| `skill.rs`、`expert.rs` | 改收落点路径与渲染产物；归属标记规则不变 |
| `block.rs`、`registry.rs` | 不动 |
| `forge-mcp/src/tools/mod.rs` | 增聚合常量 `TOOL_NAMES`，由五组既有常量拼成 |
| 专家 `tools` 风格 | 取 YAML 块风格，每项一行，与官方示例一致 |
| `agy.rs`（新） | 与 `claude.rs` 同构；`validate_dir`、`map_exit_code` 改 `pub(crate)` 共用，argv 构造各留一份 |

## 2. 资产正本

- `tenets.md`：只有第 40 行的两个工具名改占位符。
- `grilling.md`：16 处工具名改 `{{tool:<name>}}`，`AskUserQuestion` 改 `{{ask}}`，`Task` 改 `{{subagent}}`；`description` 按定稿改写，并在其后新增一行 `disable-model-invocation: true`。两个宿主的官方 Skills 文档支持同名同义的这个字段，写入正本即两侧机械拦住 agent 自动触发。
- `assets/experts/*.md`：每份只改 `tools` 行为 dsh 白名单名并保持现有顺序；`test-master` 不动。Antigravity 的四个固定字段由 `render_expert` 生成。

| 占位符 | Claude Code | Antigravity |
|---|---|---|
| `{{tool:<name>}}` | `mcp__forge__<name>` | `mcp_forge_<name>` |
| `{{ask}}` | `AskUserQuestion` | `ask_question` |
| `{{subagent}}` | `Task` | `invoke_subagent` |

## 3. 命令行契约

`forge install --agent agy [--scope user|project]`
`forge uninstall --agent agy [--scope user|project]`

- 用户级写五处：`mcp_config.json` 的 `forge` 键（全部工具 eager）、`config/AGENTS.md` 托管块、`skills/grilling/SKILL.md`、`agents/` 六份、`antigravity-cli/settings.json` 的放行规则。项目级写 `.agents/` 下三处。
- 标准输出逐项报告写入结果；跳过与失败走标准错误；失败时零写入，重跑即完整重试。
- 卸载按标记与键撤回；空的 `permissions.allow` 数组与无标记文件保留。
- 两条提示：App 内放行 MCP 工具；全局与项目级同名 `forge` 的冲突。

`forge agy [--dir <path>] [--] [agy 参数...]`

- 不注入任何权限标志，沿用 `agy` 自身的执行模式。
- 只按 PATH 与 PATHEXT 定位；找不到时提示运行 `agy install`。
- `--dir` 校验失败不启动进程；退出码 `0..=255` 原样返回。

与 `forge claude` 的差别只有三点：没有 `--no-skip-permissions`、不前置权限标志、可执行文件名。逐项输出、退出码与失败场景见 [api-usage.md](api-usage.md)。

## 4. 测试

| 层 | 条数 | 承担 |
|---|---|---|
| function 单测 | 约 40 | 渲染与适配表、专家 frontmatter、启动器 argv、逐字节基线守卫 |
| 进程内集成 | 约 23 | 两个范围的安装与卸载、`mcp_config.json` 与 `settings.json` 的各种语义 |
| 进程外黑盒 | 约 13 | 两个命令行接口的契约，启动器用假 `agy` 脚本 |
| 真机 | 9 | Antigravity App 走通 |
| 欠账 | 4 | `agy` CLI 走通，合并一张欠账卡 |
| chore | 1 | `cargo gate` |

- **逐字节守卫**：改动前的八份资产固化为 `tests/fixture/agy-baseline/`，进 git；渲染函数的 Claude Code 产物与基线比对，`grilling.md` 只比正文，frontmatter 整块不比（`description` 改写并新增 `disable-model-invocation` 一行）。两条结构守卫防止回填基线：基线含 Claude 真名、正本含占位符，两态互斥；测试代码里没有从资产生成基线的路径。
- **既有断言的改法**：`method_text.rs`、`experts.rs`、`install_user.rs` 里针对资产字面内容的断言改为针对 Claude Code 渲染产物，期望值不变；`experts.rs` 的测试侧 `TOOL_MAP` 退役，改调生产渲染函数。
- **「不写 X」类判据用哨兵法**：预写已知字节再断言不变，避免空真。
- 夹具一律经生产写径产生。分层依据、替身位置与分卡建议见 [test-strategy.md](test-strategy.md)。

## 5. 逐目标对齐

| 目标 | 判据数 | 设计承接 |
|---|---|---|
| 1 安装与卸载 | 24 | `host.rs` 的 `Layout`；`mod.rs` 两段编排；`mcpjson.rs` 的 `DuplicatePolicy` 与空文件处理 |
| 2 MCP 条目与放行 | 12 | `forge_mcp::tools::TOOL_NAMES`；`permissions.rs`；两条安装提示 |
| 3 适配表与资产正本 | 13 | `render.rs` 两个函数与常量适配表；三份正本的改动点 |
| 4 专家文件 | 17 | `render_expert` 重建 frontmatter，dsh 白名单到宿主名的映射表 |
| 5 agy 启动器 | 12 | `agy.rs`；与 `claude.rs` 共用 `validate_dir`、`map_exit_code`、`locate` |
| 6 App 真机走通 | 14 | 真机卡 9 条、欠账卡 4 条、`cargo gate` 1 条 |

## 6. 未决事项

需要真机取证：

- App 侧权限配置的界面入口。
- eager 注册的工具是否受子代理 `tools` 白名单约束；若受限，`render_expert` 的 Antigravity 映射表要追加 MCP 名。
- 本机 `mcp_config.json` 是空文件，装一次确认 Antigravity 接受写出的形状。

已定稿，不再是未决项：

- `grilling` 的 `description` 文案与 `disable-model-invocation: true` 都写入正本，两个宿主同时机械拦住自动触发。
- 空的 `mcp_config.json` 视同空对象。
- 专家 `tools` 取 YAML 块风格。
