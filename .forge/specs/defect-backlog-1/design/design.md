# 设计总览：缺陷清偿（一）

> 对应 Spec：[defect-backlog-1/spec.md](../spec.md)（已批准，4 Goals / 20 AC，档位 `internal-api` / `function` / `public-api` / `chore` / `docs`）。
> 本文由主会话按四份专家产出汇总成文，不另增主会话设计；细节以各专家正本为准：
> - 架构与接口蓝图（`architect`）：[architecture.md](architecture.md)
> - 对外 CLI 契约增量（`architect`，`public-api` 必出）：[api-usage.md](api-usage.md)
> - 四层测试策略与静态守卫（`test-master`）：[test-strategy.md](test-strategy.md)
> - 形式化不变量与边界反例（`formal-verifier`）：[invariants.md](invariants.md)

## 1. 结构与改动面总览

```mermaid
flowchart LR
  subgraph G1["Goal #1 安装与卸载"]
    render["install/render.rs<br/>两阶段块标量解析 · 删豁免"] --> expert["install/expert.rs<br/>零 Host 分支"]
    host["install/host.rs<br/>Layout 增 manifest_file / ExpertFileForm"] --> expert
    manifest["install/manifest.rs（新增）<br/>相对 scope_root · 逐项原子写"] --> block["install/block.rs<br/>返回 BlockUninstall"]
    manifest --> skill["install/skill.rs<br/>按清单剪枝"]
    manifest --> mcpjson["install/mcpjson.rs<br/>Outcome::Emptied"]
    manifest --> perms["install/permissions.rs<br/>Outcome::Emptied"]
    imod["install/mod.rs<br/>编排精确回收 / 保守分支"] --> manifest
  end

  subgraph G2["Goal #2 worktree 与补全"]
    paths["infra/worktree/paths.rs<br/>导出 is_name_form · resolve_target(cwd)"] --> cliwt["cli/worktree/mod.rs<br/>删本地谓词与 normalize_target"]
    decision["infra/worktree/decision.rs<br/>裸返回 BranchDecision · 删 OriginOutcome"] --> wtcall["checkout.rs / create.rs<br/>删无意义 map_err"]
    comp["cli/completions.rs<br/>write_registration 注入缝 · 失败退出码 2"]
  end

  subgraph G3["Goal #3 子进程收尾"]
    ports["infra/ports.rs<br/>RunError 双摘要字段 · abort_and_join 共享缓冲/deadline"]
  end

  subgraph G4["Goal #4 开库与连接清扫"]
    fhome["infra/forge_home<br/>导出 db_file_path"] --> mcpdb["mcp/db.rs<br/>去外层 Mutex · TOCTOU 二次判别"]
    specsvc["spec/service.rs<br/>删除 SpecService::open · 零路径"]
    dbopen["db/open.rs<br/>hard_link 原子落位 + 删 tmp"]
  end
```

核心跨模块结论（引自 [architecture.md](architecture.md)、[api-usage.md](api-usage.md)、[invariants.md](invariants.md) 与 [test-strategy.md](test-strategy.md)）：

- **依赖边界与零新依赖**：保持 `cli → infra → db` 单向依赖、`forge-db` 零路径逻辑，不新增 crate 或外部依赖（[architecture.md](architecture.md) §0）。
- **Goal #1 安装卸载**：
  - `render.rs` 改为「定界扫描 + 块标量字段解析」两阶段，`ExpertFrontmatter.description` 改 `String`，含换行时按合法 YAML 块标量（`|` / `|-`）输出，引号跨行标量显式划出支持范围；删除过时的模块级 `expect(dead_code)` 豁免（[architecture.md](architecture.md) §1.1、[invariants.md](invariants.md) §2）。
  - 新增 `install/manifest.rs`，JSON schema 为 `{version: 1, files[], dirs[]}`，路径统一相对 `scope_root`（`home_root` / `project_root`）存储并按 `Path::components()` 比较，逐项写盘成功后增量原子落盘（R1–R4 与 CF4）；JSON 配置文件（`.mcp.json` / `mcp_config.json` / `settings.json`）纳入新建管理，遵循不变量 I4（新建且卸空无其它用户键值才删，预存或含用户数据永不删，非法 JSON fail-closed 零删除）；无清单历史态保守保留空指令文件、空目录与 JSON 文件（[architecture.md](architecture.md) §1.2、[api-usage.md](api-usage.md) §2、[invariants.md](invariants.md) §1）。
  - `host::Layout` 新增 `manifest_file` 与 `ExpertFileForm::{Flat, Subdir}`，经 `expert_relative_file` / `expert_subdir` 彻底消除 `expert.rs` 的 `Host` 枚举分支（[architecture.md](architecture.md) §1.3）。
