# 缺陷清偿（一）：安装卸载口径、worktree 子命令、子进程收尾与开库清扫

> 本 spec 收拢台账里已登记、尚无 spec 承接的 13 条项目内缺陷，按模块归为四个目标。每条判据后括注对应台账编号；实现时按 `fix-bug` 流程先复现后修，提交后回填台账终态。

## 1. 范围

- **承接的缺陷（13 条）**：覆盖当前本项目台账全部可在本仓清偿的 `open` 项——来自 `agy-install`、`forge-cli-absorption` 收口评审、`task-kernel` 统一开库入口架构评审，以及 `worktree` 遗留测试与死代码清扫：
  - Goal #1（4 条）：`1bf68162`、`403683c6`、`9851c62b`、`171d4cba`
  - Goal #2（4 条）：`fe2b3952`、`0ae93f14`、`00f666a9`、`4f082a1d`
  - Goal #3（1 条）：`942565cc`
  - Goal #4（4 条）：`80faf861`、`038aeaa9`、`67f1e228`、`eb3a9a81`
- **不承接（2 条）**：
  - 台账 `811c8c21`（任务全结算后 AC 投影仍全未满足）属上游 `dsh-forge` 的 `task-loop` 与 `spec` 插件，不在本仓修改。
  - 台账 `77b8cdd6`（`cargo deny` 基线双版本重复）已回填 `unresolved`（当前门禁第 9 项通过）。

## 2. 目标与做法

> **结构约束校验约定**：下述单源、去分支、去冗余锁等结构判据均在对应 crate 内以静态结构测试（如编译期可见性或 `include_str!` 断言）机械守卫，撤回修复必红，不修改受保护的 `lints/` 与根配置。

### 2.1 安装与卸载

涉及 `crates/forge-cli/src/install/`（`render.rs`、`block.rs`、`expert.rs`、`host.rs`、`skill.rs`、`mod.rs`）。

- **frontmatter 闭合与多行值解析（`1bf68162`）**：
  - 首行须为顶格 `---`（兼容 LF `\n` 与 CRLF `\r\n`）。
  - 闭合定界符须为**顶格独立成行的 `---`**（后接 `\n`、`\r\n` 或 EOF；缩进行如 `  ---` 与四横线 `----` 均不是闭合定界符）。
  - `parse_expert_frontmatter` 同步支持 YAML 缩进多行块标量（如 `description: |` / `>`）的值读取，使值内独立成行的 `---` 被当作值内容吸收、不提前截断；闭合定界符之后正文内的 Markdown 分割线 `---` 原样保留。
  - 缺少合法闭合定界符时返回 `RenderError::MalformedFrontmatter`。
- **卸载口径与轻量安装清单（`403683c6`）**：
  - 采纳「不碰别人的内容」原则：**只删除安装前不存在的文件与目录**，安装前已存在的空文件、预存 JSON 配置与既有目录卸载后原样保留。
  - **实现载体**：按（宿主 × 范围）写入一份轻量安装清单（manifest JSON，落点由 `host::Layout` 给出，例如宿主配置根下的 `.forge-studio-manifest.json`），记录本次安装前盘上**不存在**、由本应用新建的文件路径与目录路径（相对 `scope_root` 即 `home_root` 或 `project_root`，`/` 分隔，按 `Path` 分量比较）。
  - **JSON 配置文件管辖**：将 `.mcp.json`、`mcp_config.json`、`settings.json` 纳入新建清单管理——安装前不存在且卸载移除本应用条目后已无其它用户键值时删除该文件并剪枝新建父目录（如 `.gemini/antigravity-cli`）；安装前已存在或卸载后仍含其它用户条目/键时仅删本条目、永不删文件。
  - **幂等与覆盖交互**：每项新建落盘后增量原子写回清单；重复执行 `install` 与既有清单做并集，不把上次新建路径误改写为「安装前已存在」；在 `Antigravity` 覆盖策略（`DuplicatePolicy::Overwrite`）下，安装前盘上已存在的文件不记为本应用新建，卸载时保留文件（托管块文件仅摘除托管块；目录仅在清单登记为新建且已空时剪枝）。
  - **历史无清单用户口径与损坏清单**：盘上不存在清单文件时首次 `--uninstall` 采取保守策略——托管块摘除后剩余为空的指令文件（含原文件仅含托管块的情形）保留空文件、既有空目录与 JSON 配置文件不删；带 `<!-- forge-studio:expert -->` 标记的专家文件与已知 `SKILL.md` 仍正常卸载，不因缺清单报错。有清单时遵循总则，安装前预存且未登记新建的同名 `SKILL.md` 卸载后保留。清单文件存在但 JSON 损坏或 schema/版本非法时，卸载 fail-closed 报错并零删除。
  - **卸载收尾**：按清单逆序（先文件、再清单自身、再深度逆序剪枝已空子目录与父目录）删除清单登记且已空的新建文件与目录（若清单所在目录亦为本应用新建且变空，同步剪枝）。
  - **最低测试矩阵**（跨 Windows/Unix，断言按 `Path` 分量比较）：预置空指令文件保留、预置非空指令文件仅摘托管块、全新安装再卸载全删净（含新建 JSON 配置文件、新建父目录与清单自身）、预置 JSON 含其它用户条目仅清本条目保留文件、预置空目录保留、`install→install→uninstall` 与 `install→uninstall→install→uninstall` 幂等、历史无清单保守卸载（含仅含托管块预存文件）、Claude 与 Antigravity 双宿主隔离。
