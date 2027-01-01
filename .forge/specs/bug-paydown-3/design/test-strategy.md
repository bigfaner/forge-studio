# bug-paydown-3 测试策略（单元层 / 集成层 / 走查支撑）

按档位词表（spec.md:49-57）与 `docs/conventions/coding.md#test-deps`（测试与夹具只经 service 写径、不直接依赖 forge-db/rusqlite）编制。替身只落测试进程内、经构造参数注入（FailRunner 先例：fixtures.rs:99-112、tree_rail.rs:40-47；opener 注入先例：doc_dialog.rs:269-282）。

预算配比基线：function/internal-api 全部进提交门禁（`cargo test -p <crate> <过滤>` 秒级）；ui 走查开发期单场景 `FORGE_VISUAL_ONLY`、整批只全量一次；chore/docs 走 `cargo gate --changed` 判据，不设测试层。

---

## 1. function 档 AC 的单测方案

| AC | 测什么 | 替身落点 | 断言形态 |
|---|---|---|---|
| 88f707e1 opener | `common/opener.rs` 按平台分支产出「打开目录」命令 | `CommandRunner` 记录取替身（记录 program/args/cwd，进程内构造注入，对照 ports.rs:41 trait、ports.rs:258 StubRunner 先例） | ① 平台无关：抽一张「目录→命令」参数表纯函数，单测覆盖 Windows/macOS/Linux 三分支的期望程序名与参数数组（每平台 `["explorer", dir]` / `["open", dir]` / `["xdg-open", dir]`，cwd = None，args 为参数数组非拼接串）；② cfg 现平台：`#[cfg(windows)]` 等平台门内单测走真实分支路径并断言替身收到的调用；③ 目录不存在分支：断言返回「目录尚未生成」信号且替身零调用。非当前平台分支只经参数表覆盖，不做进程内执行；真实开目录行为按 coding.md「真机取证」条款在走查留一条人工取证注记 |
| 69240216 stroke 终点 | 纵向 `(end.x, end.y − ARROW_LENGTH)`、横向 `(end.x − ARROW_LENGTH, end.y)` 两条终点计算 | 无替身（纯几何函数） | 白盒直调终点计算函数，`assert_eq!` 精确坐标（用 `px()` 常量，不做浮点容差）；加一条反向用例：`ARROW_LENGTH = 0` 时终点 == end，锁住语义 |
| 86f32d06 inflight 并发 | 多槽并发写径下 spinner 计数不悬挂：每个槽 acquire / release 配对，最后一槽释放清零 | 无需外部替身；若状态挂 GPUI executor，用 gpui-kit test-support 的 `cx.add_test_context`（forge-ui Cargo.toml:45 已带 `test-support` feature） | 白盒读 inflight 槽计数状态机：并发 N 槽交错完成（乱序 release）后计数归零、spinner 标志翻 false；单槽悬挂场景（release 漏调）可红 |
| 5f138191 复合键 | `resolve_hook` 按（事件 + matcher）二元组匹配 | 无替身（纯查表） | 表内同事件不同 matcher 两行：按完整复合键命中精确行；matcher 缺失 / 不匹配返回 None；不再允许仅按事件命中（旧单键行为应红） |
| 355cf9cc 渲染期 IO | `forge_exe_located` 重扫移出渲染期：渲染路径只读缓存 | 探测替身：把重扫函数做成可注入探测点（记录调用次数与发生时机），进程内注入 | ① 渲染帧回调期间探测替身零调用；② 显式重读入口调用恰好一次且结果写入缓存；③ 缓存命中路径不再重扫 |
| 866f4073 antigravity 前置 | 卸载用例在目标缺失时先判 NotFound，不先跑命令 | `CommandRunner` 记录取替身（同 88f707e1 形态） | 目标不存在：断言返回 NotFound 分类错误且替身零调用；目标存在：断言替身收到卸载命令的 program/args。外部命令真实路径按 coding.md「fake 全绿不算交付」补真机取证注记 |

落点：forge-ui 侧的放 `crates/forge-ui/src` 模块内 `#[cfg(test)]` 或 `crates/forge-ui/tests/` 白盒单测；forge-cli/forge-agents 侧（866f4073）放对应 crate。

---

