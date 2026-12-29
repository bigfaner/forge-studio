# Forge CLI 定位与随 Studio 落位：forge 根 bin 正位、FORGE_CLI_PATH、MCP 登记钉 forge 根

## 术语

- **forge 根**：`discover_forge_home(probe)` 成功返回的 `ForgeHome.root`。Studio 与 dsh-forge 共用的 forge home，库在 `<forge 根>/db/forge/forge.db`。`FORGE_HOME` / `DSH_HOME` / 平台应用数据目录三级只在所指路径下**已有库**时命中，否则回落用户默认根 `~/.dsh/forge` 并建 `db/forge/` 目录（不开库、不迁移）。本 spec 不改 `discover_forge_home`，只消费其结果；运行期 MCP 子进程仍按既有回退语义取根。
- Studio 侧 forge 根 = `studio.forge_root`（`forge-ui/src/shell.rs:266` 装配）；CLI 侧 = `discover_forge_home(&SystemProbe)` 成功返回的 `root`。函数内不二次发现。
- `$FORGE_HOME` 在本文只作环境变量名；目录一律写 `<forge 根>/…`。

## 用户旅程

```mermaid
flowchart LR
  U(("用户")) --> I["安装 Studio（随包 forge 由打包 spec 交付）"]
  I --> F["首启：同目录有 forge 则后台落到 <forge 根>/bin，没有则跳过"]
  F --> S["集成页：MCP 登记写绝对路径 + env.FORGE_HOME"]
  S --> H["宿主 Agent 拉起 forge mcp → 落到同一个库"]
  U --> P["设置页：可改 Forge CLI 路径；macOS 可一键加入 PATH"]
```

**根本需求界定**：用户不是开发者，机器上没有 cargo、PATH 里没有 forge；Studio 安装即应带同版本 Forge CLI，并让宿主拉起的 `forge mcp` 与 Studio 看同一个库。现状是解析器只看「Studio 同目录 + 进程 PATH」且住在 UI 里（`forge-ui/src/catalog.rs:756`），MCP 登记不带 `FORGE_HOME`（`forge-agents/src/install/mcptoml.rs:76`），GUI 启动的 Studio 与宿主各按各的环境变量落库，于是出现「安装失败：未找到 forge 可执行文件」与「两个 forge.db 查出两份事实」。

**范围边界**：「随包 forge」的打包配置与「Hook 钉库」不在本 spec。前者归节点 12 的 spec，本 spec 只保证同目录有 forge 即落位；后者另立 spec，本 spec 只钉 MCP 写径。Windows 安装器状态检测不在本 spec。

**意图**：`fix` + `enhancement`。

**门禁与纪律**：

- 两条入口只差输入不差规则：`forge-cli` 与 `forge-ui` 调同一组核心能力（解析器、落位、MCP 写径），入口只负责提供输入——CLI 给 `current_exe()` 与 `discover_forge_home` 的根，UI 给 settings 与 `studio.forge_root`。
- 解析器与落位放 `forge-infra::forge_home`，与 `discover_forge_home` 同模块；调用方传 forge 根，函数内不二次发现；UI 只消费 typed 结果。
- 平台差异隔离在 `#[cfg(unix)]` / `#[cfg(windows)]`：Unix 看可执行位；Windows 固定拼 `forge{EXE_SUFFIX}`（`std::env::consts::EXE_SUFFIX`），PATHEXT 只用于第 1、2 级用户给的路径。
- `explicit` 必须是绝对、存在且可执行：否则由解析器判为无效候选，返回 `None` 不落级；`FORGE_CLI_PATH` 同一条规则。
- 找不到返回 `None`；禁止把 `<Forge CLI 路径>` 之类占位符写入任何宿主配置或安装记录。
- 落位在后台 Task；失败经 `PlaceError` typed → UI 侧 `report_degraded(stderr_diag_sink(), "forge-cli-placement", …)` 进诊断，不影响启动；原子替换。
- `env.FORGE_HOME` 的取值单一来源见「术语」第二条。
- `.zshrc` 读写落 forge-infra（`forge-ui-std-fs-read-allowlist` 不新增放行）。