- **Goal #2 worktree 与补全**：
  - `forge-infra::worktree` 导出单源谓词 `is_name_form`（非空、非绝对、无 `.` 与 `..` 段），CLI 删除本地复制与 `normalize_target`；`resolve_target` 新增 `cwd` 参数承担「先查 `worktrees_root/target` 注册表，未命中再按 `cwd` 归一绝对路径精确匹配」两段消歧；Windows 盘符相对路径 `C:foo` 显式拒绝（定位 `ERR_TARGET_NOT_REGISTERED`、创建 `ERR_WORKTREE_NAME_INVALID`），绝不进入 `cwd.join`（[architecture.md](architecture.md) §2.1–2.2、[api-usage.md](api-usage.md) §3、[invariants.md](invariants.md) §3）。
  - `decide_after_fetch` 直接返回 `BranchDecision`，删除 `OriginOutcome` 及调用方无意义 `map_err`（[architecture.md](architecture.md) §2.3）。
  - `completions.rs` 抽取 `write_registration(&dyn EnvCompleter, &mut dyn Write)` 可注入缝，先写入内存缓冲确保失败时 stdout 恒空，错误输出至 stderr 并以退出码 `2` 退出（[architecture.md](architecture.md) §2.4、[api-usage.md](api-usage.md) §1）。
- **Goal #3 子进程收尾**：
  - `RunError` 新增 `stdout_summary` / `stderr_summary: Option<String>` 与 `RunError::new`（适配全仓 12 处构造点）；超时与 `try_wait` 错误共用 `abort_and_join`，读线程采用 `Arc<Mutex<Vec<u8>>>` 共享缓冲 + 共享单一 `Instant` deadline（`READER_JOIN_LIMIT = 2s`）+ 完成信号 channel，保证放弃 join 时已收字节不丢失且总延迟不超单份上限（[architecture.md](architecture.md) §3、[invariants.md](invariants.md) §4）。
- **Goal #4 开库与连接清扫**：
  - `forge-infra::forge_home` 导出 `db_file_path(forge_root: &Path) -> PathBuf`；`forge-mcp/src/db.rs` 及相关测试改调之，保留 `forge-infra/tests/forge_home.rs:32` 独立期望防循环自证（[architecture.md](architecture.md) §4.1）。
  - `forge-mcp/tests` 全部 5 处 `SpecService::open` 迁至 `open_forge_db` + `SpecService::from_shared` 后全仓零调用，直接删除 `SpecService::open` 并清理未用 import（[architecture.md](architecture.md) §4.2）。
  - `BlockingDb` 移除外层 `Arc<Mutex<SpecService>>`（全仓调用点逐一审计均为单次方法调用，无跨调用原子性依赖），`call` 入口经 Deref 无锁查 `shared.is_poisoned()` 并在闭包返回 `Err` 后二次判别 `shared.is_poisoned()`，统一 fail-closed 为 `ERR_MCP_LOCK_POISONED`（[architecture.md](architecture.md) §4.3、[invariants.md](invariants.md) §5.1）。
  - `backup_before_migrations` 在 `file_existed && max_target > 0` 时以同目录 `hard_link(&tmp_file, &backup_file)` + `remove_file(&tmp_file)` 原子落位，`Ok` / `AlreadyExists` 按成功（先落位者赢），其余 I/O 错严守 fail-closed 清理 tmp 并映射 `OpenError::Backup`（[architecture.md](architecture.md) §4.4、[invariants.md](invariants.md) §5.2）。