## 2. internal-api 档 AC 的集成测试方案

统一夹具形态：`tempfile::TempDir` + `forge_compose::open_forge_db`（fixtures.rs:125-139 `FixtureEnv` 先例），全部行经 forge-spec / forge-task / forge-project 生产写径落库（coding.md#test-deps 红线：测试不直接种行、不直接依赖 rusqlite）。

| AC | 临时库 / 夹具 | 测试文件 | 新建？ |
|---|---|---|---|
| a8cce72c 排序决胜 | FixtureEnv 造多条 `created_at` 相同、插入顺序与 uuid 字典序刻意相反的行（spec / task / bug 各一组）；读面排序断言按 rowid / seq / 业务键稳定，交换 uuid 不改变结果序 | `crates/forge-dispatch/tests/studio_read.rs`（既有，含读面用例）；bug 列表排序补在 `crates/forge-ui/tests/ledger_kernel.rs` | 否（扩展既有文件） |
| 1a6b20f0 history 三级范围 | FixtureEnv：1 roadmap × 2 milestone，各挂 spec，逐级流转留痕；断言 `roadmap_history` 只含该 roadmap 连通实体（studio_read/mod.rs:448-465 JOIN 判据）、`milestone_history` 不含兄弟里程碑的 spec 流转（mod.rs:467-484）、`spec_history` 只含本级（mod.rs:486-499） | `crates/forge-dispatch/tests/studio_read.rs` | 否 |
| a2f3f7e7 note 列 | 同上夹具 + 流转时带 note / 空 note 混合；断言三条 SQL 读出的 `HistoryRow.note` 与写入一致、空 note 为空串或 None（不抛错） | `crates/forge-dispatch/tests/studio_read.rs`（与 1a6b20f0 共夹具） | 否 |
| 92d06cac 解码与分类 | 纯文件夹具（无需库）：TempDir 内写 UTF-16 LE BOM、UTF-16 BE BOM、UTF-8 三份文本 + 一份非文本字节 + 不存在路径 + Windows 下以无共享句柄占用制造「读取被拒」；断言解码正确、分类 = 不存在 / 编码不支持 / 读取被拒 各归其类 | 落在 `read_doc_file` 所属 crate 的集成测试；若归 forge-ui 则 `crates/forge-ui/tests/read_failure_diagnostics.rs` 旁新建用例组，或独立 `crates/forge-ui/tests/read_doc_file_decode.rs` | 视 read_doc_file 归属：forge-ui 内建议新建独立文件，避免 diagnostics 文件膨胀 |
| b802698c 读失败态 | FixtureEnv 变体：project_tree 数据源指到损坏 / 不可打开的库（临时根内放非法文件或删库文件）；断言 `load_tree_rail` 返回可区分失败（Result Err 或 failure 标记）而非 default 空树 | `crates/forge-ui/tests/` 新建 `tree_rail_read_failure.rs`（或在既有 `read_failure_diagnostics.rs` 追加；建议新建，主题独立） | 是 |

集成测试全部进提交门禁（快层），不走走查档位。

---

## 3. 走查支撑：support.rs 助手与 fixtures.rs 夹具

### 3.1 support.rs 新增助手清单

```rust
// 文本守卫：对场景快照文本断言不匹配 uuid 正则
//（[0-9a-f]{8}-[0-9a-f]{4}-… 完整形；步内取窗口快照文本）
pub(super) fn assert_no_uuid(text: &str);
pub(super) fn expect_snapshot_no_uuid(describe: &'static str) -> Expect; // 汇整窗口文本后调 assert_no_uuid

// bounds 关系断言（均按 id 取 window.find(id).bounds()，容差为显式参数）
pub(super) fn expect_same_row(a: &'static str, b: &'static str, tol: Pixels) -> Expect;
    // |a.top − b.top| ≤ tol 且两 bounds 垂直方向有重叠
pub(super) fn expect_right_of(a: &'static str, b: &'static str) -> Expect;
    // a.left ≥ b.right（a 在 b 右侧，不重叠）——chip 在标题之后
pub(super) fn expect_vcenter_aligned(a: &'static str, b: &'static str, tol: Pixels) -> Expect;
    // 两 bounds 竖直中点差 ≤ tol（AC 0225677a 用 tol = px(2)）
pub(super) fn expect_hgap_at_least(a: &'static str, b: &'static str, min: Pixels) -> Expect;
    // 同行前提下 b.left − a.right ≥ min（3b3cf864 间距常量）

// 路径断言守卫：期望值一律用 Path 构造，禁止在断言里写 "/" 或 "\" 字面量
pub(super) fn assert_path_contains(snapshot_text: &str, expected_rel: &Path);
    // expected_rel 经 Path::new(段1).join(段2).join(..) 构造后转字符串再 contains 比较，
    // 比较前把分隔符按目标平台归一（expected.iter() 逐段匹配，天然平台无关）
```

