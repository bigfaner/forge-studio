# bug-paydown-2 架构设计输入（G1 / G2 / G3 / G6）

> 逐 Goal 给出修复落点、接口变化与迁移需求，每条附 file:line 证据。G4 不在本次设计范围；G5 为追加节（见文末）。

## G1 能力安装与状态的用户可见缺陷（423bee8f、f5c81fce）

### G1-1 用户级同名文件覆盖无留档无提示（423bee8f）

- 根因：整树替换的 BackupBatch 仅在项目级创建——`crates/forge-agents/src/install/mod.rs:223` `let mut backup = (env.scope == Scope::Project).then(...)`；用户级时 backup=None，换入例程 `swap_in`（`crates/forge-agents/src/install/skill.rs:225-253`）成功后把 `.bak-*` 整树备份删掉（skill.rs:249-251），用户手改过的托管文件随之丢失且无任何 emit 报告行。
- 方案（最小改法，走「留档 + 报告」双满足）：
  1. `BackupBatch::new`（skill.rs:21-30）的备份根参数化：项目级仍为 `<project_root>/.forge/backup/<cli>`，用户级传 `env.home_root` 派生的 `<home_root>/backup/<cli>`（AssetEnv 已带 home_root，mod.rs:166-171）。
  2. mod.rs:223 的条件去掉 scope 门槛，两个作用域都建 batch；`report_backup`（mod.rs:404-405）对用户级同样 emit 留档路径行，覆盖用户手改文件时报告行自然出现（batch 只在有差异时建目录，skill.rs:57-59 的 trees_match 分支已保证）。
  3. `restore_unmanaged_from_backup`（mod.rs:240-282）不变：非托管文件补回语义两作用域一致。
- 接口变化：`BackupBatch::new` 签名收窄为收备份根目录（pub(crate) 内部类型，mod.rs:224/608 两处调用点同步）；无公开 API 变化。
- 与 studio-shell-skills-experts 的关系：`InstallRequest::system`（mod.rs:123-145）只是构造器，`install_expert`/专家路径与技能整树替换不同函数（专家无文件树冲突面）；本次改动只触 skill 整树替换与 `BackupBatch`，两者不相绊。技能页/集成页调用方走 `install::run` 与单项入口，签名不变。
- 测试：集成测试——用户级安装内置技能，预改 `SKILL.md`，断言（a）安装成功（b）home_root 下出现留档目录且含原文件（c）emit 行含「留档」。

### G1-2 status() 渲染失败误判待更新（f5c81fce）

- 根因：`capabilities::status`（`crates/forge-agents/src/capabilities/mod.rs:683-685`）对 `rendered_digest` 用 `.ok().flatten()` 吞掉读错误；`status_of`（mod.rs:594-611）把 rendered=None 与 recorded 不等判为 `Stale`（「待更新」），正本损坏（frontmatter 损坏致 render 失败）被误报。
- 方案：`status()` 返回值升级为携带失败原因的结构：
  - 新增 `pub struct EntryStatusReport { pub status: EntryStatus, pub note: Option<String> }`（EntryStatus 本体 mod.rs:575-582 保持 Copy 枚举不动——UI 侧 `Vec<EntryStatus>` 大量使用，skills_page.rs:508-516、tag.rs:135-152 均按枚举映射，加 payload 会涟漪全 UI）。
  - `status()` 内 rendered/on_disk 读失败时：`status = EntryStatus::Unknown`、`note = Some(失败原因字符串)`；`status_of` 纯函数不动。
  - 唯一生产调用点 `crates/forge-ui/src/catalog.rs:117` 改取 `.status` 字段；note 当前不上 UI，仅保留在返回结构与测试断言中。
- 迁移：无 DB 迁移；`catalog.rs` 单点适配。
- 测试：单元测试——损坏正本（frontmatter 撕裂）下 `status()` 返回 `Unknown` 且 note 含渲染失败原因；`status_of` 表驱动用例不变。

## G2 读面与工具契约修正（893d970c、5ad576fc、02c26452）

### G2-1 spec_detail 边列表去重失效（893d970c）

