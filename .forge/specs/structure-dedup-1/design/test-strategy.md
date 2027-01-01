# structure-dedup-1 单元层测试策略

- 分层总纲：本 spec 全部验证落单元层（进程内白盒/灰盒）与 chore 走查；不设集成、不设 e2e。外部行为不变由既有测试回归守护，唯一行为变化（forge 进程内定位一次）不可进程内单测，降级为代码结构判据走查（豁免理由见 G2）。
- 替身铁律：所有替身在测试进程内经构造参数注入——forge-cli 的 `CommandRunner` 测试替身、forge-dispatch 的 `FixedClock` / `FakeGit` 经 `with_clock_and_runner` 注入；`locate_forge` 是纯函数，以临时目录实件替代外部文件系统语义，无注入缝需求。

## G1 CLI 测试装配 shim（crates/forge-cli/tests/support）

| AC | 验证方式 | 替身位置 |
|---|---|---|
| 映射 `AgentArg → Agent` 新增变体必编译错 | 编译期：shim 内映射为**无通配臂的穷尽 `match`**，新增变体即 `E0004` 红 | 无替身 |
| 映射逐变体值正确（Claude→ClaudeCode、Antigravity→Antigravity、Codex→Codex） | 单测：映射钉住测试，逐变体 `assert_eq!(Agent::from(AgentArg::X), Agent::X)`——`assert_eq` 非弱断言，合规；`Scope→forge_agents::Scope` 同法逐变体断言 | 无替身，纯枚举映射 |
| shim 唯一份、13 个测试文件全部改为 `mod support;` 引入 | chore 走查（见下表 grep） | — |
| support/mod.rs 不含 `#[test]`、模块内函数/impl 标 `#[cfg(test)]`（clippy 豁免机制） | chore 走查 + `cargo gate`（forge-lints 禁裸 `#[test]` 于该形态） | — |
| 防 dead_code 两道收口 | 编译期：映射测试引用全部映射臂（变体不再需要逐个 `#[expect(dead_code)]`）；走查：入口函数引用表（`run`/`run_with_reporter`/`run_with_reporter_at` 被 `ENTRY_POINTS_USED` fn 指针表引用） | — |
| 外部行为不变 | 既有 13 个测试文件迁移后**断言零改动**，回归即守卫（`cargo test -p forge-cli`） | 各文件既有 `CommandRunner` 测试替身，进程内注入不变 |

- 映射钉住测试落位：放承载它的那一个测试文件（建议 `install_golden.rs`，该文件已有 `arg_of(Agent) -> AgentArg` 反向映射可互为对照）；不落 `support/mod.rs`。测试文件引入形态照抄仓库既有约定：文件顶层 `mod support;` + `use support::{...}`，与 forge-task / forge-dispatch / forge-mcp / forge-spec 的 `tests/support/` 同形。
- 替代断言形态说明：禁弱断言清单（`is_ok`/`is_err`/`is_some`/`!is_empty`）不约束 `assert_eq` 逐值比较；映射测试天然逐变体逐值，无需规避。

## G2 页面 helper 与 forge 定位（crates/forge-ui）

| AC | 验证方式 | 替身位置 |
|---|---|---|
| `locate_forge` PATH 命中（base_dir 优先、PATH 按序回退） | 单测回归守护：`locate_forge_prefers_sibling_of_base_dir`、`locate_forge_falls_back_to_path_in_order`（catalog.rs `#[cfg(test)]`），断言不改 | 临时目录 `tempdir()` 造 `forge{EXE_SUFFIX}` 实件，`base_dir` 与 PATH 条目均传临时目录路径——纯函数收参，无注入缝 |
| `locate_forge` 未命中 | 单测回归守护：`locate_forge_without_any_hit_is_none`、`locate_forge_ignores_directories_named_like_the_executable` | 同上 |
| `forge_exe()` 改为进程内一次性定位（OnceLock 包装） | **不直接单测**，AC 以代码结构判据取证（走查，见下表） | — |
| `hook_view` / `mcp_view` 经缓存定位 | 走查：两函数体内路径取自 `forge_exe()`，无独立 `locate_forge` 调用 | — |
| `integration_page::forge_exe` 保持写径实时定位 | 走查：该函数仍直调 `catalog::locate_forge`，不经 OnceLock | — |
| mcp_page 调用点传参与现状等价（amber=false、工具区为原计数字样渲染成元素） | diff 基准 + 走查清单：以 HEAD 的 mcp_page.rs 为基准，迁移后逐调用点核对参数值与实参表达式等价 | — |
| 四 helper 签名为两页超集（`kv_row` value 为 `impl IntoElement`、`command_row` 带 amber） | 编译期：两页全部调用点迁移后 `cargo clippy -p forge-ui` 通过即证签名覆盖；共享 helper 不设渲染单测——GPUI 元素树无进程内可断言观察面，渲染等价由结构判据钉住（spec「不纳入」裁决，此处留豁免理由） | — |

OnceLock 不宜直接单测的理由：`forge_exe()` 内读 `current_exe()` 与 `PATH` 环境不可经参数注入，OnceLock 进程内一次性状态在测试进程间不可重置——直接单测要么不可红、要么产生测试顺序耦合。按分层纪律降级为黑盒可观察面，但本 spec 不设 e2e，故 AC 取证改为代码结构判据（grep + 走查），「重启后生效」的可感知取舍不做自动化验证，由走查声明收口。

