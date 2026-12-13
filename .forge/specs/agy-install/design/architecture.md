# agy-install 架构与结构设计

> Spec：[../spec.md](../spec.md)。事实依据：[../../../docs/agy.md](../../../docs/agy.md)。
> 本文只回答「结构怎么改」；判据以 Spec 第 6 章为准。

## 0. 模块图

```mermaid
flowchart TB
    subgraph forge-cli
        main["main.rs"] --> install["install/mod.rs 编排"]
        main --> agy["agy.rs 启动器"]
        main --> claude["claude.rs（现有，微改）"]
        install --> host["install/host.rs<br/>Agent 枚举落点表"]
        install --> render["install/render.rs<br/>适配表 + 占位符渲染"]
        install --> mcpjson["install/mcpjson.rs"]
        install --> perms["install/permissions.rs"]
        install --> block["install/block.rs（不动）"]
        install --> skill["install/skill.rs"]
        install --> expert["install/expert.rs"]
        install -.->|仅 Claude Code| registry["install/registry.rs（不动）"]
        agy --> resolve["resolve.rs（复用）"]
        claude --> resolve
        claude -.->|validate_dir / map_exit_code 上提共用| agy
        render -->|工具名清单| fmcp["forge-mcp TOOL_NAMES"]
        mcpjson & perms --> atomic["block::write_atomic（共用原子写）"]
    end
```

依赖方向只有两条新增：`forge-cli → forge-mcp`（已在 Cargo.toml:14 存在，只读常量）；install 内部 `mod → host/render/mcpjson/permissions/block/skill/expert`。`registry.rs` 保持 Claude Code 专有，Antigravity 路径不经过它。

## 1. 落点表与适配表放哪一层

### 1.1 `install/args.rs`（改）

- `Agent` 枚举（args.rs:4-6）增 `Antigravity` 变体；`--agent` 的 help 同步改为「claude / agy」。
- `Scope`（args.rs:9-13）不动。

### 1.2 新增 `install/host.rs`

单一职责：**每个（宿主 × 范围）的落点表与行为差异**，落点全部由它给出，其余模块不再出现 `.claude` / `.gemini` 字面路径。

```rust
pub(crate) enum DuplicatePolicy { Skip, Overwrite }

pub(crate) struct Layout {
    pub mcp_file: PathBuf,            // mcp_config.json / .mcp.json 全路径
    pub agents_md: Option<PathBuf>,   // 托管块落点；None = 不写
    pub skill_file: PathBuf,          // .../skills/grilling/SKILL.md
    pub skill_dir: PathBuf,           // 卸载用的技能目录
    pub agents_dir: PathBuf,          // 专家目录
    pub settings_file: Option<PathBuf>, // permissions.allow 落点；None = 不写
}

pub(crate) fn layout(agent: Agent, scope: Scope, home_root: &Path, project_root: &Path) -> Layout;
pub(crate) fn duplicate_policy(agent: Agent) -> DuplicatePolicy;  // Antigravity=Overwrite, Claude=Skip
```

落点表内容（Spec 2.1，一行一实例）：

| Agent × Scope | mcp_file | agents_md | skill | agents_dir | settings |
|---|---|---|---|---|---|
| Claude × User | （经 registry.rs，不走此表） | `~/.claude/CLAUDE.md` | `~/.claude/skills/…` | `~/.claude/agents` | None |
| Claude × Project | `<project>/.mcp.json` | None | `<project>/.claude/skills/…` | `<project>/.claude/agents` | None |
| Antigravity × User | `~/.gemini/config/mcp_config.json` | `~/.gemini/config/AGENTS.md` | `~/.gemini/config/skills/grilling/SKILL.md` | `~/.gemini/config/agents` | `~/.gemini/antigravity-cli/settings.json` |
| Antigravity × Project | `<project>/.agents/mcp_config.json` | None | `<project>/.agents/skills/grilling/SKILL.md` | `<project>/.agents/agents` | None |

