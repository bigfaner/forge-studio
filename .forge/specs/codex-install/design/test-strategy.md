# 测试策略：Codex 接入（安装、资产适配、项目级备份与 codex 启动器）

> Spec：[codex-install/spec.md](../spec.md)（已批准，6 目标 / 实盘点 78 条原子判据，交付档位 `function` + `public-api` + `docs` + `chore`）。
> 本文档只定策略：分层选型、覆盖声明、预算配比、替身位置清单、核心守卫断言清单、防假绿边界矩阵与本机 `codex-cli 0.177.4` 真机取证清单；不撰写具体测试脚本，不执行测试。
> 遵守 `AGENTS.md` 评审重点第 2 条（断言可红、夹具生产可达、三层落位）与「正式路径零测试后门」。

## 0. 被测面与只读侦查事实

- **纯逻辑面**：`render.rs`（`Host::Codex` 占位符渲染、经 `toml_edit` 序列化的专家 TOML 渲染与尾部 HTML 标记剥离、`agents/openai.yaml` 判定/生成）、`host.rs`（`Agent::Codex` 落点表与 `McpChannel::TomlFile`）、`codex.rs`（`build_codex_argv` 参数构造）、`hook/agent.rs`（`session_prefix(Agent::Codex) == "codex:"`）、备份时间戳格式化与碰撞序号生成均为测试进程内可直调的纯函数。
- **进程内跨模块写径**：`mcptoml.rs`（`toml_edit` 保格式读写与空表清理）、`skill.rs`（多文件写入、逐级空目录清理、项目级整树差异检测与 fail-closed 备份）、`expert.rs`（按宿主校验 `# forge-studio:expert`）、`install::run_with_reporter`（编排落点表 → `mcptoml` → `block` → `skill` → `expert` → `hooks` 零写入 → 提示输出）。沿用既有 `#[path = "../src/install/mod.rs"]` 进程内挂载 + `tempfile` 临时根。
- **黑盒 CLI 契约面**：`forge install/uninstall --agent codex --scope user|project`、`forge codex [--dir] [-- ...]` 与 `forge hook <entry> --agent codex` 的 clap 解析、进程定位、透传、退出码与前置短路只在产物二进制装配后存在，沿用 `CARGO_BIN_EXE_forge` + `cli_aux_support::TestSandbox` + 进程外假脚本（对标 `cli_agy_passthrough.rs` / `cli_agy_flags_exit.rs`）。
- **既有代码两处关键事实**：
  1. `crates/forge-cli/src/install/expert.rs:11-84` 的 `EXPERTS` 实际包含 **18 项**（17 位领域专家 + `forge-worker`，其中 `forge-worker` 含 `write/edit/pwsh`），即只读 3 位（`task-reviewer`、`triage-analyst`、`test-master`）+ 非只读 **15 位**；spec 中「17 位 / 其余 14 位」存在 1 项文案漂移，见 §9 风险 1。
  2. `crates/forge-cli/src/install/mod.rs:189,205` 在安装/卸载末尾无条件调用 `hooks::install` / `hooks::uninstall`；引入 `Agent::Codex` 后须对 Codex 返回 `Absent` 且不触碰 `hooks.json`，策略中以越界哨兵守卫。
- **lint 合规**：`lints/rules/test-no-real-environment.yml` 与 `test-unit-no-real-environment.yml` 禁止测试依赖真实环境变量与生产缝标识符；本策略全部替身落 `tempfile` 临时根、注入参数缝或隔离 `PATH` 假脚本，天然合规，不放宽任何 lint 规则。

## 1. 分层选型总览与 78 条 AC 落位

判别锚恒为**装配位置**：纯函数逻辑归 `function` 白盒单测；临时文件系统的跨模块写径与编排归 `function` 进程内集成（灰盒）；二进制装配后的 clap/spawn/stderr/stdout 契约归 `public-api` 黑盒 e2e；真实 `codex-cli 0.177.4` 与真实 `~/.codex` 的端到端联动归真机取证；文档与质量门分别归 `docs` 与 `chore`。

