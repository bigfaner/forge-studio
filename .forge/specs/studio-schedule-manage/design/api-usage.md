# API 契约与用法说明：多并行执行队列 MCP 工具（`studio-schedule-manage`）

> 档位：`public-api`。面向 Agent 与 MCP 调用方，定义多并行执行队列下 `create_schedule`、`update_schedule`、`stop_schedule` 与 `claim_task` 的入参、回执、错误码与典型调用路径。

## 1. 调用路径总览

```mermaid
sequenceDiagram
    participant U as 开发者 / Agent A（wt-a）
    participant B as Agent B（wt-b）
    participant MCP as forge-mcp
    participant DB as forge-dispatch（SQLite）

    U->>MCP: create_schedule(slugs=["spec-a","spec-b"])
    MCP->>DB: create_chain → chain_id = "ch-1"
    MCP-->>U: 返回 chain_id="ch-1", head="spec-a"

    B->>MCP: create_schedule(slugs=["spec-c","spec-d"])
    MCP->>DB: create_chain → chain_id = "ch-2"（不覆盖 ch-1）
    MCP-->>B: 返回 chain_id="ch-2", head="spec-c"

    U->>MCP: claim_task(slug="spec-a") [hook 注入 cwd=/repo/wt-a]
    MCP->>DB: 放行 ch-1 链头 + attempt.claimed(worktree="/repo/wt-a")

    B->>MCP: claim_task(slug="spec-c") [hook 注入 cwd=/repo/wt-b]
    MCP->>DB: 放行 ch-2 链头 + attempt.claimed(worktree="/repo/wt-b")

    B->>MCP: claim_task(slug="spec-free") [链外自由 Spec]
    MCP->>DB: 不在任何活跃队列 → 直接放行

    U->>MCP: update_schedule(append=["spec-e"]) [多链未传 chain_id]
    MCP-->>U: ERR_SCHEDULE_AMBIGUOUS（列出 ch-1、ch-2）

    U->>MCP: update_schedule(chain_id="ch-1", append=["spec-e"])
    MCP->>DB: 追加至 ch-1 队尾
    MCP-->>U: 更新成功回执
```

---

## 2. MCP 工具契约

### 2.1 `create_schedule`

在当前项目**新增**一条独立的并行活跃执行队列（不覆盖已有活跃队列）。同一 `slug` 不可同时属于两条活跃队列。

**入参**：

| 字段 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `slugs` | `string[]` | 是 | 有序容器 slug 清单（至少 1 项；自动 trim 与保序去重） |
| `project_path` | `string` | 否 | 项目根绝对路径；省略时按会话/进程目录解析 |

**调用示例**：

```json
{
  "slugs": ["spec-a", "spec-b"]
}
```

**成功回执**：

```text
✓ 执行队列已创建（共 2 个容器）
- 队列 ID：7f2c9a10-4b1e-4d5a-9c12-3e4f5a6b7c8d
- 执行顺序：spec-a → spec-b
- 已完成节点：无
- 当前链头：spec-a

下一步：调用 claim_task(slug="spec-a") 推进当前链头容器
```

**错误码**：
- `ERR_SCHEDULE_EMPTY`：`slugs` 为空。
- `ERR_CONTAINER_SLUG_INVALID`：存在空或纯空白 slug。
- `ERR_SCHEDULE_SLUG_CONFLICT`：任一 `slug` 已在当前项目的另一条活跃执行队列中（错误信息指名冲突的 `slug` 与其所属 `chain_id`）；零落库。

---

### 2.2 `update_schedule`

向指定活跃执行队列追加或移出容器。移出节点后若该队列剩余节点全部已完成，内核同事务自动关闭该队列（`auto_completed = true`），不影响同项目其他并行队列。

**入参**：

| 字段 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `chain_id` | `string` | 否 | 目标活跃队列 ID；项目仅有 1 条活跃队列时可省略自动命中，存在 ≥2 条活跃队列时必填 |
| `append` | `string[]` | 否 | 追加至队尾的 slug 清单（与 `remove` 至少一非空） |
| `remove` | `string[]` | 否 | 从队列移出的 slug 清单（与 `append` 至少一非空） |
| `project_path` | `string` | 否 | 项目根绝对路径 |

**调用示例（多链显式指定 `chain_id`）**：