## 2. 已确认设计裁决汇总

| # | 事项 | 定案结论 | 来源正本 |
|---|---|---|---|
| 1 | `SpecService::open` 收口 | 直接删除 `SpecService::open`；5 处 `forge-mcp/tests` 迁至 `open_forge_db` + `from_shared` 后全仓零调用，零死代码、零门禁冲突 | [architecture.md](architecture.md) §4.2、§6 #1；[test-strategy.md](test-strategy.md) §5.2 |
| 2 | manifest 管辖与路径基准 | `.mcp.json` / `mcp_config.json` / `settings.json` 纳入新建管理，路径统一相对 `scope_root` 存储；新建且卸空（无其它用户键值）即删并剪枝新建父目录，预存永不删 | [architecture.md](architecture.md) §1.2、§6 #2；[api-usage.md](api-usage.md) §2；[invariants.md](invariants.md) §1.5 |
| 3 | worktree 谓词 `.` 段与 `C:foo` | `is_name_form` 同步否定 `.` 与 `..` 段（`./sub/dir` 直走 `cwd` 归一）；Windows 盘符相对路径 `C:foo` 显式拒绝（定位 `ERR_TARGET_NOT_REGISTERED`、create `ERR_WORKTREE_NAME_INVALID`），不入 `cwd.join` | [architecture.md](architecture.md) §2.1–2.2、§6 #3；[api-usage.md](api-usage.md) §3；[invariants.md](invariants.md) §3.2 |
| 4 | `RunError` 与收尾范围 | 新增 `stdout_summary` / `stderr_summary: Option<String>` 双字段；读线程共享缓冲 + 单一共享 deadline；仅超时与 `try_wait` 错误两条异常路径有界收尾，不扩至成功路径 | [architecture.md](architecture.md) §3、§6 #4；[invariants.md](invariants.md) §4.2–4.4 |
| 5 | 锁中毒 TOCTOU 与 `hard_link` 降级 | `BlockingDb::call` 失败后二次判别 `shared.is_poisoned()` 统一归一 `ERR_MCP_LOCK_POISONED`；`hard_link` 严守 fail-closed 不降级 `rename`；并发备份测试仅验完好性与唯一性 | [architecture.md](architecture.md) §4.3–4.4、§6 #5；[invariants.md](invariants.md) §5.1–5.2；[test-strategy.md](test-strategy.md) §5.3 |
| 6 | `SharedConn` 中毒检查 API | 沿用 `Arc<Mutex<Connection>>` 别名，经 Deref 直接调 `is_poisoned()`，不改 newtype | [architecture.md](architecture.md) §4.3、§6 #6 |
| 7 | manifest JSON 字段 | 最小 schema `{version, files[], dirs[]}`，不冗余 `agent` / `scope` 字段 | [architecture.md](architecture.md) §1.2、§6 #7 |

## 3. 逐 Goal 对齐验收判据（20 AC 全量矩阵）

### Goal #1：安装与卸载（5 AC，台账 `1bf68162` / `403683c6` / `9851c62b` / `171d4cba`）

