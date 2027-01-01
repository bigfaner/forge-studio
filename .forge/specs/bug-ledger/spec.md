# Bug 台账内核：登记、修订、终态、复发链与读面

档位：internal-api / function / chore（任务档位须为其子集）

承接 forge-studio 总规格目标 5（节点 4）；是 studio-project-ledger（Bug 台账页）的前置：该页的有值态 AC 依赖本 spec 的 `list_bugs / get_bug` 读面（分布图经 `list_bugs` 全量拉取聚合；`bug_stats` 为可选聚合读面）。MCP 工具面归节点 6，本 spec 只做内核；节点 6 的工具签名按 dsh 参数投影，本 spec 的扩展参数（error_type 集 / 复发过滤 / total）不进工具签名。

## 落位与存储（已裁决）

- 新 crate **`forge-project`**：依赖 forge-db / forge-infra；forge-mcp（节点 6）与 forge-ui（ledger 页）依赖它，三条边开工前在 `lints` 的 `internal_allowed()` 登记。
- 迁移原样携带 dsh-forge **project 域 v1–v2**（钉住提交 `91a4736d`，`plugins/project/host/db/migrations-ddl.ts:14-144`）：`projects` / `workspaces` / `bugs` / `bug_revisions`，域标识与 dsh 一致；复发链**不建物理索引**，链上下文为读时推导的纯函数。
- 门面风格照 `SpecService`：`BugService`（`record_bug / update_bug / resolve_bug / list_bugs / bug_stats / get_bug`），git 解析经 `ports::CommandRunner（forge-infra/src/ports.rs 的实际 trait）` 注入，事务外解析、事务内落行。

## Goals

1. G1 登记与修订
   - AC: 登记成功：summary ≤ 50 字、bug_desc / trigger_desc / expected / actual 必填，suspected 与 error_type（自由文本）可选；recurrence_of 可选且必须是存在、未关闭、非自身的 bug；reporter 与 report session 由服务端从显式传入的会话上下文解析（集成测直传）；回执含 `errorTypeSuggestions`（项目内既有标签按频次派生，纯函数）（internal-api）
   - AC: 修订（仅 open 态，同 dsh）：summary / bug_desc / trigger_desc / expected 整体替换；actual 与 suspected 以带时间戳段落追加、空串清空；error_type 整体替换或空串清空；recurrence_of 可重指或空串摘链；note 必填并写 bug_revisions（fields_changed + note）；终态行拒绝修订（internal-api）
   - AC: fail-closed 拒收且零落库（bugs 与 bug_revisions 计数前后相等），typed 错误码逐反例：summary 超 50 / 任一必填缺失 / bug_id 形态非法 / recurrence_of 指向不存在、已关闭或自身 / 终态行修订 / 重指成环（internal-api）
   - AC: commit_hash 形态钉死为 40 位小写十六进制（short hash 拒收，typed 码）（internal-api）
2. G2 终态与复发链
   - AC: 终态回填一次性且不可逆：fixed 须 commit_hash + fix_approach；unresolved 须 unresolved_reason；closed 须 close_kind ∈ {not-a-bug, duplicate, wont-fix} + close_reason，duplicate 另须 duplicate_of 指向存在、未关闭、非自身的 bug；二次终态 typed 拒收；终态后 recurrence_of 冻结（internal-api）
   - AC: commit → worktree / 分支反查在事务外经 `ports::CommandRunner（forge-infra/src/ports.rs 的实际 trait）` 解析，fail-soft（git 缺失或失败 → 留空并留痕，不拒收）（internal-api）
   - AC: 复发链环检测为写径守卫：登记与重指时沿 recurrence_of 上溯到根，自指或成环 typed 拒收；上溯与 `get_bug` 链上下文（按时间序条目、当前位置、链长、根 bug_id；前驱已关闭仍入链）为纯函数，有单元测试（function）
   - AC: error_type 词表建议为纯函数：项目内既有标签按频次派生、相近变体归并（去分隔符与大小写归一后比对）、空表 / 精确命中 / 大小写用例；不建词表表（function）
3. G3 筛选与读面（Studio 消费；内核超集，节点 6 工具面按 dsh 参数投影）
   - AC: `list_bugs`：按 status 集（空集 = 全部）、关键词（七文本字段 + close_reason / duplicate_of / 状态标签，大小写不敏感）、error_type 集、仅复发（链长 > 1）/ 仅首次、sort ∈ {active, created}、offset / limit（非负整数，offset 超界 = 空页）过滤；返回 `BugListPage { cards, total }`，total 为过滤后总数、不随 offset / limit 变化（internal-api）
   - AC: `bug_stats`：按状态、按错误类型（`{total, open, fixed, lastSeenAt}`）、复发 vs 首次三组计数；任一过滤组合下 `bug_stats` 计数 == `list_bugs` 同过滤 total（集成判据）（internal-api）
   - AC: `get_bug`：返回 BugCard、复发链上下文、完整 bug_revisions 轨迹（revision_seq 升序、fields_changed、note）与 `duplicate_target_closed` 标注（目标事后 closed 不级联）（internal-api）
   - AC: 过滤组合与分页窗口纯逻辑（状态集交集、关键词归一化、offset 超界 = 空页、total 口径）有单元测试（function）
   - AC: 热路径索引：`list_bugs` 的 EXPLAIN QUERY PLAN 含 dsh 既有索引 `idx_*_bugs_status` 且无 `SCAN TABLE bugs`，集成测断言（internal-api）
4. G4 存储与迁移
   - AC: 迁移指纹：按钉住提交 `91a4736d` 的 project 域 v1–v2 statement digest 以常量钉进测试（沿 `forge-task/tests/migration_guards.rs` 范式），逐项相等（internal-api）
   - AC: 共库结构一致：只读打开真实 dsh 库（沿 `real_db_readonly.rs` 范式，绝不写入）比对 `projects / workspaces / bugs / bug_revisions` 表名与列快照（internal-api）
   - AC: 同事务性（同 dsh）：登记只写 bugs 行，复发链校验与落行同事务、不写 bug_revisions；修订 / 终态写径成功时 bug 行与对应 bug_revisions 行同时在场，中途失败两者皆无（internal-api）
   - AC: SQLite busy 原样上抛：临时文件库双连接，A `BEGIN IMMEDIATE` 持锁、B 写 → 错误形态钉死为 typed BUSY 码且 B 库状态不变（internal-api）

## 夹具写径（供 shell-common G8 与 ledger 复用）

`fx_bug_types_20`（20+ 错误类型，经 record_bug）、`fx_recurrence_chain`（≥ 2 条链含链根，经 record_bug 带 recurrence_of）、`fx_bug_states`（三终态 + 修订段，经 resolve_bug / update_bug）、`fx_bug_revisions`（fields_changed + note）。不可手工种行：bugs / bug_revisions / 迁移指纹行 / 复发链边——全部只走写径。
