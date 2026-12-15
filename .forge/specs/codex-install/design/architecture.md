# codex-install 架构与结构设计

> Spec：[../spec.md](../spec.md)。参照设计：[../../agy-install/design/architecture.md](../../agy-install/design/architecture.md)。
> 本文回答「模块边界、库选型、数据结构与演进约束」；对外 CLI 与配置格式契约见 [api-usage.md](api-usage.md)。

## 0. 模块与依赖图

```mermaid
flowchart TB
    subgraph forge-cli
        main["main.rs"] --> install["install/mod.rs<br/>编排 + 时钟注入"]
        main --> codex["codex.rs 启动器（新）"]
        main --> claude["claude.rs（复用 validate_dir / exit_code）"]
        main --> hook["hook/mod.rs<br/>最前端短路 Agent::Codex"]

        install --> args["install/args.rs<br/>Agent::Codex"]
        install --> host["install/host.rs<br/>McpChannel::TomlFile + Codex 落点表"]
        install --> mcptoml["install/mcptoml.rs（新）<br/>toml_edit 无损编辑"]
        install --> render["install/render.rs<br/>Host::Codex + TOML 专家 + openai.yaml"]
        install --> skill["install/skill.rs<br/>多文件落盘 + 整树差异备份 + 逐级清理"]
        install --> expert["install/expert.rs<br/>按宿主分派归属标记"]
        install --> block["install/block.rs（不动）"]
        install --> hooks["install/hooks.rs<br/>Codex 返回 Absent"]

        mcptoml & skill & expert --> atomic["block::write_atomic"]
        mcptoml & render --> toml_edit["toml_edit（新增外部库）"]
        install & skill --> chrono["chrono（workspace 已有）"]

        codex --> claude
        codex --> resolve["resolve.rs（复用 PATH/PATHEXT）"]
        hook --> h_agent["hook/agent.rs<br/>codex: 前缀"]
        hook --> h_norm["hook/normalize.rs"]
        hook --> h_render["hook/render.rs"]
    end
```

- **层级与依赖合规**：全部改动收口在 `forge-cli` 单一 crate 内，不引入新的 workspace 内部依赖边。
- **零 lint 配置改动**：`forge-lints` 的受控库规则仅约束 `rmcp`/`rusqlite`/`tokio`/`clap`，`toml_edit` 与 `chrono` 均不受限，不改动 `lints/` 与 `deny.toml`。

## 1. 第三方库选型：`toml_edit`

### 1.1 候选对比与结论

| 候选方案 | 保格式/保留用户注释 | 专家 TOML 合法转义 | 许可证 | 评估结论 |
|---|---|---|---|---|
| **`toml_edit`（采用）** | 原生 CST，完整保留原文件注释、空白、键序与表头风格 | 原生 `DocumentMut` / `Value` 序列化，自动按 TOML 1.0 转义 `\`、`"""`、引号与控制字符 | `MIT OR Apache-2.0` | **采用**，同时满足 `config.toml` 无损编辑与专家 TOML 安全序列化 |
| `toml`（serde 反序列化再写回） | 丢弃全部注释与格式并重排键序 | 支持 | `MIT OR Apache-2.0` | 否——违反 AC「config.toml 其余内容与注释保持不变」 |
| `taplo` | 支持，但为完整 LSP/formatter 工具链，依赖树重 | 支持 | `MIT` | 否——超范围、编译成本高 |
| 手写解析 / 模板拼接 | 易在多行字符串、内联表、引号键边界出错 | 裸 `"""` 拼接存在三引号与反斜杠转义漏洞 | — | 否——Spec 2.4 明文禁止手拼模板 |

### 1.2 依赖声明与 `deny.toml` 兼容性

- **根 `Cargo.toml`**：在 `[workspace.dependencies]` 新增：
  ```toml
  toml_edit = { version = "0.22", default-features = false, features = ["parse", "display"] }
  ```
  关闭默认 `serde` feature，避免无用桥接依赖；具体次版本锁入 `Cargo.lock` 后以 `cargo deny check` 验证。
- **`crates/forge-cli/Cargo.toml`**：在 `[dependencies]` 新增 `toml_edit.workspace = true` 与 `chrono.workspace = true`（`chrono` 已在根 `Cargo.toml` 声明，含 `clock` + `std` features）。
- **许可证核查**：`toml_edit` 及核心传递依赖（`winnow`、`indexmap`、`hashbrown`、`equivalent`、`toml_datetime` 等）均为 `MIT` / `Apache-2.0`，完全落在 `deny.toml` `[licenses].allow` 白名单内。

## 2. `install/` 模块扩展

### 2.1 `install/args.rs`

- `Agent` 枚举新增 `Codex` 变体（clap 派生值 `"codex"`）。
- 为 `Agent` 提供 `pub(crate) fn as_str(self) -> &'static str`（返回 `"claude"` / `"agy"` / `"codex"`），作为备份目录 `<agent>` 与提示文案的单一事实源。
- `InstallArgs.agent` 的 help 文案更新为 `"目标 agent，只接受 claude、agy 或 codex，其余值报错退出码 2"`。

