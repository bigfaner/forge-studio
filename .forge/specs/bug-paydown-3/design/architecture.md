# bug-paydown-3 结构与边界设计

> 本文档只回答结构落点、依赖顺序与边界，不含实现步骤、不改代码。代码锚点为当前 HEAD 实测。

## 1. Goal ① 路径解析：统一取根入口

**结论：把「按项目解析文档根」收成 studio_read.rs 的单一入口，签名带 project_key；`decision_doc_root()` 无参版本与 config.rs 的 `project_root()` 收敛删除；worktree_dir 不参与解析。**

### 现状（问题在谁）

- `decision_doc_root()` 无参、项目无关：`crates/forge-ui/src/studio_read.rs:199-201`，实现为 `crate::catalog::forge_home().join("project")` —— 对任意项目都返回同一个全局目录，这正是 bug 4d3d35f9 的根因（非默认位置工作区的项目读不到自己的 spec/design/证据）。
- 同一落点的重复实现：`crates/forge-ui/src/pages/project/config.rs:154-158` 的 `project_root()`，函数体与上者逐字相同，注释已自认「与决策文档根同一落点」。
- 穿透调用点共 6 文件 8 处：`studio_read.rs:309/376/394`（三处 `FsDocWriter { project_root: … }`）、`spec_detail/docs.rs:125/145`、`spec_detail/evidence.rs:34`、`overview.rs:1111`、`config.rs:156`。

### 统一入口形态

- **签名**：`pub fn decision_doc_root(project_key: &str, reader: &SharedReader) -> Result<PathBuf, …>` 的薄层不够——真正的事实源是项目行。建议拆成两层：
  1. 纯拼装（可单测、无 IO）：`pub fn doc_root_of(forge_dir: &Path) -> PathBuf`，留在 `studio_read.rs`（crate 根模块，各页可达，不触发 `forge-ui-page-no-cross-import`——页面本就 import `crate::studio_read`，见 `spec_detail.rs:57`）。
  2. 解析入口（读项目行取 forge_dir）：`pub fn decision_doc_root(project_key: &str, reader: &SharedReader) -> PathBuf`，经项目行（`crates/forge-project/src/repos.rs:127-138` 的 `ProjectRow.forge_dir`）定位工作区根后交给纯拼装。
- **放哪个 crate**：两者都留在 forge-ui 的 `studio_read.rs`。不需要下沉到 forge-infra / forge-project：目前只有 UI 一方消费（`fs::doc_writer` 的 project_root 是内核写缝参数，调用方在 UI），不满足 architecture.md:42「两个以上跨层消费者才独立成 crate」的判据。
- **如何拿到项目上下文（分两类形态，逐点定稿）**：
  - studio_read.rs:309 在 `decision_faces` 闭包链内，闭包签名本就收 `project_key`（studio_read.rs:305）——改传手上已有的 key 即可。
  - studio_read.rs:376/394（`spec_accept_write` / `spec_reject_write`，studio_read.rs:374-397）：`FsDocWriter` 构造在**闭包外**、闭包只捕获现成 writer，函数签名无 project_key——定稿取形态 (b)：两个函数各加 `project_key: &str` 参数（writer 构造随之移入参数化路径），调用点在 `decision_faces` 装配处已有 key（闭包链签名收 project_key），不必把 writer 构造塞进闭包每次解析。形态 (a)（构造移入闭包、每次调用解析根）语义等价但把 IO 挪进闭包体，装配更散，不取。
  - 自由函数三处需穿透签名：`evidence_doc_files`（spec_detail/docs.rs:90，签名只有 card/goal/ac，无 project_key）加 root 或 project_key 入参；其调用链 `evidence.rs:34` 所在方法与 overview.rs:1111 `open_decision_docs` 同理——两处页面状态已持有 project_key（OverviewPage 持有 key，overview.rs:405），穿透即闭合。
- **`config.rs:156` 的收敛**：`project_root()` 删除前先处置其两个消费方——overview.rs:798 以 `project_root().parent()` 当 forge_home（语义实为 forge_home，不可机械替换成文档根）、overview.rs:804 以它作宿主产物 root；改法：forge_home 直接取 `catalog::forge_home()`、宿主 root 经统一入口解析，然后才删 `project_root()`，消灭两处平行真相。

