# bug-paydown-2 设计

逐 Goal 对齐 AC。来源：[inputs/architect.md](inputs/architect.md)（G1/G2/G3/G5/G6 方案）、[inputs/ui-designer.md](inputs/ui-designer.md)（G3/G4 界面）、[inputs/test-master.md](inputs/test-master.md)（测试策略）；使用方式见 [ui-usage.md](ui-usage.md)、[api-usage.md](api-usage.md)。证据行号以各输入文件为准。

## 已定取舍

| 事项 | 结论 | 依据 |
|---|---|---|
| G2-AC3 `key_decisions`/`notes` | 落库可读，不回显、不移除 | schema 已接收而 handler 未消费；`evidence_json` 是 submit 全语义载荷的现成存储位，零迁移；技能文案定位为「关键决策留档」 |
| G5-AC1 直度断言红 | 改布线，不调阈值 | 阈值 2.5 已宽松，实测 2.9 是相邻 rank 短边替长边承担了避让；放阈值等于把症状合法化 |
| G3-AC1 失败场景注入 | 先把 KPI/进行中/规格进度/工人装配点收敛到可注入读源；替身只在走查进程的组合根 | 这些装配点现直接取全局 `StudioReaderHandle`，既有 trait 读源够不着；收敛后正式装配零测试开关 |
| G3-AC3 lint 冲突 | 直接改走 `forge_agents::views`，不修 lint、不走 overview_data 转出口 | `forge-ui-no-kernel-internal-path` 只拦 repos 路径；`forge-ui-no-install-mcp` 的 McpView 系列是规则 note 明示的修法 |
| G6-AC1 删除范围 | 保留 `matches_search`/`bug_search_keys`，只删 `sort_bugs`/`page_window`/`total_of`/`matches_status` | 前者是 forge-dispatch parity 测试基准，有调用方 |

## G1 能力安装与状态（forge-agents）

- **AC1 同名文件不静默丢失**：`BackupBatch::new` 备份根参数化——项目级仍 `<project_root>/.forge/backup/<cli>`，用户级传 `<home_root>/backup/<cli>`；去掉 `install/mod.rs:223` 的 scope 门槛，两个作用域都建 batch；`report_backup` 对用户级同样发报告行。`restore_unmanaged_from_backup` 不变。`BackupBatch::new` 签名收窄为收备份根目录（pub(crate)，两处调用点同步），无公开 API 变化。
- **AC2 渲染失败归「未知」**：新增 `EntryStatusReport { status, note: Option<String> }` 作为 `capabilities::status()` 返回值；渲染/磁盘读失败时 `status = Unknown`、`note` 带原因。`EntryStatus` 枚举与 `status_of` 不动（UI 多处按枚举映射）。唯一生产调用点 `forge-ui/src/catalog.rs:117` 改取 `.status`。
- 与 studio-shell-skills-experts 的 `InstallRequest::system` 同文件不同函数，不相绊。

## G2 读面与工具契约

- **AC1 边列表去重**：`Edge` 补 `derive(PartialOrd, Ord)`，`load_edges` 改 `sort()` + `dedup()`；SQL 不动。
- **AC2 时间线操作者**：`TimelineRow` 加 `actor: Option<String>`；SQL task-record 支投影 `r.actor`，dispatch 支取 `NULL`；无需迁移（actor 已在 `task_records`）。概览审计分段第二列显示 actor，dispatch 行与规格行显示 `-`。
- **AC3 submit_task 落库**：`SubmitInput` 加 `key_decisions` / `notes`；`evidence_json().fields` 写 `keyDecisions` / `notes`；读面 `ContainerSettlementRow` 加两字段（解析失败按空值收敛）。回执形态不变。契约见 [api-usage.md](api-usage.md)。

## G3 概览页与右栏

- **AC1 读失败兜底态**：装配点 `.ok()` 改保留 `Result`，页面状态按区块存 `Option<LoadFailure>`（`decisions_failure` 已存在但未接渲染，一并落地）。渲染三态互斥：装配中 / 已加载 / 读失败；失败态为 `红点 + 读取失败，请重试 + 重试按钮`，与空态（`empty_state`，无红点无按钮）区分。注入缝按上表「已定取舍」。
- **AC2 写径后台化**：五个写动作进 `cx.spawn`（范式 `milestone.rs:235`）；`decision_inflight` 标记进行中行，该行按钮禁用、主动作加转圈；打回/流转弹窗确认后立即关窗；toast 成功文案与现状一致，失败为 `{动作名}失败：[code] detail`。
- **AC3 右栏走 views**：`config.rs` 四卡数据源改为 `views::mcp_view / hook_view / skill_view / expert_view`；删除 `json_mcp_items` / `toml_mcp_items` / `hook_json_items` 与手写落点表。`HostItem` 结构不变，页面渲染零改动。

