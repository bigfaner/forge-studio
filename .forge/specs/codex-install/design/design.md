# codex-install 设计

> Spec：[../spec.md](../spec.md)。本文汇总三份子代理设计产出，按目标对齐全部判据；细节以各产出为准。
> 架构：[architecture.md](architecture.md) · 命令行契约：[api-usage.md](api-usage.md) · 测试：[test-strategy.md](test-strategy.md)

## 1. 结构

```mermaid
flowchart TB
    main["main.rs"] --> inst["install/mod.rs<br/>注册段 → 资产段（含 UTC 时钟缝）"]
    main --> codex["codex.rs（新）"]
    main --> hook["hook/mod.rs<br/>run() 最前端短路 Codex"]
    inst --> host["install/host.rs<br/>Agent::Codex · McpChannel::TomlFile"]
    inst --> mcptoml["install/mcptoml.rs（新）<br/>toml_edit 保格式读写"]
    inst --> render["install/render.rs<br/>Host::Codex · render_skill_files · TOML 专家"]
    inst --> block["install/block.rs（不动）"]
    inst --> skill["install/skill.rs<br/>多文件写删 · BackupBatch 整树备份"]
    inst --> expert["install/expert.rs<br/>按宿主分派归属标记"]
    inst -.->|"Codex 跳过"| hooks["install/hooks.rs<br/>返回 Absent 零写盘"]
    codex -->|"validate_dir · exit_code_from_status · locate"| claude["claude.rs / resolve.rs"]
```

- **单一分叉点**：`Agent::Codex` 挂入既有 `host.rs` 落点表与 `render.rs` 适配表，MCP 登记通道扩展 `McpChannel::TomlFile`（不调用 `codex` 命令）；`duplicate_policy(Agent::Codex)` 为 `Overwrite`。
- **第三方库选型**：根 `Cargo.toml` `[workspace.dependencies]` 引入 `toml_edit = { version = "0.22", default-features = false, features = ["parse", "display"] }`（`MIT OR Apache-2.0`，兼容 `deny.toml`），同时承载 `config.toml` 无损保格式编辑与专家 TOML 合法转义序列化（禁手拼 `"""`）；UTC 时间戳复用 workspace 既有 `chrono`。
- **与 `codex-dispatch` 的衔接**：本期 `install/hooks.rs` 对 `Agent::Codex` 返回 `Ok(Outcome::Absent)` 且零写盘；`hook/agent.rs` 补 `Agent::Codex => "codex:"`，`hook/mod.rs` 在 `run()` 最前端（开库与读 stdin 前）显式短路拒绝（退出码 0、stderr 诊断、stdout 空）。

各模块职责与改动摘要（完整签名见 [architecture.md](architecture.md)）：

| 模块 | 处置 |
|---|---|
| `install/args.rs` | `Agent` 增 `Codex` 与 `as_str()`；更新 clap help 文案 |
| `install/host.rs` | `McpChannel` 增 `TomlFile`；`layout` 增 `(Agent::Codex, User\|Project)` |
| `install/mcptoml.rs`（新） | `install`/`uninstall`：无损编辑 `[mcp_servers.forge]`；空/纯空白视同空文档；非法 TOML 或非 Table `mcp_servers` fail-closed 零写盘；卸载清理空 `[mcp_servers]` 表头；文件不存在返回 `Absent` |
| `install/render.rs` | `Host::Codex`（`mcp__forge__<name>` / `request_user_input` / `spawn_agent`）；`render_skill_files` 条件生成 `agents/openai.yaml`；`render_expert` 剥离尾部 HTML 标记、经 `toml_edit::DocumentMut` 合法转义、`sandbox_mode = "read-only"` 仅赋 3 位只读专家、附尾注释 `# forge-studio:expert` |
| `install/expert.rs` | 新增 `marker_for(host)` 按宿主校验归属标记；落点 `<name>.toml`；同名无标记跳过并写 stderr |
| `install/skill.rs` | `BackupBatch`（惰性建目录、同批共用 `YYYY-MM-DDTHH-MM-SSZ`、同秒碰撞 `-1`/`-2`）；`install_dir` 整树差异检测 + fail-closed 备份 + 清理跨宿主残留；`uninstall_dir` 仅删托管文件并逐级清理空目录 |
| `install/mod.rs` | 新增 `run_with_reporter_at(..., now_utc, emit)` 纯参数时钟缝（正式 `run` 固定读 `Utc::now()`）；Codex 输出三条提示 |
| `codex.rs`（新）& `main.rs` | 与 `agy.rs` 同构，复用 `claude::{validate_dir, exit_code_from_status}` 与 `resolve::locate`，不注入 `--dangerously-bypass-approvals-and-sandbox` |
| `hook/{agent,mod,normalize,render}.rs` | 前缀 `"codex:"`，`run()` 入口最前端显式短路 |
| `.gitignore` / `.forge/docs/codex.md` | 增 `/.forge/backup/`；落档 Codex `0.177.4` 官方与实测事实依据 |