### 2.2 `install/host.rs`

- `McpChannel` 枚举新增 `TomlFile` 变体：
  ```rust
  pub(crate) enum McpChannel {
      Registry,
      JsonFile,
      TomlFile,
  }
  ```
- `layout(agent, scope, home_root, project_root)` 扩展两行数据：

| Agent × Scope | `mcp_channel` | `mcp_file` | `agents_md` | `skill_dir` | `agents_dir` | `settings_file` |
|---|---|---|---|---|---|---|
| `Codex × User` | `TomlFile` | `~/.codex/config.toml` | `~/.codex/AGENTS.md` | `~/.codex/skills` | `~/.codex/agents` | `None` |
| `Codex × Project` | `TomlFile` | `<项目>/.codex/config.toml` | `None` | `<项目>/.agents/skills` | `<项目>/.codex/agents` | `None` |

- `duplicate_policy(Agent::Codex)` 返回 `DuplicatePolicy::Overwrite`。
- 其余模块不出现 `.codex` / `.agents` 字面路径，全部经 `Layout` 取值。

### 2.3 `install/mcptoml.rs`（新增）

职责唯一：使用 `toml_edit::DocumentMut` 无损编辑 `config.toml` 中的 `[mcp_servers.forge]` 表。

```rust
pub(crate) const SERVICE: &str = "forge";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Written,
    Skipped,
    Removed,
    Absent,
}

pub(crate) fn install(
    file: &Path,
    exe: &Path,
    policy: DuplicatePolicy,
) -> Result<Outcome, io::Error>;

pub(crate) fn uninstall(file: &Path) -> Result<Outcome, io::Error>;
```

状态与边界规则：

- **文件读取**：
  - `NotFound`：安装视同空 `DocumentMut::new()`；卸载直接返回 `Ok(Outcome::Absent)` 且**不创建文件**。
  - 空文件或纯空白（`text.trim().is_empty()`）：安装视同空 `DocumentMut::new()`；卸载直接返回 `Ok(Outcome::Absent)` 且不写盘。
  - 非空且 `text.parse::<DocumentMut>()` 失败：返回 `io::ErrorKind::InvalidData`（含文件名与语法错因），**零写入**。
- **`mcp_servers` 类型校验**：
  - 节点存在但非 `Item::Table`（如字符串、数组、数字或数组表）：返回 `io::ErrorKind::InvalidData`（指明 `mcp_servers 不是表`），**零写入**。
- **安装写入**：
  - `mcp_servers` 缺失时创建 `Table` 并标记 `set_implicit(true)`，避免产出多余空 `[mcp_servers]` 表头。
  - `mcp_servers.forge` 已存在且 `policy == DuplicatePolicy::Skip` 时返回 `Ok(Outcome::Skipped)` 零写入；`Overwrite` 时以新子表覆盖 `forge` 键：
    - `command = exe.to_string_lossy().as_ref()`
    - `args = ["mcp"]`
    - `default_tools_approval_mode = "approve"`
  - `doc.to_string()` 补齐尾换行后经 `write_atomic` 落盘，返回 `Ok(Outcome::Written)`。
- **卸载与空表清理**：
  - `mcp_servers` 缺失或不含 `forge` 键时返回 `Ok(Outcome::Absent)` 零写入。
  - 删除 `forge` 键后，若 `mcp_servers` 表变空（`servers.is_empty()`），同步执行 `doc.remove("mcp_servers")` 清理空表头；其余表与注释原样保留。
  - 经 `write_atomic` 落盘，返回 `Ok(Outcome::Removed)`。

