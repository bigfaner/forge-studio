# forge-cli-discovery 设计

> Spec：[../spec.md](../spec.md)。本文汇总 [architecture.md](architecture.md)（architect）与 [ui-design.md](ui-design.md)（ui-designer）的产出，按 Goal 对齐 AC，不新增设计；使用方式见 [api-usage.md](api-usage.md)、[ui-usage.md](ui-usage.md)。章节号 `A §n` 指 architecture.md，`U §n` 指 ui-design.md。

## 0. 两条入口，一组核心

```mermaid
flowchart LR
  CLI["forge-cli<br/>install / uninstall"]
  UI["forge-ui<br/>集成页 · MCP 页 · Hooks 页 · 设置页"]
  CLI --> C1["forge-agents<br/>install::run · capabilities::run_with_enabled_custom<br/>registry / mcpjson / mcptoml · mcp_read"]
  UI --> C1
  CLI --> C2["forge-infra::forge_home<br/>discover · locate · place · settings · zshrc"]
  UI --> C2
  C1 -.->|"forge_home"| C2
```

入口只差输入，不差规则：

| 入口 | `exe` | forge 根 | 重复策略 |
|---|---|---|---|
| `forge-cli install` | `current_exe()` | `discover_forge_home(&SystemProbe)`，组合根发现、参数注入（A §4.2） | 宿主默认（`duplicate_override = None`） |
| `forge-ui` | `locate_forge_cli(settings.forge_cli_path, studio.forge_root, …)` | `studio.forge_root`，shell 注入 `IntegrationPageEnv.forge_home`（A §3.3） | 行内「更新」与含待更新行的「整体安装」传 `Overwrite`；其余 `None` |

## 1. Goal 1 解析器单源

- 模块与公开面：`forge_home::{mod, cli_locate, placement, settings, zshrc}`，子模块间唯一依赖 `placement → cli_locate`；`zshrc` 挂在 `forge_home` 下的理由与改名触发条件见 A §1.1–1.2。
- `EnvProbe` 增 `path_is_executable` 默认方法（存在即可执行），`SystemProbe` 在 Unix 覆写为权限位判定；其余 7 处实现零改动（A §1.3）。PATHEXT 只补全第 1、2 级；第 5 级 Windows 只认 `forge.exe`。
- **无效候选规则在核心（fail-closed）**：`locate_forge_cli` 对非绝对、不存在或不可执行的 `explicit`（含 `FORGE_CLI_PATH`）返回 `None`、不落级；设置页的即时提示只是调核心校验器 `validate_explicit` 做镜像（U §1.2）。
- `forge-cli install` 不经解析器，`command` 直取 `current_exe()`；`forge_root()` 在 `main.rs::install_exit_code` 发现而非适配层内，避免单测触真机 `~/.dsh/forge`（A §4.2）。
- UI 消费：`catalog::forge_cli_location(forge_home)` 取代 `locate_forge` / `forge_exe`；`IntegrationPageEnv::system()` 不再自行发现（A §3.3、U §2.5）。

AC 对齐：`forge_cli_path` / `locate_forge_cli` 签名、五级短路、Unix 可执行位、Windows 拼名与 PATHEXT、无平台分支、非绝对 `explicit → None`、皆未命中 `None` → A §1.1、§1.3；install 四条 → A §4.2、api-usage §3。

## 2. Goal 2 随 Studio 落位

- 流程与各态：source 不存在 `Ok(None)`；`create_dir_all` 失败 `RootNotWritable`；`Placed` / `UpToDate` / `Refreshed`；`sha2` 摘要；`fs::copy` 保留权限位；rename 失败删 tmp 返 `Replace`（A §2.1）。
- `PlaceError { code: PlaceErrorCode, path, source: io::Error }`，`code.as_str()` 为稳定机器码（A §2.2）。
- UI 映射只在 `shell.rs` 一处：`report_placement_failure(sink, &PlaceError)` → `report_degraded(sink, "forge-cli-placement", "-", code, detail)`；`Studio::new` 在 `with_loaders` 后 `background_spawn` 一次，`Ok(None)` 与 `Ok(Some(_))` 不记诊断，首屏不等待（A §2.3）。
- 无界面：落位四条 ui AC 全部零用户可见面，理由见 U §4。

AC 对齐：`Ok(None)`、三态、替换失败保原文件、可执行位、建 `bin/`、不触库、四错误码 → A §2.1–2.2；后台 Task、不记诊断、进诊断、不影响启动 → A §2.3、U §4。