- 根因：`load_edges`（`crates/forge-dispatch/src/studio_read/spec_detail.rs:211-226`）两条 SQL（task 侧 / prerequisite 侧各查一遍，行序随 join 分组序不同）拼接后 `edges.dedup()`（:224）只删相邻重复，去重失效。
- 方案：`Edge`（spec_detail.rs:202-208）已是字段级 Eq；补 `derive(PartialOrd, Ord)`（按 task_id、prerequisite_id 字段序），把 :224 改为 `edges.sort(); edges.dedup();`。SQL 不动，两查询语义（deps / waiting_on_me 双视角）保留。
- 接口变化：无；`Edge` 加 Ord 仅为内部排序。
- 迁移：无。
- 测试：forge-dispatch 集成测试——容器内任务带依赖边，断言 deps / waiting_on_me 每条边恰一条（复用 probe 中的 fx-dag 形态：d-b 两条、d-d 四条 → 各减半）。

### G2-2 审计读面补操作者列（5ad576fc）

- 现状：`TimelineRow`（`crates/forge-dispatch/src/timeline.rs:34-42`）无 actor；合并 SQL（timeline.rs:51-60）未投影 `task_records.actor`；actor 三值（plugin-tool/ui/core）已落库（`crates/forge-task/src/migrations.rs:121-122`），dispatch_events 无 actor 列。
- 方案：
  1. `TimelineRow` 加 `pub actor: Option<String>`。
  2. `SQL_DISPATCH_AND_TASK_RECORDS` 两支各补一列：task-record 支取 `r.actor`，dispatch 支取 `NULL`（列位追加在 ref_path 后，`query_two_sql_sources` timeline.rs:97-128 同步读列）；`spec_source_rows`（timeline.rs:130-142）填 None。
  3. UI 概览审计分段第二列（overview.rs load_audit 消费处）改显示 actor；dispatch 行与规格行显示 `-`。
- 迁移：**不需要 SQL 迁移**——actor 已在 task_records 表内，纯读面投影。
- 测试：forge-dispatch 集成测试断言 list_audit 行 actor 值与写入的 AuditAppend.actor 一致；UI 走查断言第二列文本。

### G2-3 submit_task 的 key_decisions / notes（02c26452）

- 现状核实：
  - schema 声明并接收：`crates/forge-mcp/src/tools/task_settle_tools.rs:877-879`；
  - 处理链不消费：`handle_submit_task`（task_settle_tools.rs:277-396）全程未读这两个字段，`SubmitInput`（`crates/forge-task/src/submit.rs:262-279`）也无对应字段；
  - 既有存储位：**有**——`task_settlements.evidence_json` 注释即「submit 全语义载荷终态聚合」（migrations.rs:60），`evidence_json()`（submit.rs:438-489）聚合 summary/reason、gates、files、fields（runtimeEvidence / evidenceDebt），key_decisions / notes 有自然归属，**无需表结构迁移**；
  - 读面缺口：`ContainerSettlementRow`（`crates/forge-task/src/list.rs:419-446`）不投 evidence_json 内容；
  - 技能仍在引导填写：`assets/skills/submit-task/SKILL.md:20-22`。
- 推荐：**落库可读**（三选一）。
  1. 工具层把 `key_decisions` / `notes` 传入 `SubmitInput` 两个新字段（`Option<&[&str]>` / `Option<&str>`）；
  2. `evidence_json()` 在有值时于 `fields` 对象写 `keyDecisions` / `notes`（与 runtimeEvidence 同位，submit.rs:469-487 形态照抄）；
  3. 读面：`ContainerSettlementRow` 加 `key_decisions: Vec<String>` / `notes: Option<String>`，从 evidence_json 解析（解析失败按空值收敛，不拒读）。
- 理由：
  - 技能把 key_decisions 定位为「关键决策留档」（SKILL.md:22），回执回显只活在当轮会话，落库才符合其意图；
  - 存储位现成，零迁移；回显分支不产生任何持久痕迹，移除分支要同时改 schema 快照（forge-mcp/tests/snapshots/submit_task.json:167）、技能与既有用例（task_tools.rs:510-511、928-930），且丢失 skill 明示要求的能力——三条路径中落库的信息价值 / 改动面比最优。
- 回执：不加回显——契约只承诺「落库可读」，回执保持现有最小形（task_id / status / settlement_id / seq，submit.rs:817-823）。
- 契约测试：submit_task 带 key_decisions/notes → 结算成功 → 读面行返回同值；不带 → 读面行为空。契约使用说明见 [api-usage.md](../api-usage.md)。

