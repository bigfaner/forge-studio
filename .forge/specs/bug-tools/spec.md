# Bug 工具面：内核 API 按 dsh 口径投影为 MCP 工具

## 背景

bug-ledger 交付了 `forge-project::BugService`（登记 / 修订 / 终态 / 复发链 / 筛选 / 读面），但 forge-mcp 没有任何 bug 工具路由；forge-agents 的专家工具映射已登记 `mcp__forge__record_bug` / `resolve_bug` / `get_bug` / `list_bugs`（`definition.rs:504-507`），指向的工具不存在——fix-bug 流程的登记与回填、triage-analyst 的只读深挖在 Studio 下结构性不可达。本 spec 是路线图节点 6「MCP 工具面余项」的 bug 工具部分。

## 定位

内核全能力，工具面按 dsh 参数口径投影（ADR 2026-12-19 原则三）：剪裁发生在边界，不在内核。

- 正本：dsh-forge `plugins/project/host/tools/bug-tools.ts`（钉住提交 91a4736d）的五工具 inputSchema、回执 schema 与执行点语义
- **不进工具面的内核面**：`ListBugsInput.error_types` / `recurrence_only`、`BugListPage.total`（dsh `list_bugs` 回执只有 `cards`，`additionalProperties: false`）、`bug_stats`；回执字段以 dsh 各工具 outputSchema 为准（`record_bug` 的 `errorTypeSuggestions` 是 dsh 原生字段，投影保留）
- `update_bug` 主会话专用，不入 worker 白名单（与 dsh 一致）；hook 对全部 `mcp__forge__*` 调用统一并入 `session_id` / `cwd`，不看工具名
- 面向所有 agent：工具契约与宿主无关

## 范围

- forge-mcp 新增五条工具路由（`crates/forge-mcp/src/tools/bug_tools.rs`），照 `dyn_tool_route` / `ctx_route!` / `render` 回执范式；**不走 `task_db_call!`**——`BugService` 自带连接锁与事务，工具层直接 `spawn_blocking` 调服务（与 `BlockingDb::call` 同构），避免同一 `Mutex` 二次加锁
- 装配：`open_forge_db` 注册 project 域迁移链（`crates/forge-mcp/src/db.rs`）+ `BugService::from_parts(shared_conn, runner, clock)` 共享连接；`tests/unified_open.rs` 的 schema_meta 期望同步含 project 域
- 错误投影：新增 `ForgeMcpError::from_project`，逐码透传 `ProjectError::code()`（`ERR_BUG_*` / `ERR_DB_BUSY`），不按 message 匹配
- reporter：工具层以会话 cwd 解析 git 身份，经 `SessionContext.reporter_override` 传入；解析缺席落占位并留痕（fail-soft，同 dsh）
- 契约：`tools/list` inputSchema 快照以 dsh 91a4736d 为正本手工生成（`tests/snapshots/<工具名>.json`，文件名须等于工具名，文件注明来源 commit），**对照时剥离 `description` 字段只比结构**，照 `mcp_contract.rs` 的 tools/list 快照范式断言，并过宿主兼容断言（禁 `$defs` / `anyOf` 等）与体积预算；`unified_open.rs` 的期望同步含 schema_meta 域清单与 `migration_digests` 计数
- **描述简洁**：dsh 正本的 description 带长叙事，不照抄；工具与参数说明照既有 forge-mcp 工具风格（英文、一两句、参数一行），上限由契约测试断言（工具 ≤ 200 字符、参数 ≤ 120 字符）
- `EXPECTED_TOOL_NAMES` / `TOOL_NAMES`、五份快照同步；`tool_handler(version = …)` 字面量随版本递增同步

## 不在范围

- bug 内核行为（bug-ledger 已交付；差异一律视为本投影缺陷，不改内核）
- `bug_stats` 与超集参数 / 字段的工具化
- 专家白名单新增条目（`update_bug` 不登记；bug-hunter 资产不在本仓）
- UI 面读模型（studio-read-faces）；「带任务与评审的完整恢复现场」（节点 6 另一半）

## 依赖

- 硬前置：bug-ledger（`BugService` 六方法与 `forge-project` crate）；lint 边 forge-mcp → forge-project（bug-ledger 0.1 已登记）
- 契约测试范式：`crates/forge-mcp/tests/mcp_contract.rs::tool_schemas`；进程内黑盒：`tests/support::TestSession`（`serve_directly` + duplex）