- **取根内部只用 `PathBuf::join` 拼接**：`doc_root_of` 及其下游（`.forge`、`specs`、`<slug>` 等各段）一律作为独立路径组件逐段 join，不拼字符串、不出现路径分隔符字面量；显示侧统一经 `Path::display` 取 OS 原生分隔符（f86eea02 的表头绝对路径同口径）。
- **`config.rs:248` 的硬编码分隔符随 f86eea02 退役**：`display_path`（crates/forge-ui/src/pages/project/config.rs:243-252）第 248 行的 `rel.to_string_lossy().replace('\\', "/")` 把 Windows 分隔符改写成斜杠，属硬编码分隔符；两棵树重写时替代口径为——子行相对段由 `strip_prefix` 得到后直接经 `Path::display` 成文（其 249 行的 `"."` 路径行一并按 AC f86eea02 消除）。
### worktree 场景取舍

**结论：取 `ProjectRow.forge_dir`，不取 `worktree_dir`。**

- 依据架构裁决「概念锚 = 一个 worktree 对应官方 dsh 一个工作区」，spec/design/证据产物是**项目级正本**，不属于某个 worktree；路径归一时 worktree 已归拢到主检出（forge-infra `project_key` 机制，architecture.md:72）。
- bug a1ff1742 的 workdir 为空夹具只要求弹层不崩：解析入口对 forge_dir 为空串返回空 PathBuf（渲染空串路径行），不做回退猜测——空就是空，不悄悄落到全局目录，避免再次制造「读错项目」的静默错误。
- **存量证据路径处置（定稿：接受不迁移）**：证据 artifact 在结算侧以 checkout_root / 文档根的**相对路径**存储（forge-task submit.rs:630/667-682 对 artifact 逐条 join checkout_root 校验；UI 读侧 evidence.rs:34 `decision_doc_root().join(artifact)`），未见绝对路径落库形态；相对存储在切根后随新根重新锚定，无需改写存量数据。物理文件落在旧全局目录的部分**不搬家**：迁移属对共库/产物目录的批量写径，触碰硬红线 1「真实共库只读不写」，且历史批次证据属过程性产物（不入 git、按批次核对），新批次证据自然落新根。不登记例外。

## 2. Goal ① opener：common/opener.rs 的边界

**结论：opener 是 forge-ui common 层的一个装配函数，把「平台命令选择」与「执行缝」分开——平台分支在 cfg，执行经 CommandRunner 注入，对外产出 dialogs.rs 的 `FolderOpener` 类型；UI 线程只发请求，spawn 在实现内部完成。**

- **与 CommandRunner 的关系**：`forge_infra::ports::CommandRunner`（crates/forge-infra/src/ports.rs:41-51）签名 `run(program, args, cwd)` 天然满足硬红线「外部命令传参数数组，禁壳包装」（AGENTS.md:60）。opener 不自建执行缝，持 `Arc<dyn CommandRunner>` 由组合根注入；Windows `explorer` / macOS `open` / Linux `xdg-open` 的分支隔离用 `#[cfg(windows)]` / `#[cfg(unix)]`（同红线），各自返回 `(&str program, &[&str args])`，与 cfg 面一起收在 opener.rs 私有函数里，不外泄。目录参数以 `PathBuf` 原样进入参数数组（经 `OsStr` 转换即可），不转字符串再拼、保留 OS 原生路径形式——Windows 下 `explorer` 收反斜杠路径，不经任何分隔符改写。CREATE_NO_WINDOW 红线（AGENTS.md:60）已由 forge-infra 集中施加（ports.rs:160 定义、ports.rs:201 在 `execute` 统一 `creation_flags`），opener 复用 CommandRunner 即自动满足；**禁止绕开 ports 自建 `Command::new`**——自建即失去该红线与超时/收集的机械保障。
- **UI 线程与 spawn 分工**：CommandRunner 是同步阻塞缝，而 `FolderOpener`（crates/forge-ui/src/common/dialogs.rs:31-33）是主线程回调（`Fn(&Path, &mut Window, &mut App)`，明确不要求 Send/Sync）。边界：`FolderOpener` 回调内**不执行命令**，只把请求路径转交后台执行——定稿经 `cx.background_spawn` 包住 `runner.run(...)`（overview.rs:925 的 `background_spawn(async move { … })` 为既有先例），结果经 toast 回流，与 forge-ui/AGENTS.md:21「写径后台执行、结果回流」的既有线程约定同构。AGENTS.md:57「同步连接锁不跨 spawn_blocking / .await」不适用本缝：opener 不持任何数据库连接锁，闭包里只有 CommandRunner。
- **与 dialogs.rs:31 的接缝统一**：不新增第二种缝。common/opener.rs 提供生产装配 `pub fn system_folder_opener(runner: Arc<dyn CommandRunner>) -> FolderOpener`，产出物就是 dialogs.rs 已有的 `FolderOpener` 类型——走查侧可注入替身的先例不变（doc_dialog.rs:269-281 已按此断言请求路径），生产侧组合根注入 system 版。裁决 23「UI 档只发请求，不真开」的语义由类型边界保持：dialogs.rs 只认 `FolderOpener`，永远不知道 CommandRunner 存在。
- 不新建 crate：opener 是单一消费者（forge-ui）内的一个模块，判据同第 1 节。