Claude×User 的 MCP 登记仍走 `registry.rs`（子进程调 `claude mcp add`），不经 `mcp_file`；落点表里该项以「registry 通道」表达，即 `Layout` 增一字段 `mcp_channel: McpChannel { Registry, JsonFile }`，避免宿主判断散进编排。

**备选与取舍**：

- 备选 A：落点散在 mod.rs 的 match 里（现状写法，mod.rs:86/92 硬编码 `.claude/CLAUDE.md`）。否——task-dispatch 后续要往同一张表加 `hooks.json`（Spec 2.1 末），表必须是数据不是分支。
- 备选 B：落点表放配置文件。否——Spec 2.3 明言适配表是代码常量；落点同理，换宿主改代码加列。

## 2. `install/mod.rs` 编排分叉

现状（mod.rs:57-101）：MCP 登记最先、失败在任何文件写入前上抛；随后托管块 → 技能 → 专家。

改法：**顺序骨架不变，按 `Agent` 取 `Layout` 与渲染结果**。

```rust
pub(crate) fn run(args: &InstallArgs, home_root: &Path, project_root: &Path,
                  runner: &dyn CommandRunner, claude: Option<&str>) -> Result<(), InstallError>;
```

签名不变（main.rs:74 调用点不动，`Agent::Antigravity` 时 `claude` 参数传 `None` 也不被使用）。内部分两段：

1. **注册段（全部前置，零写入即可失败）**
   - `McpChannel::Registry`：照旧 `registry::install/uninstall`（Claude User）。
   - `McpChannel::JsonFile`：`mcpjson::install/uninstall(&layout.mcp_file, &exe, &plan)`。
   - `layout.settings_file.is_some()` 且非卸载或卸载皆适用：`permissions::apply(path, uninstall)`——JSON 解析失败在此上抛，先于任何写入（AC「settings.json 不是合法 JSON 时不动文件」要求它排在块/技能/专家之前）。
2. **资产段**：`agents_md.is_some()` 才动托管块（调 `block::install/uninstall`，签名已收路径，block.rs:32/53 不改）；技能与专家按 `layout.skill_file / agents_dir` + 渲染产物写入。

报告输出按通道分叉：`report_mcpjson`（mod.rs:107）复用，消息前缀改用文件名（`.mcp.json：…` / `mcp_config.json：…`）；Antigravity 安装尾部追加两条提示——「App 内请在权限界面放行 forge 的 MCP 工具」「全局与项目级同名 forge 服务先启者占名」。`InstallError` 增 `Permissions(permissions::PermError)` 变体，`From` 实现照 mod.rs:38-54 现有模式补。

Claude 路径保真：`Agent::Claude` 时 `Layout` 各字段取值与现硬编码逐一同值，`DuplicatePolicy::Skip`、无 eager、无 settings——行为与现状等价。

## 3. 各模块改动清单

### 3.1 `install/mcpjson.rs`（改）

- `FILE_NAME` 常量（mcpjson.rs:13）删除；`install/uninstall` 改收全路径 `file: &Path`，`read_servers/write_root`（mcpjson.rs:67/91）改收 `file`。
- `service_entry(exe)`（mcpjson.rs:37-42）增参：`service_entry(exe: &Path, eager_tools: Option<&[&str]>) -> Value`——有清单时输出 `"tools": { "<name>": {"eager": true}, … }`，键序即清单序。
- 重复安装语义参数化：`install(file, exe, policy: DuplicatePolicy)`——`Skip` 走现状 mcpjson.rs:46-48 分支；`Overwrite` 直接 `servers.insert`（覆盖 forge 键、其余条目不动）。语义差异收在本模块一处，编排只传枚举。
- 错误信息里的 `.mcp.json` 字样（mcpjson.rs:64）改带文件名。
- Claude Code 的两个调用点（项目级）传 `DuplicatePolicy::Skip` + `None`，产物字节不变。

### 3.2 `install/block.rs`（不动）