| # | 验收判据（对齐 Spec） | 档位 | 架构与契约落点 | 不变量锚点 | 测试策略与可红锚点（[test-strategy.md](test-strategy.md)） |
|---|---|---|---|---|---|
| 1 | frontmatter 仅在顶格独立成行的 `---`（不含缩进行与四横线 `----`，兼容 LF/CRLF）处闭合，多行块标量值内独立成行的 `---` 不提前截断且正文内 `---` 分割线不被吞没，缺闭合时报 `MalformedFrontmatter`。（`1bf68162`） | `function` | `install/render.rs` 两阶段扫描 + 块标量字段解析 + 多行渲染（[architecture.md](architecture.md) §1.1） | L1–L10 行状态机，L8 引号跨行显式划出（[invariants.md](invariants.md) §2） | `render.rs` 单测 10 格矩阵（LF/CRLF/EOF/缩进/四横线/`\|`/`>` 块内 `---`/正文分割线/缺闭合），精确变体与全文相等断言（§3.1） |
| 2 | 安装按宿主落点写入轻量清单（路径相对 `scope_root`，纳入新建 JSON 配置文件）记录本应用新建的文件与目录，卸载仅删除清单登记且已空（无其它用户键值）的新建文件与目录并移除清单自身；安装前已有的空文件、预存 JSON、既有目录以及无清单的历史安装空文件在卸载后均保留，覆盖双宿主与重复装卸幂等矩阵。（`403683c6`） | `internal-api` | `install/manifest.rs` + `host::Layout::manifest_file` + `block::BlockUninstall` + `mcpjson`/`permissions` `Outcome::Emptied` + `mod.rs` 双分支编排（[architecture.md](architecture.md) §1.2；[api-usage.md](api-usage.md) §2） | I1–I4、R1–R4、CF1–CF8、J1–J4（含逐项原子写盘与非法 JSON 零删，[invariants.md](invariants.md) §1） | `install_uninstall.rs` + `install_antigravity.rs` 12 族进程内集成矩阵（哨兵字节法、`Path::components` 比较、新建/预存 JSON、无清单仅含托管块文件保留，§3.2） |
| 3 | `host.rs` 的 `Layout` 统一给出各宿主专家文件的相对形态与目录剪枝策略，Claude（`agents/<name>.md`）与 Antigravity（`agents/<name>/agent.md` 及空子目录回收）的安装与卸载路径形态均有集成测试覆盖。（`9851c62b`） | `internal-api` | `host::ExpertFileForm::{Flat, Subdir}`、`Layout::expert_relative_file` / `expert_subdir`（[architecture.md](architecture.md) §1.3） | CF2 跨宿主子目录隔离剪枝（[invariants.md](invariants.md) §1.3） | `host.rs` 参数化单测 + `install_antigravity.rs` / `experts.rs` 集成测试树快照相等断言（§3.3） |
| 4 | `expert.rs` 不含按 `Host` 枚举分支判断文件形态或目录剪枝的代码，由静态结构测试机械校验。（`9851c62b`） | `chore` | `expert.rs` 改收 `&Layout`，移除 `Host` 分支（[architecture.md](architecture.md) §1.3、§5 #1） | — | 静态结构测试剥注释后断言 `expert.rs` 不含 `Host::ClaudeCode` / `Host::Antigravity` / `match host`（§6.1） |
| 5 | 删除 `render.rs` 模块级过时的 `expect(dead_code)` 豁免，非测试构建与质量门均无 `dead_code` 或未命中 `expect` 告警。（`171d4cba`） | `chore` | 删除 `render.rs:2-8` 豁免（[architecture.md](architecture.md) §1.1） | — | 非测试 profile `cargo check -p forge-cli` + `cargo gate` 零告警，可选词法守卫（§3.4、§6.5） |

### Goal #2：worktree 子命令与补全脚本（7 AC，台账 `fe2b3952` / `0ae93f14` / `00f666a9` / `4f082a1d`）

