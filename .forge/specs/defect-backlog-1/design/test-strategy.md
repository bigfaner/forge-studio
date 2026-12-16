# 测试策略：缺陷清偿（一）——安装卸载口径、worktree 子命令、子进程收尾与开库清扫

> Spec：[defect-backlog-1/spec.md](../spec.md)（已批准，4 Goals / 20 AC，档位 `function` / `internal-api` / `public-api` / `chore` / `docs`）。
> 本文档只定策略：分层选型、AC 全量映射、替身位置、防假红（可红性）与预算配比；不产出测试脚本，不执行测试。
> AC 编号说明：spec 以缺陷为目不逐条编号，本文按判据语义把 20 条 AC 拆为 AC1–AC20（每条括注台账 id），映射表的「AC」列以本文编号为准。

## 0. 被测面与既有事实（只读侦查结论）

- **Goal #1**：`crates/forge-cli/src/install/`，`render.rs:122-167` 的 `parse_expert_frontmatter` / `split_at_closing_delimiter` 是纯字符串函数（单测主战场）；`mod.rs:99-196` 的 `run` / `run_with_reporter` 已有 `home_root` / `project_root` / `runner` / `emit` 四个显式注入参数，既有 `install_uninstall.rs` 等以 `#[path = "../src/install/mod.rs"]` + `tempfile` + `NoopRunner` 进程内挂载——清单机制直接沿用该形态；`host.rs::Layout` 是纯落点表（已有单测）；`expert.rs:42-47` 的 `expert_file` 当前含 `Host::` 分支（9851c62b 要去除）。
- **Goal #2**：谓词正本在 `forge-infra/src/worktree/paths.rs:15-26`（`is_name_absolute` / `has_parent_segment` / `is_windows_drive_absolute`，私有）；`forge-cli/src/worktree/mod.rs:49-60` 存在本地复制版 `is_name_form` / `is_windows_drive_absolute`（fe2b3952 要删）；`paths.rs:42-63` 的 `resolve_target` 已按「名称形态 → 注册表 → 路径精确匹配」次序，cwd 归一层在 CLI 侧 `normalize_target`；`decision.rs:52-65` 的 `decide_after_fetch` 恒 `Ok`，冗余 `OriginOutcome`（00f666a9）；`completions.rs:40-65` 无写入缝，失败路径返回 `ExitCode::FAILURE`（=1，4f082a1d 要求 2）；`worktree_cli.rs:63-72` 的 `assert_default_root_path` 用 `to_string_lossy` 字符串拼接比较（0ae93f14）。
- **Goal #3**：`ports.rs:53-104` 的 `spawn_and_collect` 超时分支只携带 stderr 摘要（stdout 缺失）、join 无界（`join_reader` 无上限）、`try_wait` 出错分支裸 `join()`——三条异常路径待统一收尾函数。
- **Goal #4**：`forge-infra/src/forge_home/mod.rs:22-23` 已有私有 `DB_SUBDIR` / `DB_FILE`，待公开派生函数；`forge-mcp/src/db.rs:62` 与 `forge-spec/src/service.rs:62` 各自硬编码 `join("db").join("forge").join("forge.db")`（80faf861）；`forge-mcp/tests/` 的 5 处 `SpecService::open` 在 `support/mod.rs:90,193`、`mcp_contract.rs:420,422`、`task_tools.rs:117`（038aeaa9）；`db.rs:13` 的 `Arc<Mutex<SpecService>>` 外层锁与 `mcp_contract.rs:417-434` 的中毒用例（67f1e228）；`open.rs:179-211` 的 `backup_before_migrations` 用 exists-then-rename（eb3a9a81 改 hard_link）。
- **lint 约束核查（`lints/README.md` 第 3 项 ast-grep 规则）**：
  - `test-no-real-environment.yml`（scope `crates/*/tests/**`）与 `test-unit-no-real-environment.yml`（scope `crates/*/src/**` 的 `#[cfg(test)]`）：禁真实库路径片段、生产缝标识符（`SystemProbe`/`SystemRunner`/`FsCanonicalize`/`SystemClock`）、直读 `FORGE_HOME`/`DSH_HOME`/`APPDATA`/`HOME`；`crates/*/tests/real_*.rs` 内每个测试必须 `#[ignore]`。**本策略全部替身落 tempfile 临时目录 / 进程内注入，零命中，不放宽规则**；真实子进程超时测试文件命名为 `spawn_timeout.rs`（不带 `real_` 前缀——被测对象是本仓公开函数，替身子进程由测试自建，不触真实环境）。
  - 正式源码禁定义显式测试替身 / 测试开关后门：本策略不新增任何生产侧 trait 之外的替身；`spawn_and_collect` 重构若需轮询抽象，须为「生产 trait + 真实实现 + 测试侧假实现」形态（与既有 `CommandRunner` / `Canonicalize` 同型），不引入 `cfg!(test)` 分支。
  - 测试禁弱断言（`is_ok`/`is_err`/`is_some`/`!is_empty`/`len() > 0`）：所有断言写具体期望值；「stderr 非空」类契约断言改为断言含具体错误要素（错误码或原因关键词）。
  - 第 6 项 clippy：禁 `unwrap`/`expect`/`panic!` 于正式源码；测试豁免由 `allow-*-in-tests` 承载。第 11 项 `cargo test --workspace --all-features` 是收口门。
- **既有可复用测试资产**：`install_uninstall.rs`（清单矩阵落点）、`install_antigravity.rs` / `experts.rs`（专家与子目录）、`worktree_cli.rs`（真实 git 临时仓 + `CARGO_BIN_EXE` 黑盒 harness，1869 行既有回归）、`worktree_cli_completions.rs`、`forge-mcp/tests/support/mod.rs`（`TestProbe`/`TestClock`/`TestRunner` 全套替身）、`forge-db/src/open.rs` 内嵌单测、`forge-mcp/tests/unified_open.rs`（开库收口既有用例）。

## 1. 分层选型总览与预算配比