- **专家文件形态与目录剪枝收敛（`9851c62b`）**：
  - `host::Layout` 统一提供每宿主专家文件的相对落点形态（Claude：`agents/<name>.md`；Antigravity：`agents/<name>/agent.md`）以及是否含每专家独立子目录的剪枝策略。
  - `expert.rs` 只按 `Layout` 组装路径与执行清理，不再出现 `Host::ClaudeCode` / `Host::Antigravity` 分支判断，由静态结构测试守卫；补充 Antigravity 专家安装与卸载（含子目录回收）集成测试。
- **过时豁免清理（`171d4cba`）**：
  - 删除 `crates/forge-cli/src/install/render.rs:2-8` 模块级 `#![cfg_attr(not(test), expect(dead_code, ...))]`，确认非测试构建与 `cargo gate` 无 `dead_code` 或未命中 `expect` 告警。

### 2.2 worktree 子命令与补全脚本

涉及 `crates/forge-infra/src/worktree/`（`paths.rs`、`decision.rs`、`checkout.rs`、`create.rs`）、`crates/forge-cli/src/worktree/mod.rs`、`crates/forge-cli/src/completions.rs`、`crates/forge-cli/tests/worktree_cli.rs` 与 `.forge/specs/forge-cli-absorption/design/api-usage.md`。

- **名称形态谓词单源（`fe2b3952`）**：
  - 由 `forge-infra::worktree` 公开导出 target 名称形态谓词（基于 `paths.rs` 现有规则并同步否定 `.` 段：非空、非绝对路径、无 `.` 与 `..` 段）；Windows 盘符相对路径（如 `C:foo`，盘符冒号后非 `/` 非 `\`）在定位与创建中均显式拒绝报错（定位报 `ERR_TARGET_NOT_REGISTERED`、`create` 报 `ERR_WORKTREE_NAME_INVALID`），绝不进入 `cwd.join`。
  - `crates/forge-cli/src/worktree/mod.rs` 删除本地复制的 `is_name_form` 与 `is_windows_drive_absolute`，直接调用 `forge-infra` 导出函数，由静态结构测试守卫。
- **含斜杠名称与相对多段路径的消歧规则（`fe2b3952`、`0ae93f14`）**：
  - 由于合法多段 worktree 名（如 `feature/x`）与相对多段路径（如 `sub/dir`）词法同构，不能仅靠 CLI 层单串预转换决定形态。统一按如下次序消歧：

```mermaid
flowchart LR
  In["收到 target 与进程 cwd"] --> N{"满足名称形态谓词？"}
  N -->|"是"| R1["在注册表按 worktrees_root/target 匹配"]
  R1 -->|"命中"| Hit["返回该 worktree"]
  R1 -->|"未命中"| R2["按 cwd 归一为绝对路径后精确匹配"]
  N -->|"否"| R2
  R2 -->|"命中"| Hit
  R2 -->|"未命中"| Err["返回 ERR_TARGET_NOT_REGISTERED"]