断言全部读真实 bounds、可红（tests/AGENTS.md 防假绿表）；禁止像素坐标点击，只作关系判定。**路径类断言（相对路径片段 contains、路径相等）一律走 `assert_path_contains` / `PathBuf` 比较，禁写分隔符字面量**。

### 3.2 Select searchable 驱动

```rust
pub(super) fn select_open(id: &'static str) -> Step;      // click 弹出下拉
pub(super) fn select_type(text: &'static str) -> Step;    // 键入过滤词
pub(super) fn select_pick(label: &'static str) -> Vec<Step>; // 断言过滤后选项在场并回车选中
```

**前置风险（spec.md:41 已点名零先例）**：仓库锁 `gpui-kit = "=1.0.0"`（根 Cargo.toml:24）——AC 文本写「gpui-component 1.0.0」，实现面是 gpui-kit，以其 Select 为准。现有下拉先例只有自定义组件的键盘驱动（support.rs:472-482 `select_agent`），gpui-kit Select 的弹出 / 过滤 / 选中在 `TestWindowExt`（TestAppContext）下的事件路径未验证过：弹出是否吃合成 click、过滤是否吃合成 keystroke、选项元素是否经 `registered_paths` 可查。**必须先在 `scenarios/support.rs` 以最小 Act→Settle 探针场景验证三步事件路径，任一步不通则上抛裁决**（改用状态断言 `downcast` 读 Select 内部选中值，或走架构提案给 Select 补 test_support）；验证通过后派 31cc9a44 / 50b90c95 的场景任务。

### 3.3 fixtures.rs 非根工作区夹具

```rust
pub(crate) struct NonrootWorkspace { pub(crate) workspace_root: PathBuf, pub(crate) project_key: String }
pub(crate) fn fx_nonroot_workspace(env: &FixtureEnv) -> NonrootWorkspace;
```

形态：在 `env.root` 下用 `PathBuf::join` 逐段建非根工作区（`env.root.join("workspace").join("nonroot-proj")`，≠ forge home 根，也 ≠ 现有 `project_root`），层级再 join：规格文档 = 工作区根 + 相对段常量逐段 join（`.forge` / `specs` / `<slug>` / `spec.md`、`design.md`），证据目录 = 工作区根 + `evidence` 段下放 PNG；**夹具内不出现任何分隔符字面量**，相对段收成具名常量供场景断言复用（断言侧同样 join 后比较）。内容含走查可断言的文本片段；project 行经 `seed_project_row`（fixtures.rs:866-873 先例）以该根派生的 project_key 登记；spec 行经 `SpecService::create_spec`（生产写径）落到该工作区。消费：4d3d35f9（弹窗路径文本指向真实文件 + 内容片段，走 §3.1 `assert_path_contains`）。夹具红线不变：不手工种行、不设测试开关。

---

## 4. 场景文件落点（逐 ui AC）