- `install/uninstall` 已收目标路径（block.rs:32/53），托管块标记与原子写与宿主无关。唯一共享件 `write_atomic`（block.rs:90-103）继续供 mcpjson/permissions/skill/expert 使用。

### 3.3 `install/skill.rs`（改）

- `install(root)`（skill.rs:9）改为 `install(file: &Path, content: &str)`：路径来自落点表，内容经渲染后由 mod 传入；`GRILLING` 常量上提到 mod（与 `TENETS` mod.rs:19 并列）或改由 mod 传模板——取后者，skill.rs 不再 `include_str!`。
- `uninstall(root)`（skill.rs:18）改为 `uninstall(dir: &Path)` 收技能目录全路径。

### 3.4 `install/expert.rs`（改）

- `install(root)`（expert.rs:41）改为 `install(dir: &Path, agent: Agent)`：内部对每份正本调 `render::expert(agent, template)` 再落盘；跳过逻辑（expert.rs:45-53，无标记不覆盖）与卸载按标记删（expert.rs:59-69）不变，仅 `agents` 路径改由参数给出。
- `EXPERTS` 表（expert.rs:10-35）不动，仍编译期 `include_str!`。

### 3.5 `install/registry.rs`（不动）

只服务 Claude User 通道（Spec 3.1 事实）；Antigravity 不产生子进程调用（AC「安装不调用 agy 命令」自然满足）。

### 3.6 新增 `install/permissions.rs`

职责唯一：`settings.json` 的 `permissions.allow` 增删 `mcp(forge/*)` 一条。

```rust
pub(crate) enum PermError { InvalidJson(String), Io(io::Error) }
pub(crate) fn apply(file: &Path, remove: bool) -> Result<Outcome, PermError>;
```

语义（全部来自 Spec 2.1 与 3.2）：

- 文件不存在：安装时创建最小形状 `{"permissions": {"allow": ["mcp(forge/*)"]}}`；卸载时直接返回 Absent。
- 只增删那一条规则：解析为 `serde_json::Value`，`permissions.allow` 缺失则建数组；数组里已有该规则时不重复加（AC 目标 2）；卸载后**保留空数组**。
- 其余键在 JSON 语义上不变：不重排、不补默认值，序列化用 `to_string_pretty` + 尾换行（与 mcpjson.rs:100-102 同口径）。
- 非法 JSON 或顶层非对象：报 `InvalidJson`，零写入（解析在任何写之前完成）。
- 宿主归一化重写无需配合：判据按 JSON 语义等价，不比键序空白（Spec 2.1 末）。

## 4. 渲染层 `install/render.rs`

### 4.1 适配表（代码常量，Spec 2.3）

```rust
pub(crate) fn render_text(agent: Agent, template: &str) -> String;   // tenets 与 grilling
pub(crate) fn render_expert(agent: Agent, template: &str) -> String; // 六份专家
```

**grilling 只由用户显式触发，机械保证落在正本**：`grilling.md` 的 frontmatter 直接写 `disable-model-invocation: true`。Claude Code 与 Antigravity 的官方 Skills 文档支持同名同义的这个字段，两宿主装出的 `SKILL.md` 是同一份渲染产物，不需要按宿主注入 frontmatter 字段，所以不设 `render_skill`，也没有宿主专属字段的适配表。

映射表（常量）：

| 占位符 | Claude | Antigravity |
|---|---|---|
| `{{tool:<name>}}` | `mcp__forge__<name>` | `mcp_forge_<name>` |
| `{{ask}}` | `AskUserQuestion` | `ask_question` |
| `{{subagent}}` | `Task` | `invoke_subagent` |

专家 frontmatter 的 dsh 白名单 → 宿主名映射也是常量：Claude 侧 `read→Read, grep→Grep, glob→Glob, edit→Edit, write→Write, pwsh→Bash, todo_write→TodoWrite`；Antigravity 侧按 Spec 2.4 表（read/grep/glob→`read_file`，edit→`edit_file`，write→`write_file`，pwsh→`run_command`+`manage_task`，todo_write→丢弃）。出现白名单之外的名字在编译期不可检，由测试锁死（见 §7）。