```json
{
  "chain_id": "7f2c9a10-4b1e-4d5a-9c12-3e4f5a6b7c8d",
  "append": ["spec-e"],
  "remove": ["spec-b"]
}
```

**成功回执**：

```text
✓ 执行队列已更新（共 2 个容器）
- 队列 ID：7f2c9a10-4b1e-4d5a-9c12-3e4f5a6b7c8d
- 执行顺序：spec-a → spec-e
- 已完成节点：无
- 当前链头：spec-a

下一步：调用 claim_task(slug="spec-a") 推进当前链头容器
```

**错误码**：
- `ERR_ARGS_INVALID`：`append` 与 `remove` 同时为空。
- `ERR_SCHEDULE_CLOSED`：项目无活跃队列，或指定的 `chain_id` 不存在/已关闭。
- `ERR_SCHEDULE_AMBIGUOUS`：省略 `chain_id` 且项目存在 ≥2 条活跃队列；错误信息列出所有活跃 `chain_id` 与各自当前链头。
- `ERR_SCHEDULE_SLUG_CONFLICT`：`append` 中存在已属于其他活跃队列的 `slug`。
- `ERR_SCHEDULE_EMPTY`：`remove` 后队列剩余节点为空（请改用 `stop_schedule`）。

---

### 2.3 `stop_schedule`

关闭指定活跃执行队列并记录停链原因；仅解除该队列内规格的顺序门禁，不影响同项目其他并行队列。

**入参**：

| 字段 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `reason` | `string` | 是 | 停链原因（trim 后非空，记入 `schedule.stopped`） |
| `chain_id` | `string` | 否 | 目标活跃队列 ID；单链可省、多链必填 |
| `project_path` | `string` | 否 | 项目根绝对路径 |

**调用示例**：

```json
{
  "chain_id": "7f2c9a10-4b1e-4d5a-9c12-3e4f5a6b7c8d",
  "reason": "需求变更，拆分为独立并行推进"
}
```

**成功回执**：

```text
✓ 执行队列已停止
- 队列 ID：7f2c9a10-4b1e-4d5a-9c12-3e4f5a6b7c8d
- 队列状态：已关闭
- 停链原因：需求变更，拆分为独立并行推进

下一步：该队列顺序门禁已解除，其内容器可独立调用 claim_task
```

**错误码**：
- `ERR_REASON_REQUIRED`：`reason` 为空或纯空白。
- `ERR_SCHEDULE_CLOSED`：无活跃队列或指定 `chain_id` 不存在/已关闭。
- `ERR_SCHEDULE_AMBIGUOUS`：省略 `chain_id` 且存在 ≥2 条活跃队列（列出各活跃 `chain_id` 与当前链头）。

---

### 2.4 `claim_task`（Worktree 上报与多链门禁行为）

**入参契约不变**：调用方仅传 `slug`（及可选 `project_path`）；`session_id` 与 `cwd` 由宿主 hook 自动注入，调用方禁止手填。

**本 Spec 新增行为**：
1. **Worktree 自动上报**：`handle_claim_task` 使用 `ctx.resolver.resolve(cwd.or(project_path))` 解析出的 `address.workspace_root`（即当前 Worktree 根路径），随 `ClaimStepInput.worktree` 写入 `attempt.claimed` 事件的 `worktree` 字段；Studio 概览页据此自动投影每条活跃队列的 Worktree 归属。
2. **多链门禁判定**：
   - `slug` 不在当前项目任何活跃队列中 → **直接放行**，可与其他活跃队列在不同 Worktree 并行推进。
   - `slug` 属于某活跃队列 `C` 且等于 `C` 的首个未完成节点（`head`）→ **放行**。
   - `slug` 属于某活跃队列 `C` 但非 `head` → 返回 `ScheduleBlocked` 回执，指名所属 `chain_id`、原因代码（`prev_not_completed` 或 `not_head`）、当前链头与队列顺序。

**多链省略 `chain_id` 歧义错误示例**（`update_schedule` / `stop_schedule`）：

```json
{
  "code": "ERR_SCHEDULE_AMBIGUOUS",
  "message": "当前项目存在多条活跃执行队列，请显式指定 chain_id：ch-1 (head=spec-a)、ch-2 (head=spec-c)"
}
```