| # | 验收判据（对齐 Spec） | 档位 | 架构与契约落点 | 不变量锚点 | 测试策略与可红锚点（[test-strategy.md](test-strategy.md)） |
|---|---|---|---|---|---|
| 6 | `forge-infra::worktree` 公开导出 target 名称形态谓词，单测覆盖单段名、含斜杠多段名、空串、绝对路径、含 `.` 或 `..` 段及 Windows 盘符相对路径等正反用例。（`fe2b3952`） | `function` | `paths.rs::is_name_form` + `worktree/mod.rs` 再导出（[architecture.md](architecture.md) §2.1） | D3（否定 `.` 段）、D5（拒绝 `C:foo`）（[invariants.md](invariants.md) §3.2） | `paths.rs` 平台无关正反用例矩阵（`.`/`a/./b`/`./sub/dir`/`C:foo` 均判 `false`，§4.1） |
| 7 | `forge-cli` 的 worktree 模块删除本地复制的名称形态谓词，直接复用 `forge-infra` 导出函数，由静态结构测试机械校验。（`fe2b3952`） | `chore` | 删除 `cli/worktree/mod.rs` 本地 `is_name_form` / `is_windows_drive_absolute`（[architecture.md](architecture.md) §2.1、§5 #2） | — | 正守卫编译期调用导出函数 + 负守卫剥注释断言 `cli/worktree/mod.rs` 不含本地复制定义（§6.2） |
| 8 | target 按「先按名称形态在注册表匹配，未命中再按进程 `cwd` 归一为绝对路径精确匹配，Windows 盘符相对路径显式拒绝，仍未命中报 `ERR_TARGET_NOT_REGISTERED`」消歧；补齐相对多段路径 target 用例并修复 `worktree_cli.rs` 的 `assert_default_root_path` 改按 `Path` 分量比较，Windows 与 Unix 均通过。（`fe2b3952`、`0ae93f14`） | `internal-api` | `resolve_target` 增 `cwd` 参数、删 CLI `normalize_target`、`C:foo` 显式拒绝（[architecture.md](architecture.md) §2.2；[api-usage.md](api-usage.md) §3） | D1–D6（确定性、双登记名称优先、`.` 与 `C:foo` 收口，[invariants.md](invariants.md) §3.2） | `resolve_target` 扩展单测（含双登记碰撞与 `C:foo` 拒绝）+ `worktree_cli.rs` 相对多段路径与 `feature/x` 回归 + `assert_default_root_path` 改 `Path::components` 比较（§4.2–4.3） |
| 9 | `forge-cli-absorption` 的 `api-usage.md` 统一并写明 target 名称形态与相对路径的消歧次序，消除文档前后口径冲突。（`fe2b3952`） | `docs` | 修订 `.forge/specs/forge-cli-absorption/design/api-usage.md` L32–33（精确对照块见 [api-usage.md](api-usage.md) §3） | 与两段消歧流程图及 D3/D5 口径一致 | 逐行 diff 核对，确保与 AC #8 表述无冲突（§2 AC11） |
| 10 | `decide_after_fetch` 改为直接返回 `BranchDecision`，删除冗余的 `OriginOutcome` 与调用方无意义 `map_err`，单测覆盖 `TrackOrigin` 与降级分支。（`00f666a9`） | `function` | `decision.rs` 去 `Result` 与 `OriginOutcome`，`checkout.rs` / `create.rs` 去 `map_err`（[architecture.md](architecture.md) §2.3） | — | `decision.rs` 单测去 `Ok(...)` 包装并断言 `TrackOrigin` 与降级分支（编译期守卫，§4.4） |
| 11 | `completions.rs` 抽取可注入写入缝（正式路径零测试后门），注入失败替身时验证返回退出码 `2`、stderr 输出失败原因且 stdout 为空。（`4f082a1d`） | `function` | `completions.rs::write_registration(&dyn EnvCompleter, &mut dyn Write)` + 先缓冲后写 stdout（[architecture.md](architecture.md) §2.4） | — | `completions.rs` 单测注入失败 `EnvCompleter` 与失败 sink，三联断言退出码 `2` + stderr 含原因 + stdout 空（§4.5） |
| 12 | `forge completions <shell>` 黑盒命令行成功路径（stdout 输出注册脚本、退出码 `0`）与非法参数失败路径（退出码 `2`、stderr 非空）端到端契约通过。（`4f082a1d`） | `public-api` | `forge completions <shell>` 对外退出码与流契约（[api-usage.md](api-usage.md) §1、§4） | — | `cli_completions.rs` 经 `CARGO_BIN_EXE_forge` 覆盖 4 种合法 shell 成功（`0` + 注册锚 + stderr 空）与非法/缺参失败（`2` + stderr 含用法 + stdout 空，§4.5） |

### Goal #3：子进程收尾（2 AC，台账 `942565cc`）