### 2.4 `install/render.rs`

- `Host` 枚举新增 `Codex`。
- 占位符映射扩展：

| 占位符 | `Host::ClaudeCode` | `Host::Antigravity` | `Host::Codex` |
|---|---|---|---|
| `{{tool:<name>}}` | `mcp__forge__<name>` | `mcp_forge_<name>` | `mcp__forge__<name>` |
| `{{ask}}` | `AskUserQuestion` | `ask_question` | `request_user_input` |
| `{{subagent}}` | `Task` | `invoke_subagent` | `spawn_agent` |

- **技能文件集合渲染**：新增纯函数统一生成单个技能目录内的目标文件集合（相对路径 → 内容）：
  ```rust
  pub(crate) fn render_skill_files(
      host: Host,
      canonical: &str,
  ) -> Result<BTreeMap<PathBuf, String>, RenderError>;
  ```
  - 所有宿主均产出 `SKILL.md` → `render_method_text(host, canonical)?`。
  - 仅当 `host == Host::Codex` 且正本 YAML frontmatter 含 `disable-model-invocation: true`（解析首个 `---\n...\n---` 区块的键值行，不扫描正文）时，额外产出：
    `agents/openai.yaml` → `"policy:\n  allow_implicit_invocation: false\n"`。
  - 不含该字段的技能不产出 `agents/openai.yaml`。
- **专家 TOML 渲染（`render_expert(Host::Codex, canonical)`）**：
  1. 复用 `parse_expert_frontmatter(canonical)` 提取 `name`、`description`、`tools` 与 `body`。
  2. 剥离 `body` 尾部的正本 HTML 归属标记 `<!-- forge-studio:expert -->`（去尾随换行后若以该标记结尾则剥离，并规整尾部空行，不改正文其余字节）。
  3. 只读判定：`is_readonly_expert(tools: &[&str]) -> bool`，当且仅当 `tools` 不含 `"write"`、`"edit"`、`"pwsh"`（含空表如 `test-master`）时返回 `true`。
  4. 通过 `toml_edit::DocumentMut` 序列化：
     - `doc["name"] = value(fields.name)`
     - `doc["description"] = value(fields.description)`
     - 若 `is_readonly_expert(&fields.tools)`：`doc["sandbox_mode"] = value("read-only")`；否则省略该键
     - `doc["developer_instructions"] = value(cleaned_body)`（由 `toml_edit` 自动合法转义反斜杠、三引号与换行，无损可逆）
  5. 文档末尾追加独立注释行 `# forge-studio:expert\n`。
  - `render_expert_tools(Host::Codex, _)` 返回 `Ok(None)`（Codex 专家不输出 `tools` 字段）。

### 2.5 `install/expert.rs`

- 按宿主分派归属标记与落点文件名：
  ```rust
  pub(crate) const MARKER: &str = "<!-- forge-studio:expert -->";
  pub(crate) const CODEX_MARKER: &str = "# forge-studio:expert";

  pub(crate) fn marker_for(host: super::render::Host) -> &'static str {
      match host {
          super::render::Host::ClaudeCode | super::render::Host::Antigravity => MARKER,
          super::render::Host::Codex => CODEX_MARKER,
      }
  }
  ```
- `expert_file(host, agents, name)` 新增分支：`Host::Codex => agents.join(format!("{name}.toml"))`。
- `install` 与 `uninstall` 均改用 `marker_for(host)` 校验：
  - 目标文件已存在且不含对应宿主的归属标记时，安装向 stderr 报出冲突路径并跳过该文件，继续安装其余专家；卸载不删除该文件。
- **专家清单核查事实**：`EXPERTS` 常量当前共 **18** 份档案（17 位角色专家 + `forge-worker` 通用执行 worker），其中 3 位纯只读（`task-reviewer`、`triage-analyst`、`test-master`），其余 15 位含 `write`/`edit`/`pwsh` 省略 `sandbox_mode`；全部 18 份的 `name` 均不与 Codex 内置子代理名 `default`、`worker`、`explorer` 重名。`expert::install` 统一遍历 `EXPERTS` 常量，不另行过滤，保持三宿主同源一致。

### 2.6 `install/hooks.rs` 与 `install/mod.rs` 编排