| AC | 落点 | 说明 |
|---|---|---|
| 4d3d35f9 非根工作区弹窗 | `doc_dialog.rs` 新场景 `doc-dialog-nonroot` | opener 注入先例同文件 |
| f86eea02 产物目录两棵树 | `doc_dialog.rs` 新场景 `product-tree` | 同一弹窗面 |
| 88f707e1 opener 走查 | `doc_dialog.rs` 现有场景扩展 | 复用 `requested` 记录缝（doc_dialog.rs:269-282） |
| a1ff1742 空 workdir 弹层 | `project_switch.rs` 新场景 | 夹具：不 seed 项目行的空键 |
| cc9297af Spec 文档树 | `spec_detail.rs` 新场景 `spec-docs-tree` | 快照断言清单与层级 |
| 314b2648 / 4411b87e 台账 / 里程碑左树 | `tree_rail.rs` 新场景 `tree-rail-ledger`、`tree-rail-milestone` | 复用 build_fixture + `click_sidebar` |
| b802698c 读失败态走查 | `tree_rail.rs` 新场景 `tree-rail-read-failure` | 失败夹具经 fixtures.rs（§2）注入 |
| 96d29e59 顶级导航面包屑 | `shell.rs` 新场景 `crumbs-topnav` | 点击真实侧栏入口到达（不走 goto_page） |
| c69afd4d 里程碑面包屑 / AC 行 | `milestone.rs` | 用 `assert_no_uuid` |
| 4b1ced58 / e6cefb2c 透视卡 | `xray.rs` | 同上 |
| 866fede5 里程碑弹窗（标识 + 内容） | `node_dialog.rs` 新场景 `milestone-dialog-identity` | |
| 64d4ec63 / 7b3ec64b / afecff36 / 0225677a / 69240216(ui) / b56fa2f4 | `wire.rs` | 全部走 bounds 关系断言助手 |
| cff54976 Hooks/MCP 首项对齐 | `hooks.rs` 与 `mcp.rs` 各一场景 | 跨页无法同帧比较：两页各自断言首项 top y == 同一期望常量（±1px），常量收口进 support |
| abcec98a Hooks 容器宽度 | `hooks.rs` | 长 command 夹具（fixtures.rs 补一条） |
| 78c26f78 导航徽标 bounds | `sidebar.rs` | |
| 00e2de82 图表卡间距 | `ledger.rs` | 断言 top y == 内容区 top y + CARD_GAP |
| 9e2c8b56 弹窗 chip 同行 | `node_dialog.rs`（代表面） | 其余弹窗同类断言就近放各自场景文件 |
| 3b3cf864 / bd6bed12 / 596ab330 Bug 弹窗 | `ledger.rs` | |
| 1c22639e 文档弹窗箭头 / 键翻页 | `doc_dialog.rs` 现有多文件场景扩展 | |
| 92d06cac 弹窗三文案 | `doc_dialog.rs` 新场景 `doc-dialog-failure-cases` | 三种损坏文件夹具（§2 夹具复用） |
| c6dfdf2d 里程碑空态 | `milestone.rs` 新场景 | |
| a2f3f7e7 note 展示 | `spec_detail.rs`（`fx-history` 夹具，fixtures.rs:848-862） | |
| 31cc9a44 透视 select | `xray.rs` 新场景 | 依赖 §3.2 验证通过 |
| 50b90c95 Hooks 分组搜索 | `hooks.rs` 新场景 | 同上 |
| 0f0f9536 首屏默认项目 | `overview.rs` 新场景 `first-paint-default` | |
| 7d137cd2 证据行标签 | `spec_detail.rs` | |
| 0f291d70 / ce3b3d9c Bug 列表列 / 分页 | `ledger.rs` | `fx_bug_table` 夹具（fixtures.rs:1098）已够 2 页 |
| fee9167c complex.mmd 基线 | `diagrams.rs` | 截图比对兜底 |

新建场景最小结构（对齐 tree_rail.rs 先例）：

```rust
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![scenario("场景名", vec![
        fixture_act("夹具描述", &[], || build_fixture()),   // 懒播种，bug cbfc59c2 纪律
        /* Act → Settle → ExpectState(可红断言) → Snapshot */
    ])]
}
```

---

## 5. 分层校验（只列建议，不改 spec）

按金字塔复核 56 条 AC 的档位标注，绝大多数落位正确（几何/快照类 ui、读面 SQL 类 internal-api、纯逻辑 function）。调整建议：