判据从装配位置出发：frontmatter 解析、谓词、决策、argv/路径派生是测试进程内可直接触达的纯逻辑，归 `function` 白盒单测；清单落盘、消歧链路、子进程收尾、开库迁移与并发是进程内组装真实模块 + tempfile 的跨模块契约，归 `internal-api` 灰盒集成；`forge completions <shell>` 的 clap 解析 + 退出码契约只在产物二进制装配后存在，归 `public-api` 黑盒 e2e；四项单源 / 去锁结构判据归 `chore` 静态守卫（非运行时测试层）；`api-usage.md` 文档统一归 `docs`，以逐行 diff 核对不设自动化测试。

| 层 | 条数 | 构成 | 执行策略 |
|---|---|---|---|
| function 单测 | ~26 | AC1-3（frontmatter 矩阵）、AC8（谓词矩阵）、AC12（decide_after_fetch）、AC13（completions 注入缝）、AC15（收尾函数三分支）、AC16（库路径派生）+ 既有用例改签 | 精确执行（改动面 = 执行面），进提交门禁快层 `cargo test --lib` |
| internal-api 集成 | ~22 | AC4-5（清单卸载矩阵）、AC6（Layout/子目录回收）、AC9-10（消歧 + 路径断言）、AC14 集成半（真实子进程超时）、AC17-20（开库收口、并发、中毒、备份） | 进程内组装真实模块 + tempfile，秒级，进提交门禁 |
| public-api e2e | ~6 | AC14 黑盒半（completions 契约）+ AC9 的 CLI 级回归（既有 `worktree_cli.rs` 保留） | `CARGO_BIN_EXE` 驱动，进每次 `cargo test` |
| chore 静态守卫 | 5 | AC7（豁免删除）、AC6/8/16/18 的单源 / 去分支 / 去锁结构守卫 | `include_str!` + 编译期可见性，随 `cargo test` 快层 |
| docs | 1 | AC11（api-usage.md 消歧次序统一） | diff 核对，无自动化 |

配比自检：慢层（e2e 6 条）只收口真实装配链契约；高频回归面（解析、谓词、决策）全落快层；并发 / 迁移用真实临时库但仍在进程内，秒级可进提交门禁——符合精确执行 / 回归收口 / CI 门禁三条执行策略判据。**不新增 e2e**：安装卸载文件面已被集成层全覆盖，e2e 只收口 completions 契约，不为安全感堆高程。

```mermaid
flowchart LR
    A["function 单测 ~26<br/>frontmatter / 谓词 / 决策 / 收尾函数 / 路径派生"] -->|"跨模块写径覆盖不了的"| B["internal-api 集成 ~22<br/>清单卸载 / 消歧 / 子进程 / 开库并发备份"]
    B -->|"真实 clap + spawn 链才存在的契约"| C["public-api e2e ~6<br/>forge completions 契约"]
    D["chore 静态守卫 5<br/>单源 / 去分支 / 去锁"] -.->|"撤回修复必红"| A
```

## 2. 20 条 AC 全量分层映射表

可红断言锚点以「撤回修复的哪一行必红」表述；实现落位后由作者补行号。