## 方案

### 1. 解析器：七级顺序，forge 根 bin 优先、覆盖已安装路径

`forge_cli_path(forge_home: &Path) -> PathBuf` 返回 `<forge 根>/bin/forge{EXE_SUFFIX}`。

`locate_forge_cli(explicit: Option<&Path>, forge_home: &Path, probe: &impl EnvProbe, studio_dir: Option<&Path>) -> Option<ForgeCliLocation { path, level }>`，顺序：

1. `explicit`（设置页显式路径，来源见 §3）
2. `FORGE_CLI_PATH` 环境变量（自动化 / 开发）
3. `forge_cli_path(forge_home)`（产品正位，§2 落位）
4. `CARGO_HOME/bin` 或 `~/.cargo/bin`（`cargo install` 已安装路径）
5. 进程 PATH（Windows 只认 `forge.exe`，不认 `.cmd/.bat` shim）
6. 登录 shell PATH（Unix 下经 `$SHELL -lc` 解析，兼容 Finder / launchd 启动）
7. `studio_dir`（Studio 可执行文件同目录 / bundle 内携带副本）

`explicit` 非绝对、不存在、不可执行或未通过身份校验（`<候选> version` 退出 0 且输出单行 semver）时视为无效候选，返回 `None`、不落级；`FORGE_CLI_PATH` 同一规则。第 3–5 级候选采用前同样执行身份校验，未通过则视为未命中继续向下探测。设置页的即时提示只是调核心校验器做镜像。

调用方传根：Studio 侧以 `studio.forge_root` 经 `IntegrationPageEnv.forge_home` 注入，`IntegrationPageEnv::system()` 不再自行发现；集成页、Hooks 页、MCP 页都经它取路径，未找到时 Hooks 页胶囊文案「未找到 Forge CLI」。CLI 侧传 `discover_forge_home(&SystemProbe)` 成功返回的 `root`，`Err` 以 `InstallError` typed 变体报错。

`forge-cli install` 不经解析器：`command` 直接取 `current_exe()`，不读 `studio-settings.json`、不看 `FORGE_CLI_PATH`；`current_exe()` 失败仍按今天报 `InstallError::Io`。

### 2. 随 Studio 落位

`place_forge_cli(source: &Path, forge_home: &Path) -> Result<Option<Placement>, PlaceError>`，`Placement { Placed | UpToDate | Refreshed, path }`：

- source 不存在 → `Ok(None)`，不进诊断。`cargo run` 与现有 `bundle-*` 脚本都不出 forge，这是常态。
- 目标不存在 → `Placed`；摘要相同 → `UpToDate`；不同 → 原子替换 `Refreshed`。
- `<forge 根>/bin/` 不存在时创建；不打开库、不建 `db/`、不触发迁移。
- `PlaceError { code: RootNotWritable | SourceRead | Digest | Replace, path }`；Windows 下目标被宿主 `forge mcp` 占用时 `Replace` 进诊断，下次启动重试。
- Studio 启动后在后台 Task 调用，source = `current_exe()` 同目录的 `forge`，forge_home = `studio.forge_root`。

### 3. 设置项

设置页新增「Forge CLI 可执行文件路径」：用户级项，随当前 forge 根持久化（`<forge 根>/studio-settings.json`），切根需重设；留空自动探测。读写下沉 `forge-infra::forge_home::settings`，结构只含 `forge_cli_path: Option<PathBuf>`，口径对齐 `crates/forge-agents/src/capabilities/manifest.rs` 先例（`#[serde(default)]`、原子写、损坏回默认）；forge-infra 新增 `serde` / `serde_json` 依赖。路径校验三条：非绝对 → 即时提示「请填绝对路径」、不落盘；非空且不存在 → 即时提示「路径不存在」、不落盘；存在但未通过 Forge CLI 身份校验 → 即时提示「这不是 Forge CLI」、不落盘。`ui-design.md 4.20` 与 `studio-settings-page` 同步增补本项与 PATH 开关。

