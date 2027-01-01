# bug-paydown-2 测试策略（test-master）

依据：spec 14 AC、AGENTS.md「测试分层」、coding.md#test-deps / #正式路径零测试后门、quality-gate.md、forge-ui/tests/AGENTS.md。判据恒从装配位置出发：进程内组装=集成，进程内白盒=单元，真实窗口黑盒=走查，MCP 工具面=契约。

## 逐 AC 一行表

| AC | 层 | 落点 | 注入缝 / 替身（装配位置） |
|---|---|---|---|
| G1-AC1 同名文件安装不静默丢失 | 集成 | 新建 `crates/forge-agents/tests/install_conflict.rs` | 缝已存在：`InstallRequest::system(scope, home_root: &Path, …)` 直接吃路径——测试侧组合根把 `home_root` 指向 tempdir 并预置同名文件；hooks/claude 调用经 `CommandRunner` 测试桩注入（同为测试侧）。无需新缝 |
| G1-AC2 status 渲染失败归「未知」 | 单元 | `crates/forge-agents/src/capabilities/mod.rs` 既有 `#[cfg(test)]` | 纯函数级：直接构造 `StatusFacts` 断言 `status_of`；`status()` 全链用 tempdir forge_home 夹具（共享 G1-AC1 的临时根构造）。无需替身 |
| G2-AC1 spec_detail 边列表无重复 | 契约 | 既有 `crates/forge-mcp/tests/mcp_contract.rs` 新增用例 | 无需替身：走 `support::session` + `call_tool` 真实工具通道，断言边 (from,to,label) 无重复对 |
| G2-AC2 时间线返回操作者、审计第二列 | 集成 + 走查 | 内核读面：`crates/forge` 既有集成测文件新增用例；走查：`forge-ui/tests/visual/scenarios/overview.rs` | 集成无替身（真实 service + 数据夹具经 service 写入，遵守 test-deps）；走查断言概览审计分段第二列文本为操作者，复用既有场景夹具 |
| G2-AC3 submit_task key_decisions/notes 契约一致 | 契约 | `crates/forge-mcp/tests/mcp_contract.rs` 新增用例 | 无需替身：`support::call_tool("list_tools")` 断言 schema 与实现取舍一致；选「落库可读、回执回显」路线时用 `call_tool("submit_task")` → `query_task` 断言落库与回执回显；「移除」路线则断言 schema 无该字段。实现方三选一后契约测试跟着定死 |
| G3-AC1 读装配失败渲染「读取失败」兜底态 | 走查 + 单元 | 走查：`tests/visual/scenarios/overview.rs`；单元：`overview_data` / `overview.rs` 既有 `#[cfg(test)]` | 缝现状：decision/timeline/bug 读源已是 trait（`DecisionSource`/`TimelineSource`/`OpenBugSource`），但 KPI/进行中/规格进度/worker 各装配点经 `cx.global::<StudioReaderHandle>()` 直取 reader——**需开的缝**：把这几处读装配收敛到同一可注入读源 trait（或统一经 overview_data 转出口），`build()` 正式传真实 faces；走查入口（`visual_walkthrough.rs` 即走查进程的测试侧组合根）在场景装配前注册键控失败的 reader 包装替身（对指定 project_key 返回 Err），正式装配零测试开关 |
| G3-AC2 待裁决写径后台 Task + toast 回流 | 单元 + 走查 | 单元：`overview.rs` 既有 `#[cfg(test)]`；走查：`tests/visual/scenarios/overview.rs` | 单元经既有 `DecisionWrite` trait 注入慢/失败替身（测试侧构造），断言 pending 态先置后清、reports 空；走查用真实路径 |
| G3-AC3 四类条目经 forge_agents::views 单源 | 结构守卫 + 走查 | ast-grep 规则或评审 checklist（config.rs 无手写 JSON/TOML 解析调用）；走查 config 页渲染场景 | 非测试层判据：结构 pin（禁 `serde_json::from`/手写 toml 解析出现在 config.rs），与 forge-ui-no-kernel-internal-path lint 处置按 spec 记裁决；走查侧仅验证渲染不回归 |
| G4-AC1 集成页安装对话框取消关闭 | 走查 | 既有 `tests/visual/scenarios/integration.rs`（integration-install-dialog-cancel 场景修复） | 无需替身：真实点击「取消」→ `settle_when` 读对话框关闭态；断言可红（现状即红） |
| G4-AC2 项目切换弹层两行显示 | 走查 | 既有 shell/项目切换场景文件（无则新建 scenarios 模块并登记 mod.rs 清单） | 无需替身：`ExpectState` 断言首行=项目名、次行=工作目录路径 + Snapshot |
| G4-AC3 侧栏徽标完整可见 | 走查 | `tests/visual/scenarios`（shell 场景文件，与 G4-AC2 同文件） | 夹具：预置 ≥10 条待裁决（经 service 写入，走查共享临时根）；`ExpectWidth` 断言徽标 bounds 完整含于行右缘 padding，覆盖两位数形态；折叠图标栏形态单独一条断言 |
| G5-AC1 vendor 布线直度基线绿 | 单元 | 既有 vendor 布线直度测试 + bug 5b1ebe07 密集图源作回归夹具补一例 | 无替身：纯布局函数白盒；基线从红转绿即验收 |
| G5-AC2 标签/回边/基线几何断言 | 单元 | 新建 `vendor/mermaid-rs-renderer/tests/flowchart_geometry.rs` | 经 `layout_dump` 模块取中间量做几何断言（见下节）；无替身 |
| G6-AC1 filter.rs 死代码删除 | 无新增测试 | 删除 `crates/forge-project/tests/filter_pure.rs` 中与 SQL 读面相悖的用例与死函数 | 验收 = `cargo gate --changed` 绿（编译+既有 suite），不做无声豁免：删除面在结算 notes 列明 |
| G6-AC2 commit-msg owner 接受 lints/<owner>/Cargo.toml | 单元 | 既有 `lints/tests/commit_msg.rs`：FakeProbe 正反例 + 既有 `real_fs_probe` 用例扩 lints 布局（真实目录布局，fail-closed 负例：未知 owner 仍拒） | `PathProbe` trait 既有注入缝，替身在测试文件内；`commit_msg_hook.rs` 忽略档钩子测不动 |