| AC | 判据（缩写 / 台账 id） | 档位 | 层 | 落点 | 替身装配 | 撤回修复必红锚点 |
|---|---|---|---|---|---|---|
| AC1 | frontmatter 顶格 `---`（LF/CRLF）与闭合定界符规则：缩进 `  ---`、`----` 不闭合（`1bf68162`） | function | 单元 | `crates/forge-cli/src/install/render.rs` `#[cfg(test)] mod tests` | 无外部依赖，纯字符串直调 | 恢复 `split_once("\n---\n")` 单一匹配（不校验顶格 / 恰三横）→ 缩进 / 四横线用例红；闭合后缀只认 `\n---` 不认 `\r\n` → CRLF 用例红 |
| AC2 | 块标量（`\|` / `>`）值内独立 `---` 被吸收，正文 Markdown 分割线保留（`1bf68162`） | function | 单元 | 同上 | 同上 | 解析回退为逐行 `split_once` 扫描（不吸收块标量）→ 值内 `---` 用例提前截断红；正文分割线丢失 → 正文相等断言红 |
| AC3 | 缺合法闭合 → `RenderError::MalformedFrontmatter`（`1bf68162`） | function | 单元 | 同上 | 同上 | 错误分支误吞（返回空 frontmatter）→ matches 断言红 |
| AC4 | 轻量清单卸载口径：只删新建、预置文件 / 目录保留、`install→install→uninstall` 与 `install→uninstall→install→uninstall` 幂等、`Overwrite` 下预置文件不误记新建（`403683c6`） | internal-api | 集成 | `crates/forge-cli/tests/install_uninstall.rs`（扩展）+ `install_antigravity.rs` | `#[path]` 挂载 `install::run`、tempfile HOME、`NoopRunner`（计数型可断言零调用）、`emit` 收集器 | 清单登记逻辑回退为「全部路径照记」→ 预置文件被删、保留断言红；`install→install` 覆写清单丢失既有登记 → 二次卸载后新建文件残留、相等断言红 |
| AC5 | 历史无清单保守卸载 + 双宿主（Claude / Antigravity）隔离（`403683c6`） | internal-api | 集成 | 同上 | 同上 | 无清单分支误删既有空文件 / 目录 → 哨兵断言红；卸载 A 宿主动到 B 宿主落点 → 路径分量哨兵红 |
| AC6 | `host::Layout` 统一专家落点形态与剪枝策略；`expert.rs` 去宿主分支；Antigravity 安装 + 子目录回收（`9851c62b`） | internal-api + chore | 集成 + 静态守卫 | `crates/forge-cli/tests/install_antigravity.rs` / `experts.rs`；守卫 `tests/structure_guards.rs` | tempfile + 进程内挂载 | Layout 不给落点形态 / expert.rs 恢复 `Host::` 分支 → 落点断言红 + 守卫红（§6.1）；子目录回收缺失 → `agents/<name>/agent.md` 卸载后目录残留红 |
| AC7 | 删除 `render.rs:2-8` 过时 `expect(dead_code)` 豁免（`171d4cba`） | chore | 静态守卫 + 构建验证 | 非 test profile `cargo check -p forge-cli` + `cargo gate`；可选守卫条目见 §6.5 | 无 | 豁免加回 → 非 test 构建出现未命中 expect 告警 → `cargo gate` 第 6 项红 |
| AC8 | 名称形态谓词由 `forge-infra::worktree` 单源导出，CLI 删本地复制（`fe2b3952`） | function + chore | 单元 + 静态守卫 | `forge-infra/src/worktree/paths.rs` 单测 + `tests/structure_guards.rs` | 无 | 谓词规则任一条（空 / 绝对 / `..` / 盘符）撤掉 → 对应反例红；CLI 侧恢复本地复制 → 守卫红（§6.2） |
| AC9 | 相对多段路径 target 按 cwd 归一命中缺省根外已登记 worktree；含斜杠名 `feature/x` 回归保留（`fe2b3952`/`0ae93f14`） | internal-api | 集成（核心）+ e2e 回归 | `forge-infra` `resolve_target` 单测扩展 + `crates/forge-cli/tests/worktree_cli.rs` 新用例 | 真实 git 临时仓（既有 sandbox harness） | 消歧次序反转（先路径后名称）→ 同目录 `feature/x` 用例误命中路径红；cwd 归一缺失 → `sub/dir` 相对 target 用例红（ERR_TARGET_NOT_REGISTERED） |
| AC10 | `assert_default_root_path` 改 `Path` 分量比较（`0ae93f14`） | internal-api | 集成（harness 修复） | `crates/forge-cli/tests/worktree_cli_support.rs` | 同上 | 恢复 `to_string_lossy` 字符串拼接 → Windows 分隔符 / 盘符大小写差异用例红（§3.3） |
| AC11 | `api-usage.md` 第 32/33 行消歧次序统一（docs） | docs | 文档核对 | `.forge/specs/forge-cli-absorption/design/api-usage.md` | — | 与 AC9 规则表述不一致即评审不通过，diff 单独可见 |
| AC12 | `decide_after_fetch` 直接返回 `BranchDecision`，删 `OriginOutcome` 与无意义 `map_err`（`00f666a9`） | function | 单元 | `crates/forge-infra/src/worktree/decision.rs` 单测改签 | 无 | 恢复 `Result` 包装 / 中间枚举 → 相等断言编译失败或类型不匹配即红（编译期守卫属性） |
| AC13 | `completions` 可注入写入缝：失败替身验证退出码 `2` + stderr 含原因 + stdout 空（`4f082a1d`） | function | 单元 | `crates/forge-cli/src/completions.rs` `#[cfg(test)] mod tests`（替身在测试模块内） | 失败 `EnvCompleter` 假实现 + `Vec<u8>` 捕获 sink，经新内部入口参数注入 | 三断言任一撤：退出码回到 `FAILURE`(1) → 码相等断言红；stderr 不写原因 → 含因断言红；失败仍写 stdout → 空断言红 |
| AC14 | `forge completions <shell>` 黑盒契约：成功输出注册脚本 + 码 0；非法 shell / 参数码 2 + stderr 非空（`4f082a1d`） | public-api | e2e | 新文件 `crates/forge-cli/tests/cli_completions.rs`（`CARGO_BIN_EXE_forge`） | 真实二进制，无替身（子命令不触外部依赖） | 注册生成或写入失败分支撤掉 → 失败路径用例码 0/1 红；非法参数分支被 clap 吞成帮助 → 码 2 断言红 |
| AC15 | `spawn_and_collect` 统一异常收尾：超时 / `try_wait` 错 / join 超限三分支，stdout+stderr 摘要可区分随 `RunError` 携带（`942565cc`） | function + internal-api | 单元（三分支）+ 集成（真实子进程超时） | 单元 `crates/forge-infra/src/ports.rs` `#[cfg(test)]`；集成 `crates/forge-infra/tests/spawn_timeout.rs` | 单元：子进程轮询缝假实现 + 长睡读线程；集成：真实子进程（§4.2） | 收尾函数丢 stdout 摘要 → 标记在场断言红；join 有界上限撤掉 → 超限用例悬挂（测试超时即红）；两摘要不区分 → 区分断言红 |
| AC16 | `forge_home` 公开库文件路径派生函数（`forge_root/db/forge/forge.db`），`db.rs` / `service.rs` 调用之，删硬编码（`80faf861`） | function + chore | 单元 + 静态守卫 | `forge-infra/src/forge_home/mod.rs` 单测 + `tests/structure_guards.rs` | 无 | 派生函数改拼接顺序 → 分量相等断言红；`db.rs` / `service.rs` 恢复硬编码 → 守卫红（§6.3） |
| AC17 | `SpecService::open` **直接删除**（全仓 5 处调用全在 `forge-mcp/tests`，迁 `open_forge_db` 后零调用，用户裁决）；`forge-mcp/tests` 5 处迁 `open_forge_db`（`038aeaa9`） | internal-api + chore | 集成 + 编译期守卫 | 迁移清单见 §5.2；守卫 §6.4 | 既有 `support/mod.rs` 替身全套 | `open` 恢复定义 → 编译期守卫红 + 词法守卫红；迁移回退 → 测试编译失败红 |
| AC18 | `BlockingDb` 去外层 `Mutex<SpecService>`；`shared.is_poisoned()` fail-closed；中毒用例改经底层 `SharedConn`（`67f1e228`） | internal-api + chore | 集成 + 静态守卫 | `crates/forge-mcp/tests/mcp_contract.rs` 重构 + 守卫 §6.4 | 真实临时库（§5.3） | `is_poisoned` 检查撤掉 → 中毒后闭包被执行、fail-closed 断言红；外层锁加回 → 守卫红 |
| AC19 | `BlockingDb` 真实临时文件库多线程并发写事务，最终状态一致（`67f1e228`） | internal-api | 集成 | `crates/forge-mcp/tests/db_concurrency.rs`（新） | tempfile 真实文件库（禁 `:memory:`）、tokio 多任务并发 | 去外层锁引入竞态 → 计数 / 深层相等断言概率红（busy_timeout 5s 兜底）；并发改串行假并发 → 用 Barrier 使串行实现仍红（线程数 > 1 且断言同时在场） |
| AC20 | `backup_before_migrations` hard_link 原子落位：(a) 已有备份不覆写；(b) Barrier 并发开库仅一份完好备份；全新建库不备份；零 `.tmp` 残留（`eb3a9a81`） | internal-api | 集成 | `crates/forge-db/tests/backup_atomic.rs`（新） | tempfile 真实 WAL 临时库、`std::sync::Barrier` | 恢复 exists-then-rename → (a) TOCTOU 窗口竞态概率红 + (b) rename 在备份已存在时失败、全员成功断言红；AlreadyExists 不按成功处理 → (b) 部分线程红；`file_existed` 条件撤掉 → 全新建库反例红 |