macOS「将 Forge CLI 加入 PATH」开关：开启态由 `~/.zshrc` 中带 `# forge-studio` 标记的 `export PATH="<forge 根>/bin:$PATH"` 行是否存在决定，不另存字段；开启追加、再点移除、幂等、旁常显手抄。只对交互式 zsh 生效，服务人手敲命令，不影响 MCP（已绝对路径 + env）。`~/.zshrc` 缺失 / 只读 / dotfiles 软链 / `$HOME` 缺席时返回 typed 错误、不创建也不改写该文件。

Windows 与 Linux 同口径：常显手抄行（Windows `setx PATH "%PATH%;<forge 根>\bin"`，Linux `export PATH="<forge 根>/bin:$PATH"`），无开关、不假设 shell；不实现安装器状态检测，安装器写 PATH 归节点 12 的 spec。

### 4. MCP 登记钉根

`InstallRequest` 与 `McpEnv` 增 `forge_home: &Path`（`InstallRequest::system` 同步增参；CLI 由 `discover_forge_home` 填，测试填 tempdir）。`forge-cli install` 的自定义技能 / 专家经 `capabilities::run_with_enabled_custom` 以同一 forge 根读取，与 Studio 同一入口、同一根。按写径枚举：

| 写径 | 落点 | env 写法 |
|---|---|---|
| Codex | `[mcp_servers.forge.env]` | `FORGE_HOME = "<forge 根>"` |
| Claude 项目级 | `.mcp.json` `mcpServers.forge.env` | `FORGE_HOME` |
| Claude 用户级 | `claude mcp add --scope user forge -e "FORGE_HOME=<forge 根>" -- "<exe>" mcp` | `-e` |
| Antigravity | `mcp_config.json` `mcpServers.forge.env` | `FORGE_HOME` |

`claude mcp add` 支持 `-e, --env <env...>`（`-e KEY=value`），已核实本机 `claude` CLI（2.1.236 (Claude Code)）帮助文本；手工登记命令文本同步带 `-e`，复制文本对 `<exe>` 与 env 值加双引号（只改文本，`claude` 参数数组不动）。

`McpEnv` 与 `InstallRequest` 增 `duplicate_override: Option<DuplicatePolicy>`：`Some` 时覆盖宿主默认重复策略。集成页行内「更新」与含待更新行的「整体安装」传 `Overwrite`——显式动作即对齐意图；`forge-cli install` 传 `None`，维持宿主默认策略。两入口同一写径。

`DuplicatePolicy::Skip` 窄口径补齐（CLI 侧生效）：已存在 `forge` 条目的 command/args 与当前一致而缺 `env.FORGE_HOME` 时补写 env 段、其余键与同级其他条目原样保留；其余情况维持跳过，由集成页与 MCP 页标「待更新」。`uninstall_mcp` 行为不改（整条移除含 env），`McpStep` 增字段后其构造处同步。

读面：`mcp_read.rs` 暴露已登记条目的 `command` 与 `env.FORGE_HOME`；`McpRegistered` 增「已登记但内容过期」态，注册表形态不比对。

首次副作用：`forge-cli install` 今天不触 forge 根，此后 `install` 与 `uninstall` 都先调用 `discover_forge_home` 发现根，根无库时会新建 `~/.dsh/forge/db/forge/` 目录（既有行为）。

金样：除各落点新增 `env.FORGE_HOME`（TOML 子表 / JSON `env` 对象）外逐字节不变；比对侧把 forge 根绝对路径归一为 `<FORGE_HOME>`，`<EXE>` 归一规则不变。