## G4 界面小修

- **AC1 对话框取消**：footer 形态不变；行为契约为点「取消」必关闭且无副作用，实现走与 Esc 同效的关闭回调（`DialogClose` 包装层点击通路可疑）。
- **AC2 项目切换弹层**：`ProjectRow` 增 `path`，由 `studio_read::list_projects` 从 summary 工作目录填充。首行项目名称（title 空回退 key），次行路径（11px muted 等宽，空时 `—`）。pills 与高亮不动。
- **AC3 徽标裁切**：展开态 suffix 容器加右内边距（徽标右缘距行边界 ≥ 6px），宽度自适应；折叠态 `right(px(-2.))` 改为收纳在栏内。走查以 bounds 宽度断言，覆盖两位数形态。

## G5 mermaid 布线（vendor/mermaid-rs-renderer）

- **AC1 直度**：对 rank 差 = 1 的边收紧长度上限（`path_cleanup.rs:131` `MAX_LEN_RATIO_HARD`，如 ≤ 1.6）；把「与相邻层短边相交」加入 `clear_router_loop_channel`（`post_route.rs:188`）触发谓词，由长边承担避让。以 `flowchart_dense.mmd` 让避让与直度两条断言同时通过。
- **AC2 标签与回边**：
  - 标签：`build_edge_layouts`（`post_route.rs:424`）对 `label_anchor` 为 None 且有中心标签的边，用 `edge_label_anchor_from_points(&edge.points)`（`routing.rs:2386`）按最终折线补填。
  - 回边：把 `clear_router_loop_channel` 的平移谓词从成环边推广为「任意路径主体段穿非端点节点 rect」，作为 post_route 独立 pass。
  - 基线对齐：rank 已算（`manual_layout.rs:128-193`），不需新增计算，只导出。
  - 导出：`layout_dump.rs` 的 `NodeDump` 补 `rank`，`EdgeDump` 补 `label_anchor`。几何断言：标签盒不与所属边折线相交、同 rank 节点中心差 ≤ 容差、非端点节点 rect 不与他边折线主体段相交。
- **留痕**：补丁号 forge.4（`DIAGRAMS_LIB_VERSION` +forge.3 → +forge.4）；`FORGE-PATCHES.md` 追加 forge.4 节并把 dense 直度条目移出「上游已知失败」；diff 正本放 `.forge/spikes/mermaid-rendering/`。验证用 `cargo test --manifest-path vendor/mermaid-rs-renderer/Cargo.toml --lib`。

## G6 质量门与死代码

- **AC1 filter.rs**：删 `sort_bugs` / `page_window` / `total_of` / `matches_status` 与 `filter_pure.rs` 对应用例；`matches_search` / `bug_search_keys` 保留并注明为 parity 基准、不得当生产路径。`filter_pure.rs:77` 的 Unicode 双侧折叠用例改为与 SQL `LOWER` 一致的口径。
- **AC2 commit-msg owner**：`classify_owner` crate 分支扩为双探针 `crates/<owner>/Cargo.toml` 或 `lints/<owner>/Cargo.toml`，加根布局特例 `owner == "forge-lints"` 且存在 `lints/Cargo.toml`；fail-closed 不变。`commit_msg_real_fs.rs` 补 forge-lints 正例与未知 owner 反例。

## 依赖与时序

```mermaid
graph LR
  SD1[structure-dedup-1 合并] --> G2[G2 全部：同文件 task_settle_tools.rs]
  G2a[G2-AC2 timeline actor] --> G3a[G3 审计第二列]
  G1[G1 status 返回结构] --> CAT[catalog.rs 同批适配]
  G1b[G1 BackupBatch] --> CAT
```

- G2 全部排在 structure-dedup-1 合并后。
- G3 三条同在 `overview.rs` / `config.rs`，内部串行或分提交合入。
- G5、G6 与其余 Goal 零文件交集，可并行。

## 测试落点

逐 AC 的层、文件与注入缝见 [inputs/test-master.md](inputs/test-master.md)。预算：单元/契约 9 条、集成 2 条、走查新增或修复 ≤ 5 个场景（全复用既有场景文件）；G3-AC3 走结构守卫、G6-AC1 以门禁绿验收，均不新增测试。