## 3. Goal ② 左树：最小修、失败态与 lint 边界

**结论：最小修照抄 overview 页既有装配模式（load 后 set_model）；失败态用「模型带标记」承载，Result 只存在于 load_tree_rail 返回值；ast-grep 规则按字面量同文件判定足够，漏报面照 forge-agent-single-source 先例登记。**

### 最小修（314b2648 / 4411b87e）

- ledger.rs:1095 以 `TreeRailState::new(TreeRailModel::default(), …)` 装配后从未喂模型；milestone.rs:236 虽调 `load_tree_rail` 但结果只用于取 seq（milestone.rs:237），同样没喂 rail。而正确形态三处已有：overview.rs:496-497、roadmap_xray.rs:636-637、spec_detail.rs:603-605，模式均为「后台 Task 里 load → `rail.update(cx, |rail, cx| rail.set_model(model, cx))`」。`set_model` 缝已存在且语义完备（wire.rs:360-363，重建时保持折叠/展开集合）。边界：ledger.rs 与 milestone.rs 各自补同模式装配，不动 wire.rs、不动 tree_source.rs。

### 失败态承载（b802698c）

- 现状：`load_tree_rail`（tree_source.rs:52-73）任一失败收敛为 `TreeRailModel::default()`——读失败与空数据在模型上不可分，只经 sink 出诊断。
- **取「带标记」不取 Result 进模型**：`load_tree_rail` 的返回改为 `Result<TreeRailModel, …>`（失败分支不再吞错），`TreeRailModel` 增一个 `read_failed: bool` 类标记字段。理由：wire.rs 是 common 层纯装配，`TreeRailState` 只认模型不认错误类型——把 `Result` 传进 TreeRailState 会让 common 层持有内核错误语义，越界。渲染兜底的边界在**页面层**（forge-ui/AGENTS.md:20 的既有约定「读失败渲染『读取失败，请重试』兜底态」）：页面把 Result 折叠成 `model.read_failed = true` 喂给 rail，rail 按标记渲染失败行，空数据（`!read_failed` 且树空）仍渲染空态。两态在 TreeRailState 内互斥可辨，走查快照可断言。
- 影响面收口：`load_tree_rail` 现有 4 处生产调用（overview/roadmap_xray/spec_detail/milestone）+ 测试调用（tree_source.rs:281 等），改返回类型后全部收成同一折叠式，不新增第 5 种消费形态。

### ast-grep 规则判定边界（e4ad7315）

- 规则形态：同文件出现 `TreeRailState::new(TreeRailModel::default(` 则同文件必须出现 `.set_model(`。**对本批足够**：两条已知回归（ledger.rs:1095、milestone.rs 潜在同型）都是「default 装配后不喂模型」这一形态，字面量同文件匹配能精确命中且不误伤 overview 等已合规文件。
- 已知漏报面要像 `forge-agent-single-source` 的先例一样登记（lints/README.md:82 的做法）：构造参数不是 `TreeRailModel::default()` 字面量的写法（如先 let 再传）不在判定范围；真实出现并造成实质风险时再评估 regex 兜底，不预先扩规则。
- 落点纪律：规则进 `lints/rules/`，正反用例（含换行变体）进 `lints/rule-tests/`（README.md:97）；`lints/` 受保护文件，提交需用户批准（spec.md:40、AGENTS.md:62）。

## 4. Goal ③④ 双 node_card：各自改什么

**结论：本批不合并（spec.md:7 已裁决），边界一句话——「连线/DAG/AC 连线视图」的改 common/wire.rs:1806，「透视页 / xr- / 里程碑弹窗」的改 roadmap_xray.rs:1017；③④ 的 AC 没有一条跨两份。**