## G3 概览页与右栏的读写纪律（ce13f434、f1b22024、67dd8143）

### G3-1 六处读装配失败兜底（ce13f434）

- 现状：overview.rs:341/468/486/512/542/567/593/640/688 各读装配 `.ok()` 落空态（bug 列 394/516/534/614/641/688 为渲染位），仅 decisions 有 failure 态。
- 方案：复用既有 `LoadFailure` 形态（`overview_data.rs:28-38`，milestone.rs / roadmap_xray.rs 已在用）：
  1. 页面状态按区块存 `Result<T, LoadFailure>`（或 `data: Option<T>` + `failure: Option<LoadFailure>`），装配点从 `.ok()` 改为保留 Result；
  2. 渲染统一兜底「读取失败，请重试」，与空态分支互斥；
  3. 各装配函数（load_kpi / load_workers / load_attempt_page / load_timeline / load_audit / load_spec_page / load_bug_top / load_worker_detail，overview_data.rs:205-308）已返回 `Result<_, LoadFailure>`，页面层零内核改动。
- 注入缝与红线 5：**不动生产代码**。注入面已经存在——页面实体持有 `Option<Arc<dyn DecisionSource>>` / `Option<Arc<dyn OpenBugSource>>` / `Option<Arc<dyn TimelineSource>>`（overview.rs:274/293）与构造注入的 `Arc<dyn StudioReader>`；测试在组装根注入返回 `Err(LoadFailure)` 的测试替身即构造失败场景，替身只存在于测试模块，不触 `prod-no-test-backdoor`（lints/rules/prod-no-test-backdoor.yml：禁正式源码测试开关）。走查场景断言兜底态出现。
- 防复发：按 bug 记录把「读失败兜底态」条款补进 forge-ui 的 AGENTS.md。

### G3-2 待裁决写径进后台 Task（f1b22024）

- 现状：overview.rs:824/846/868/990/1063 五个动作（验收通过 / 打回 / 派生修复卡 / 转中断）在 UI 线程同步调内核写径（transition_spec 含 FsDocWriter 落盘 + DB 事务）。
- 方案：统一形态照既有范式 `crates/forge-ui/src/pages/project/milestone.rs:235` / `ledger.rs:428`：`cx.spawn(async move |this, cx| { ... })` 内执行写径，返回后经 toast 通知回流；动作期间按钮置禁用 / 进行中态。已有 `forge-ui-no-timer` / `no-startup-precompute` 规则均放行 spawn 内读写，无 lint 冲突。
- 接口变化：无内核改动，仅页面事件处理改异步。

### G3-3 右栏四类条目走 forge_agents::views（67dd8143）

- 现状：config.rs:292-450 手撕 mcp.json / hooks / TOML 解析（mcp_items :292-308、hook_items :310-319、json_mcp_items :353-377、toml_mcp_items :379-399）；`views::mcp_view`（`crates/forge-agents/src/views.rs:296`）已支持 Scope::Project，`hook_view`（views.rs:208）、`skill_view`（views.rs:91）、`expert_view`（views.rs:148）齐备。
- **明确推荐：直接改走 `forge_agents::views`，不需要修 lint、不需要 overview_data 转出口裁决。**依据：
  - `forge-ui-no-kernel-internal-path`（lints/rules/forge-ui-no-kernel-internal-path.yml:17-19）只拦 `forge_project::repos` / `forge_spec::repos`，**不涉 forge_agents**——引 views 不命中；
  - `forge-ui-no-install-mcp`（lints/rules/forge-ui-no-install-mcp.yml）拦的是 `install::mcp_*` 函数与 `McpRegistered` / `McpRegistration` / `McpTarget` / `McpManualCommands` 类型；views 的返回形状是 `McpView` 系列（views.rs:84），不在禁区，note 亦明示「改用 forge_agents::views（mcp_view 及 McpView 系列）」为修法。当初手撕解析属过度规避。
- 方案：config.rs 四卡数据源改为 `views::mcp_view / hook_view / skill_view / expert_view`；删除 json_mcp_items / toml_mcp_items / hook_json_items 及手写落点表推导（:280-330 的 per_host 落点拼装一并废弃，views 内部自持）。HostItem 映射层保留，字段从 view 结构取。
- 接口变化：HostItem 内部结构不变（页面渲染零改动）；config.rs 私有解析函数删除。
- 迁移：无。
- 测试：现有右栏走查场景应保持绿；补一条「views 与右栏条目一致」断言防回退。