## 3. Goal #1 测试策略

### 3.1 `render.rs` frontmatter 解析单元用例矩阵（AC1-3）

落点：`crates/forge-cli/src/install/render.rs` 既有 `#[cfg(test)] mod tests` 内新增解析族；全部输入为字符串字面量，零环境依赖。矩阵（每格一条断言，期望值写全量产物而非 contains）：

| # | 输入形态 | 期望 | 撤回必红点 |
|---|---|---|---|
| 1 | 顶格 `---\n...` LF、闭合 `\n---\n` | 解析成功，body 为闭合后正文 | 闭合匹配撤行 |
| 2 | 顶格 `---\r\n` 开头、闭合 `\r\n---\r\n` | 解析成功（CRLF 全兼容） | 仅认 `\n` 的 strip_prefix / split_once |
| 3 | 闭合后接 EOF（frontmatter 结尾即文件尾 `\n---`） | 解析成功，body 为空 | `strip_suffix("\n---")` 分支 |
| 4 | 缩进闭合 `  ---\n` | 不闭合 → `MalformedFrontmatter`（或被吸收进 frontmatter 值语义，按实现口径二选一，但**不得**当闭合） | 闭合判定放宽为 trim 后比较 |
| 5 | 四横线 `----\n` | 不是闭合定界符 | 同上（恰三横校验撤行） |
| 6 | `description: \|` 块标量，值内含独立成行 `---` | `---` 被吸收为值内容，闭合在其后的真实顶格 `---` | 逐行扫描不维护块标量状态 → 提前截断红 |
| 7 | `description: >` 折叠标量同理 | 同上 | 同上 |
| 8 | 闭合之后正文含 `---` Markdown 分割线 | 正文原样保留（body 相等断言） | 解析误把正文首个 `---` 当二次闭合 |
| 9 | 无任何合法闭合 | `Err(MalformedFrontmatter)` | 错误分支吞掉 |
| 10 | 首行非顶格 `---`（前导空格 / 直接正文） | `Err(MalformedFrontmatter)` | strip_prefix 放宽 |

防假绿：用例 4/5 断言错误变体用 `matches!(.., Err(RenderError::MalformedFrontmatter))` 而非 `is_err()`（lint 弱断言禁令）；用例 6/8 的期望正文写完整字面量相等，不用 contains。

### 3.2 `install` / `uninstall` 清单矩阵（AC4-5）