## 关键构造问题答复

- **G1-AC1 tempdir 安装根**：`InstallRequest` 本身收 `home_root: &Path`（install/mod.rs:88），集成测在 tempdir 下先写同名用户手改文件，再 `InstallRequest::system(scope, temp_root, …)` 走真实安装函数，断言留档或报告提示二者其一。若触发 hooks/claude 外部命令，用 `CommandRunner` 测试桩注入同结构体字段——全部测试侧装配，正式路径不动。
- **G3-AC1 走查里构造读装配失败**：替身不进走查场景步骤、进走查进程的测试侧组合根——`visual_walkthrough.rs` 在本场景装配前把 `StudioReaderHandle` 全局换成键控失败包装（仅对目标 project_key 报错，其余读面正常，避免污染同进程其他场景）；trait 读源类装配点直接传失败实现。前提是先开上面表列的读源收敛缝；不开缝则该 AC 无法在走查黑盒内构造，须先做架构决策。
- **G3-AC2 toast 探测**：现有探测只 `settle_when` 判在场（如 experts.rs:150）。加强为三段：① `settle_when` 读页面状态断言写径 pending 态先置后清（读真实状态，条件可红）；② 断言 toast 文本内容匹配预期语义（成功/失败分类），不止判在场；③ 断言 `reports` 为空（结果走 toast 不落报告行，同 experts_page.rs:1846 的既有单元断言形态）。
- **G5 几何断言暴露的布局中间量**：vendor 已有 `layout_dump.rs` 导出 `LayoutDump`（节点 rect、label_width/height/lines），但 flowchart 边的 `label_anchor` 现恒 `None`（block.rs:158）——修复须补填后暴露：① 节点矩形 (x,y,w,h)；② 边折线路径点序列；③ 边标签锚点矩形（label_anchor）；④ 节点纵向基线 y（同层）。断言全部由这四类中间量计算：标签矩形不与折线/节点矩形相交、回边折线不穿节点矩形（线段-矩形相交判定）、同层节点 y 基线一致。禁止对 SVG 字符串做脆弱子串断言。
- **G2-AC3 契约测试通道**：复用 `crates/forge-mcp/tests/mcp_contract.rs` 现成装配（`support::{session, call_tool}`），schema 检查仿既有 `submit_task_schema_requires_gate_booleans…`（:311），回显断言仿 :1606 既有 submit_task 用例。
- **G4-AC3 徽标夹具**：走查共享临时根内经 service 写 ≥10 条待裁决（test-deps：只经 service 写，不碰 forge-db），跑两位数形态；一位数形态由既有夹具场景覆盖。