```mermaid
flowchart LR
    A["function 白盒单测<br/>占位符/TOML 渲染/落点表/argv/hook 前缀/UTC 格式<br/>19 条 AC"] -->|"覆盖不了：跨模块文件写径与备份编排"| B["function 进程内集成（灰盒）<br/>install::run + mcptoml + skill 备份 + tempdir<br/>34 条 AC"]
    B -->|"覆盖不了：真实 clap 解析 + OS spawn 链 + hook 短路"| C["public-api 黑盒 e2e<br/>CARGO_BIN_EXE + 假 codex 脚本<br/>14 条 AC"]
    C -->|"进程外替身不构成真实宿主证据"| D["真机端到端取证<br/>本机 codex-cli 0.177.4 + 真实 ~/.codex<br/>8 条 AC"]
    E["docs / chore<br/>.forge/docs/codex.md · .gitignore · cargo gate<br/>3 条 AC"]
```

### 1.1 按目标逐条落位表（6 目标 / 78 条 AC）

| 目标 | AC 总数 | function 单测 | function 进程内集成 | public-api 黑盒 e2e | 真机取证 | docs / chore | 落位依据 |
|---|---:|---:|---:|---:|---:|---:|---|
| 目标 1：Codex 安装与卸载 | 19 | — | 17 | 2 | — | — | `install`/`uninstall --agent codex --scope user\|project` 的 CLI 接收契约归 e2e（2 条）；其余落点、托管块、技能/openai.yaml、专家归属标记、断言零调用 runner、卸载不误删归进程内集成（17 条） |
| 目标 2：MCP 配置（`config.toml`）与安装提示 | 14 | 3 | 11 | — | — | — | `mcptoml` 纯文本解析边界（空文件、非法 TOML、非 Table `mcp_servers` 的结构校验）可与文件层协同，3 条纯语义/字段构造落单测，11 条跨模块写盘/保格式/空表清理/提示输出落进程内集成（经 `run_with_reporter` 收集器） |
| 目标 3：Codex 占位符适配与专家 TOML 渲染 | 13 | 12 | 1 | — | — | — | 占位符映射、无残留、TOML 合法性与转义往返、`name`/`description`/`developer_instructions` 剥离 HTML 标记、`# forge-studio:expert`、`sandbox_mode` 判定、内置名无冲突全为纯函数归单测（12 条）；「既有 Claude/Agy 安装与渲染测试全通过」归既有套件回归（1 条） |
| 目标 4：项目级 Skill 冲突备份 | 9 | 2 | 6 | — | — | 1（chore） | UTC 格式 `YYYY-MM-DDTHH-MM-SSZ` 与同秒碰撞序号逻辑落单测（2 条）；整树差异检测、跨宿主清理 `agents/openai.yaml`、fail-closed 失败中止、幂等不备份、三宿主统一、打印路径落进程内集成（6 条）；`.gitignore` 忽略 `/.forge/backup/` 归 chore 核验（1 条） |
| 目标 5：`forge codex` 启动器与 `hook` 枚举闭环 | 13 | 2 | — | 11 | — | — | `build_codex_argv` 不含 `--dangerously-bypass-approvals-and-sandbox` 与 `hook::agent::session_prefix(Agent::Codex) == "codex:"` 落单测（2 条，其中启动器权限标志在 e2e 假脚本同步复核）；`--help`、透传、`--dir`、缺席/启动失败、退出码 `0..=255`、`forge hook <entry> --agent codex` 四入口前置短路落黑盒 e2e（11 条） |
| 目标 6：Codex 真机走通与工程质量门 | 10 | — | — | — | 8 | 2（1 docs + 1 chore） | 本机 `codex-cli 0.177.4` 真实 `~/.codex` 安装/MCP/启动器/委派/卸载复原 8 条归真机取证；`.forge/docs/codex.md` 归 docs；`cargo gate` 归 chore |
| **合计** | **78** | **19** | **35** | **13 + 1** | **8** | **3** | 注：目标 5 的权限标志判据由单测（向量级全量）+ e2e（假脚本复核）双层共守，不重复计数，总计 78 条 |

## 2. 注入缝与替身位置清单

严格遵守「替身只落测试进程内或应用进程外；正式装配组合根（`main.rs`、`install::run`、`hook::run`）零测试配置开关、零测试环境变量」。