## G6 质量门与死代码清理（deb003ed、697be0c7）

### G6-1 filter.rs 死函数裁撤（deb003ed）

- 现状：SQL 下推后生产零调用的纯函数——`matches_search`（filter.rs:51）、`sort_bugs`（:60）、`page_window`（:73）、`total_of`（:86）；仅 `crates/forge-project/tests/filter_pure.rs` 消费。例外：`matches_search` + `bug_search_keys`（:21）是 forge-dispatch 读面 parity 测试的基准（`crates/forge-dispatch/tests/studio_read.rs:2231-2252`），`matches_status`（:46）生产亦零调用。
- 方案（裁撤为主、parity 基准保留）：
  1. 删 `sort_bugs` / `page_window` / `total_of` / `matches_status` 与 filter_pure.rs 对应用例（:83-133）；`ListSort` / `BugCard` / `BugListPage` 保留（service.rs:10、lib.rs:13、repos.rs:4 仍在用）。
  2. `matches_search` / `bug_search_keys` 保留，函数注释标注「SQL 读面之前的内核规范，作 forge-dispatch parity 测试基准，不得当生产路径」。
  3. 与 SQL 读面相悖的断言移除：filter_pure.rs:77 的 `matches_search(Some("TEXT"), ...)` 一类 Unicode 双侧折叠用例改为 ASCII 折叠口径（SQL `LOWER` 语义），矛盾用例不再守卫旧语义。
- 编译与测试为绿即验收，无迁移。

### G6-2 commit-msg owner 判定接受 lints 布局（697be0c7）

- 现状：`classify_owner`（`lints/src/commit_msg.rs:159-167`）crate 判定只查 `crates/<owner>/Cargo.toml`；forge-lints crate 实际位于仓库根 `lints/`，`lint(forge-lints)` 被拒。
- 最小改法：classify_owner 的 crate 分支扩为双探针——`crates/<owner>/Cargo.toml` **或** `lints/<owner>/Cargo.toml` 存在即认 crate owner；同时接受根布局特例 `owner == "forge-lints" && exists("lints/Cargo.toml")`（当前 lints/ 是单 crate 目录，包名与目录不同名，探针 `lints/forge-lints/Cargo.toml` 不存在；硬编码一行并以注释钉住与 `lints/Cargo.toml` 的对应，lints/ 若拆子 crate 再改为清单驱动）。fail-closed 不变：两个探针都不存在仍走后续 spec / task / spike 判定与最终拒绝。
- 测试夹具：`lints/tests/commit_msg_real_fs.rs` 的 `real_layout_accepts_existing_crates` 用真实目录布局，加回 forge-lints 正例；fail-closed 反例（`lint(forge-nope)` 拒绝）补一条。
- 关联：`githooks/` 与 commit_msg.rs 在 AGENTS.md 受保护清单，属预期修改面。

## 任务间先后依赖

```mermaid
graph LR
  SD1[structure-dedup-1 合并] --> G2[G2 全部]
  G2a[G2-2 timeline actor] --> G3b[G3 概览审计列渲染]
  G1[G1 forge-agents status 签名] --> CAT[forge-ui catalog.rs 适配]
```

- **G2 ↔ structure-dedup-1**：同文件不同函数（structure-dedup-1 触 `crates/forge-mcp/src/tools/task_settle_tools.rs` 的调用点迁移与 `settle.rs` 的 SettleContext，spec.md:40/61；G2-3 触同文件的 `SubmitTaskArgs` / `handle_submit_task`），按简报 G2 排在其合并后接手，避免同文件并行编辑。
- **G2-2 → G3**：审计第二列改操作者依赖 `TimelineRow.actor` 先落地；G3 其余区块（兜底态 / 写径 / 右栏 views）与 G2 无耦合，可并行。
- **G1 → forge-ui catalog**：`capabilities::status` 返回类型变化需 catalog.rs 同批适配；G3 的 config.rs 消费 `views`，与 G1 触的 `capabilities` / `install` 无交集，可并行。
- **G3-1 / G3-2 / G3-3 同文件（overview.rs / config.rs）**：G3 内部串行或分提交合入，避免自碰。
- G6 与其余 Goal 零文件交集（forge-project/filter.rs、lints/commit_msg.rs），随时可做。