| AC | 落点 |
|---|---|
| ④ 64d4ec63、7b3ec64b（任务卡两行版式，DAG 与 AC 连线分支） | `common/wire.rs:1806` node_card 的 Task 分支（两分支同函数三分支装配，wire.rs:1798-1859） |
| ④ afecff36、0225677a（AC 卡两行版式、证据 chip 对中） | 同上 Ac 分支及其证据行 |
| ④ 69240216（连线终点收至三角底边中点，两条 stroke 路径） | `common/wire.rs` stroke 几何（node_card 所属同一 canvas 装配体） |
| ③ 4b1ced58、e6cefb2c（透视页 Roadmap/Milestone/Spec/Task 卡去 uuid，行标识序号） | `roadmap_xray.rs:1017` node_card 方法及其 AC 行装配 |
| ③ c69afd4d（AC 行序号） | roadmap_xray.rs 卡内 AC 行 |
| ③ 866fede5（标识行 M{seq}） | roadmap_xray.rs 的 node_dialog Milestone 分支（roadmap_xray.rs:357-465，DetailDialogData 装配）+ roadmap_xray.rs:446（`DetailRow::text("标识", milestone.id)` 即标识行） |
| ⑤ 0e7b99e1（透视页摘要弹窗，uuid 不渲染） | roadmap_xray.rs 的 CardDialog / DetailDialogData 装配（roadmap_xray.rs:437-464 即现形态） |

- 防改错文件的两条判据：① AC 文本出现「DAG / 连线 / bounds 中三角 / ARROW」⇒ wire.rs；出现「透视 / xr-node / 里程碑弹窗 / 标识」⇒ roadmap_xray.rs。② wire.rs 版 node_card 无 `on_open` 与 AC 行折叠（wire.rs:1806-1814 签名可辨），roadmap_xray 版是方法且收 `rows: &[AcRow]`（roadmap_xray.rs:1028）——按签名即可定位，不需要在本批引入共享抽象。
- ④ 中不涉 node_card 的 AC 各归其位：b56fa2f4 → command_row、f0f853f9 → Hooks/MCP 页左栏常量、78c26f78 → 导航徽标、00e2de82 → ledger.rs CARD_GAP。

## 5. Goal ⑦ 修订记录读面

**结论：不新增类型——`HistoryRow` 是 `forge_spec::service::ProjectTransitionRow` 的别名，直接给该结构加 `note` 字段，三条 SQL 加列、收窄 WHERE；UI 侧两个入口共用同一别名自动获得。**

- 类型事实：`crates/forge-dispatch/src/studio_read/types.rs:10` `pub type HistoryRow = forge_spec::service::ProjectTransitionRow`，正本在 `crates/forge-spec/src/service.rs:252-261`（8 字段，无 note）。
- 加列（共 4 条 SQL）：`crates/forge-dispatch/src/studio_read/mod.rs:448-499` 三条 SQL SELECT 追加 `t.note`（COALESCE 空串），映射处 `history_rows`（mod.rs:509-514）同步补字段；**第 4 条**是 forge-spec 的 `PROJECT_TRANSITIONS_SQL`（service.rs:271-281，`list_project_transitions` 走同一条 SELECT 面）——`ProjectTransitionRow` 加 `note` 字段后该 SQL 必须同步加列，否则 `row.get` 越列失败；其映射在 service.rs:313。**构造面核查结论**：全仓生产构造 `ProjectTransitionRow` 仅 service.rs:313 与 mod.rs:509 两处需补字段，timeline 等消费方经类型别名透明获得新字段、无需改动；`spec_detail/tests.rs:164-165` 夹具补一个字段即编译闭合。UI 消费方（common/status.rs:87 `history_entries`、spec_detail/bugs.rs:154、milestone_data.rs:69）经别名自动拿到。
- 收窄到本级（1a6b20f0）：三条 SQL 现在 WHERE 不同但共享同一段 JOIN 链（mod.rs:454-461）——
  - `roadmap_history`（461 行 WHERE）含全部下属 milestone/spec 流转 → 收窄为 `t.entity_kind='roadmap' AND t.entity_id=?1`；
  - `milestone_history`（479-481 行）含下属 spec 流转 → 收窄为 `t.entity_kind='milestone' AND t.entity_id=?1`；
  - `spec_history`（495 行）已是本级，不动。
  - 收窄后 JOIN 链里只剩标题 COALESCE 需要的表，多余的 LEFT JOIN 一并去除。「Task 页核实为本级」按 spec.md:59 属结算要求，不在读面改动范围。
