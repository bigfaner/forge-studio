# 结构去重（一）：CLI 测试装配 shim、页面 helper 与 forge 定位、SettleContext 入参

```yaml
spec: structure-dedup-1
created: 2026-12
status: 草稿
来源: bug 台账 5399ab3c、4c4af224、67377d80
```

## 用例图

```mermaid
flowchart LR
    D["开发者"] --> T["改一处装配签名，13 个 CLI 测试文件自动跟随"]
    D["开发者"] --> W["第四个页面复用 kv_row / section_block / copy_button / command_row"]
    D["开发者"] --> P["Hooks 页每帧不再遍历 PATH"]
    D["开发者"] --> S["结算调用点按字段名传参，错位有编译保护"]
```

## 用户旅程

1. 开发者给安装装配加一个参数：只改 `tests/support/` 一处，13 个测试文件不动。
2. 开发者在新页面需要一个「键值行」：从 `widgets` 直接取，不在页面内再写一份。
3. 开发者打开 Hooks 页并切换 Agent：各帧共用同一次 forge 定位；详情区每次渲染直读 hooks 文件，外部改动后下一帧反映。入口卡与 Agent 卡是页面装载时的快照，不在本 spec 范围。
4. 开发者写结算调用点：结构体字面量按名传参，三个同为 `String` 的字段不会互相错位。

## 根本需求界定

意图类型：**refactor / cleanup**。三处结构问题已在台账登记并裁决为纯结构收敛——外部行为不变，由既有测试守住。

本 spec 唯一有意的行为变化是 forge 可执行文件改为进程内定位一次（见「可感知取舍」）。范围只含这三条。

## 方案

- **CLI 共享测试模块**：`crates/forge-cli/tests/support/mod.rs` 承载唯一一份安装装配 shim（AgentArg、Scope、InstallArgs、dispatch、run / run_with_reporter / run_with_reporter_at）。按仓库约定：测试文件以顶层 `mod support;` 引入，模块内顶层函数与 impl 标 `#[cfg(test)]`（集成测试获得 clippy 豁免的机制），**模块内不含 `#[test]`**。映射钉住测试放在引入它的测试文件里：AgentArg→Agent、Scope→内核作用域为无通配臂的穷尽 `match`，并逐一断言每个变体的映射结果。防 dead_code 以「映射测试引用全部映射臂 + 入口函数引用表」两道收口。
- **页面 helper**：`kv_row`、`section_block`、`copy_button`、`command_row` 提入 `crates/forge-ui/src/widgets.rs`，各一份。签名取两页的超集：`kv_row` 的 value 用 `impl IntoElement` 泛型（不把类型擦除固化进共享 API）；`command_row` 带 amber 参数；`section_block` 的工具区为通用元素，mcp_page 的调用点把原计数字样渲染成元素传入。两页调用点传参与现状等价：mcp_page 的 amber 取 false，工具区仍为原计数字样，渲染结果不变。`catalog.rs` 的 `skill_note_fields` 等是「视图 → 展示数据」的装配，与纯渲染的 helper 分属两层，不迁移。
- **等宽文本渲染去重**：`widgets.rs` 的 `mono_text_block` 与 `mono_text_lines` 函数体逐字相同，合并为一份实现，另一个删除或改为薄委托；两处调用点行为不变。
- **forge 定位**：`catalog::forge_exe()` 由「每次调用 `locate_forge`」改为进程内一次性定位（纯函数 `locate_forge(base_dir, path_entries)` 不变，外面包 `OnceLock`）；`hook_view`、`mcp_view` 经它取路径。`integration_page::forge_exe` 是安装落点的**写径**，保持每次实时 `locate_forge`，不进缓存。hooks 与登记落点文件仍每次直读，不缓存内容。
- **可感知取舍**：应用运行期间新安装的 forge 需重启后才在 Hooks 页与 MCP 页被识别；安装写径不受影响。
- **SettleContext 入参**：结算入参（project_key、slug、local_id、result、commit_hash、files、evidence_debt、report_paths、project_root）收成 `settle.rs` 内的具名结构体，派生 `Debug` 与 `Clone`。构造签名：`new(conn_factory, input)` 与 `with_clock_and_runner(clock, runner, conn_factory, input)`——连接工厂与时钟、执行器同属注入缝，留在构造器参数，不进公开结构体字段。6 个调用点（生产 1、测试 5）改为结构体字面量；`settle.rs` 两处 `clippy::too_many_arguments` 豁免删除。同批把 `tests/settle.rs` 夹具函数 `add` 改收 `AddTaskInput` 字面量，消除该文件第三处豁免。