- **`install/hooks.rs`**：为 `Agent::Codex` 补齐枚举分支，`install` 与 `uninstall` 均直接返回 `Ok(Outcome::Absent)`（零文件读写，等待 `codex-dispatch` 接入）。
- **`install/mod.rs` 编排顺序**：
  1. **前置注册段（零资产写入即可失败）**：
     - `McpChannel::Registry` → `registry::install/uninstall`
     - `McpChannel::JsonFile` → `mcpjson::install/uninstall`
     - `McpChannel::TomlFile` → `mcptoml::install/uninstall`（含 `report_mcptoml` 输出）
     - `layout.settings_file` → `permissions::install/uninstall`
  2. **资产写入/卸载段**：
     - `layout.agents_md` → `block::install/uninstall`（仅 `user` 级存在）
     - `SKILLS` → 经 `render::render_skill_files` 生成目标文件集合，交由 `skill::install_dir`（带项目级 `BackupBatch`）或 `skill::uninstall_dir` 执行
     - `expert::install/uninstall`
     - `hooks::install/uninstall`（仅 `args.agent != Agent::Codex` 时调用，避免在 Codex 路径向 stderr 误报 `Outcome::Absent`）
  3. **尾部提示段（仅安装）**：
     - 若项目级技能触发了备份，在 stdout 输出备份目录路径；
     - `Agent::Codex` 始终输出「用户级与项目级同时定义同名 `forge` 服务时的冲突风险」提示；
     - `Agent::Codex` 且 `Scope::Project` 额外输出「`.codex/config.toml` 仅在 Codex 受信任项目中生效」与「`.agents/skills/` 与 Antigravity 项目级技能路径重合的冲突风险」两条提示。
- **UTC 时钟注入缝**：
  - 既有 `run(...)` 与 `run_with_reporter(...)` 签名保持不变，内部固定取 `chrono::Utc::now()`（正式路径零测试开关/环境变量）；
  - 新增内部入口 `pub(crate) fn run_with_reporter_at(..., now_utc: chrono::DateTime<chrono::Utc>, emit: &mut dyn FnMut(bool, &str)) -> Result<(), InstallError>` 供集成测试注入确定性 UTC 时间点验证格式与同秒碰撞。

## 3. 项目级 Skill 冲突备份（三宿主统一）

### 3.1 流程与 fail-closed 状态机

```mermaid
flowchart TD
    S["准备写入 <skill_dir>/<name>/"] --> E{"目标目录已存在?"}
    E -->|"否"| W["直接原子写入 desired 文件集合"]
    E -->|"是"| SC{"--scope project?"}
    SC -->|"否（user）"| CLU["清理旧残留并原子写入 desired"]
    SC -->|"是（project）"| DIFF["递归扫描目标树并与 desired 逐文件比对"]
    DIFF -->|"文件集合与字节完全一致<br/>且无多余目录"| NOP["幂等跳过备份，直接原子写"]
    DIFF -->|"内容或文件集合有差异"| BK["惰性锁定批次目录<br/>.forge/backup/<agent>/<UTC>[-N]/"]
    BK --> CP["整树递归拷贝旧目录到<br/>.../skills/<name>/"]
    CP -->|"任一步骤失败"| ABORT["返回 Err 中止覆盖<br/>旧技能目录原样保留（fail-closed）"]
    CP -->|"全部拷贝成功"| SWAP["清理旧技能目录（消除跨宿主残留）<br/>再逐文件 write_atomic 写入 desired"]
```

### 3.2 核心类型与接口（`install/skill.rs`）

```rust
pub(crate) struct BackupBatch {
    backup_root: PathBuf, // <project_root>/.forge/backup/<agent>
    timestamp: String,    // YYYY-MM-DDTHH-MM-SSZ
    batch_dir: Option<PathBuf>,
}

impl BackupBatch {
    pub(crate) fn new(
        project_root: &Path,
        agent: Agent,
        now_utc: chrono::DateTime<chrono::Utc>,
    ) -> Self;

    /// 若本次批次曾触发备份，返回实际落盘的批次目录路径。
    pub(crate) fn created_dir(&self) -> Option<&Path>;
}

pub(crate) fn install_dir(
    skill_dir: &Path,
    skill_name: &str,
    files: &BTreeMap<PathBuf, String>,
    backup: Option<&mut BackupBatch>,
) -> io::Result<()>;

pub(crate) fn uninstall_dir(
    skill_dir: &Path,
    skill_name: &str,
    managed_rel_paths: &[&str],
) -> io::Result<()>;
```

