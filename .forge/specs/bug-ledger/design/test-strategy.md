# bug-ledger 测试策略（test-master 方案稿）

基线：评审轮「AC → 验证层 → 断言」表；遵循测试金字塔，能单元不集成、能集成不 e2e。本 spec 无 ui 档，无 e2e 层。判据锚为装配位置：`BugService` 组装在测试进程内（临时文件库 + 注入 `ports::CommandRunner`），属集成灰盒；纯函数白盒归单元。

## 1. 按 AC 档位的验证方式表

| AC（原文前 20 字） | 档位 | 验证层 | 可数断言 |
|---|---|---|---|
| 登记成功：summary ≤ 50 字… | internal-api | 集成（临时文件库 + 直传会话上下文） | 1 组装成功登记，回执字段全量断言；2 `errorTypeSuggestions` 按频次序断言；3 recurrence_of 合法指向成功；4 非法指向落到错误路径表（见 §3） |
| 修订（仅 open 态，同 dsh… | internal-api | 集成 | 1 整体替换字段逐字段相等；2 actual/suspected 追加段带时间戳且旧段保留；3 空串清空断言；4 note 落 bug_revisions 且 fields_changed 正确；5 终态行修订 → typed 拒收 |
| fail-closed 拒收且零落库… | internal-api | 集成 | 每反例一对断言：typed 错误码 + bugs/bug_revisions 计数前后相等（G1-AC3 的 6 反例，另含关联 AC 的 3 个反例共 9 行，见 §3 表） |
| commit_hash 形态钉死为 40… | internal-api | 集成 | 1 合法 40 位小写 hex 通过；2 short hash / 大写 / 非.hex 各一 typed 拒收（≥3 反例） |
| 终态回填一次性且不可逆… | internal-api | 集成 | 1 fixed 缺 commit_hash 或 fix_approach 拒收 ×2；2 unresolved 缺 reason 拒收；3 closed 缺 close_kind / 非法 kind 拒收 ×2；4 duplicate 缺 duplicate_of / 指向已关闭拒收 ×2；5 二次终态 typed 拒收；6 终态后 recurrence_of 冻结（重指拒收） |
| commit → worktree / 分支反… | internal-api | 集成（注入假 CommandRunner） | 1 正常解析回填；2 executor 报错 → 字段留空 + 留痕记录在场 + 登记仍成功（fail-soft，2 断言）；3 executor 缺失（None）同上 |
| 复发链环检测为写径守卫… | function + internal-api | 纯函数部分单元；写径拒收部分集成 | 单元：1 自指判环 2 成环判环 3 正常链上溯到根 4 前驱已关闭仍入链；集成：登记 / 重指成环 typed 拒收 ×2；get_bug 链上下文三字段（条目序 / 当前位 / 链长 / 根）集成断言 |
| error_type 词表建议为纯函… | function | 单元 | 1 空表 → 空建议 2 精确命中 3 大小写 / 分隔符变体归并 4 频次排序 |
| list_bugs：按 status 集… | internal-api | 集成 | 1 status 空集 = 全部 2 关键词命中七字段 + close_reason/duplicate_of + 状态标签（大小写不敏感）3 error_type 集过滤 4 仅复发 / 仅首次 5 sort=active 与 created 各一 6 offset 超界 = 空页 7 total 不随 offset/limit 变化 |
| bug_stats：按状态、按错… | internal-api | 集成 | 同一夹具库上 ≥3 种过滤组合断言 `bug_stats 计数 == list_bugs total`；三组计数（状态 / error_type / 复发 vs 首次）各一 |
| get_bug：返回 BugCard… | internal-api | 集成 | 1 BugCard 全字段 2 链上下文 3 revisions 轨迹 revision_seq 升序 + fields_changed + note 4 duplicate_target_closed 标注（目标事后 closed 不级联） |
| 过滤组合与分页窗口纯逻辑… | function | 单元 | 1 状态集交集 2 关键词归一化 3 offset 超界空页 4 total 口径（各 ≥1 反例可红） |
| 热路径索引：EXPLAIN QUERY… | internal-api | 集成 | EXPLAIN QUERY PLAN 输出含 `idx_*_bugs_status` 且无 `SCAN TABLE bugs`（≥1 代表性过滤组合） |
| 迁移指纹：按钉住提交… | internal-api | 集成（沿 migration_guards.rs 范式） | `statement_digests(project_migrations()) == [DIGEST_V1, DIGEST_V2]` 常量逐项相等 |
| 共库结构一致：只读打开真… | internal-api | 集成（`#[ignore]` 真机只读，沿 real_db_readonly.rs 范式） | 真库 `projects/workspaces/bugs/bug_revisions` 表名 + 列快照与 fixture 常量相等 |
| 同事务性：登记 / 修订 /… | internal-api | 集成 | 1 登记成功：只有 bugs 行、无 bug_revisions 行（同 dsh）；修订 / 终态成功：bug 行 + bug_revisions 行同在场（两种写径 ×1）2 注入失败点后 bugs 与 bug_revisions 计数均不变 |
| SQLite busy 原样上抛… | internal-api | 集成 | 双连接：A `BEGIN IMMEDIATE` 持锁、B 写 → typed BUSY 码 + B 库快照不变 |