## 改动范围

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/forge-infra/src/forge_home/{mod,cli_locate,placement,settings,zshrc}.rs`、`crates/forge-infra/src/ports.rs` | 改 / 新 | 解析器、落位、设置持久化、`.zshrc` 读写；`EnvProbe` 增 `path_is_executable` 默认方法 |
| `crates/forge-infra/Cargo.toml` | 改 | 加 `serde` / `serde_json`（coding.md#deps） |
| `crates/forge-infra/tests/forge_home.rs` | 改 | 解析器五级、落位各态、设置与 `.zshrc` 边界测试 |
| `crates/forge-cli/src/install/mod.rs` | 改 | `command` 直取 `current_exe()`，填 `forge_home`，`Err` 分支；自定义条目改经 `run_with_enabled_custom` 以 forge 根读取 |
| `crates/forge-cli/tests/{install_golden,install_skill_backup,install_uninstall}.rs`、`crates/forge-cli/tests/fixture/golden/**` | 改 | 金样加 env、`<FORGE_HOME>` 归一；`InstallRequest` 字面量装配 |
| `crates/forge-agents/src/install/{mod,mcptoml,mcpjson,registry,mcp_read,permissions}.rs`、`crates/forge-agents/src/views.rs` | 改 | `InstallRequest` / `McpEnv` / `McpStep` 增 `forge_home` 与 `duplicate_override`、注册表 `-e`、Skip 补齐、读面暴露 command/env；`permissions.rs` 仅模块内测试构造器 |
| `crates/forge-agents/tests/{install_single,install_run,install_traversal,mcp_read,views}.rs`、`crates/forge-agents/tests/common/mod.rs` | 改 | env 写径、Skip 补齐、覆盖策略、新态读面测试；`InstallRequest` 字面量装配 |
| `crates/forge-ui/src/{integration_page,mcp_page,catalog,shell,hooks_page}.rs`、`crates/forge-ui/src/pages/settings.rs` | 改 | 消费解析器、落位接线、待更新判定与「更新」覆盖写径、Hooks 页文案、设置项与 PATH 开关；`IntegrationPageEnv::system()` 不再自行发现 |
| `crates/forge-ui/tests/{integration_install,visual/scenarios/integration,visual/scenarios/mcp}.rs` | 改 | 测试与走查 |
| `crates/forge-ui/tests/visual/scenarios/settings.rs` | 新 | 设置页走查 |
| `.forge/specs/forge-studio/design/ui-design.md` §4.20、`.forge/specs/studio-settings-page/spec.md` | 改 | 增补设置项与 PATH 开关 |
| `.forge/docs/roadmap.md`、`.forge/specs/forge-studio/spec.md` 节点 12 行 | 改 | 补「打包带 forge、安装器写用户 PATH」，macOS/Linux 打包同口径 |

## tiers 交付档位

- `internal-api`：解析器、落位、设置持久化、`.zshrc` 读写（追加 / 幂等 / 移除 / 边界）、MCP env 写径、覆盖策略参数与读面。
- `public-api`：`forge-cli install` 的 command 取值、自定义条目根、失败分支、金样、Claude 用户级手工命令文本。与 `forge install` 本机真机取证。
- `ui`：集成页 / MCP 页 / Hooks 页提示 / 待更新 / 跳设置 / 更新、落位接线、设置项、PATH 开关界面。与走查取证。
- `docs`：设计稿与 roadmap 增补。

## Goals 与 AC

### Goal 1 解析器单源

**解析器下沉 forge-infra::forge_home，五级顺序，forge 根 bin 正位，调用方传根；install 不经解析器。**

- `forge-infra::forge_home` 公开 `forge_cli_path(forge_home) -> PathBuf`，返回 `<forge 根>/bin/forge{EXE_SUFFIX}`。〔internal-api〕
- `forge-infra::forge_home` 公开 `locate_forge_cli(explicit, forge_home, probe: &impl EnvProbe, studio_dir) -> Option<ForgeCliLocation { path, level }>`，`level` 可区分五个来源等级。〔internal-api〕
- 五级候选同时存在时按「explicit > FORGE_CLI_PATH > forge 根 bin > studio_dir > PATH」命中，命中后不再向下探测；证据：每级一条单测。〔internal-api〕
- Unix 候选有可执行位才算命中。〔internal-api〕
- Windows 下第 3、4、5 级候选固定拼 `forge{EXE_SUFFIX}`。〔internal-api〕
- Windows 下仅第 1、2 级用户给的路径按 PATHEXT 补全，第 5 级不认 `.cmd/.bat`。〔internal-api〕
- `locate_forge_cli` 的签名与返回类型无平台分支。〔internal-api〕
- `locate_forge_cli` 对非绝对、不存在或不可执行的 `explicit` 与 `FORGE_CLI_PATH` 返回 `None`，不落级。〔internal-api〕
- 五级皆未命中时返回 `None`。〔internal-api〕
- `forge-cli install` 写入各宿主的 `command` 直接取 `current_exe()`，不调用 `locate_forge_cli`。〔public-api〕
- `studio-settings.json` 的 `forge_cli_path` 指向另一 forge 时，`forge-cli install` 写入的 `command` 仍为 `current_exe()`。〔public-api〕
- `FORGE_CLI_PATH` 指向另一 forge 时，`forge-cli install` 写入的 `command` 仍为 `current_exe()`。〔public-api〕
- `forge-cli install` 在 `current_exe()` 失败时仍报 `InstallError::Io`，不回退解析器。〔public-api〕

### Goal 2 随 Studio 落位

**同目录有 forge 即后台落到 forge 根/bin；摘要比对、原子替换；无 forge 不算失败。**

- `place_forge_cli(source, forge_home) -> Result<Option<Placement>, PlaceError>` 在 source 不存在时返回 `Ok(None)`。〔internal-api〕
- 目标不存在时落位并返回 `Placed`。〔internal-api〕
- 目标与 source 摘要相同时返回 `UpToDate`，目标文件不改。〔internal-api〕
- 摘要不同时原子替换并返回 `Refreshed`。〔internal-api〕
- 替换中途失败（含 Windows 目标被占用）返回 `PlaceError::Replace`。〔internal-api〕
- 替换失败后目标保持原文件、不留半写。〔internal-api〕
- Unix 下落位文件保留可执行位。〔internal-api〕
- `place_forge_cli` 在 `<forge 根>/bin/` 不存在时创建该目录。〔internal-api〕
- `place_forge_cli` 不打开库、不建 `db/`、不触发迁移。〔internal-api〕
- `PlaceError` 含 `RootNotWritable` / `SourceRead` / `Digest` / `Replace` 四个错误码与出错路径。〔internal-api〕
- Studio 启动后在后台 Task 调用 `place_forge_cli(source=同目录 forge, forge_home=studio.forge_root)`。〔ui〕
- `place_forge_cli` 返回 `Ok(None)` 时 Studio 不记诊断。〔ui〕
- 落位失败经 `report_degraded(stderr_diag_sink(), "forge-cli-placement", …)` 进诊断。〔ui〕
- 落位失败不影响启动与首屏。〔ui〕

### Goal 3 设置与 PATH

**设置页 Forge CLI 路径项随 forge 根持久化；macOS 加入 PATH 开关；Windows / Linux 同口径手抄。**

- `forge_infra::forge_home::settings` 从 `<forge 根>/studio-settings.json` 读出 `forge_cli_path`。〔internal-api〕
- `studio-settings.json` 结构仅含 `forge_cli_path: Option<PathBuf>`，字段带 `#[serde(default)]`。〔internal-api〕
- 文件缺失时读回 `forge_cli_path = None`。〔internal-api〕
- 文件损坏（非法 JSON 或类型不符）时读回默认值，不 panic。〔internal-api〕
- `settings` 写入 `<forge 根>/studio-settings.json` 为原子替换。〔internal-api〕
- `~/.zshrc` 缺失、只读、dotfiles 软链或 `$HOME` 缺席时 PATH 开关返回 typed 错误；证据：四种边界各一测试。〔internal-api〕
- 上述任一边界下 `~/.zshrc` 不被创建或改写。〔internal-api〕
- macOS 开启开关：向 `~/.zshrc` 追加带 `# forge-studio` 标记的 `export PATH="<forge 根>/bin:$PATH"` 一行。〔internal-api〕
- macOS 重复开启不重复追加。〔internal-api〕
- macOS 关闭开关时移除该标记行。〔internal-api〕
- macOS 设置页有「将 Forge CLI 加入 PATH」开关，开启态由 `~/.zshrc` 标记行是否存在决定。〔ui〕
- macOS 开关旁常显该行文本供手抄。〔ui〕
- 设置页展示「Forge CLI 可执行文件路径」项并回显当前值。〔ui〕
- 设置页「Forge CLI 可执行文件路径」留空保存即恢复自动探测。〔ui〕
- 保存后集成页立即按新路径重扫。〔ui〕
- 输入非空且不存在的路径时即时提示「路径不存在」。〔ui〕
- 输入非空且不存在的路径时不写入新值、保留旧值。〔ui〕
- 输入相对路径时即时提示「请填绝对路径」且不落盘。〔ui〕
- Windows 设置页常显手抄行 `setx PATH "%PATH%;<forge 根>\bin"`。〔ui〕
- Linux 设置页常显手抄行 `export PATH="<forge 根>/bin:$PATH"`。〔ui〕
- `ui-design.md 4.20` 增补「Forge CLI 可执行文件路径」项与「将 Forge CLI 加入 PATH」开关。〔docs〕
- `studio-settings-page` spec 增补同两项。〔docs〕

### Goal 4 MCP 登记钉根

**按写径枚举写 env.FORGE_HOME；覆盖策略参数化；Skip 窄口径补 env；集成页 / MCP 页 / Hooks 页新增待更新判定与统一文案。**

- `InstallRequest` 与 `McpEnv` 增 `forge_home: &Path`，`InstallRequest::system` 同步增参。〔internal-api〕
- `McpEnv` 与 `InstallRequest` 增 `duplicate_override: Option<DuplicatePolicy>`，`Some` 时覆盖宿主默认重复策略，两入口同经此参数。〔internal-api〕
- `forge-cli install` 把 `discover_forge_home(&SystemProbe)` 成功返回的根填入 `forge_home`。〔internal-api〕
- `forge-cli install` 在 `discover_forge_home` 返回 `Err` 时以 `InstallError` typed 变体报错。〔public-api〕
- `forge-cli install` 的自定义技能 / 专家经 `capabilities::run_with_enabled_custom` 以 `discover_forge_home` 返回的根读取，与 Studio 同一入口、同一根。〔public-api〕
- Codex `[mcp_servers.forge.env]` 写 `FORGE_HOME = "<forge 根>"`。〔internal-api〕
- Claude 项目级 `.mcp.json` 的 `mcpServers.forge.env` 写 `FORGE_HOME`。〔internal-api〕
- Claude 用户级注册表经 `claude mcp add --scope user forge -e "FORGE_HOME=<forge 根>" -- "<exe>" mcp` 写 env。〔internal-api〕
- Claude 用户级手工登记命令文本含 `-e "FORGE_HOME=<forge 根>"`，`<exe>` 与 env 值加双引号。〔public-api〕
- Antigravity `mcp_config.json` 的 `mcpServers.forge.env` 写 `FORGE_HOME`。〔internal-api〕
- Skip 策略下已存在 `forge` 条目且 command/args 与当前一致、缺 `env.FORGE_HOME` 时，补写 `env.FORGE_HOME` 段。〔internal-api〕
- 补写不改条目其余键与同级其他条目。〔internal-api〕
- 读面对文件形态已登记条目暴露 `command`。〔internal-api〕
- 读面对文件形态已登记条目暴露 `env.FORGE_HOME`。〔internal-api〕
- 文件形态已登记条目的 `command` 或 `env.FORGE_HOME` 与当前不一致时，读面返回「已登记但内容过期」；`exe` 未定位时维持「已登记」。〔internal-api〕
- 注册表形态条目不比对内容，读面维持「已登记」。〔internal-api〕
- 金样除各落点新增 `env.FORGE_HOME`（TOML 子表 / JSON `env` 对象）外逐字节不变。〔public-api〕
- 金样比对把 forge 根绝对路径归一为 `<FORGE_HOME>`。〔public-api〕
- 金样比对对 `command` 的 `<EXE>` 归一规则不变。〔public-api〕
- 集成页 MCP 行在「已登记但内容过期」时显示「待更新」。〔ui〕
- 集成页行内「更新」与含待更新行的「整体安装」以 `duplicate_override = Overwrite` 写入，过期条目重写后回到「已安装」。〔ui〕
- MCP 页对「已登记但内容过期」条目显示「待更新」。〔ui〕
- 未找到 Forge CLI 时页头提示文案为「未找到 Forge CLI，去设置指定路径」。〔ui〕
- 该提示可点击跳转到设置页。〔ui〕
- Hooks 页未找到 Forge CLI 时胶囊文案为「未找到 Forge CLI」。〔ui〕
- 未找到 Forge CLI 时集成页行内命令文案以 `<Forge CLI 路径>` 占位。〔ui〕
- `<Forge CLI 路径>` 不写入任何宿主配置或安装记录；证据：`exe=None` 时安装写径零写入。〔internal-api〕
- 集成页与 hooks 页的 forge 路径由 `locate_forge_cli(explicit=settings.forge_cli_path, forge_home=studio.forge_root, studio_dir=current_exe 同目录)` 得出；证据：forge-ui 中 `catalog::locate_forge` / `catalog::forge_exe` 定义零命中。〔ui〕
- 集成页的 forge 根由 shell 以 `studio.forge_root` 注入，`IntegrationPageEnv::system()` 不再自行发现。〔ui〕
- `IntegrationPageEnv.exe` 仍可注入，测试不依赖真实 Forge CLI。〔ui〕
- 集成页 MCP 登记与「待更新」比对使用的 forge 根同为 `IntegrationPageEnv.forge_home`（即 `studio.forge_root`）。〔ui〕
- `.forge/docs/roadmap.md` 节点 12 行含「打包带 forge、安装器写用户 PATH；macOS/Linux 打包同口径」。〔docs〕
- forge-studio spec 节点 12 行含同一句。〔docs〕
- 新增设置页走查场景并同步集成总览、MCP 页场景覆盖 `design/ui-usage.md` §7 核对表，完成 `--profile walkthrough` 真机取证（1280 档）。〔ui〕
- 隔离 HOME 与 FORGE_HOME 下以本机构建的 `forge` 执行 `install`，Codex / Claude 项目级 / Antigravity 文件落点均含 `env.FORGE_HOME = <forge 根>`。〔public-api〕
- 隔离 HOME 下经本机 `claude` CLI 执行 Claude 用户级登记，注册表条目带 `FORGE_HOME=<forge 根>`。〔public-api〕

## 设计引用

- FORGE_HOME 四级顺序与「仅库已存在才命中」：`.forge/docs/guide.md` 第八节；`crates/forge-infra/src/forge_home/mod.rs` `discover_forge_home`。
- 宿主配置落点：`.forge/docs/guide.md` 第六节。
- Claude 用户级注册表形态与 Skip 策略：`crates/forge-agents/src/agents/claude_code.rs`。
- 设置页整体设计：`.forge/specs/forge-studio/design/ui-design.md 4.20`、`studio-settings-page`。
- 打包带 forge 与安装器写 PATH：节点 12（`.forge/docs/roadmap.md`）。
- Hook 钉库：另立 spec，本 spec 不覆盖。