| # | 验收判据（对齐 Spec） | 档位 | 架构与契约落点 | 不变量锚点 | 测试策略与可红锚点（[test-strategy.md](test-strategy.md)） |
|---|---|---|---|---|---|
| 13 | `spawn_and_collect` 的超时与 `try_wait` 出错路径共用统一收尾函数：以共享截止时间的有界上限 join 两个读线程（共享缓冲保已收字节不丢）并通过 `RunError` 结构化 `stdout_summary` / `stderr_summary` 携带摘要，单元测覆盖超时、`try_wait` 错误与有界 join 超限三条分支。（`942565cc`） | `function` | `ports.rs` `RunError` 双字段 + `RunError::new` + `abort_and_join`（共享 `Arc<Mutex<Vec<u8>>>` + 共享 `Instant` deadline + `mpsc` 信号，[architecture.md](architecture.md) §3） | V1–V4（总延迟 ≤ budget、已收字节不丢、字段可区分、kill 尽力而为；V5 保留已知前提，[invariants.md](invariants.md) §4） | `ports.rs` 单测经生产轮询 trait 假实现 + 显式 `join_budget` 确定性覆盖三分支，字段级相等断言双摘要与超限提示（§5.1） |
| 14 | 真实子进程（无壳参数数组启动）写 stdout 后超时被终止时，`spawn_and_collect` 返回错误不悬挂且错误携带已输出的 stdout 标记（与 stderr 摘要可区分）。（`942565cc`） | `internal-api` | 同上，真实 `spawn_and_collect` 超时路径（[architecture.md](architecture.md) §3.2） | V1–V3 真机验证 | `forge-infra/tests/spawn_timeout.rs` 沿用 `real_command_runner.rs` 参数数组先例（禁 `cmd /c`），断言 `stdout_summary` 含标记、`stderr_summary` 可区分、正常瞬时退出对照通过（§5.1） |

### Goal #4：开库与连接清扫（6 AC，台账 `80faf861` / `038aeaa9` / `67f1e228` / `eb3a9a81`）