## 在途现场

两条重构各有一份改到一半的现场，保存在本机 stash（按消息名恢复，恢复后先盘点再续做）：

- `wip(5399ab3c): CLI 测试装配 shim 收敛现场，改到一半，待 spec 任务卡接手` —— 已改造 13 个测试文件并新建 `tests/common/mod.rs`；已知待修：目录须由 `common/` 改为 `support/`；`install_hooks.rs` 的模块声明被写坏；`ENTRY_POINTS_USED` 的 fn 指针类型与 `run` 签名不符；模块内的映射测试须移到测试文件。
- `wip(4c4af224): hooks_page/mcp_page helper 提入 widgets 现场，改到一半，待 spec 任务卡接手` —— `widgets.rs` 四 helper 已加（`kv_row` 为 `AnyElement` 版，须改泛型签名）、`hooks_page.rs` 已切换；`mcp_page.rs` 未切换。

stash 只存在于记录它的开发机；stash 不可得时任务卡从零重做，不影响判据。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-cli/tests/support/mod.rs`（新增） | 唯一一份安装装配 shim |
| `crates/forge-cli/tests/` 下 experts、install_antigravity、install_block_host、install_codex、install_codex_hooks、install_golden、install_hooks、install_project、install_skill_backup、install_uninstall、install_user、skills、uninstall_mixed（共 13 个） | 删内联 shim，改为 `mod support;` 与 `use`；其中一个承载映射钉住测试 |
| `crates/forge-ui/src/widgets.rs` | 新增四个共享 helper；mono_text_block 与 mono_text_lines 合并为一份实现 |
| `crates/forge-ui/src/hooks_page.rs`、`mcp_page.rs` | 删本地 helper，改用 `widgets` |
| `crates/forge-ui/src/catalog.rs` | `forge_exe()` 加进程内一次性定位；定位纯函数单测 |
| `crates/forge-dispatch/src/settle.rs` | 入参结构体；删两处 `too_many_arguments` 豁免 |
| `crates/forge-dispatch/tests/{hooks,settle,stop}.rs`、`crates/forge-mcp/src/tools/task_settle_tools.rs` | 调用点迁移；`tests/settle.rs` 夹具 `add` 改收 `AddTaskInput` |

复用核销：forge 定位沿用 `catalog` 既有的 `locate_forge`，不新写查找逻辑；共享测试模块沿用仓库 `tests/support/` 约定（forge-spec、forge-task、forge-dispatch、forge-mcp 同名同形）。两处既有命名分歧本次不动：forge-agents 用 `tests/common/`；forge-cli 已有 `cli_aux_support/`、`worktree_cli_support/` 两个目录。入参结构体不引入新的 crate 依赖。

台账口径：5399ab3c 登记为「12 个测试文件」，HEAD 实查为 13 个，以本 spec 为准。

## tiers 交付档位

- `function`：实现可在进程内验证——shim 映射单测、forge 定位纯函数单测、各 crate 既有测试回归
- `chore`：文件布局、签名形态、豁免清理、代码结构核验与 `cargo gate`

## 不纳入

- 两页 helper 切换后的渲染走查：传参等价由 G2 的结构判据钉住（以 HEAD 现状为 diff 基准）；渲染层的真机证据由 `studio-walkthrough-fixes-1` 的走查任务顺带覆盖，本 spec 不设 ui 档
- `d5589591` Executor 宿主映射：由 `executor-rename-agent` 处理
- 4c4af224 的页面缓存面：入口卡与 Agent 卡的装载期快照、显式重扫动作属界面行为变更，另议。本 spec 交付后 4c4af224 的关闭口径为「DRY 面已消；每帧开销由 forge 定位一次性化收口；hooks 文件每帧直读有意保留」
- forge-cli 既有两种 support 命名目录与 forge-agents 的 `common/` 是否统一