- UI 展示（a2f3f7e7 第二条）：note 渲染落 `history_entries` 消费面（common/status.rs:87 与 spec_detail/bugs.rs:154 各自成形行时追加），空 note 不占位是渲染分支约定，不需要新类型。

## 6. 跨 Goal 顺序约束与依赖图

**结论：只有 Goal 1 是硬前置（spec.md:18、39）；其余 10 个 Goal 相互无数据依赖，仅受「同文件编辑串行」约束。**

- **硬依赖**：G1 → G5。G5 的文档弹窗路径、cc9297af 文档树都经第 1 节统一取根入口；G1 未落地前改 G5 会把旧无参根固化为新调用点，违反 spec.md:39「实现不得临时扩散」。G1 的 6 条 AC 内部：opener AC（88f707e1 生产 opener）先于产物目录「打开文件夹」AC（88f707e1 前一条），后者消费前者产出的装配。
- **同文件串行（可并行但须错峰合入）**：
  - wire.rs：G2（TreeRailModel 失败标记）与 G4（node_card/连线）同文件不同区域，建议 G2 先（小改动先合，G4 的 12 条 AC 在干净基线上走查）。
  - dialogs.rs：G5 与 G6（92d06cac 文档弹窗失败文案）同文件，G6 依赖 G1 的读失败分类入口（read_doc_file 分类），实际时序自然错开。
  - roadmap_xray.rs：G3 与 G5（0e7b99e1 透视页摘要弹窗）同文件，合并顺序二选一，内容不相交；866fede5（标识行）按 spec 分组表归 **G3**（不在 G5 的 AC 清单里），随 G3 走组 C。
  - milestone.rs：G6 的 c6dfdf2d（里程碑空态文案）与 G3（c69afd4d AC 行序号）同改 milestone.rs，错峰合入。
  - lints/（受保护文件）：G2 的 e4ad7315 规则与 G11 的 lint 清偿都动 `lints/rules/` 与 `lints/rule-tests/`，同一用户批准队列，**必须串行**（先 G2 规则后 G11 清偿，或合并一次批准），不并行提交。
- **完全独立可并行**：G7（kernel 读面 + history_card）、G8（Select/首屏）、G9（证据行标注 + dsh-forge 提示词，跨仓）、G10（ledger 表格）、G11（14 条工程质量）。G2 的 lint AC（e4ad7315）依赖 G2 最小修先行（规则要抓的是修完后不应复现的形态）。
- 首屏并行组建议：**组 A**（串行链）G1 → G5 → G6；**组 B** G2 → G4；**组 C** G3、G7、G8、G9、G10、G11 任意并行。

```mermaid
flowchart LR
  subgraph A[组 A：串行链]
    G1[① 路径解析<br/>取根入口 + opener] --> G5[⑤ 弹窗]
    G5 --> G6[⑥ 空态与读失败]
  end
  subgraph B[组 B：wire.rs 错峰]
    G2[② 左树装配<br/>含 lint 规则] --> G4[④ 版式<br/>wire.rs node_card]
  end
  subgraph C[组 C：任意并行]
    G3[③ 去 uuid<br/>roadmap_xray.rs]
    G7[⑦ 修订记录<br/>kernel 读面]
    G8[⑧ 选择器与首屏]
    G9[⑨ 语义标注<br/>跨仓 dsh-forge]
    G10[⑩ Bug 台账列表]
    G11[⑪ 工程质量与 lint]
  end
  G3 -.同文件错峰.- G5
```

### 横切约束：路径无硬编码分隔符（全批适用）

- 拼接一律 `PathBuf::join`，各段独立组件，禁字符串拼路径与分隔符字面量；
- 显示一律 `Path::display`，取 OS 原生分隔符，禁 `.replace('\\', "/")` 类改写（config.rs:248 即待退役实例）；
- 测试期望值用 `Path::join` 构造再比对，不写含分隔符的字符串字面量期望；
- 实现指引自查：本文档实现侧未使用 "/" 路径字面量（正文中的 `.forge` / `specs` / `<slug>` 均为组件名示意文字，不是拼接写法）。