```

  - 补齐「相对多段路径（如 `sub/dir`）指向缺省根外已登记 worktree」按 `cwd` 归一命中的集成用例，并保留既有含斜杠名称用例（`feature/x`）全部通过。
  - 同步修复 `crates/forge-cli/tests/worktree_cli.rs` 的 `assert_default_root_path`（台账 `0ae93f14`），改按 `Path` 分量比较而非 `to_string_lossy` 字符串拼接比较；所有新增路径断言遵循同一跨平台口径。
  - 更新 `.forge/specs/forge-cli-absorption/design/api-usage.md`，统一第 32 行与第 33 行关于 `<target>` 名称形态与相对路径归一的消歧次序，消除前后矛盾。
- **死代码清理（`00f666a9`）**：
  - `crates/forge-infra/src/worktree/decision.rs` 的 `decide_after_fetch` 签名改为直接返回 `BranchDecision`（去掉恒 `Ok` 的 `Result<_, DecisionReject>`），删除冗余中间枚举 `OriginOutcome` 及 `checkout.rs`、`create.rs` 中无意义的 `map_err`。
- **补全脚本失败诊断与可注入写入缝（`4f082a1d`）**：
  - `crates/forge-cli/src/completions.rs` 抽取可注入内部入口（接收 `&dyn EnvCompleter` 与 `&mut dyn Write`），正式路径传入真身与标准输出（零测试后门）；注册脚本生成或写入失败时，向标准错误输出原因、不写标准输出、返回退出码 `2`。
  - 单元测试注入失败替身验证退出码 `2` + stderr 含原因 + stdout 为空三断言；黑盒 CLI 端到端测试覆盖 `forge completions <shell>` 成功路径（stdout 注册脚本、退出码 `0`）与非法参数失败路径（退出码 `2`、stderr 非空）。

### 2.3 子进程收尾

涉及 `crates/forge-infra/src/ports.rs`。

- **`spawn_and_collect` 异常收尾统一化（`942565cc`）**：
  - 超时与 `try_wait` 出错两条异常路径共用统一收尾函数（成功路径不扩范围、维持现行为）：先终止并等待直接子进程，再以**共享单一 `Instant` 截止时间的有界等待上限**尝试 join `stdout` 与 `stderr` 两个读线程（防止孙进程继承管道句柄造成无限阻塞或双倍等待；超出上限放弃 join 并在错误诊断中注明读线程未在时限内退出）。
  - 读线程采用共享缓冲（`Arc<Mutex<Vec<u8>>>`）实时写入，放弃 join 时直接摘取已收字节确保不丢失；`RunError` 新增结构化 `stdout_summary` 与 `stderr_summary` 字段（`Option<String>`，配 `RunError::new` 构造器），两条异常路径均将可程序化区分的 stdout/stderr 摘要随 `RunError` 携带。
  - 单元测试针对统一收尾函数覆盖超时、模拟 `try_wait` 错误、有界 join 超限三条分支；集成测试以真实子进程（无壳参数数组启动，写 stdout 标记后长睡）触发超时，验证返回错误不悬挂且错误携带该 stdout 标记（与 stderr 摘要可区分）。

### 2.4 开库与连接清扫

涉及 `crates/forge-infra/src/forge_home/mod.rs`、`crates/forge-mcp/src/db.rs`、`crates/forge-spec/src/service.rs`、`crates/forge-db/src/open.rs` 及 `crates/forge-mcp/tests/`。

- **库文件路径单源（`80faf861`）**：
  - 遵守 `.forge/docs/architecture.md` 中 `forge-db`「不含任何路径」的分层边界，在 `crates/forge-infra/src/forge_home/mod.rs` 复用既有 `DB_SUBDIR`/`DB_FILE` 公开导出库文件路径派生函数（`forge_root/db/forge/forge.db`）。
  - `crates/forge-mcp/src/db.rs` 改调该导出函数，删除本地硬编码拼接（`crates/forge-spec/src/service.rs` 随删除 `SpecService::open` 彻底消除路径拼接），两处均由静态结构测试守卫不含 `"forge.db"` / `.join("db")` / `.join("forge")`。
- **单域开库入口删除收口（`038aeaa9`）**：
  - 在本 spec 内一并收口：将 `crates/forge-mcp/tests/` 中全部 5 处 `SpecService::open` 调用（`task_tools.rs`、`mcp_contract.rs`、`support/mod.rs`）迁至统一多域入口 `open_forge_db` + `SpecService::from_shared`。
  - 迁移后全仓零调用点，直接删除 `SpecService::open` 单域入口（同步清理 `service.rs` 未用 import），由编译期彻底杜绝误用半检单域入口，避免保留死代码或触发测试后门门禁。
- **`BlockingDb` 去除冗余服务锁（`67f1e228`）**：
  - `crates/forge-mcp/src/db.rs` 移除外层 `Arc<Mutex<SpecService>>`，直接共享 `Arc<SpecService>` 与 `SharedConn`（由静态结构测试守卫不再出现外层 `Mutex<SpecService>`）。
  - `BlockingDb::call` 入口以无锁 `shared.is_poisoned()`（经 `Arc<Mutex<Connection>>` Deref 直达）校验连接锁状态，并在 `spawn_blocking` 闭包返回 `Err` 后二次判别 `shared.is_poisoned()`，任一命中均 fail-closed 返回 `ERR_MCP_LOCK_POISONED`（完全闭合 TOCTOU 窗口，不改 `forge-spec` 错误面）；同步更新 `crates/forge-mcp/tests/mcp_contract.rs` 的锁中毒用例以中毒底层 `SharedConn`，并在设计阶段已逐点审计全部既有 `BlockingDb::call` 闭包确认无跨调用外层锁原子性依赖。
  - 在真实临时文件库上并发执行多个 `BlockingDb::call` 写事务，验证全部成功且最终状态一致。
- **首迁移前备份原子落位（`eb3a9a81`）**：
  - 触发场景：仅在**已有库文件存在待应用迁移**（`file_existed && max_target > 0`）时执行迁移前备份；全新建库不走备份。
  - `crates/forge-db/src/open.rs` 的 `backup_before_migrations` 将「先 `exists()` 再 `rename`」改为同目录 `std::fs::hard_link(&tmp_file, &backup_file)` 原子落位并删除 `tmp_file`：返回 `Ok(())` 或 `ErrorKind::AlreadyExists` 均按成功处理，严格保住「落点已存在时不覆盖（先落位者赢）」不变量；其它 I/O 错误（含不支持硬链的特殊文件系统）严守 fail-closed 映射为明确 `OpenError::Backup` 并清理临时文件，不降级 `rename`。
  - 集成测试同时覆盖两类可红用例：(a) 目标备份文件已存在时再触发迁移前备份，验证返回成功、既有备份内容未被覆写且无残留 `.tmp`；(b) 对已落盘且处于旧版本 WAL 模式的真实临时文件库，使用 `std::sync::Barrier` 同步并发执行多个开库迁移调用（无固定 `sleep`），验证全部开库成功、仅留一份完好备份（经 `PRAGMA integrity_check` 校验，不断言备份停在哪个中间版本）且无残留 `.tmp`。

## 3. 裁决记录

| # | 事项 | 结论 |
|---|---|---|
| 1 | 卸载空文件、目录与 JSON 配置载体 | 按（宿主 × 范围）落轻量安装清单（相对 `scope_root` 存储）记录新建文件（含 `.mcp.json`/`mcp_config.json`/`settings.json`）与目录；新建 JSON 卸空无其它用户键即删并剪枝新建父目录，预存文件/目录/JSON 永不删；历史无清单保守保留 |
| 2 | 相对多段路径 target 消歧与谓词边界 | 谓词同步否定 `.` 与 `..` 段，Windows 盘符相对路径 `C:foo` 显式拒绝不入 `cwd.join`；先按名称形态查注册表，未命中再按进程 `cwd` 归一绝对路径精确匹配；同步修复 `worktree_cli.rs` Windows 路径分量断言 |
| 3 | 单域开库入口收口方式 | 在本 spec 内直接删除 `SpecService::open`：`forge-mcp/tests` 5 处迁至 `open_forge_db` + `from_shared` 后全仓零调用，彻底移除单域入口 |
| 4 | 范围与遗留台账 | 台账 `00f666a9` 与 `0ae93f14` 一并纳入 Goal #2 清偿；不承接仅留上游插件 `811c8c21` 与已回填无法复现的 `77b8cdd6` |
| 5 | 首迁移前备份并发落点 | 改用同目录 `hard_link` + 删 `tmp`、`AlreadyExists` 按成功处理，非 `AlreadyExists` 错严守 fail-closed 报 `OpenError::Backup` 不降级 `rename`；并发测试验完好性与唯一性 |
| 6 | `RunError` 形态与异常收尾范围 | `RunError` 新增 `stdout_summary` / `stderr_summary` 双字段，读线程用共享缓冲 + 共享 `Instant` deadline；仅超时与 `try_wait` 错误两条异常路径有界收尾，不扩至成功路径 |
| 7 | `BlockingDb` 锁中毒 TOCTOU | 入口无锁 `shared.is_poisoned()` + 闭包返回 `Err` 后二次判别 `shared.is_poisoned()`，统一收敛为 `ERR_MCP_LOCK_POISONED` |

## 4. 交付档位

- `internal-api`：卸载清单与目录保留矩阵、专家落点与子目录回收、相对路径 target 消歧与 Windows 路径断言、真实子进程超时收集、多域开库收口、`BlockingDb` 临时文件库并发写、迁移前备份原子落位与并发开库（进程内组装真实模块与临时目录/库）。
- `function`：frontmatter 顶层闭合与块标量解析、target 名称形态谓词正本、`decide_after_fetch` 签名简化、`completions` 可注入失败缝、`spawn_and_collect` 统一异常收尾函数、`forge_home` 库文件路径派生正本（纯逻辑与可注入单元单测）。
- `public-api`：`forge completions <shell>` 黑盒命令行成功输出与非法参数退出码契约。
- `chore`：删除 `render.rs` 过时豁免，以及 `expert.rs` 去宿主分支、`worktree/mod.rs` 谓词单源、库路径单源、`BlockingDb` 去外层锁四项静态结构守卫。
- `docs`：`.forge/specs/forge-cli-absorption/design/api-usage.md` 统一 target 名称形态与相对路径消歧规则。