### 4.2 `render_text` 实现

- 占位符替换用朴素 `str::replace` 全量替换（正本里无嵌套、无转义需求，不引模板引擎）。
- 替换完成后扫描残留 `{{`，命中即 panic 级错误（返回 `Result` 并归入 `InstallError`，错误码口径与既有 `InvalidData` 一致）——AC「渲染后的文本不含未替换的占位符」的机械兜底。
- **Claude 逐字节不变的自检**：Claude 映射是恒等回写——正本里删掉 `mcp__forge__x` 换成 `{{tool:x}}`，渲染回 `mcp__forge__x`；`AskUserQuestion`/`Task` 同理。故字节不变性只依赖「占位符放得准」，由既有字面断言测试迁移保证。

### 4.3 `render_expert` 实现

正本 frontmatter 保持三字段（name / description / tools 用 dsh 名），正文照旧。渲染分叉：

- **Claude**：只把 `tools:` 行的 dsh 名逐个映射为 Claude 名，其余原样——产物与现文件逐字节相同（前提见 §6.3）。
- **Antigravity**：从 frontmatter 解出 `name`、`description`、`tools`，重建完整 frontmatter：

```yaml
---
name: <不变>
description: <不变>
tools:                      # test-master 省略此行；pwsh 展开为 run_command 与 manage_task，各占一行
  - read_file
  - write_file
subagent: true
mainAgent: false
model: inherit
commandExecutionPolicy: sandbox
---
```

  正文取首个 `---` 之后的内容照搬，文件尾保留 `<!-- forge-studio:expert -->` 归属标记（expert.rs:7 的 `MARKER` 常量上提到 render/expert 共用或经 mod 引用）。
- 不写 `inheritMcp`、`inheritCustomizations`（默认即继承，Spec 2.4）。

### 4.4 eager 工具清单来源

现状事实：forge-mcp 没有单一清单常量，名字分散在五个模块常量里——`DIR_TOOL_NAMES[2]`（dir_tools.rs:14）、`SPEC_TOOL_NAMES[6]`（spec_tools.rs:44）、`ROADMAP_TOOL_NAMES[5]`（roadmap_tools.rs:26）、`MILESTONE_TOOL_NAMES[6]`（milestone_tools.rs:31）、`RESTORE_TOOL_NAME`（restore.rs:12）。合计 20，与测试锁定表 `EXPECTED_TOOL_NAMES[20]`（mcp_contract.rs:14）一致。

- **改法**：`crates/forge-mcp/src/tools/mod.rs` 增一个聚合常量 `pub const TOOL_NAMES: &[&str]`，逐个拼接五组常量；不另造名单——聚合体与各模块常量同源，新增工具改模块常量即自动带入（裁决 #18）。
- forge-cli 侧 `render::eager_tools()` 直接 `forge_mcp::tools::TOOL_NAMES`，不复制清单。
- 依赖方向合规：forge-cli → forge-mcp 已存在（Cargo.toml:14），且只读常量，不引入反向依赖。
- `mcp_contract.rs` 的 20 工具清单测试继续是「聚合常量 = 注册表」的守卫：建议补一条断言 `TOOL_NAMES` 与 `EXPECTED_TOOL_NAMES` 排序相等，防聚合遗漏。

**备选**：forge-cli 在运行期起一个 tools/list 查询。否——需起 MCP 会话，安装命令不应依赖服务运行；编译期常量即事实源（注册路由与常量同文件相邻，漂移面由契约测试兜住）。

## 5. 资产正本改动点（逐处）

### 5.1 `assets/tenets.md`（改 1 处）

- 行 40：`mcp__forge__forge_dirs` → `{{tool:forge_dirs}}`；`mcp__forge__forge_resolve_path` → `{{tool:forge_resolve_path}}`。其余无 Claude/Antigravity 专名，不动。

