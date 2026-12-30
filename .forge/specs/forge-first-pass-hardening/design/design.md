# 设计总览：Forge 一次交付加固（`forge-first-pass-hardening`）

> 本文汇总 `architect` 与 `test-master` 产出的设计正本，逐 Goal 对齐 `.forge/specs/forge-first-pass-hardening/spec.md` 的 15 条 AC。

## 设计产物索引

| 产物 | 负责专家 | 内容 |
|---|---|---|
| `design/architecture.md` | `architect` | 分层依赖方向、6 平台打包落位、跨 crate 函数/类型签名、事务边界、错误码与失败计次矩阵、单次 JOIN 回退推导 |
| `design/api-usage.md` | `architect` | `mcp_forge_submit_task`、`mcp_forge_submit_triage`、`mcp_forge_query_impl_checkpoints` 对外契约、schema 与正/负向示例 |
| `design/test-strategy.md` | `test-master` | 15 条 AC 分层选型、覆盖声明、预算配比、替身位置清单与核心守卫断言清单 G1–G10 |

## 总体架构

```mermaid
flowchart LR
    ui["forge-ui<br/>shell.rs 首启顺序落位"] --> infra["forge-infra<br/>forge_home/placement.rs"]
    mcp["forge-mcp<br/>task_settle / triage / checkpoint tools"] --> disp["forge-dispatch<br/>triage / brief / events / progress"]
    mcp --> task["forge-task<br/>submit / review / update / checkpoints"]
    disp --> task
    disp --> infra
    task --> infra
```

- 零新增跨 crate 依赖边，零 UI 界面改动，零新增 MCP 工具，零新增专家角色。

---

## 逐 Goal 设计与 AC 对齐

### Goal 1：`ast-grep` 发版期随包预置与后台原子落位
- **架构与落位**（详见 `design/architecture.md` §Goal 1）：
  - **AC 1.1（`chore`）**：`.github/workflows/release-studio.yml` 与 `scripts/bundle-{macos,linux,windows}.{sh,ps1}` 下载钉死版本 `ast-grep` 并校验 6 平台 SHA-256（不匹配非零退出且清理临时文件）；Windows zip 显式纳入 `ast-grep.exe`，macOS 放入 `.app/Contents/MacOS/ast-grep`（`0755`），Linux `.deb` 放入 `/usr/lib/forge-studio/ast-grep`（避开 `/usr/bin/ast-grep` 包冲突）。
  - **AC 1.2（`internal-api`）**：`crates/forge-infra/src/forge_home/placement.rs` 抽取 `place_binary` 骨架，临时文件名按目标文件隔离为 `.{file_name}-{pid}.tmp`；新增 `ast_grep_path`、`ast_grep_bundled_source`、`place_ast_grep`；`crates/forge-ui/src/shell.rs` 在同一后台 Task 内顺序落位 `forge` 与 `ast-grep`，源文件缺席返回 `Ok(None)`。
- **验证口径**（详见 `design/test-strategy.md`）：
  - AC 1.1：本机验证当前 OS 静态检查、SHA-256 篡改失败反例与本机产物路径；6 平台 CI 矩阵留待正式打 tag 发版时验证（已由用户裁定）。
  - AC 1.2：`forge-infra` 集成层用真实 `TempDir` 覆盖四态与同目录并发/连续落位不撞名。