## 3. Goal 3 设置与 PATH

- `settings`：`StudioSettings { #[serde(default)] forge_cli_path: Option<PathBuf> }`，`load` 三臂（缺失 → 默认、损坏 → 默认 + 警告文本、正常），`store` 原子写；口径逐项对齐 `capabilities/manifest.rs`（A §3.1）。
- `write_atomic`：forge-infra 自带模块私有一份，`settings` 与 `placement` 共用；仓库已有两份文本版在 forge-agents，下沉去重记为后续事项（§5）。
- `zshrc`：`is_enabled` / `enable` / `disable`，`ZshrcError { HomeMissing, Missing, ReadOnly, Symlinked, Io }`；读写不对称——缺失时读回「关」，只在动手开启时报错；`path_line` 单源供手抄行与匹配行（A §3.2）。模块不 `cfg` 门控，任何有 `HOME` 的平台可测。
- UI 数据通路：设置页持输入与开关状态，读写全在 `background_spawn`，render 只读快照；保存成功 emit `ShellStatus::ForgeCliChanged`，壳层 downcast 已挂载三页调各自重扫（A §3.3、U §2.6）。
- 界面：设置页第一张卡「Forge CLI」，路径项（输入框 + 「当前生效」二选一槽位）→ macOS 开关 + 手抄行 / Windows `setx` 手抄行 / Linux `export PATH` 手抄行；状态全集与组件对齐见 U §1.1–1.6；对 `ui-design.md 4.20` 的整节替换文案见 U §5.1。

AC 对齐：settings 读写五条 → A §3.1；`.zshrc` 四边界与追加 / 幂等 / 移除 → A §3.2；设置页回显、留空、重扫、「路径不存在」、「请填绝对路径」、三平台手抄行、开关 → U §1.2–1.5；设计稿增补 → U §5.1。

## 4. Goal 4 MCP 登记钉根

- 构造链：`InstallRequest` / `McpEnv` / `McpStep` 各增 `forge_home: &Path` 与 `duplicate_override: Option<DuplicatePolicy>`；`InstallRequest::system` 增参；`uninstall_mcp` 签名不变（内部以空串占位，卸载臂不读）；25 处 `InstallRequest` 字面量清单见 A §4.1、§4.6。
- CLI 侧：`forge_root()` → `InstallError::ForgeHome(io::Error)` 新变体；`uninstall` 同样先发现根（A §4.2）。
- **自定义条目同根**：`forge-cli install` 的自定义技能 / 专家改经 `capabilities::run_with_enabled_custom` 以 forge 根读取，与 Studio 同一入口、同一根；该函数自带的 `forge_home` 形参与 `request.forge_home` 两参合一归并行 spec（A §4.1）。
- 四写径 env 形态：Codex 子表 `[mcp_servers.forge.env]`、Claude 项目级与 Antigravity JSON `env` 对象、Claude 用户级 `claude mcp add … -e "FORGE_HOME=<根>" -- "<exe>" mcp`；复制文本对 `<exe>` 与 env 值加双引号，`claude` 参数数组不动（A §4.3）。
- 重复策略：`duplicate_override = Some(Overwrite)` 时整条重写；`None` 走宿主默认。Skip 窄口径补齐只在 CLI 侧生效——`same_command_args` 直比绝对路径、`env.FORGE_HOME` 缺失或不同才补写一个键，`Outcome::EnvPatched` 走 stdout；`block.rs` / `hooks_config.rs` 不复用（A §4.4）。
- 读面：`McpRegistered { Registered(entry), Stale(entry), Absent, RegistryForm, Invalid }`，`entry = { command: Option<String>, forge_home: Option<String> }`；`exe` 改 `Option`，未定位时落 `Registered`、不比对 env（spec 例外）；`McpView.command: Option<String>`，占位文案由 UI 渲染；注册表形态不可比对（A §4.5）。
- 界面：集成总览页头下横幅「未找到 Forge CLI，去设置指定路径」+「去设置」（只在集成总览挂，MCP / Hooks 页用说明行承载）；MCP 行 `Stale → 待更新（琥珀）+ 更新`，「更新」与含待更新行的整体安装走 `Overwrite`；行内 `<Forge CLI 路径>` 等宽斜体占位；MCP 页卡头「待更新」+ 说明行过期字段、无写入口；Hooks 页胶囊文案改「未找到 Forge CLI」（U §2、§3）。
- 金样：六格各落点加 `env`，`install_golden.rs` 在 `<EXE>` 之外增 `<FORGE_HOME>` 归一（A §4.6）。