## 2. function 档：纯函数用例清单

| 纯函数 | 输入 → 期望 | 落位 |
|---|---|---|
| 复发链上溯 / 环检测 | 自指边 → 判环；A→B→A → 判环；A→B→C → 条目 [A,B,C]、当前 B、链长 3、根 A；前驱 closed → 仍入链 | `crates/forge-project/src/recurrence.rs`（或模块内）→ 单测 `crates/forge-project/src/recurrence.rs` `#[cfg(test)]` 或 `tests/recurrence_pure.rs` |
| error_type 词表建议 | 空标签表 → []；精确命中 → 命中项；"Timeout" vs "timeout" / "time_out" → 归并为一；多频次 → 按频次降序 | `crates/forge-project/src/suggestions.rs` → `tests/suggestions_pure.rs` |
| list_bugs 过滤窗口 | 状态集交集为空 → 空页；关键词大小写混合命中；offset 超界 → 空页 + total 不变；limit=0 → 空页 | `crates/forge-project/src/filter.rs` → `tests/filter_pure.rs` |

单元测不上 rusqlite、不起库；输入即结构体 / vec，全部进程内。

## 3. internal-api 档

**组装**：测试进程内 `forge_db` 开临时文件库 → 跑 project 域迁移 → 构造 `BugService`，`CommandRunner` 以 trait 对象 / 泛型注入假实现（git 解析事务外）。造数一律走写径（见 §5），不手工种行。

**错误路径表（G1-AC3 / G2-AC1 反例 → typed 码 → 零落库）**：

| 反例 | typed 码（命名占位，实现时对齐） | 零落库断言 |
|---|---|---|
| summary 超 50 | ERR_BUG_SUMMARY_TOO_LONG | bugs 与 bug_revisions 计数前后相等 |
| 必填缺失（逐字段） | ERR_BUG_FIELD_REQUIRED（带字段名） | 同上 |
| bug_id 形态非法 | ERR_BUG_ID_MALFORMED | 同上 |
| recurrence_of 不存在 / 已关闭 / 自身 | ERR_BUG_RECURRENCE_TARGET_INVALID | 同上 |
| 终态行修订 | ERR_BUG_TERMINAL_IMMUTABLE | 同上（修订不落 revision） |
| 重指成环 / 自指 | ERR_BUG_RECURRENCE_CYCLE | 同上 |
| commit_hash 非 40 位小写 hex | ERR_BUG_COMMIT_HASH_FORMAT | 同上 |
| 终态必填缺失（fixed/unresolved/closed/duplicate 各分支） | ERR_BUG_RESOLVE_FIELD_REQUIRED | 同上 |
| 二次终态 | ERR_BUG_ALREADY_TERMINAL | 同上 |

