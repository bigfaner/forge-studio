# bug-tools 设计

Spec：[spec.md](../spec.md)（已批准，档位 public-api / internal-api / function / chore）。按用户裁决不出接口手册（api-usage.md），工具契约以 `tools/list` 快照（`tests/snapshots/<工具名>.json`，正本 dsh 91a4736d）为唯一真源。

## 职责

```mermaid
flowchart LR
    A["agent / hook"] -->|"tools/call<br/>session_id · cwd 已并入"| R["bug_tools.rs<br/>参数映射 · reporter 解析"]
    R -->|"spawn_blocking"| S["BugService<br/>自带连接锁与事务"]
    S --> D[("forge.db<br/>project 域")]
    S -->|"事务外"| G["CommandRunner<br/>git 身份 / commit 反查"]
    S -.->|ProjectError| E["ForgeMcpError::from_project<br/>逐码透传"] --> A
```

## 落位

| 文件 | 改动 |
|---|---|
| `crates/forge-mcp/src/tools/bug_tools.rs`（新） | 五条 `dyn_tool_route` 路由；参数结构体（dsh 口径）→ 内核 Input 映射；`list_bugs` 固定 `error_types: &[]`、`recurrence_only: None`；每路由 `spawn_blocking` 直调 `BugService`，回执照 `render` 范式 |
| `crates/forge-mcp/src/db.rs` | `open_forge_db` 注册 project 域迁移链（`forge_project::migrations::project_migrations()`），与 spec / task-loop / dispatch 同一开库路径 |
| `crates/forge-mcp/src/server.rs` | `ForgeServer::new` 增挂 `bug_tool_routes()`；`ServerCtx` 新增 `Arc<BugService>`（`from_parts(db.shared_conn(), runner, clock)`）；`tool_handler(version)` 随版本同步 |
| `crates/forge-mcp/src/errors.rs` | `ForgeMcpError::from_project(ProjectError)`：按 `code()` 逐码透传，`ERR_DB_BUSY` 原样 |
| `crates/forge-mcp/src/tools/mod.rs` | `EXPECTED_TOOL_NAMES` / `TOOL_NAMES` 增五项 |
| `crates/forge-mcp/tests/snapshots/{record_bug,resolve_bug,update_bug,get_bug,list_bugs}.json`（新） | dsh 正本结构（剥离 description），文件头注明来源 commit |
| `crates/forge-mcp/tests/mcp_contract.rs` | 五工具结构对照（剥离 description）、description 长度上限、宿主兼容与体积预算 |
| `crates/forge-mcp/tests/unified_open.rs` | schema_meta 期望含 project 域；`migration_digests` 计数 + project 条数 |
| `crates/forge-mcp/tests/bug_tools.rs`（新） | 进程内黑盒全链、执行点校验、错误码与零落库 |
| `crates/forge-mcp/tests/expert_reach.rs`（或并入既有 experts 测试） | 专家映射四工具在场、`update_bug` 缺席 |

## 关键决策

| 决策 | 理由 |
|---|---|
| 共享连接 + 注册 project 域，不用 `BugService::open` 自开 | 同一库两条迁移路径会各自备份与校验指纹，违背共库指纹一致 |
| 不走 `task_db_call!`，`spawn_blocking` 直调服务 | 宏先锁 `ctx.task_conn`，`BugService` 内部再锁同一 Arc → 非重入 Mutex 死锁 |
| session 缺席降级缺席，project 不可解析才拒 | dsh `optionalSessionId` / `requireProjectId` 语义 |
| reporter 由工具层以会话 cwd 解析，经 `reporter_override` 传入 | `from_parts` 装配下内核 `git_cwd = None`，git 以服务进程 cwd 执行不可靠；override 短路内核 git 路径 |
| 快照对照剥离 description | 结构忠实 dsh，文本按既有工具风格（≤200 / ≤120 字符） |
| `update_bug` 不入专家映射 | dsh：主会话专用，不进 worker 白名单；hook 注入对全部 `mcp__forge__*` 生效不看工具名 |

## 逐 Goal 落点

| Goal | 落点 | 验证 |
|---|---|---|
| G1 投影与契约 | `bug_tools.rs` + snapshots + `mcp_contract.rs` + `tests/bug_tools.rs` | 契约快照、进程内黑盒、执行点校验；真机 stdio 取证独立成卡 |
| G2 装配与错误投影 | `db.rs` / `server.rs` / `errors.rs` | `unified_open.rs`、错误码与零落库集成测 |
| G3 专家可达与门禁 | `definition.rs` 对照测试、lint 边 | 白名单断言、`cargo gate` |

## 实施顺序

装配（db / server / errors）→ 路由与快照 → 契约与黑盒测 → 专家可达与 gate → 真机取证。硬前置：bug-ledger 收口（`BugService` 六方法齐备，读面 4.1 完成）。

## 未核实

- `mcp_contract.rs` 现有范式对「剥离字段后比较」是否需扩 helper（预计一个 `strip_descriptions` 即可）
- stdio 真机取证的启动方式沿 `spec-interview-mcp` 先例，具体命令实现时核对