沿用 `install_uninstall.rs` 的 `#[path]` 挂载 + `tempfile` HOME/项目根 + `NoopRunner` 形态；Antigravity 侧用 `install_antigravity.rs`（JSON 通道，不经 claude 登记）。清单断言口径统一：**路径比较按 `Path` 分量**（`Path::new(a).components()` 序列相等，或经统一 `norm` 助手把 `\` 归一为 `/` 后比），禁止 `to_string_lossy` 拼接比较。

矩阵（spec 最低 7 项 + 补充反例，共 9 族）：

1. **预置空指令文件保留**：安装前写空 `CLAUDE.md` → install → uninstall → 文件仍在且为空。
2. **预置非空指令文件仅摘托管块**：预置含正文 + 托管块 → uninstall → 托管块摘除、标记外字节不变（逐字节相等）。
3. **全新安装再卸载全删净**：空 HOME → install → 断言产物集（含清单文件本身）→ uninstall → HOME 恢复空（目录树快照相等，含新建父目录被剪枝）。
4. **预置空目录保留**：预置 `.claude/skills/grilling/` 空目录 → uninstall → 目录仍在。
5. **幂等 ×2**：`install→install→uninstall` 与 `install→uninstall→install→uninstall`，终态与单轮完全一致（树快照相等）；首轮 install 登记不被二次 install 改写为「已存在」。
6. **历史无清单保守卸载**：手工构造「装过但无清单」状态（预置托管块文件与空目录、删清单）→ uninstall → 空文件与空目录保留、带标记专家文件与已知 `SKILL.md` 正常卸载、不报错。
7. **双宿主隔离**：同一 HOME 先后装 Claude 与 Antigravity → 卸载 Antigravity 后 Claude 落点（`.claude/`）逐字节不动，反之亦然（哨兵字节法）。
8. **Overwrite 反例**：Antigravity `DuplicatePolicy::Overwrite` 下预置非空指令文件 → install → uninstall → 预置文件保留（托管块摘除），**清单中不得登记该文件为新建**（断言：卸载后文件仍在且内容为摘块后正文）。
9. **清单登记哨兵法**：每条「不删 X」断言必须在安装前于 X 处预写已知字节（哨兵），卸载后断言字节未变——目标本来不存在的「不删」断言不可红，禁用。
10. **新建 JSON 配置全删净（裁决 2）**：manifest 基准统一取 `scope_root`（`home_root` 或 `project_root`）并管辖 `.mcp.json` / `mcp_config.json` / `settings.json`——Claude Project `.mcp.json`、Antigravity User `mcp_config.json` + `settings.json` 全新安装再卸载后整文件删除，新建父目录（如 `.gemini/antigravity-cli`）按清单剪枝（树快照相等断言）。
11. **预存 JSON 仅清本条目（裁决 2）**：安装前 JSON 已存在且含其它用户键/条目 → install → uninstall → 仅移除本应用条目，文件保留且用户数据逐键语义不变（JSON 解析后深层相等，不比键序空白）；「安装前不存在但卸载清完条目后已无其它用户键值」的中间态同口径：整文件删除并入清单剪枝。
12. **历史无清单托管块文件保留（裁决 2）**：历史无清单下预存文件仅含托管块 → 经 `block::uninstall` 摘块后剩余为空仍**保留空文件**（哨兵：摘块后文件在场且为空，不误删）。

### 3.3 `host::Layout` 与专家子目录（AC6）

- Layout 落点形态扩展（`agents/<name>.md` vs `agents/<name>/agent.md`、是否剪枝子目录）在 `host.rs` 既有单测基础上加两格参数化断言（期望落点 `Path` 相等）。
- Antigravity 安装 + 回收集成（`install_antigravity.rs` / `experts.rs`）：装 → 断言 `agents/<七名>/agent.md` 存在 → uninstall → 断言每专家子目录与 `agents/` 目录被剪枝（树快照相等）；预置无标记专家文件跳过路径既有用例保留。
- `expert.rs` 去宿主分支的静态守卫见 §6.1。

### 3.4 `render.rs` 豁免删除的验证方式（AC7）

非测试产物层验证，无测试代码：

1. `cargo check -p forge-cli`（默认非 test profile）：无 `dead_code` / 未命中 `expect` 告警（豁免删掉后若消费方未接线，编译器会直接提示「unfulfilled expectation」——这正是撤回修复必红的机械点）。
2. `cargo gate` 全绿（第 6 项 clippy 覆盖）。

## 4. Goal #2 测试策略

### 4.1 谓词正反用例矩阵（AC8）

谓词正本由 `forge-infra/src/worktree/paths.rs` 公开导出（建议名 `is_valid_target_name`，语义 = 非空、非绝对、无 `..` 段；导出形态谓词与 `derive_default_worktree_path` 内部判定共享同一函数，保单源）。谓词是**平台无关字符串判定**（`/` 与 `\` 双口径在所有平台生效），矩阵全部用例双平台无 `cfg` 运行：

| 形态 | 用例 | 期望 |
|---|---|---|
| 单段名 | `wt1`、`a..b`、`..hidden`（合法近似形态，既有用例保留） | true |
| 含斜杠多段名 | `feature/x`、`feature\x` | true |
| 空串 / 纯空白 | `""`、`"   "` | false |
| 单点段（裁决 3） | `.`、`a/./b`、`./sub/dir` | **false**（非名称形态，直接走 `cwd` 归一分支） |
| Unix 绝对 | `/abs`、`//srv/share` | false |
| Windows 盘符绝对 | `C:\a`、`C:/a`、`c:x`（小写盘符也判） | false |
| Windows 盘符相对（裁决 3） | `C:foo`（盘符后非 `/` 非 `\`） | **false**，且在定位/创建中均显式拒绝报错（不进入 `cwd.join`）的反例用例 |
| UNC | `\\srv\share` | false |
| `..` 段 | `..`、`a/../b`、`a\..\b`、`feature/../../x` | false |

### 4.2 消歧集成与既有回归（AC9）

- **核心层（进程内）**：cwd 归一决策建议下沉到 `forge-infra::worktree`（`resolve_target` 增补 cwd 参数或在 CLI 侧保留纯函数 `normalize_target(target, cwd)`）。进程内集成落 `worktree_cli.rs` 既有真实 git 临时仓 harness：在缺省根外登记 worktree（`git worktree add <root>/sub/dir`），在主检出以相对 target `sub/dir` 调 `forge worktree status sub/dir` → 命中（stdout 为该路径）；同目录下先登记含斜杠名 `feature/x`，再传 `feature/x` → 仍按名称命中（消歧次序反转即红，锚点见表 AC9）；未命中 → `ERR_TARGET_NOT_REGISTERED`。
- **单测层**：`resolve_target` 扩展用例——多段相对 target 命中注册表路径键、`feature/x` 名称优先于路径、形态非法直接走路径匹配、**双登记碰撞用例（裁决 3）**：`worktrees_root/sub/dir` 与 `cwd/sub/dir` 同时已登记时，名称形态优先命中 `worktrees_root` 下的前者（消歧次序反转即红）。
- **`C:foo` 拒绝反例（裁决 3）**：盘符相对形态在定位与创建两条命令路径上均显式报错（不进入 `cwd.join`）——撤掉显式拒绝分支 → `cwd.join("C:foo")` 产生盘符重定向歧义路径 → 断言红。
- **e2e 回归**：`worktree_cli.rs` 全部既有含斜杠用例（如 L931 `feature/x`）原样存活，作为结构守卫不删不改期望。

### 4.3 `assert_default_root_path` 修复方案（AC10）

`worktree_cli_support.rs` 助手改为跨平台 `Path` 分量比较：

- 期望侧与实际侧都经统一归一（`to_string_lossy().replace('\\', "/")` 后再比，两侧同口径），或直接 `Path::new(actual)` 与期望 `PathBuf` 做 `components()` 序列相等——推荐后者，天然免疫分隔符与盘符大小写。
- 全文件其余 `to_string_lossy` 断言（L658、L748 等已做 `replace('\\', "/")` 的除外）随同一口径巡查；本条是 harness 修复不是新增用例，可红性 = 恢复字符串拼接后 Windows 上分隔符差异用例红。

### 4.4 `decide_after_fetch` 改签（AC12）

既有三条单测（`decision.rs:159-200`）期望值去掉 `Ok(...)` 包装改为裸 `BranchDecision` 相等；补一条 `TrackOrigin` 优先于 fallback 的次序断言。`OriginOutcome` 删除后若有人恢复中间枚举，`decide_after_fetch` 签名不匹配 → 编译红（编译期守卫属性，`checkout.rs` / `create.rs` 的 `map_err` 清理由 `cargo clippy` 冗余闭包告警兜底）。

### 4.5 `completions` 注入缝与黑盒契约（AC13-14）

- **缝设计**：`completions.rs` 抽内部入口 `fn emit_registration(completer: &dyn EnvCompleter, out: &mut dyn Write) -> Result<String, CompletionsError>`（生成 + 写入合一，返回脚本或错误）；正式路径 `run` 传真身 completer 与 `std::io::stdout` 锁定句柄，失败时 eprintln 原因并返回 `ExitCode::from(2)`。零测试开关、零 `cfg(test)` 正式分支——替身只在 `#[cfg(test)] mod tests` 内定义（lint 守卫 scope 之外）。
- **单元矩阵**：① 失败 `EnvCompleter` 假实现（`write_registration` 返回 `Err`）→ 断言三联：内部入口返回错误、stderr 缓冲含原因、stdout `Vec<u8>` 为空；② 写入 sink 报错（`Vec<u8>` 不可写形态或 `io::Error` sink 假实现）→ 同三联；③ 成功路径 → 返回 Ok 且脚本完整写入。防假绿：stdout 空断言写 `assert!(captured.is_empty(), ...)` 带消息——注意 `!is_empty` 是弱断言禁词，正向存在断言用具体前缀相等（如脚本以注册引导行开头）。
- **e2e（`cli_completions.rs`）**：`forge completions bash` / `powershell` / `zsh` / `fish` → 退出码 0、stdout 含该 shell 注册脚本特征串（`COMPLETE=forge` 类引导行，逐 shell 固定锚）、stderr 空；`forge completions nope`（clap ValueEnum 拒绝）与 `forge completions`（缺参）→ 退出码 2、stderr 非空（断言含 clap 用法提示关键词）、stdout 空。非法 shell 走 clap 解析失败路径时退出码是否恰为 2 取决于 clap 版本行为，实现落位后若为 1 需回签 AC14 期望值（见 §7 注意事项 3）。