## 2. 命令行与配置契约

- `forge install --agent codex [--scope user|project]` / `forge uninstall --agent codex [--scope user|project]`：
  - 用户级写 `~/.codex/config.toml`、`~/.codex/AGENTS.md` 托管块、`~/.codex/skills/<name>/`（含 `grilling/agents/openai.yaml`）、`~/.codex/agents/<name>.toml`；不触碰 `~/.codex/hooks.json` 与 `~/.agents/skills/`。
  - 项目级写 `<项目>/.codex/config.toml`、`<项目>/.agents/skills/<name>/`、`<项目>/.codex/agents/<name>.toml`；不改项目 `AGENTS.md`，不触碰 `.codex/hooks.json`。
  - 三宿主项目级安装遇技能目录树内容或文件集合差异时，先整树备份至 `<项目>/.forge/backup/<agent>/<YYYY-MM-DDTHH-MM-SSZ>/skills/<name>/` 并打印备份路径，再清理旧目录并写入；备份失败 fail-closed 保留旧目录。
- `forge codex [--dir <path>] [--] [codex 参数...]`：只按 `PATH`/`PATHEXT` 定位 `codex`，不注入权限跳过标志，原样透传参数与 `0..=255` 退出码。
- `forge hook <entry> --agent codex`：退出码 0、stderr 输出不支持诊断、stdout 严格为空。
- 逐项输出、错误格式与文件模板见 [api-usage.md](api-usage.md)。

## 3. 测试策略

| 层 | 承担 AC 数 | 承担 |
|---|---:|---|
| `function` 白盒单测 | 19 | 占位符映射、TOML 合法性与转义往返、HTML 标记剥离、`sandbox_mode` 二分、落点表、argv 向量、UTC 格式与碰撞、`hook` 前缀 |
| `function` 进程内集成 | 35 | 两级安装卸载、`mcptoml` fail-closed 与保格式、断言零调用 `CommandRunner`、三宿主整树差异备份与 fail-closed、卸载不误删、越界哨兵 |
| `public-api` 黑盒 e2e | 14 | `install`/`uninstall --agent codex` CLI 契约、`forge codex` 假脚本透传与退出码、`forge hook --agent codex` 四入口前置短路 |
| 真机端到端取证 | 8 | 本机 `codex-cli 0.177.4` + 真实 `~/.codex` 基线快照、安装、MCP、委派 `design-reviewer`、`forge codex --dir`、卸载基线复原 |
| `docs` / `chore` | 3 | `.forge/docs/codex.md`、`.gitignore`、`cargo gate` |

完整防假绿矩阵、11 条核心守卫断言与真机核对清单见 [test-strategy.md](test-strategy.md)。

## 4. 逐目标对齐（实盘点 78 条 AC）

| 目标 | 判据数 | 设计承接 |
|---|---:|---|
| 1 Codex 安装与卸载 | 19 | `host.rs`、`block.rs`、`skill.rs`、`expert.rs`、`hooks.rs` 零写盘 |
| 2 MCP 配置与安装提示 | 14 | `mcptoml.rs`（`toml_edit`）、`mod.rs` 三条提示 |
| 3 占位符适配与专家 TOML 渲染 | 13 | `render.rs`（`Host::Codex` + `toml_edit::DocumentMut` + 剥离 HTML 标记） |
| 4 项目级 Skill 冲突备份 | 9 | `skill.rs` `BackupBatch`、`run_with_reporter_at` 时钟缝、`.gitignore` |
| 5 `forge codex` 启动器与 `hook` 闭环 | 13 | `codex.rs`、`hook/agent.rs`、`hook/mod.rs` 前置短路 |
| 6 真机走通与工程质量门 | 10 | 真机取证清单（8 条）、`.forge/docs/codex.md`、`cargo gate` |

## 5. 口径确认记录（已对齐，无未决事项）

1. **专家总数以仓库事实为准（18 份）**：按 `crates/forge-cli/src/install/expert.rs` 的 `EXPERTS` 单一事实源全量安装（17 位领域专家 + `forge-worker`，3 位只读 + 15 份非只读），`spec.md` 与设计文档已同步对齐。
2. **AC 实际计数**：逐行清点 `spec.md` §6 实为 **78 条**（19+14+13+9+13+10），测试策略已按 78 条全量覆盖。