### Goal 2：Triage 分流、`expand-scope` 原地扩域与环境硬刹车
- **架构与契约**（详见 `design/architecture.md` §Goal 2、`design/api-usage.md` §1–§2）：
  - **AC 2.1（`internal-api`）**：`crates/forge-task/src/submit.rs` 对 `blocked.kind` 命中 `scope-mismatch` / `env-blocked` 时跳过 `create_blocked_fix_card`，直接落 `blocked` 态；后续 `claim_step` 返回主 Agent 直接复核的 `triage_required` 回执（不生成 `triage-analyst` 派发指令）；既有 `new-problem` / `same-family-recurrence` / `None` 维持自动派生不变。
  - **AC 2.2（`internal-api`）**：`crates/forge-task/src/update.rs` 新增 `ScopeDelta`、`ExpandScopeInput`、`ExpandScopeOutcome` 与事务内原语 `expand_scope_and_restore_in_tx`，走 `machines().program()` 与 `ACTION_TABLE`（`TaskAction::UnblockTask`）双键守卫，同事务去重合并 `scope_json`、恢复 `pending` 并写 `task_records` 审计行。
  - **AC 2.3（`internal-api`）**：`crates/forge-dispatch/src/triage.rs` 接入五动作枚举与 `ProgressScenario::BlockedScopeExpanded`；前置门卫失败（非 `blocked` 态）全库零写入；`scope_add` 全空、绝对路径、`..` 越界或与自身/源任务既有 `scope` 跨数组冲突时，`task_tasks` / `task_records` 零写入并记 `triage.submitted(report_invalid, counted=true, cached=false)`，不触发缓存重放。
  - **AC 2.4（`public-api`）**：`crates/forge-mcp/src/tools/{task_settle_tools,triage_tools}.rs` 暴露 `BlockKindArg` 四枚举与 `submit_triage` 五动作/`scope_add` 契约，经进程外真实 `forge mcp` stdio 黑盒验证 `tools/list` schema 与正负向回执及状态落库。
  - **AC 2.5（`function`）**：`crates/forge-dispatch/src/brief.rs` 切换五动作契约，移除零改动优先 `add-fix` 旧措辞，输出 `scope-mismatch` 优先 `expand-scope`、环境阻塞或范围外模块/包测试失败禁止 `add-fix` 转 `escalate` 的硬刹车指令。
- **验证口径**（详见 `design/test-strategy.md`）：AC 2.5 归单元层白盒单测；AC 2.1–2.3 归集成层；AC 2.4 归进程外 `forge mcp` stdio 黑盒 e2e。

### Goal 3：全语言通用化与按角色边界收敛内置技能与专家规范
- **改动边界**（详见 `design/architecture.md` §Goal 3）：
  - **AC 3.1 – AC 3.5（`docs`）**：更新 `assets/skills/{to-tasks,run-tasks}/SKILL.md` 及 `assets/experts/{feature-builder,refactor-surgeon,bug-hunter,triage-analyst,ui-craftsman,design-reviewer,test-master}.md` 共 9 份正本（`run-tasks` 仅补主 Agent 直办 `scope-mismatch` / `env-blocked` 分流），全面清除特定语言专属词（Rust / `crate` / `cargo`），不动 `code-reviewer`、`to-spec`、`to-design`。
- **验证口径**：按 `docs` 档位逐文件核对必含要素与零特定语言专属词。

### Goal 4：飞轮 `fixDensity` 写径修复、历史回退推导与单次查询收口
- **架构与契约**（详见 `design/architecture.md` §Goal 4、`design/api-usage.md` §3）：
  - **AC 4.1（`internal-api`）**：新增 `TaskRepo::fix_root_id_of`，`crates/forge-task/src/submit.rs` 与 `review.rs` 落库 `task_settlements` 时写入修复链根任务 id（非修复链写 `None`）。
  - **AC 4.2（`internal-api`）**：`crates/forge-task/src/checkpoints.rs` 提供 `container_metrics` 单次递归 CTE + `COALESCE` 历史 `NULL` 回退推导入口（禁 UUID `id` tiebreak），由 `forge-mcp` 与 `forge-dispatch` 共同复用消除 N+1。
  - **AC 4.3（`public-api`）**：进程外真实 `forge mcp` stdio 黑盒验证修复链结算后及历史 `NULL` 回退场景下 `mcp_forge_query_impl_checkpoints(slug=...)` 输出精确 `fixDensity`。
- **验证口径**（详见 `design/test-strategy.md`）：
  - AC 4.2 在 `forge-task` 集成测试中采用 `rusqlite::Connection::trace_v2` 自动断言 $N=1$ 与 $N=20$ 任务下 SQL 查询次数恒定 $O(1)$（已由用户裁定）。
  - AC 4.3 归进程外 `forge mcp` stdio 黑盒 e2e。

---

## 已裁决事项

1. **AC 1.1 跨平台打包验证收口边界**：本机仅验当前 OS 静态检查、SHA-256 失败反例与本机产物路径；6 平台 CI 矩阵留待正式打 tag 发版时验证。
2. **AC 4.2 性能守卫实现**：在 `forge-task` 集成测试中使用 `rusqlite::Connection::trace_v2` 断言 $N=1$ 与 $N=20$ 下 SQL 查库次数恒定（$O(1)$）。
3. **主 Agent 直办 `scope-mismatch` / `env-blocked`**：这两类阻塞跳过自动派生 `fix-*` 卡，且 `claim_step` 回执引导主 Agent 直接复核后调 `submit_triage`（不派 `triage-analyst` 子代理）。
4. **未决事项**：无。