| 外部依赖 | 注入缝（消费 code-master 接口） | 替身形态 | 落点 | 正式路径约束 |
|---|---|---|---|---|
| 用户 HOME / 项目根文件系统 | `install::run_with_reporter(..., home_root, project_root, ...)` 参数 | `tempfile::tempdir()` 独立临时根（`home` 与 `project` 必须分设两个不同目录，防止路径串写假绿） | 测试进程内 | 正式入口从 OS 探针解析路径 |
| 子进程命令执行（`codex` / `claude`） | `runner: &dyn CommandRunner` 参数 | **断言零调用替身**（如 `RejectAnyCallRunner`：一旦 `run()` 被调用直接 `panic!` 或返回计数并断言 `calls == 0`），**禁止**在 Codex 用例中用 `NoopRunner` | 测试进程内 | 正式入口传入 `SystemRunner` |
| 标准输出 / 标准错误报告 | `emit: &mut dyn FnMut(bool, &str)` 参数 | 测试侧收集器 `Vec<(bool, String)>`，区分 stdout / stderr 精确断言安装提示与备份路径 | 测试进程内 | 正式 `install::run` 绑定 `println!`/`eprintln!` |
| UTC 时钟（项目级备份时间戳） | 内部纯函数或编排辅助函数接收 `now: DateTime<Utc>` 参数（如 `skill::backup_dir_for(project_root, agent, now)` / 内部带时钟参数的编排入口） | 固定 UTC 时间点（如 `2026-12-15T10:30:45Z`），用于确定性验证格式、同批复用与同秒碰撞序号 | 测试进程内 | **正式 `install::run` 固定读取 `Utc::now()`，严禁任何 `FORGE_TEST_TIME` 类环境变量或开关** |
| `codex` 外部可执行文件 | `PATH` / `PATHEXT` 进程外解析 | 临时目录写进程外假脚本 `codex`（Unix `0755`）/ `codex.cmd`（Windows CRLF）与不可执行损坏文件 `broken codex`；`TestSandbox` 隔离 `PATH` 仅指向临时目录 | 应用进程外 | `codex::run` 仅走 `resolve::locate`，无测试分支 |
| `forge hook --agent codex` 前置短路 | 黑盒进程环境（无有效库 / 不喂 stdin 或喂非法 JSON） | 空/损坏 `FORGE_HOME` + 关闭 stdin，验证 `hook::run()` 在开库与读 stdin 之前即短路 | 应用进程外 | 正式 `hook::run()` 最前端按 `Agent::Codex` 分支显式拒绝 |

## 3. 覆盖声明与物理边界豁免

### 3.1 每层验证什么、放过什么

- **function 白盒单测**
  - **验证**：`Host::Codex` 三类占位符替换与闭包无 `{{` 残留；专家 TOML 合法性、特殊字符转义往返、HTML 标记剥离与 `# forge-studio:expert` 尾标、`sandbox_mode` 二分规则、与内置子代理无重名；`agents/openai.yaml` 触发条件；`layout(Agent::Codex, User|Project)` 路径表；`build_codex_argv` 参数向量 bit 级保真；`session_prefix(Agent::Codex)`；UTC 时间戳格式与碰撞后缀算法。
  - **放过**：实际落盘原子性、目录递归拷贝/清理、clap 子命令解析（分别归进程内集成与黑盒 e2e，避免单测 mock 文件系统）。
- **function 进程内集成（灰盒）**
  - **验证**：`install::run_with_reporter` 完整装配链（`config.toml` 无损保格式读写与 fail-closed、`AGENTS.md` 托管块、6 项技能含 `agents/openai.yaml`、全量专家 `.toml` 含冲突跳过与卸载保留、断言零调用 `CommandRunner`、安装提示文本、三宿主项目级整树差异备份/清理/fail-closed 失败保护、越界负断言哨兵）。
  - **放过**：逐字节比对所有渲染正文（复用生产渲染函数结论，逐字节/转义守卫已落单测，不在集成层重复维护双份期望）；真实 `codex` 进程启动（归 e2e 与真机）。
- **public-api 黑盒 e2e**
  - **验证**：`forge install/uninstall --agent codex --scope user|project` 的 CLI 参数接收（注：使用隔离 `HOME`/`USERPROFILE` 与临时工作目录运行二进制，仅收口 CLI 契约面，不重复验证全部文件细节）；`forge codex` 全部 11 条启动器契约；`forge hook <entry> --agent codex` 四入口退出码 0 + stderr 诊断 + 空 stdout + 不开库不读 stdin。
  - **放过**：不把 19 条安装细节与 9 条备份分支堆进慢层二进制 e2e（已由进程内集成全覆盖）。