## G5 mermaid 布线修复（0df7d5b4、5b1ebe07）

### G5-AC1 直度断言红的根因与修复方向（0df7d5b4）

- 事实链：断言 `dense_flowchart_keeps_mid_span_edge_reasonably_direct`（`vendor/mermaid-rs-renderer/src/layout/mod.rs:1750-1779`）要求 path/manhattan ≤ 2.5，实测 486.1/168.1 ≈ 2.9。`FORGE-PATCHES.md:30` 已记载该测试在未打补丁的上游 0.2.2 上同红同值——上游携带的既有失败，非 forge 补丁引入（bug 卡另有基线 6a36c65 点测佐证）。
- 判断：**改布线，不改阈值**。依据：
  1. 阈值 2.5 已宽松（相邻层直角折线 path/manhattan = 1.0，一次避让弯 ≈ 1.2–1.5）；2.9 意味着 B→E 多出约 320px 无谓折行，肉眼即「乱线」，正是 5b1ebe07 的症状面——放阈值等于把症状合法化。
  2. B→E 是相邻 rank 短边（fixture `vendor/mermaid-rs-renderer/docs/comparison_sources/flowchart_dense.mmd:5`，rank1→rank2），本无需绕行；同文件伴随断言 `dense_flowchart_avoids_crossing_between_middle_and_far_edges`（mod.rs:1723-1747）要求 B→E 不与跨层长边 D→H 相交，当前布线以「弯曲短边」满足避让——代价分配错误：避让应由本来就需通道的长边承担。
- 修复方向（布线侧，不特判该图）：
  1. 相邻 rank 边收紧长度上限：候选比较已有长度项（`vendor/mermaid-rs-renderer/src/layout/flowchart/path_cleanup.rs:113-205`，硬上限 `MAX_LEN_RATIO_HARD` :131）；对 rank 差 = 1 的边把可接受放大比收紧（如 ≤1.6），迫使避让落到长边。布线候选评分入口在 `vendor/mermaid-rs-renderer/src/layout/routing.rs:506`（`route_candidate_better`）、:1208/:1589 两个路由器。
  2. 长边通道承担避让：跨层边通道平移机械已有——`post_route.rs:188` `clear_router_loop_channel`（forge.3）；把「与相邻层短边相交」加入其触发谓词，复用该机械，不新建平行机制。
  3. 密集路径次序耦合须双测同绿：`edge_pipeline.rs:493-495`（dense_flowchart_routing）、:561-566（≥10 边时按 cross 轴排序布线）都会改变布线次序；修后须以 flowchart_dense.mmd 让避让与直度两条断言同时通过，不允许只满足其一。

### G5-AC2 标签漂移与回边穿节点的根因落点与最小修法（5b1ebe07）

- 标签漂移根因：flowchart 边标签锚点只对「预留布线间隙」的边写入——`vendor/mermaid-rs-renderer/src/layout/flowchart/route_labels.rs:95-99` 小标签被 `flowchart_label_needs_reserved_route_gap` 过滤、不建 plan → `label_anchors[idx]` 保持 None → `build_edge_layouts`（`vendor/mermaid-rs-renderer/src/layout/flowchart/post_route.rs:424`）透传 None → `vendor/mermaid-rs-renderer/src/render.rs:784-791` 回退为「两端点中点 + 起点线上方固定 gap」估算，不跟随布线后折线（路径经 detour/清理后中点早已不在直线上）→ 标签压线或离边很远。
  最小修法：`build_edge_layouts` 落位前对 label_anchor 为 None 且有中心标签的边，统一用 `edge_label_anchor_from_points(&edge.points)`（`vendor/mermaid-rs-renderer/src/layout/routing.rs:2386`，按路径进度取中点并吸附最近段）补填——布线后计算，天然贴合最终折线；不做标签避让重排（那是 plan 路径的职责）。