## 5. Goal #3 与 Goal #4 测试策略

### 5.1 Goal #3：统一收尾函数（AC15）

**缝设计**（与既有 `CommandRunner` 同型，零测试后门；裁决 4 口径）：

1. `RunError` 新增结构化双字段 `stdout_summary: Option<String>` / `stderr_summary: Option<String>`——测试**程序化断言两字段**（`Option` 相等 + 内容区分），不退化为仅字符串包含。
2. 读线程采用**共享缓冲**（`Arc<Mutex<Vec<u8>>>`，读线程持续写入，收尾函数随时可取已收字节）——超限放弃 join 时已写入共享缓冲的字节不丢失。
3. 统一收尾函数 `fn finalize_after_failure(child, stdout_reader, stderr_reader, join_budget) -> RunError`：kill → wait → 双线程有界 join（**共享单一 `Instant` deadline**，两线程合计等待不超过单份 budget）→ 从共享缓冲取已收字节组装双摘要。`join_budget` 是显式参数——正式调用点传常量，测试传极短值，无需真实定时。
4. 轮询循环抽为可注入形态：`try_wait` 经最小 trait（如 `trait ChildPoll { fn try_wait(&mut self) -> io::Result<Option<ExitStatus-ish>>; fn kill_wait(&mut self); }`，真实实现包 std `Child`）——假实现可在测试里确定性返回 `Ok(None)` 恒未退 / `Err(io::Error)`。**该 trait 是生产抽象不是测试替身**（正式代码仅真实实现），过 lint 禁替身规则。仅超时与 `try_wait` 错误两条异常路径走统一有界收尾。

**单元三分支矩阵**（`ports.rs` `#[cfg(test)]`，全进程内、无真实子进程、无 sleep 依赖脆弱定时）：

| 分支 | 确定性触发 | 断言 |
|---|---|---|
| ① 超时 | 假 poll 恒 `Ok(None)` + timeout 传 `Duration::ZERO` | Err；`err.stdout_summary` / `err.stderr_summary` 两字段为 `Some` 且内容可区分（字段级相等断言，非字符串包含）；消息含「超时」 |
| ② `try_wait` I/O 错误 | 假 poll 返回 `Err(预设 io::Error)` | Err；双摘要在场可区分；kill_wait 被调用（计数假实现断言 ≥1）；消息含该错误文本 |
| ③ join 超限 | 真线程（测试内 `thread::spawn` 长睡 + 先写共享缓冲再睡）+ `join_budget = 1ms` | Err；诊断含「读线程未在时限内退出」类提示；**超限前已写入共享缓冲的字节仍在双摘要中**（不丢失）；总等待不超单份 budget（两线程共享 deadline） |

防假绿：③ 的断言对象是「超限提示 + 已收内容不丢」两件事，撤掉「放弃 join 后仍取共享缓冲组装摘要」的逻辑 → 摘要断言红；撤掉超限提示 → 文本断言红；双字段合拼成一个字符串 → 字段级区分断言红。

**集成（`crates/forge-infra/tests/spawn_timeout.rs`，AC15 集成半）**：真实子进程跨平台可靠触发——

- **禁 `cmd /c` 壳包装**（`AGENTS.md` 红线）。沿用仓库既有先例 `crates/forge-infra/tests/real_command_runner.rs:53` 的参数数组形态：Windows 传 `powershell` + `["-NoProfile", "-Command", "[Console]::Out.Write('STDOUT_MARK');Start-Sleep -Seconds 60"]`；Unix 传 `sh` + `["-c", "printf 'STDOUT_MARK'; sleep 60"]`（`#[cfg]` 分平台，两分支断言同构）。
- `spawn_and_collect(cmd, Some(Duration::from_millis(500)))` → 返回 Err（不悬挂：标记在场即证收尾完成）；`err.stdout_summary` 含 `STDOUT_MARK`（stdout 摘要随行）；`err.stderr_summary` 为 `Some` 且内容为空（该子进程无 stderr 输出 → 空摘要与缺失可区分，区分度由此可红）。
- 正常路径对照用例：瞬时退出子进程 → Ok 且 stdout 全量收集（守卫「收尾改造不伤正常路径」）。
- 门禁合规：文件不触真实库路径 / 生产缝标识符 / 真实环境变量，命名不带 `real_` 前缀，无需 `#[ignore]`。