## 预算配比与共用

- **快慢层配比**：15 条 AC 中 9 条落在单元/契约（毫秒级、进提交门禁 `cargo gate --changed`），4 条走查场景（慢层，只收口真实装配链：对话框点击、弹层、徽标、兜底态、toast 全链），2 条无新增测试。走查场景合计新增/修复 ≤5 个，全部复用既有场景文件，不新建走查模块（G4-AC2 仅当 shell 无既有文件才新建）。
- **共用夹具**：
  - `mcp_contract.rs`：G2-AC1 + G2-AC3 共用 `session()` 夹具与 seed_spec，同一文件新增两个用例即可。
  - `overview.rs` 走查场景：G3-AC1 + G3-AC2 + G2-AC2 列断言共用一份夹具与页面状态访问器，避免为每 AC 起独立场景。
  - forge-agents：G1-AC1 集成测与 G1-AC2 `status()` 用例共用 tempdir forge_home 构造辅助。
  - shell 走查：G4-AC2 + G4-AC3 同文件同夹具。
  - vendor：G5-AC1 回归夹具与 G5-AC2 几何用例共用 bug 5b1ebe07 图源，同一测试目录。
- **放弃覆盖声明**：G3-AC3 不走测试层（结构 pin 归 lint/评审，渲染由 config 页既有走查顺带覆盖）；G6-AC1 不新增测试（删除面以门禁绿为验收）；G2-AC2 内核字段不经 MCP 契约重复覆盖（集成测已覆盖同一读面，不越级）。

## 核心守卫断言清单（可红）

| 断言 | 层 | 可红方式 |
|---|---|---|
| 同名用户文件安装后有留档或报告提示（至少其一） | G1-AC1 集成 | 删掉留档/提示逻辑即红 |
| `StatusFacts{installed:true, recorded:None, rendered:Err}` → `Unknown` 非 `Stale` | G1-AC2 单元 | 恢复 `rendered.ok()` 吞错即红 |
| spec_detail 边序列无重复对 | G2-AC1 契约 | 构造重复边源数据即红 |
| submit_task 契约（schema/落库/回执三者取一） | G2-AC3 契约 | 任一路线漂移即红 |
| 键控失败 reader 下 KPI/规格进度区渲染「读取失败」兜底态且 ≠ 空态 | G3-AC1 走查 | 恢复 `.ok()` 落空态即红 |
| 写径 pending 先置后清 + toast 内容匹配 + reports 空 | G3-AC2 单元+走查 | 写径回 UI 线程或 toast 丢内容即红 |
| 点「取消」后对话框关闭 | G4-AC1 走查 | 现状即红 |
| 徽标 bounds 完整含于行右缘（两位数） | G4-AC3 走查 | 恢复裁切布局即红 |
| 密集图：标签矩形不压线、回边折线不穿节点、同层基线 y 相等 | G5-AC2 单元 | 恢复旧布线即红（基线本身曾红，判例在） |
| `feat(lints): …` 通过、未知 owner fail-closed | G6-AC2 单元 | 删 lints 分支/放宽判定即红 |