- **真机端到端取证**
  - **验证**：真实 `codex-cli 0.177.4` 对 `config.toml`、`AGENTS.md`、`skills/`、`agents/*.toml` 的真实解析与加载、MCP 工具调用与 `forge.db` 互通、`design-reviewer` 委派、`forge codex --dir` 真实工作目录、卸载零残留与原有配置完好。
  - **放过**：对话内容主观质量与模型非确定性措辞（只验工具调用、状态流转、子代理唤起与文件状态）。

### 3.2 物理边界豁免矩阵（Windows `cmd.exe` 与 OS 边界）

以下两类形态物理上无法经进程外假脚本观测，明确由 `function` 单测承担全量证据，不做无声豁免：

1. **空参数与 shell 元字符的 bit 级透传保真**：Windows `cmd.exe` 二次解析会吞空串并改写 `%VAR%`/`&`/`^`/`|`，该形态由 `build_codex_argv` 向量相等单测守卫；凡 `cmd.exe` 能保真的形态（顺序、空格、`--` 截断、同名 `--dir`/`--help` 透传、不含 `--dangerously-bypass-approvals-and-sandbox`）e2e 仍必测。
2. **退出码超范围 / Unix 信号终止映射**：假脚本 `exit /b` 仅能稳定表达 `0..=255`；超范围/信号映射复用 `claude::exit_code_from_status` 既有单测，e2e 实测 `0` 与非零精确码（如 `42`）双向回传。

## 4. 关键防假绿与边界用例矩阵

下表覆盖评审重点第 2 条要求的高风险防假绿场景，每条均给出**夹具构造**、**可观察断言**与**可红方式**：