### 5.2 Goal #4：开库收口（AC16-17）

- **路径派生单测**（AC16）：`forge_home/mod.rs` 公开 `pub fn db_file_path(forge_root: &Path) -> PathBuf`（复用 `DB_SUBDIR`/`DB_FILE`）；单测断言 `db_file_path(Path::new("R"))` 分量相等 `R/db/forge/forge.db`（`Path` 相等，双平台天然通过）。
- **5 处迁移验证清单**（AC17，裁决 1：`SpecService::open` **直接删除**——全仓实核仅 5 处调用且全在 `forge-mcp/tests`，`forge-spec` 内部零调用，迁毕后全仓零调用）：
  1. `support/mod.rs:90`（`session_with_deps` 预建库）→ `forge_mcp::db::open_forge_db(&forge_home, clock)` 得 `SharedConn`，再 `SpecService::from_shared(shared)`（如需服务形态）。
  2. `support/mod.rs:193`（`ui_transition` 夹具服务）→ 同上，`from_shared` 组装。
  3. `mcp_contract.rs:420` 预建 + `:422` 开库 → `open_forge_db`；中毒用例（AC18）改经 `db.shared_conn()` 直接锁底连接。
  4. `task_tools.rs:117` → 同上。
  5. 迁移后机械核查：`grep "SpecService::open" .` 全仓零命中；`open` 连同其内部路径拼接逻辑整体删除（`service.rs` 不再有任何 `join("db")` 类路径逻辑，见 §6.4 守卫）；`cargo test -p forge-mcp --all-features` 全绿。
- **编译期守卫**：`open` 不复存在，生产误用直接编译失败——机械证据三件：① 全仓 `grep "fn open("` 于 `service.rs` 零命中（词法守卫 §6.4）；② `cargo check --workspace --all-features` + `cargo hack --feature-powerset`（门禁第 8 项）下不存在该公开面；③ `service.rs` 彻底零路径逻辑由负守卫保障（§6.4）。

### 5.3 Goal #4：BlockingDb 与备份（AC18-20）

- **并发写事务集成（AC19，`db_concurrency.rs`）**：`tempfile` 真实文件库经 `open_forge_db`（**禁 `:memory:`**——WAL、busy_timeout、文件锁语义只在真实文件上存在）；tokio 多任务（≥4）并发 `BlockingDb::call` 写事务（各写唯一键的 spec 行）；join 全部成功后断言：行数精确 N、键集合精确相等、无重复无丢失（深层相等，非 len 弱断言）。真实文件库路径由测试 tempfile 提供，不触真实环境。
- **中毒用例重构（AC18，`mcp_contract.rs:417-434`）**：经 `db.shared_conn()` 克隆 `Arc`，在独立线程持锁 `lock()` 后 panic 使底连接锁中毒（`is_poisoned()` 为真）；随后 `BlockingDb::call` → `ERR_MCP_LOCK_POISONED`，且**闭包未被执行**（闭包内置位标志，断言标志为 false——fail-closed 的可红形式，比只断言错误码强：撤掉 `is_poisoned` 检查后闭包会执行，标志断言红）。原用例的「外层服务锁中毒」前提随去锁消失，整体重写不保留旧断言形态。
- **TOCTOU 二次判别用例（AC18，裁决 5）**：模拟竞态窗口——闭包进入时连接锁未中毒（入口 `is_poisoned` 检查通过），闭包执行中途触发连接锁中毒并返回 `SpecError::DbWrite`；`BlockingDb::call` 对失败结果**二次判别**连接锁中毒状态，仍返回 `ERR_MCP_LOCK_POISONED`（不以业务错误码蒙混放行）。撤掉二次判别 → 该用例返回 `ERR_SPEC_DB_WRITE` 类业务码 → 错误码断言红。
- **`backup_before_migrations`（AC20，`backup_atomic.rs`）**：
  - 夹具构造：旧版本真实 WAL 库落盘（先以 v0 迁移集建库写入数据，再以更高版本迁移集开库触发备份）；断言备份文件以 `open_readonly` 打开并通过 `PRAGMA integrity_check`、版本与数据在位（「完好」的可判定形态）。
  - (a) **已有备份不覆写**：先手工放置目标备份文件写入哨兵字节 → 触发迁移 → 返回 Ok、哨兵字节逐字节未变、目录无 `.tmp` 残留（`read_dir` 过滤后缀相等断言为空集合）。
  - (b) **Barrier 并发开库**：N 线程（≥4）`std::sync::Barrier` 同步后各自 `open_connection`（同库文件、含待应用迁移）→ 全员 Ok、备份文件恰一份（文件名集合大小断言 == 1）、该备份完好（`PRAGMA integrity_check` 通过 + 数据在位）、零 `.tmp` 残留。**无任何固定 `sleep`**——同步靠 Barrier，竞态窗口靠并发本身。**断言范围声明（裁决 5）**：不断言备份停留在哪个中间迁移版本——WAL 快照隔离下并发备份可能落到已部分迁移后的合法稳态，只守「唯一、完好、零残留」三条不变量。
  - 反例：全新建库（文件不存在）→ 不产生任何 `*.bak-*` 文件（`file_existed` 条件撤掉即红）。
  - `AlreadyExists` 按成功处理的直接可红点：(b) 中并发落位必有输者，输者走 AlreadyExists 分支——若该分支改回 Err，全员成功断言概率红；(a) 是其确定性版本。

## 6. 四项 chore 静态守卫防假绿规范（§问题 6）

统一原则（四项共用，落 `crates/forge-cli/tests/structure_guards.rs` 与 `crates/forge-mcp/tests/structure_guards.rs` 各自 crate 内）：