| # | 验收判据（对齐 Spec） | 档位 | 架构与契约落点 | 不变量锚点 | 测试策略与可红锚点（[test-strategy.md](test-strategy.md)） |
|---|---|---|---|---|---|
| 15 | `forge-infra::forge_home` 公开导出库文件路径派生函数（复用既有 `DB_SUBDIR`/`DB_FILE`，`forge-db` 保持零路径逻辑），单测钉住 `forge_root/db/forge/forge.db` 拼装结果。（`80faf861`） | `function` | `forge_home/mod.rs::db_file_path`（[architecture.md](architecture.md) §4.1） | — | `forge_home` 单测按 `Path` 分量断言 `R/db/forge/forge.db`，保留 `forge_home.rs:32` 独立期望防自证（§5.2） |
| 16 | `forge-mcp/src/db.rs` 改调 `forge-infra` 导出函数，且 `forge-mcp/src/db.rs` 与 `forge-spec/src/service.rs` 均不含本地硬编码 `forge.db` 路径，由静态结构测试机械校验。（`80faf861`） | `chore` | `forge-mcp/src/db.rs` 改调 `db_file_path`；`service.rs` 随删 `open` 零路径（[architecture.md](architecture.md) §4.1–4.2、§5 #3） | — | 编译期调用 `db_file_path` + 剥注释 `include_str!` 守卫 `db.rs` 与 `service.rs` 不含 `"forge.db"` / `.join("db")` / `.join("forge")`（§6.3） |
| 17 | 多域开库入口收口为唯一开库入口，`forge-mcp/tests` 全部 5 处预建库调用迁至 `open_forge_db` + `SpecService::from_shared`，直接删除单域 `SpecService::open` 入口。（`038aeaa9`） | `internal-api` | 删除 `service.rs:61-68` `SpecService::open` 及未用 import；迁移 5 处测试调用（[architecture.md](architecture.md) §4.2） | — | 5 处测试全绿 + 全仓零 `SpecService::open` + 静态守卫断言 `service.rs` 不含 `fn open(`（§5.2、§6.4） |
| 18 | `BlockingDb` 去掉外层服务锁，在真实临时文件库上并发执行多个 `BlockingDb::call` 写事务全部成功且一致；入口检查与失败后二次判别闭合 TOCTOU 窗口，连接锁中毒均 fail-closed 返回 `ERR_MCP_LOCK_POISONED`，既有全部 `call` 闭包经审计无跨调用外层锁原子性依赖。（`67f1e228`） | `internal-api` | `BlockingDb` 直接持 `Arc<SpecService>` + `SharedConn`；入口 `is_poisoned` + 失败二次判别；全仓调用点审计表（[architecture.md](architecture.md) §4.3） | 全仓闭包单方法调用、TOCTOU 窗口单向完备闭环（[invariants.md](invariants.md) §5.1） | `db_concurrency.rs` 真实 tempfile 库（禁 `:memory:`）多任务并发写深层相等 + `mcp_contract.rs` 底层 `SharedConn` 中毒且闭包未执行 + TOCTOU 二次判别可红用例（§5.3） |
| 19 | `forge-mcp/src/db.rs` 不再持有外层 `Mutex<SpecService>`，仅存单一连接锁层级，由静态结构测试机械校验。（`67f1e228`） | `chore` | 移除 `BlockingDb` 外层 `Mutex<SpecService>`（[architecture.md](architecture.md) §4.3、§5 #4） | — | 剥注释 `include_str!` 断言 `db.rs` 不含 `Mutex<SpecService>` / `service.lock()` 且含 `is_poisoned`（§6.4） |
| 20 | `backup_before_migrations` 改用同目录 `hard_link` 原子落位并删除临时文件，`AlreadyExists` 按成功处理保住「先落位者赢」不变量，其它 I/O 错严守 fail-closed 映射 `OpenError::Backup` 不降级 `rename`；目标备份已存在反例与已有旧版本 WAL 临时文件库的 `Barrier` 并发迁移测试均通过（校验备份完好性与唯一性）且无残留 `.tmp` 文件。（`eb3a9a81`） | `internal-api` | `forge-db/src/open.rs:196-199` 改 `hard_link` + `remove_file`，保留 PID+`AtomicU64` 唯一临时名（[architecture.md](architecture.md) §4.4） | T1–T4（唯一临时名、原子先落位者赢、WAL 快照完好、fail-closed 无降级，[invariants.md](invariants.md) §5.2） | `forge-db/tests/backup_atomic.rs`：(a) 预置目标备份哨兵字节不覆写；(b) `Barrier` 并发开库唯一份备份 + `PRAGMA integrity_check` + 零 `.tmp`；(c) 全新建库不产生备份（§5.3） |

## 4. 已知盲区与执行注意事项

来自 [test-strategy.md](test-strategy.md) §7 与 [invariants.md](invariants.md) §4.4 / §5.2（均已明示记录，不构成阻断设计的未决项）：

1. **`hard_link` 不受支持卷的自动化盲区（Goal #4）**：NTFS/ext4 临时目录无法稳定触发不支持硬链的错误分支；保留人工代码走查与评审验证，不为此新增 fs 替身缝。
2. **Unix 侧实机覆盖边界（Goal #2 / #3）**：当前开发机为 Windows，`spawn_timeout.rs` 的 `#[cfg(unix)]` 分支与 Unix 真实 FS 路径语义需在 Unix CI 或 Unix 环境复验；平台无关谓词与路径派生在双平台无 `cfg` 全覆盖。
3. **成功路径无界 join 已知前提（Goal #3，V5）**：按裁决 4 维持成功退出路径现语义，不扩范围；若成功退出子进程的孙进程仍持管道写端可能阻塞，作为已知前提留档。
4. **`clap` 未知枚举退出码实测确认（Goal #2）**：实现 `cli_completions.rs` 时实测当前锁定 `clap` 版本对未知 shell / 缺参的退出码确为 `2`，若偏差则显式映射并回验。
5. **`worktree_cli.rs` 回归定位（Goal #2）**：消歧核心由进程内 `resolve_target` 覆盖（`internal-api`），既有 `worktree_cli.rs`（`CARGO_BIN_EXE` + 真实 git 临时仓）作为回归与 Windows `Path` 分量断言修复载体保留。