| # | 场景 | 所属层 | 夹具构造（生产可达） | 断言（观察面） | 可红方式（撤哪处必红） |
|---|---|---|---|---|---|
| M1 | **非法 TOML 零写入** | 集成 | 预置 `config.toml` 内容为 `"[mcp_servers\nbroken = "`，记录原字节与目录文件清单 | `install` 返回 `Err`；`config.toml` 字节与安装前逐字节相同；`AGENTS.md` / `skills/` / `agents/` 均未创建（MCP 阶段最先执行，失败零落盘） | 去掉解析报错或先写其他资产再写 `config.toml` → 返回 `Ok` 或出现半态文件 → 红 |
| M2 | **合法 TOML 但 `mcp_servers` 非 Table 零写入** | 集成 | 预置 `config.toml` 为 `mcp_servers = "oops"\n` 及 `mcp_servers = [1, 2]\n` 两组 | 同 M1：返回 `Err`、原文件逐字节不变、无其他资产落盘 | 用 `as_table_mut().unwrap_or_insert()` 强覆盖非 Table → 原文件被改写 → 红 |
| M3 | **保格式编辑与空 `[mcp_servers]` 清理** | 集成 | 预置含注释、其他表 `[features]` 与兄弟服务 `[mcp_servers.other]` 的 `config.toml`；另设仅含 `[mcp_servers.forge]` 与注释的卸载夹具 | 安装后注释与 `[features]`/`[mcp_servers.other]` 原样保留；仅剩 `forge` 时卸载连带移除空 `[mcp_servers]` 表头；有兄弟服务时卸载保留 `[mcp_servers.other]`；文件不存在时卸载返回 `Absent` 且不建文件 | 用 `serde` 重写丢注释、或卸载遗留空 `[mcp_servers]`、或卸载空目录建空文件 → 断言红 |
| M4 | **反斜杠与三引号专家正文无损往返** | 单测 | 构造含 Windows 路径 `C:\Users\dev\forge\n`、三双引号 `"""code"""`、三单引号 `'''raw'''` 与换行符的合成专家正本 | `render_expert(Host::Codex, ...)` 输出经独立 `toml_edit::DocumentMut::from_str` 解析合法，解析出的 `developer_instructions` 字符串与输入正文（去尾标后）逐字符相等 | 改为手拼 `"""..."""` 模板 → 解析报语法错误或反斜杠被转义吃掉 → 红 |
| M5 | **剥离尾部 HTML 标记与 Codex 尾标分派** | 单测 + 集成 | 使用全部真实正本（末尾含 `<!-- forge-studio:expert -->`） | 解析出的 `developer_instructions` 不含 `<!-- forge-studio:expert -->`；渲染出的整个 `.toml` 文件尾带独立注释行 `# forge-studio:expert`；`expert::install` 遇无 `# forge-studio:expert` 的同名 `.toml`（即便正文中含旧 HTML 标记！）仍跳过并报 stderr、卸载不删 | 忘记剥离正本尾标 → `developer_instructions.contains("<!-- forge-studio:expert -->")` 红；`expert.rs` 未按宿主分派标记 → 含 HTML 标记的无 `# forge-studio:expert` 文件被误覆/误删 → 红 |
| M6 | **只读 `sandbox_mode` 二分守卫** | 单测 | 遍历 `expert::EXPERTS` 全集（含 `task-reviewer`、`triage-analyst`、`test-master` 及所有含 `write`/`edit`/`pwsh` 专家） | 解析每份 TOML：仅上述 3 位含 `sandbox_mode == "read-only"`，其余全部缺失 `sandbox_mode` 键（非空串）；全部 `name` 不与 `default`/`worker`/`explorer` 重名 | 漏判无 `tools` 字段的 `test-master`、或给非只读专家多写 `sandbox_mode` → 断言红 |
| M7 | **跨宿主 `codex` ↔ `agy` 整树差异备份与零残留** | 集成 | 项目级先装 `codex`（`.agents/skills/grilling/` 含 `SKILL.md` + `agents/openai.yaml`），再装 `agy`；反向先装 `agy` 再装 `codex` | 1) 触发备份到 `.forge/backup/agy/<UTC>/skills/grilling/`，备份树完整保留原 `SKILL.md` 与 `agents/openai.yaml`；2) 覆盖后目标 `.agents/skills/grilling/agents/openai.yaml` **不存在**（无跨宿主残留）；3) 同宿主重复安装（整树一致）不创建 `.forge/backup/` | 只比对 `SKILL.md` 不扫子树、或覆盖前不清理旧目录 → `agents/openai.yaml` 残留或漏备份 → 红 |
| M8 | **备份失败 fail-closed 中止覆盖** | 集成 | 在项目级将 `<项目>/.forge/backup`（或目标备份文件父路径）预置为**同名普通文件**（跨 Windows/macOS/Linux 三平台稳定触发目录创建/拷贝 IO 错误，不依赖 `chmod`） | 安装返回 `Err`；旧 `.agents/skills/<name>/` 全部文件与字节原样保留（未被删除或半写） | 先删旧目录再拷贝、或忽略备份错误继续写盘 → 旧目录受损或返回 `Ok` → 红 |
| M9 | **同批共用时间戳与同秒碰撞序号** | 单测 + 集成 | 固定注入 UTC 时间点 `2026-12-15T10:30:45Z`：1) 同一次安装触发多个技能（如 6 项）差异；2) 同一秒内二次触发差异安装（预置已有 `2026-12-15T10-30-45Z` 目录） | 1) 6 项技能全部落入同一个 `2026-12-15T10-30-45Z/skills/<name>/`（无冒号，匹配正则 `^\d{4}-\d{2}-\d{2}T\d{2}-\d{2}-\d{2}Z$`）；2) 第二次落 `2026-12-15T10-30-45Z-1`，第三次落 `...-2`；3) 安装输出 stdout 打印实际备份目录路径 | 每个技能各自取时间戳、或未做碰撞递增覆盖前次备份 → 路径断言红 |
| M10 | **卸载不误删用户自放文件与逐级清目录** | 集成 | 安装后在 `skills/grilling/` 放用户文件 `notes.txt`、在 `skills/grilling/agents/` 放 `custom.yaml`；另保留 `skills/to-spec/` 纯净无自放文件 | 卸载后：1) `grilling/SKILL.md` 与 `grilling/agents/openai.yaml` 被删，但 `notes.txt` 与 `agents/custom.yaml` 字节完好、非空目录保留；2) `to-spec/` 无自放文件，其目录被清理；3) 若所有技能目录均变空则 `skills/` 一并清理 | 用 `remove_dir_all` 粗暴删技能目录 → 用户哨兵文件丢失 → 红 |
| M11 | **越界负断言（哨兵法）** | 集成 | 安装前预置哨兵：`~/.codex/hooks.json`、`<项目>/.codex/hooks.json`、`<项目>/AGENTS.md`（写入已知字节）；并断言 `~/.agents/skills/` 不存在 | `install` 与 `uninstall`（user 与 project 两个 scope）执行后，三个哨兵文件字节逐字节未变，`~/.agents/skills/` 未被创建 | `hooks::install` 未对 Codex 短路、或项目级误写 `AGENTS.md`、或用户级误写 `~/.agents/skills/` → 哨兵字节变化或目录出现 → 红 |
| M12 | **`forge hook --agent codex` 前置短路** | 黑盒 e2e | 隔离 `HOME`/`FORGE_HOME` 指向不存在或不可写路径，**不喂有效 JSON**（空 stdin 或非法串 `"not-json"`），遍历 `pre-tool-use`、`worker-start`、`worker-stop`、`stop` 四入口 | 四个入口均：退出码 `== 0`、stdout **严格为空**（`out.stdout.is_empty()`）、stderr 非空且含不支持诊断语义；且未在临时根下创建 `forge.db` | 未在 `hook::run()` 最前端短路而先跑 `assemble()` 或 `normalize()` → 错误变成开库/JSON 解析错误或建出 `forge.db` → 红 |