### 5.2 `assets/grilling.md`（改两类 + description 重写）

- 工具名占位化，全部为 `mcp__forge__<tool>` 字面：行 16（`create_spec` 示例名一并占位）、19、20、57、71、72、73、80、81、103（代码块内三处）、108、110、153、155。其中 forge_dirs/forge_resolve_path/create_roadmap/create_milestone/create_spec/list_specs/transition_spec/update_spec/replace_spec_goals 各自 `{{tool:<名>}}`。
- 行 44：`AskUserQuestion` → `{{ask}}`；行 50：`（Task）` → `（{{subagent}}）`。
- 行 3 `description` 定稿：写明产出落 Forge 的 spec 库，不写触发条件与「触发语」一类表述；触发方式由下一行的 `disable-model-invocation: true` 机械保证。
- frontmatter 的 `description` 之后新增一行 `disable-model-invocation: true`：两个宿主的官方 Skills 文档都支持这个同名同义的字段，写入正本即两侧机械生效。Claude 侧产物与现文件的差异因此是 frontmatter 的这两行，正文仍逐字节相同。

### 5.3 `assets/experts/*.md`（每份 1 处，test-master 0 处）

frontmatter 的 `tools` 行改为 dsh 白名单名，**保持现有顺序**以保 Claude 渲染逐字节回写：

| 文件 | 现值 | 改为 |
|---|---|---|
| architect.md | `Read, Write, Edit, Grep, Glob, Bash, TodoWrite` | `read, write, edit, grep, glob, pwsh, todo_write` |
| design-reviewer.md | `Read, Grep, Glob, Write` | `read, grep, glob, write` |
| formal-verifier.md | 同 architect | 同 architect 行 |
| security-auditor.md | `Read, Grep, Glob, Bash` | `read, grep, glob, pwsh` |
| test-master.md | 无 tools 行 | 不动（两宿主都省略） |
| ui-designer.md | `Read, Grep, Glob, Write` | `read, grep, glob, write` |

- 每份文件仅改 tools 行；`name`、`description`、正文与文件尾归属标记一字不动。
- Claude 专属 frontmatter 字段：现状正本里没有 tools 之外的字段，「移入渲染」即 Antigravity 的 `subagent/mainAgent/model/commandExecutionPolicy` 四个字段由 `render_expert` 生成，正本不写（最小必要）。

## 6. `agy` 启动器

### 6.1 新增 `src/agy.rs`，注册于 `main.rs`

`main.rs` 增 `#[command(about = "在指定目录启动 Antigravity CLI 会话")] Agy(AgyArgs)`（main.rs:18-27 枚举加变体）。

```rust
pub(crate) struct AgyArgs {
    #[arg(long, value_name = "PATH")] dir: Option<PathBuf>,
    #[arg(id = "agy_args", trailing_var_arg = true, allow_hyphen_values = true)] passthrough: Vec<OsString>,
}
pub(crate) fn run(args: &AgyArgs) -> ExitCode;
```

### 6.2 与 `claude.rs` / `resolve.rs` 的复用边界

| 件 | 处置 |
|---|---|
| `validate_dir`（claude.rs:39-57） | **上提共用**：改为 `pub(crate)`（留在 claude.rs 或移入共享小模块均可，取「改可见性」最小改法），agy.rs 直接调用 |
| `map_exit_code` / `exit_code_from_status`（claude.rs:59-78） | **上提共用**：改 `pub(crate)`，两启动器共用同一 0..=255 与信号映射 |
| `SearchEnv::from_process` + `locate`（resolve.rs:36/118） | **原样复用**：agy 定位走同一条 PATH/PATHEXT 缝，满足裁决 #12 |
| `build_claude_argv`（claude.rs:30-37） | **保持两份**：claude 注入权限标志，agy 注入空——agy 的 argv 构造就是 `passthrough.clone()`，不配共享抽象 |
| `ClaudeArgs.no_skip_permissions` | agy 无对应字段：不注入任何权限标志（裁决 #11），AC「参数向量不含 --dangerously-skip-permissions」由构造即为空保证 |
| spawn 方式 | 同 claude.rs:101-106：`Command::new(resolved).status()`，交互进程不加 `CREATE_NO_WINDOW`（该标志只用于 resolve.rs:145-160 的后台捕获输出路径，交互启动器沿用 claude 的口径） |