每行两断言：`err.code()` 精确匹配 + 计数快照不变；实现时码表若有出入以实现为准回填本表。

**迁移指纹与只读真库**：
- 指纹：沿 `crates/forge-task/tests/migration_guards.rs`——`statement_digests(&project_migrations())` 与常量 `DIGEST_V1 / DIGEST_V2` 比对；常量来源为钉住提交 `91a4736d` 的 `plugins/project/host/db/migrations-ddl.ts:14-144`，提取一次钉死。另加一条拒开路径测试（篡改 digest 行 → typed 拒开 + 零写入），防迁移守卫自身失效。
- 真库：沿 `crates/forge-task/tests/real_db_readonly.rs`——`#[ignore = "真机只读取证，仅人手工点名运行"]`，`open_readonly(Z:\dsh_desktop_data\harness\forge\db\forge\forge.db)`，比对四表列快照（`PRAGMA table_info` 投影为常量）。

**并发双连接 busy 断言**：临时文件库开连接 A、B；A `BEGIN IMMEDIATE` 后 B 执行写径调用 → 断言 typed BUSY 码精确匹配 + B 库 bugs/bug_revisions 计数快照不变（失败写径零残留）。

**EXPLAIN QUERY PLAN**：对 `list_bugs` 代表性过滤组合执行 `EXPLAIN QUERY PLAN <实际 SQL>`，断言输出行含 `idx_bugs_status`（以迁移 DDL 实际索引名为准，取自钉住提交）且无 `SCAN TABLE bugs`。SQL 从服务层暴露的查询构造处取得或按同源常量拼接，避免测试内复写一份漂移的 SQL。

## 4. ui / chore 档

本 spec 无 ui 档；chore 项（新 crate 依赖边）判据：`lints` 登记后 `cargo check --workspace` 通过——归质量门，不设测试层。

## 5. 夹具

写径造数函数（供 shell-common G8 复用，落 `crates/forge-project/tests/support/`，`mod support` 范式）：

- `fx_bug_types_20(db)`：经 record_bug 登记 ≥20 条带各 error_type 的 bug。
- `fx_recurrence_chain(db)`：经 record_bug 带 recurrence_of 建 ≥2 条链（含链根）。
- `fx_bug_states(db)`：经 resolve_bug 落三终态 + update_bug 造修订段。
- `fx_bug_revisions(db)`：经 update_bug 造 fields_changed + note 轨迹。

不可手工种行：bugs / bug_revisions / 迁移指纹行 / 复发链边——夹具内只调服务写径；效果失败的造数需求归 studio-read-faces（见其策略 §5）。

## 6. 缺口与前置

- 本 spec 是 studio-read-faces 的硬前置（projects 表迁移）。测试顺序：本 spec 迁移指纹 / 建库测试先行落地并绿，read-faces 的 `list_projects` 集成测才能在同一迁移上组装。
- 缺口：无。所需能力（临时文件库、trait 注入、EXPLAIN、只读打开）现有基建均支持。
- 真库只读测试依赖本机 `Z:\dsh_desktop_data\...` 存在，`#[ignore]` 隔离，不进 CI 门禁。

## 7. 不测什么

- MCP 工具面（节点 6）：本 spec 无此层，工具签名投影不测。
- dsh 侧迁移 SQL 的语义正确性：指纹逐项相等 + 结构快照已钉住，不复刻 dsh 的行为测试。
- git 真实解析：`CommandRunner` 以假实现覆盖分支语义，不起真实 git 仓库（真实解析属 dsh 已验证面，fail-soft 路径由假实现覆盖足够）。
- 性能 / 压测：20 条夹具量级下的查询计划断言已覆盖索引正确性，不做基准。
- ui 渲染：无 ui 档任务。