1. **正守卫走编译期可见性**：能 `use` 到的（forge-infra 导出谓词 / 路径派生函数）直接在守卫文件里真实调用——单源被撤导出即编译红，零词法误报。
2. **负守卫走 `include_str!` + 词法切分**：读受保护源文件全文，先按行剥除注释（`//` 行注释与 `///`/`//!` 文档行；块注释按 `/* */` 配对剥除），再对剩余代码文本断言禁词不在场——注释里的举例（如本 spec 讨论文本）不触发误报。字符串字面量保留参与匹配（它们是代码语义）。
3. **禁词选唯一性 token**：只禁「回归时必然出现的具体标识符」（如 `Mutex<SpecService>`），不禁泛化模式（如 `Mutex`）——控制误报。
4. **不碰受保护配置**：守卫文件只读受保护源文件，不写 `lints/` 与根配置；`lints/` 规则测试（`sgconfig.yml` / `rule-tests`）不动。
5. **守卫自身可红性自检**：每条守卫在 PR 描述里附一句「撤回修复的 token 是什么」；评审波按 §2 表锚点列抽样核对守卫在场。

### 6.1 `expert.rs` 去宿主分支（AC6 chore 半）

- include_str 守卫：剥注释后 `crates/forge-cli/src/install/expert.rs` 不含 `Host::ClaudeCode` 与 `Host::Antigravity`（重构后路径组装由 `Layout` 提供，签名不再收 `render::Host`）。撤回修复 = 分支 match 回来 → token 在场 → 红。

### 6.2 `worktree/mod.rs` 谓词单源（AC8 chore 半）

- 正守卫（编译期）：守卫文件 `use forge_infra::worktree::is_valid_target_name;`（或实际导出名）并真实调用两例——导出被撤即编译红。
- 负守卫（词法）：剥注释后 `crates/forge-cli/src/worktree/mod.rs` 不含 `fn is_name_form` 与 `fn is_windows_drive_absolute`。本地复制恢复 → 红。

### 6.3 `db.rs` / `service.rs` 库路径单源（AC16 chore 半）

- 正守卫（编译期）：守卫文件调用 `forge_infra::forge_home::db_file_path` 断言分量。
- 负守卫（词法）：剥注释后 `crates/forge-mcp/src/db.rs` 与 `crates/forge-spec/src/service.rs` 均不含 `"forge.db"`、`.join("db")`、`.join("forge")`。硬编码拼接恢复 → 红。

### 6.4 `BlockingDb` 去外层锁 + `SpecService::open` 删除（AC17/18 chore 半）

- 词法守卫：剥注释后 `crates/forge-mcp/src/db.rs` 不含 `Mutex<SpecService>`、不含 `service.lock()`；含 `is_poisoned`（正守卫，fail-closed 检查在场的词法证据）。外层锁加回 / 中毒检查撤掉 → 红。
- 词法守卫（裁决 1）：剥注释后 `crates/forge-spec/src/service.rs` 不含 `fn open(`，且不含任何路径拼接 token（`"forge.db"`、`.join("db")`、`.join("forge")`——与 §6.3 负守卫同口径）——`open` 恢复定义或任何路径逻辑回流 → 红。编译期证据（全仓无该公开面）与词法守卫互为冗余：编译期防生产误用，词法守卫防静默回退。

### 6.5 `render.rs` 豁免删除（AC7，可选守卫）

- 主证据是非 test 构建无未命中 expect 告警（§3.4）；可加一条词法守卫：剥注释后 `render.rs` 不含 `expect(\n dead_code` 形态的模块级豁免——豁免加回即红。是否落守卫由实现方按 taste 取舍（豁免回归有编译器原生提示兜底，守卫属冗余保险）。

## 7. 裁决收口与遗留盲区

**用户裁决收口记录**（5 项已全部拍板，设计已按裁决更新，不再是待裁决项）：

1. `SpecService::open` **直接删除**（非收口为测试专用），取消 `feature = "test-support"` 方案——见 AC17 / §5.2 / §6.4。
2. manifest 纳入 JSON 配置文件管辖、基准统一取 `scope_root`——见 §3.2 矩阵第 10-12 族。
3. worktree 谓词否定 `.` 段、显式拒绝 `C:foo` 盘符相对形态、双登记碰撞名称优先——见 §4.1 / §4.2。
4. `RunError` 双字段 + 共享缓冲 + 共享 deadline + 禁 `cmd /c` 壳包装——见 §5.1。
5. `BlockingDb` TOCTOU 二次判别、`hard_link` 严守 fail-closed、并发备份只断言「唯一 / 完好 / 零残留」不断言中间版本——见 §5.3。

**仍有效的真实盲区与执行注意事项**：

1. **hard_link 不受支持卷分支（AC20）**：`OpenError::Backup` 的「不支持硬链的文件系统」错误映射分支，在 NTFS/ext4 临时目录上无法确定性触发；留人工评审核对 + 代码走查，不设自动化用例，豁免理由：物理不可稳定复现。若要机械覆盖须给 fs 层加缝（新架构决策），本 spec 不扩缝。
2. **Unix 侧真实行为覆盖边界**：本机为 Windows——Unix 专属行为（shell 脚本执行位、`sh -c` 子进程路径、Unix 绝对路径的真实 FS 语义）在 Windows 开发机上处于永不执行状态；谓词与路径派生因平台无关字符串判定可覆盖，但 `spawn_timeout.rs` 的 `#[cfg(unix)]` 分支与 worktree 集成的 Unix 分支依赖 Unix CI 轮次或本地验证。需确认 CI 是否有 Unix runner；否则 Unix 覆盖声明降级为「本地验证」并留欠账说明。
3. **`forge completions` 非法参数退出码恰为 2 的口径（AC14）**：clap 对未知枚举值 / 缺参的默认退出码是 2，但版本行为可能差异；实现落位后若实测非 2，需实现侧显式映射并回签 AC14 期望值。
4. **`worktree_cli.rs` 属真实 git 黑盒**：其 harness 经 `CARGO_BIN_EXE` 驱动真实二进制 + 真实 git 临时仓，形态上是 e2e；spec 将消歧判据定为 internal-api——本策略把消歧核心落进程内（`resolve_target` 扩展），CLI 黑盒用例作为回归收口而非判据唯一载体。若评审认为该文件整体应升 public-api 档，AC9 档位需回签（不影响测试设计本身）。