AC 对齐：字段与覆盖参数、`forge_root()` 填入、`Err` 分支、自定义条目根 → A §4.1–4.2；四写径与手工命令 → A §4.3、api-usage §4、§7；Skip 补齐两条 → A §4.4；读面四条 → A §4.5；金样三条 → A §4.6；横幅 / 跳设置 / 待更新 / 更新 / 占位 / Hooks 文案 / 注入 → U §2–§3；占位不落盘 → A §4.5（`exe = None` 时 `entry_text` / `manual` 为 `None`）。

## 5. 改动面、跨 spec 与后续事项

- 改动面清单（供拆卡）：`InstallRequest` 字面量 25 处、`InstallRequest::system` 4 处、`McpEnv` / `install_mcp` / `uninstall_mcp` 调用 12 处、`mcp_registered` / `mcp_registration` / `mcp_view` 36 处、金样六格——见 A §4.6。
- 跨 spec 规则核对：与 `studio-integration-item-actions`、`capability-page-shared-shell`、`capability-scope-consolidation`、`forge-ui-layering-read-paths`、`bug-paydown-6`、`studio-keyboard-ergonomics` 无「合起来成死路」的冲突；`capability-scope-consolidation` 与本 spec 并行改 `mcp_read.rs` / `views.rs`，合并顺序需对齐（A §5）。
- 并行 spec 未提交改动（`install/mod.rs`、`capabilities/mod.rs`、`integration_page.rs`、`.forge/docs/architecture.md`）与本 spec 范围重叠：拆卡前先让其落地，`file:line` 以落地后的工作树为准。
- 并行 spec 写进 `.forge/docs/architecture.md` 的「`McpEnv`（forge 根、可执行文件）」与代码不符（`McpEnv.root` 是落点根），应改为「落点根、可执行文件」并补「forge 根」；不属本 spec 写范围，由对方在该段落地前改。
- 后续事项（不在本 spec）：`write_atomic` 三份 tmp→rename 去重；`run_with_enabled_custom` 的 `forge_home` 与 `request.forge_home` 两参合一；「随包 forge」打包与安装器写 PATH 归节点 12；Hook 钉库另立 spec。

## 6. 裁决记录

| # | 事项 | 结论 | 落点 |
|---|---|---|---|
| 1 | 「更新」撞 Skip 写径 | 规则进核心：`duplicate_override` 参数，两入口同经；显式「更新」与含待更新行的整体安装传 `Overwrite`，CLI 传宿主默认 | AC「`duplicate_override`」「更新…Overwrite」；A §4.1、§4.4；U §2.3 |
| 2 | CLI 自定义条目读错根 | 改经 `run_with_enabled_custom` 以 forge 根，与 Studio 同一入口 | AC「自定义技能 / 专家…同一根」；A §4.1 |
| 3 | 手工命令引号 | 复制文本对 `<exe>` 与 env 值加双引号 | AC「手工登记命令文本…加双引号」；api-usage §7 |
| 4 | 路径须绝对 | 规则进核心：非绝对 `explicit → None`；设置页镜像 | AC「非绝对路径的 `explicit`」「请填绝对路径」；A §1.3、U §1.2 |
| 5 | Linux PATH 项 | 常显 `export PATH` 手抄行，无开关 | AC「Linux 设置页常显手抄行」；U §1.4 |
| 6 | Hooks 页文案 | 改「未找到 Forge CLI」 | AC「Hooks 页…胶囊文案」；U §2.5 |
| 7 | 横幅范围 | 只挂集成总览 | U §2.1 |
| 8 | `write_atomic` | forge-infra 自带一份，去重记后续 | A §3.1；§5 |
| 9 | 并行 `architecture.md` 措辞 | 由对方改为「落点根、可执行文件」并补「forge 根」 | §5 |
| 10 | 读面过期判定缺 `exe=None` 例外（拆解复核） | `exe` 未定位时维持「已登记」，不比对 env | AC「已登记但内容过期」；A §4.5 |
| 11 | 绝对但无效的 `explicit`（拆解复核） | 非绝对、不存在或不可执行 → `None` 不落级，`FORGE_CLI_PATH` 同规则 | AC「无效 `explicit`」；A §1.3 |
| 12 | `uninstall` 触 forge 根（拆解复核） | 方案段补「`uninstall` 同样先发现根」 | spec §4 |