## G3 SettleContext 入参结构化（crates/forge-dispatch）

| AC | 验证方式 | 替身位置 |
|---|---|---|
| 结算行为不变 | 回归守护：`tests/settle.rs`、`tests/hooks.rs`、`tests/stop.rs` 既有测试**断言零改动**，仅构造点改为结构体字面量；forge-mcp 生产调用点（task_settle_tools.rs）由 forge-mcp 既有测试回归守护 | `Clock`/`CommandRunner` 经 `with_clock_and_runner` 注入，既有 `FixedClock`（support/mod.rs）与 `FakeGit`（tests/settle.rs）不变 |
| 入参收成具名结构体、派生 `Debug` + `Clone` | 编译期承担：derive 缺失时使用点（`format!("{input:?}")` / `.clone()`）编译错即红；不新增专门单测——「Debug 输出内容正确」无独立行为语义，属派生存在性判据 | 无替身 |
| 构造签名 `new(conn_factory, input)` / `with_clock_and_runner(clock, runner, conn_factory, input)`；依赖留构造器参数不进公开字段 | 编译期承担：6 个调用点（生产 1、测试 5）改字面量后编译即守卫签名形态；「依赖不进公开字段」走查结构体字段表 | 同上 |
| 调用点错位防护（三个同为 `String` 的字段） | 编译期承担：结构体字面量按名传参，字段改名/删字段即编译错 | 无替身 |
| `settle.rs` 两处 `too_many_arguments` 豁免删除 | chore 走查：grep 计数归零 + `cargo clippy` 自动提示清理兜底 | — |
| `tests/settle.rs` 夹具 `add` 改收 `AddTaskInput` 字面量、豁免删除 | chore 走查 + 该文件既有测试回归（夹具签名变更后全部调用点随编译迁移） | 不变 |

新增单测结论：**0 个**。结构化本身全部可由编译期与既有回归承担；若主会话要求显式钉住 derive 消费点，可在 `tests/settle.rs` 现有夹具路径上加一处 `format!("{input:?}")` 使用，不单设 `#[test]`。

## chore 判据取证清单（只能走查/grep）

| 判据 | 核验命令 / 位置 |
|---|---|
| shim 定义点唯一 | `grep -rn "enum AgentArg" crates/forge-cli/tests` → 仅 `tests/support/mod.rs`；`crates/forge-cli/src/install/args.rs` 为正式定义点（forge-agent-single-source 规则 a 按路径豁免面不变） |
| 13 个测试文件全部引入 | `grep -rL "mod support;" crates/forge-cli/tests --include="*.rs"` 输出为空（support/mod.rs 自身除外） |
| support/mod.rs 无 `#[test]` | `grep -n "#\[test\]" crates/forge-cli/tests/support/mod.rs` → 0 命中；顶层函数均有 `#[cfg(test)]` |
| 入口函数引用表收口 dead_code | 走查 `tests/support/mod.rs`：`ENTRY_POINTS_USED` fn 指针表引用 `run` / `run_with_reporter` / `run_with_reporter_at` |
| 四 helper 定义点唯一 | `grep -rn "fn kv_row\|fn section_block\|fn copy_button\|fn command_row" crates/forge-ui/src` → 仅 `widgets.rs` |
| hooks_page / mcp_page 无本地 helper 残留 | `grep -n "fn kv_row\|fn section_block\|fn copy_button\|fn command_row" crates/forge-ui/src/{hooks_page,mcp_page}.rs` → 0 命中 |
| forge_exe 一次性定位 | `grep -n "OnceLock" crates/forge-ui/src/catalog.rs` → `forge_exe()` 内；`hook_view` / `mcp_view` 体走查 |
| 写径不缓存 | `grep -n "locate_forge" crates/forge-ui/src/integration_page.rs` → `forge_exe`（约 :135）直调 |
| 豁免清理 | `grep -n "too_many_arguments" crates/forge-dispatch/src/settle.rs crates/forge-dispatch/tests/settle.rs` → 0 命中 |
| 调用点迁移完整 | `grep -rn "SettleContext::with_clock_and_runner\|SettleContext::new" crates/` → 6 处调用点均为结构体字面量形态 |
| 结构体派生 | 走查 `crates/forge-dispatch/src/settle.rs`：入参结构体 derive 含 `Debug, Clone` |
| 总收口 | `cargo gate`（含 clippy、forge-lints 测试弱断言/环境触达扫描、`cargo test --workspace`） |

## 未决事项

1. **映射钉住测试落位文件**：spec 说「其中一个测试文件承载」，未点名；本策略建议 `install_golden.rs`（已有反向映射可对照），取舍归主会话/实现任务卡。
2. **G3 是否加一处 derive 消费点**：编译期已可红，本策略建议不加新 `#[test]`；若评审波要求显式留痕，加 `format!("{input:?}")` 一处即可，归主会话裁决。
3. **入参结构体命名与可见性**：spec 只说「settle.rs 内具名结构体」；forge-mcp 生产调用点须跨 crate 字面量构造，故结构体至少 pub 到 forge-mcp 可达，命名（如 `SettleInput`）归 code-master。
4. **mcp_page 计数字样渲染成元素的 diff 取证基线**：以 HEAD 为基准逐调用点核对是本策略给定的取证方式；若实现机 stash 可恢复，stash 中的半成品不作为基线，仍以 HEAD 为准——此口径如需改变归主会话。