流程：`--dir` 校验失败 → stderr 写原因、退出码 2、不启动；`agy` 找不到 → stderr 提示「请运行 `agy install` 把它加进 PATH」（Spec 2.5）退出非零；启动失败同 fail 口径；退出码经 `map_exit_code` 原样回传。不写数据库、不碰配置。

## 7. 测试面影响（结构侧结论）

- 资产字面断言迁移：`tests/method_text.rs`、`tests/experts.rs`、`tests/install_user.rs` 里针对 `assets/` 的断言改为「对 `Agent::Claude` 调 `render_text/render_expert` 后断言」，期望值除 grilling 的 frontmatter 外不变——这组迁移同时充当 §4.2 的字节恒等守卫。
- **逐字节基线固化为测试夹具进 git**（用户已裁决）：`crates/forge-cli/tests/fixture/agy-baseline/` 收当前资产（或其 Claude 渲染产物）作为基线，渲染函数的输出逐字节比对基线；基线更新是显式改动，不靠运行时豁免。
- 专家 dsh→宿主映射的验证**调生产渲染函数**（不复制映射表进测试）：断言 `render_expert(Agent::Antigravity, …)` 产出的 tools 数组逐份符合 Spec 2.4 表。
- 新增纯函数测试：落点表（四格 × 五资产）、mcpjson 对空文件与纯空白文件的处理、两宿主渲染、专家 frontmatter 形状、permissions 增删四态（缺文件/已有/重复/非法 JSON）——均为白盒单测，不经缝（Spec 3.4）。
- 集成测试：`tests/install_antigravity.rs` 走既有 HOME 根/项目根参数缝；启动器契约用进程外假 `agy` 脚本，与 `claude` 启动器同一做法。
- 正式路径零测试后门：渲染与落点是纯函数无分支后门；`Agent` 枚举即分叉点，测试从参数注入，不留环境变量开关。

## 8. 跨 Spec 冲突核对

- `task-dispatch`（approved）：其方案节以「在同一落点表上加 hooks.json 条目」衔接（Spec 2.1 末），本设计把落点表固化为 `host.rs::Layout` 数据——正是该衔接要求的形状，无死路；唯一约束是 task-dispatch 落地时只扩 `Layout` 字段与 `host.rs`，不另开子命令，与本设计一致。
- `cli-aux-commands`（awaiting_acceptance）：定义 claude 启动器契约；本设计对 `validate_dir`/`map_exit_code` 只改可见性不改行为，其 AC 不受影响。
- `spec-interview-mcp`（awaiting_acceptance）：交付的 install 编排顺序（MCP 最先）被本设计原样保留，无冲突。

## 9. 未决事项

- **App 侧权限配置落点**：官方文档未给出 App 的权限写法（Spec 2.2），安装输出只能提示人在界面放行；真机走通时核实界面入口。
- **eager 注册是否受子代理 `tools` 白名单约束**：官方未说明（Spec 3.2 待核销），真机委派判据承载；若受限，`render_expert` 的 Antigravity tools 表需追加 MCP 名，属真机证据后的修订。
- **本机 `mcp_config.json` 是 0 字节空文件**（Spec 3.3）：mcpjson.rs:69-77 只对 NotFound 建空对象，空文件会交给 `serde_json::from_str("")` 报 InvalidData。`mcpjson.rs` 把空文件与纯空白文件视同空对象，非空非法 JSON 仍报错零写入；真机装一次确认 Antigravity 接受写出的形状。
- **专家 `tools` 的 YAML 风格**：取块风格，与官方 Custom subagents 与 Build plugins 两页的全部示例一致。