| AC | 现档 | 建议 | 判据 |
|---|---|---|---|
| 0f291d70 / ce3b3d9c | ui | **补一条 internal-api 侧覆盖**（拆或并入结算 notes） | 「每页 30 条且可调」的分页行为是 `list_bugs` limit 读径，集成测试即可覆盖且更便宜；ui 只保留列集合与首屏行数快照 |
| c69afd4d / 4b1ced58 / e6cefb2c | ui | **读面侧补 internal-api 回归**，ui 保留代表断言 | 「快照不匹配 uuid 正则」的根因在读面拼装；读面出文本即可断言，不必每处都起真实应用。回归若涉及相对路径字段（如 doc_rel_path 断言），期望值一律 `Path::new(..).join(..)` 构造后比较，禁写分隔符字面量 |
| 4d3d35f9 | ui | **补 function 单测**（工作区根锚定路径解析纯逻辑） | 锚定算法是纯函数，按「能单元覆盖的不升层」应先单元覆盖，走查只收口弹窗装配链。断言形态：`doc_root_of` 输出用 `PathBuf` 比较（`assert_eq!(doc_root_of(..), expected: PathBuf)`，期望值由 join 构造）；附跨平台用例——Windows 下输出 `to_string_lossy()` 不含 "/"（反斜杠平台断言分隔符归一），不在断言里写任何分隔符字面量 |
| 88f707e1 / 866f4073 | function | 档位不变，**结算须附真机取证注记** | 两处均为外部命令装配，coding.md「fake 契约全绿不算交付」条款要求同成因真机取证 |
| 86f32d06 / 355cf9cc | function | 不变 | 状态机 / 缓存时序白盒可测，无需升档 |
| 92d06cac / 1a6b20f0 / a2f3f7e7 / a8cce72c / b802698c | internal-api | 不变 | 均需真实模块或真实文件 IO / 临时库，白盒替身测不了 |
| 00e2de82 / 78c26f78 / 几何类 | ui | 不变 | bounds 相对关系必须真实渲染帧，不能降白盒 |

无「标 function 但需真实模块」的升档项。

---

## 6. e4ad7315 ast-grep 规则 rule-tests 用例清单

规则：文件内出现 `TreeRailState::new(TreeRailModel::default(` 则同文件必须出现 `.set_model(`。落 `lints/rules/forge-ui-tree-rail-set-model.yml` + `lints/rule-tests/forge-ui-tree-rail-set-model-test.yml`（lints/README.md:97 流程）。

**invalid（该报）**

1. 同文件 `TreeRailState::new(TreeRailModel::default())` 且全文件无 `.set_model(`——基线反例。
2. 换行变体：`TreeRailState::new(\n    TreeRailModel::default(),\n)` 无 set_model——AST 匹配不依赖换行。
3. set_model 落在别的文件（跨文件引用写法）而本文件只有 new——明确「同文件」判定边界。

**valid（不该报）**

1. 同文件 new 后接 `.set_model(model)`——正例。
2. 换行变体 + 同文件 `.set_model(...)` 在后——链式/换行均不报。
3. 非 default 构造：`TreeRailState::new(load_model(cx))` 无 set_model——规则只盯 `TreeRailModel::default(` 字面构造。

**边界例**

1. 注释 / 字符串字面量含 `TreeRailState::new(TreeRailModel::default(`（ast-grep 按 AST 匹配，注释与字符串不构成调用节点 → 不报）；对照 `read-sql-no-uuid-id-tiebreak-test.yml`（lints/rule-tests/）的字符串 SQL 用例形态书写。
2. 形近调用：`TreeRailState::new(TreeRailModel::default()).set_model(m)` 同行链式——不报（同文件有 set_model）。
3. 其他类型：`OtherRail::new(OtherModel::default())` 无 set_model——模式不命中，不报。

---

## 结论

- function 档 6 条全部可白盒落地，替身仅两处 `CommandRunner` 记录取替身（88f707e1、866f4073），均经构造参数注入，正式装配零测试痕迹。
- internal-api 档 5 条中 3 条扩既有 `forge-dispatch/tests/studio_read.rs`，2 条需新建文件（read_doc_file 解码分类、tree_rail 读失败）；夹具全走生产写径 + 临时库。
- 走查支撑最大风险是 gpui-kit 1.0.0 Select 在 TestAppContext 下的合成事件路径零先例——须先在 support.rs 做最小验证探针再派选择器任务，失败即上抛裁决。
- 分层校验无整体错档：3 处建议补低层覆盖（分页读径、uuid 读面文本、根锚定纯函数），2 条 function AC 需真机取证注记。