## 5. 核心守卫断言清单（评审波可红性抽样权威母体）

评审波按本清单核对代表性守卫断言在场，不自行重选抽样对象：

| # | 核心守卫断言 | 所在层 | 可红方式 |
|---|---|---|---|
| G1 | Codex 安装全程 `CommandRunner` 调用次数 `== 0`（断言零调用替身） | function 进程内集成 | 若实现调用 `codex mcp add` → 替身立即 panic/计数非零 → 红 |
| G2 | `config.toml` 非法 TOML 或 `mcp_servers` 非 Table 时返回 `Err`、原文件字节不变且零落盘 | function 进程内集成 | 放松解析校验或调整落盘顺序 → 断言红 |
| G3 | 专家 TOML 经独立 `toml_edit` 解析合法，含反斜杠与三引号正文无损往返且不含 `<!-- forge-studio:expert -->` | function 单测 | 改为字符串拼接或漏剥离 HTML 标记 → 断言红 |
| G4 | `sandbox_mode = "read-only"` 仅出现在 `task-reviewer` / `triage-analyst` / `test-master`，其余专家省略该键 | function 单测 | 删任一只读特判或误设默认 `read-only` → 断言红 |
| G5 | `disable-model-invocation: true` 技能生成 `agents/openai.yaml`（含 `allow_implicit_invocation: false`），其余技能不生成 | function 进程内集成 | 撤判定分支（全生成或全不生成）→ 断言红 |
| G6 | 项目级 `codex` → `agy` 覆盖触发整树备份到 `.forge/backup/agy/<UTC>/skills/<name>/` 且目标目录不残留 `agents/openai.yaml` | function 进程内集成 | 删清理旧目录逻辑或仅比对 `SKILL.md` → 断言红 |
| G7 | 备份父路径不可创建（同名文件占坑）时返回 `Err` 且旧技能目录字节完好 | function 进程内集成 | 先删旧目录后拷贝或吞掉备份错误 → 断言红 |
| G8 | `forge codex` 透传测试中，向量单测与假 `codex` 脚本实收参数均不含 `--dangerously-bypass-approvals-and-sandbox` | function 单测 + public-api e2e | 注入该权限标志 → 双层同红 |
| G9 | `forge codex` 在 `--dir` 不存在/为文件、或 `PATH` 缺 `codex` 时非零退出、stderr 写明原因且哨兵结果文件未创建 | public-api e2e | 漏校验 `--dir` 或仍尝试 spawn → 哨兵或退出码红 |
| G10 | `forge hook <entry> --agent codex` 四入口退出码 0、stdout 为空、stderr 有不支持诊断且不开库 | public-api e2e | 删前置短路分支或误写 stdout / 非零退出 → 断言红 |
| G11 | `install`/`uninstall --agent codex` 哨兵守卫：`~/.codex/hooks.json`、`.codex/hooks.json`、`<项目>/AGENTS.md` 字节未变 | function 进程内集成 | `hooks.rs` 对 Codex 误写或项目级误写 `AGENTS.md` → 哨兵红 |

## 6. 测试预算配比

按「精确执行（改动面 = 执行面）/ 全量仅属回归面 / CI 门禁分层（快层进提交门禁，慢层进收口/发布轮）」三条判据评估：