- 回边穿节点根因：通道平移机械已存在但门槛窄——`settle_same_side_loops`（`post_route.rs:36`）只接管「标签两端同侧 + stub 垂直主轴」的环边，forge.3 兜底 `clear_router_loop_channel`（`post_route.rs:188`）只处理成环边；非成环路径穿节点仅由 path_cleanup 的简化候选把关（`path_cleanup.rs:707-770`；穿节点检查 `flowchart_path_hits_non_endpoint_nodes` 只用于 tiny-cycle 用例，layout/mod.rs:1392-1406），常规布线候选本身允许穿节点（绕行只避标签框：`route_labels.rs:334` `detour_flowchart_path_around_label`）。
  最小修法：把 `clear_router_loop_channel` 的「通道平移避节点」谓词从成环边推广为「任意路径主体段穿非端点节点 rect」，作为 post_route 独立 pass（`apply_edge_path_cleanup` 之后，edge_pipeline.rs:818-826 一带挂接），候选位移从小到大取整条路径不穿者。
- 分叉同层基线对齐：布局层**已计算** rank——`vendor/mermaid-rs-renderer/src/layout/flowchart/manual_layout.rs:128-193`（compute_ranks_subset + rank_nodes 分桶）、同 rank 摆位 `place_rank`（manual_layout.rs:432）、`NodeLayout` 自带 `rank` 字段（render.rs:1877 消费）。忽高忽低来自事后微调：`apply_visual_objectives`（layout/mod.rs:445）的边松弛会平移 cross 轴位置（`vendor/mermaid-rs-renderer/src/layout/flowchart/objectives.rs:219` 起）。布局层不需新增计算，断言所需是**导出既有中间量**（见下条）。
- label_anchor 补填与需导出的中间量：
  1. 锚点补填：上文的 `build_edge_layouts` 统一兜底（一处改动覆盖全部 flowchart 边）。
  2. `vendor/mermaid-rs-renderer/src/layout_dump.rs` NodeDump（:20-32）补 `rank` 字段——「同 rank 节点 cross 轴中心差 ≤ 容差」断言直接可用；EdgeDump（:35-42）补 `label_anchor: Option<[f32;2]>`。
  3. 几何断言可用量：节点 rect（NodeDump.x/y/width/height，已有）、边折线（EdgeDump.points，已有）、标签盒 = anchor ± (label 尺寸/2 + pad)（label_width/label_height 已导出）。断言形态：①标签盒与所属边折线段不相交（轴向直线遮线段除外）；②同 rank 节点中心差 ≤ 容差；③非端点节点 rect 与他边折线主体段不相交。subgraph rect 已有（layout_dump.rs:45-54），分叉在 subgraph 内时可收紧容差。
- 事实更正：简报「flowchart 边 label_anchor 恒为 None（block.rs:158）」定位有误——`layout/block.rs:158` 是 block 图布线的初始值；flowchart 边的 None 出口是 `post_route.rs:424`（label_anchors 未填时透传）。

### G5 vendor 改动留痕

- 补丁编号：本次为 **forge.4**（`FORGE-PATCHES.md:3` 的 `DIAGRAMS_LIB_VERSION` 后缀 0.2.2+forge.3 → +forge.4 同步）。`FORGE-PATCHES.md` 追加 forge.4 节，格式照 forge.2/forge.3（「位置 → 改动 → 为什么」表格 + 单测名）。
- 与既有补丁的关系：三处改动分别是 forge.3 `clear_router_loop_channel`（post_route.rs:188）的谓词推广、forge.2 route_labels 预留机制的锚点兜底补全（route_labels.rs:66-99）、以及上游既有布线缺陷的首修——`FORGE-PATCHES.md:28-32`「上游已知失败」一节须同步更新：dense 直度条目修复后从「已知失败」移入 forge.4 表。
- diff 正本照 forge.1 先例放 `.forge/spikes/mermaid-rendering/`（不入 git），FORGE-PATCHES.md 引用路径；修完更新 knowledge forge/pipeline 三根因条目（mermaid-rs-renderer-edge-routing-pipe-label-vendor-patch-diagram）追加 forge.4 形态。
- 依赖：G5 只触 vendor crate 与 layout_dump 导出面，与其余 Goal 零文件交集，可并行；vendor crate 在 workspace 外，验证用 `cargo test --manifest-path vendor/mermaid-rs-renderer/Cargo.toml --lib`（`cargo test --workspace` 不覆盖，见 bug 0df7d5b4 卡）。