关键不变量：

- **时间戳格式**：`now_utc.format("%Y-%m-%dT%H-%M-%SZ").to_string()`，不含 `:`，兼容 Windows / macOS / Linux。
- **同批共用 + 同秒碰撞保护**：
  - 批次内首次触发备份时，先 `create_dir_all(&backup_root)`，再尝试原子 `fs::create_dir(&base)`；若返回 `AlreadyExists`，则循环尝试 `format!("{timestamp}-{n}")`（`n = 1, 2, ...`）直到 `fs::create_dir` 成功，将胜出路径缓存到 `self.batch_dir`。
  - 同一安装批次内后续技能复用 `self.batch_dir`，落在 `<batch_dir>/skills/<skill-name>/`。
  - 无任何差异时不调用 `create_dir_all`，不产生空 `.forge/backup/` 目录。
- **整树差异检测**：
  - 递归收集 `target_dir` 下所有相对路径文件（字节内容）及子目录；
  - 仅当「现有文件相对路径集合 == `files` 键集合」、「每个文件字节内容逐字节一致」、且「无多余子目录或非普通文件」时判为一致；否则触发备份。
  - 若 `target_dir` 中存在无法读取的条目或符号链接指向异常，视同有差异并进入备份阶段，由备份拷贝 fail-closed 报错中止。
- **卸载逐级清理**：
  - `uninstall_dir` 仅删除 `managed_rel_paths`（当前为 `&["SKILL.md", "agents/openai.yaml"]`）中存在的文件；
  - 删除后按相对路径深度从深到浅对父目录调用 `prune_dir_if_empty`，依次尝试清理 `agents/` → `<skill-name>/` → `skills/`；非空目录（含用户自放文件）自动保留。
- **git 忽略**：仓库根 `.gitignore` 在 `# Forge 过程产物...` 段新增 `/.forge/backup/`。

## 4. `forge codex` 启动器与 `hook` 枚举闭环

### 4.1 `crates/forge-cli/src/codex.rs`（新增）

与 `agy.rs` 完全同构，不引入多余抽象层：

```rust
#[derive(Debug, Parser)]
#[command(name = "codex")]
pub(crate) struct CodexArgs {
    #[arg(long, value_name = "PATH")]
    dir: Option<PathBuf>,

    #[arg(id = "codex_args", trailing_var_arg = true, allow_hyphen_values = true)]
    passthrough: Vec<OsString>,
}

pub(crate) fn build_codex_argv(passthrough: &[OsString]) -> Vec<OsString>;
pub(crate) fn run(args: &CodexArgs) -> ExitCode;
```

- 直接复用 `crate::claude::{validate_dir, exit_code_from_status}` 与 `crate::resolve::{SearchEnv, locate}`。
- `build_codex_argv` 原样返回 `passthrough.to_vec()`，绝不注入 `--dangerously-bypass-approvals-and-sandbox` 或其他权限标志。
- 仅按 `PATH` / `PATHEXT` 定位 `codex`；缺失时向 stderr 报出明确原因并提示安装 Codex CLI，返回退出码 `2`，不启动进程。
- `main.rs` 的 `Cli` 枚举注册 `#[command(about = "在指定目录启动 Codex CLI 会话")] Codex(codex::CodexArgs)`。

### 4.2 `crates/forge-cli/src/hook/` 枚举闭环

- `hook/agent.rs`：`session_prefix(Agent::Codex)` 返回 `"codex:"`。
- `hook/mod.rs`：
  - `hook::run(args)` **最前端**（在 `assemble()` 开库与 `stdin` 读取之前）增加显式短路：
    ```rust
    if args.agent == Agent::Codex {
        hook_stderr("Codex 调度 hooks 尚未接入（归属 codex-dispatch），本次调用已忽略");
        return std::process::ExitCode::SUCCESS;
    }
    ```
    保证零开库、零读 stdin、退出码 0、stderr 明确诊断、stdout 为空。
  - `HookArgs.agent` 的 help 同步列出 `claude / agy / codex`。
  - 内部穷尽分支补齐：`agent_label(Agent::Codex) => "codex"`、`HookExpertProbe::installed_in` 中 `Agent::Codex => dir.join(format!("{expert}.toml"))`、`pre_tool_use` 中 `Agent::Codex => HookOutcome::Pass`。