| 测试层 | 承担 AC 数 | 建议测试文件落点 | 执行成本 | 门禁轮次 |
|---|---:|---|---|---|
| function 白盒单测 | 19 | `src/install/{host,mcptoml,render,skill}.rs`、`src/codex.rs`、`src/hook/agent.rs`、`tests/{method_text,experts,skills}.rs` | 毫秒级 | 提交门禁快层（`cargo test --lib` + 精确测试目标） |
| function 进程内集成 | 35 | `tests/install_codex.rs`、`tests/install_skill_backup.rs`、`tests/experts.rs`、`tests/skills.rs` | 亚秒~秒级（纯 tempdir 内存/本地临时 IO） | 提交门禁 |
| public-api 黑盒 e2e | 14 | `tests/cli_codex_passthrough.rs`、`tests/cli_codex_flags_exit.rs`（含 `install`/`uninstall --agent codex` 与 `hook --agent codex` CLI 契约） | 秒级（每个用例 spawn 假脚本，无网络） | 全量回归 / `cargo gate` |
| 真机端到端取证 | 8 | 人工走查，证据落 `.forge/tmp/codex-install-e2e/`（不入 git） | 分钟级（真实 `codex-cli 0.177.4` 交互） | 交付验收前一次性执行 |
| docs / chore | 3 | `.forge/docs/codex.md`、`.gitignore`、`cargo gate` | — | 收口核验 |

配比自检：高频回归面（占位符、TOML 序列化、备份路径/差异、参数构造、hook 前缀）全部落快层（54/78 ≈ 69%）；黑盒 e2e 仅收口 14 条纯 CLI 装配契约，不把安装文件细节重复搬上慢层；8 条真实宿主协议与端际联动收口于真机取证，符合成本倾斜与零假绿纪律。

## 7. 本机 `codex-cli 0.177.4` 真机端到端取证清单

> 参照 [agy-install/design/test-strategy.md](../../agy-install/design/test-strategy.md) §6 风格。证据留存 `.forge/tmp/codex-install-e2e/`（不入 git），**绝不修改或污染用户原有 `~/.codex` 配置**。

### 7.1 事前基线快照（执行安装前必做）

在 `.forge/tmp/codex-install-e2e/` 记录真实 `~/.codex` 事前基线：

1. 版本核对：执行 `codex --version`，确认输出 `codex-cli 0.177.4`（及 `which codex` 指向 `/opt/homebrew/bin/codex`）。
2. 目录与校验和快照：
   - 列出 `~/.codex/` 树结构，保存至 `baseline-tree.txt`；
   - 对既有 `~/.codex/config.toml`、`~/.codex/hooks.json`、`~/.codex/AGENTS.md`（若存在）及既有 `~/.codex/skills/` 计算 SHA-256 摘要并备份只读副本到 `.forge/tmp/codex-install-e2e/baseline/`。
3. 准备一次性临时测试项目目录：`.forge/tmp/codex-install-e2e/scratch-proj/`（初始化空 git 仓库以便 `forge` 项目键解析）。

### 7.2 逐步端到端取证步骤（对应目标 6 前 6 条 AC）

| 步骤 | 操作 | 对应 AC | 必须留存的证据 |
|---|---|---|---|
| 1. 用户级安装 | 用本次构建的 `forge` 执行 `forge install --agent codex --scope user` | 目标 6-1 | 命令 stdout（含同名冲突提示）；`~/.codex/config.toml` 新增 `[mcp_servers.forge]` 且原有表与注释完好；`~/.codex/AGENTS.md` 托管块、`~/.codex/skills/` 6 项（`grilling` 含 `agents/openai.yaml`）、`~/.codex/agents/*.toml` 清单 |
| 2. MCP 发现 | 执行 `codex mcp list` | 目标 6-1 | 终端输出明确列出 `forge` 服务，保存至 `mcp-list.txt` |
| 3. 启动器工作目录 | 执行 `forge codex --dir .forge/tmp/codex-install-e2e/scratch-proj` | 目标 6-2 | 在启动后的会话中确认进程工作目录为该临时目录（如首轮让 codex 报出 `pwd` 或检查进程 cwd），截屏/保存记录 |
| 4. MCP 读/写/流转闭环 | 在该 codex CLI 会话中依次触发：`mcp__forge__forge_dirs` → `mcp__forge__create_spec`（创建临时草稿 spec）→ `mcp__forge__transition_spec`（送审至 `awaiting_acceptance`/`awaiting_approval`） | 目标 6-3、6-4、6-5 | 1) 三次工具调用与回执记录（且未触发人工审批弹窗，验证 `default_tools_approval_mode = "approve"` 生效）；2) 在 dsh / Forge Studio 侧调用 `list_specs` / `query_spec` 读回该 spec 的草稿与待评审状态（注意：取证完毕清理或废弃该临时测试 spec，不污染正式项目库） |
| 5. 子代理委派 | 在会话中按名委派 `design-reviewer` 对临时规格或片段做一次评审 | 目标 6-6 | 对话记录显示 `spawn_agent` 唤起 `design-reviewer` 并返回评审意见，无 TOML 解析错误或未知子代理报错 |
| 6. 用户级卸载 | 执行 `forge uninstall --agent codex --scope user` | 目标 6-7、6-8 | 进入 §7.3 逐项核对清单 |

### 7.3 卸载复原逐项核对清单

执行卸载后，逐项比对 §7.1 的基线快照，全部勾选方可通过：

- [ ] `~/.codex/config.toml` 中 `[mcp_servers.forge]` 已移除；若原有文件存在，其余配置表、注释与原有兄弟服务与基线语义一致且未损坏（若原本无 `[mcp_servers]`，空表头已清理）。
- [ ] `~/.codex/AGENTS.md` 中 `<!-- forge-studio:tenets v0 -->` 至 `<!-- /forge-studio:tenets -->` 托管块已移除；标记外原有内容与基线逐字节一致。
- [ ] `~/.codex/skills/` 下本应用写入的 6 项技能（含 `grilling/agents/openai.yaml`）已移除且空目录已清理；基线中原有的其他用户技能 SHA-256 与基线完全一致。
- [ ] `~/.codex/agents/` 下带 `# forge-studio:expert` 标记的专家 `.toml` 全部移除；原有非本应用文件完好。
- [ ] `~/.codex/hooks.json` 的 SHA-256 与安装前基线完全一致（安装与卸载全程零触碰）。
- [ ] `codex mcp list` 不再列出 `forge`。
- [ ] 清理 `.forge/tmp/codex-install-e2e/scratch-proj/` 及临时测试 spec（验收归档后按过程文档纪律清理）。

## 8. 既有测试改动影响核查

- `crates/forge-cli/tests/method_text.rs`：保留全部 Claude Code / Antigravity 断言不动，新增 `Host::Codex` 渲染分支断言（`mcp__forge__<name>`、`spawn_agent`、`request_user_input`、全资产无 `{{` 残留）。
- `crates/forge-cli/tests/experts.rs`：保留既有 Claude Code / Antigravity 断言与逐字节基线不动，新增 Codex TOML 渲染与归属标记参数化覆盖。
- `crates/forge-cli/tests/skills.rs`：保留既有 6 项技能正本与 Claude/Agy 安装断言不动，新增 Codex 技能落点与 `agents/openai.yaml` 判定覆盖。
- 原则：既有断言零删除、零放宽，目标 3 第 13 条「既有 Claude Code 与 Antigravity 的安装与渲染测试全部保持通过」以全量运行既有测试文件验证。

## 9. 风险与待裁决事项

1. **【待裁决】专家总数 17 位 vs 18 位（`forge-worker`）**：`crates/forge-cli/src/install/expert.rs:11-84` 的 `EXPERTS` 实为 **18 项**（17 位领域专家 + `forge-worker`），其中只读 3 位、非只读 **15 位**；而 `codex-install/spec.md` 多处写作「17 位专家 / 其余 14 位」。
   - **建议（推荐）**：Codex 安装与测试统一遍历 `expert::EXPERTS` 全集（18 项，3 只读 + 15 非只读），不特判排除 `forge-worker`（保持三宿主一致且为 `codex-dispatch` 预留）；同步确认是否更新 spec 措辞计数。
2. **【事实核销】AC 总数实为 78 条**：`codex-install/spec.md` §6 逐条清点为 78 条（19+14+13+9+13+10），本策略已按 78 条全覆盖，评审波与拆解任务以实际条目为准。
3. **【架构接线注意】`install/hooks.rs` 对 Codex 必须零写入**：当前 `install::run_with_reporter` 末尾无条件调用 `hooks::install`/`hooks::uninstall`，新增 `Agent::Codex` 时须显式返回 `Absent` 且不触碰 `hooks.json`；本策略已用 M11/G11 哨兵用例锁定。
4. **`--dir ""` 空串行为**：与 `agy-install` 同源，复用 `claude::validate_dir`（空串按不存在路径报错退出），e2e 用例按非法输入覆盖；若实现侧另有变更须回签。
5. **非 Plan 模式下 `request_user_input` 的宿主行为差异**：`spec.md` §3.2 已核销非 Plan 模式下 Codex 可能退回文字追问，真机取证不把 `request_user_input` 弹窗形态作为必选判据，只按目标 6 明确的 8 条 AC 取证。