- `hook/normalize.rs` 与 `hook/render.rs`：
  - `normalize` 遇 `Agent::Codex` 返回 `Err("Codex 调度 hooks 尚未接入".to_owned())`；
  - `render` 遇 `Agent::Codex` 返回 `None`；
  - 不使用通配符 `_`，确保未来新增宿主时编译器强制穷尽检查。

## 5. 测试面与真机取证结构

- **纯函数单元测试**：
  - `host.rs`：`Codex × User/Project` 落点表、`McpChannel::TomlFile`、`DuplicatePolicy::Overwrite`。
  - `mcptoml.rs`：新增、保留注释与其他表、空文件/纯空白、非法 TOML、非 Table `mcp_servers`、覆盖写入、卸载空表清理、缺失文件 `Absent`。
  - `render.rs`：`Host::Codex` 三类占位符、专家 TOML 合法解析与反斜杠/三引号无损还原、HTML 归属标记剥离、`# forge-studio:expert` 尾注释、`sandbox_mode` 只读/非只读判定、`agents/openai.yaml` 判定生成。
  - `codex.rs`：参数解析、`--` 截断、尾随透传、不含权限跳过标志、`locate` 空环境。
  - `hook/agent.rs`：`session_prefix(Agent::Codex) == "codex:"`。
- **集成测试**：
  - `tests/install_codex.rs`：HOME/项目根缝 + **断言零调用**的 `CommandRunner` 替身，覆盖安装/卸载全量判据与三类提示文案。
  - `tests/install_skill_backup.rs`：经 `run_with_reporter_at` 注入固定 UTC 时间点，覆盖三宿主项目级差异备份、跨宿主残留清理、同秒碰撞 `-1`/`-2`、幂等无差异不建备份、备份失败 fail-closed 零覆盖、卸载逐级空目录清理与保留用户文件。
  - `tests/cli_codex_passthrough.rs`、`tests/cli_codex_flags_exit.rs`：进程外假 `codex` 脚本 + 隔离 `PATH`/`PATHEXT`，断言实收参数不含 `--dangerously-bypass-approvals-and-sandbox` 及退出码/目录校验/hook 短路拒绝。
  - `tests/{method_text.rs,experts.rs,skills.rs}`：补齐 Codex 渲染与既有 Claude/Agy 零回归。
- **真机取证**：使用本机 `/opt/homebrew/bin/codex`（`0.177.4`）与真实 `~/.codex` 走完 Spec 3.3 的 4 步端到端验收并还原现场；事实依据落入 `.forge/docs/codex.md`。

## 6. 跨 Spec 规则冲突核对

| 相关 Spec | 交集点 | 核对结论与建议 |
|---|---|---|
| `codex-dispatch`（后续） | `install/host.rs`、`install/hooks.rs`、`hook/mod.rs` | 无冲突。本设计已按约定在 `host.rs` 交付 `Agent::Codex` 落点，在 `hooks.rs` 返回 `Absent`、在 `hook::run()` 前置短路；`codex-dispatch` 落地时直接追加 `hooks.json` 读写并替换短路分支即可。 |
| `agy-install`（已交付） | `<项目>/.agents/skills/` 写入与覆盖语义 | 行为增强且向后兼容。项目级冲突备份对 `agy` 同步生效；同宿主幂等重装（内容一致）不建备份目录，既有 `agy` 测试零回归。 |
| `task-dispatch`（已交付） | `hook/` 共享 `install::args::Agent` | 无冲突。`claude` 与 `agy` 路径零变更。 |
| `codex-install` Spec 正文计数 | `EXPERTS` 常量实际为 18 份（含 `forge-worker`），Spec 文案表述为「17 位 / 其余 14 位」 | **待主会话/用户确认口径**：实现按 `EXPERTS` 单一事实源遍历（18 份：3 位只读 + 15 位省略 `sandbox_mode`，均无内置名冲突），建议测试与文档统一以 `EXPERTS` 实际清单（18 份）为准，不人为排除 `forge-worker`。 |
