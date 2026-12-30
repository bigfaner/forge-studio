# 外部 API 用法与 MCP 契约：`forge-first-pass-hardening`

> 本文定义本 Spec 涉及的三项公开 MCP 工具契约变更（`submit_task`、`submit_triage`、`query_impl_checkpoints`），以调用方视角给出入参 schema、返回回执与典型调用示例。

---

## 1. `mcp_forge_submit_task`（新增 `blocked.kind` 分流）

### 变更点
- `blocked.kind` 封闭枚举由 2 项扩展为 4 项：
  - `"new-problem"`（既有）：落 `blocked` 态并自动派生 `fix-*` 卡。
  - `"same-family-recurrence"`（既有）：落 `blocked` 态并自动派生 `fix-*` 卡。
  - `"scope-mismatch"`（**新增**）：落 `blocked` 态，**跳过自动派生 `fix-*` 卡**，由下次 `claim_task` 引导主 Agent 直接复核并调 `submit_triage(action="expand-scope")`（不派 `triage-analyst`）。
  - `"env-blocked"`（**新增**）：落 `blocked` 态，**跳过自动派生 `fix-*` 卡**，由下次 `claim_task` 引导主 Agent 直接复核并调 `submit_triage(action="escalate")`（不派 `triage-analyst`）。

### 典型调用示例（Worker 发现 `scope` 漏列跨模块调用点）

入参：
```json
{
  "slug": "forge-first-pass-hardening",
  "local_id": "2.1",
  "result": "blocked",
  "blocked": {
    "kind": "scope-mismatch",
    "reason": "修改 BlockKindArg 后需同步更新 crates/forge-mcp/tests/settle_blackbox.rs，该文件不在当前任务 scope 内"
  }
}
```

返回（成功落账为 `blocked`，不派生 `fix-*` 卡）：
```text
✓ 任务已结算为受阻：forge-first-pass-hardening/2.1
- 结果：blocked
- 受阻原因：修改 BlockKindArg 后需同步更新 crates/forge-mcp/tests/settle_blackbox.rs，该文件不在当前任务 scope 内

下一步：调用 claim_task(slug="forge-first-pass-hardening") 进入异常处置（triage）
```

---

## 2. `mcp_forge_submit_triage`（新增 `expand-scope` 动作与 `scope_add`）

### 变更点
- `decision.action` 封闭枚举扩展为 5 项：
  - `"add-fix"` | `"expand-scope"` | `"split-remainder"` | `"wait-external"` | `"escalate"`
- `decision` 新增可选对象字段 `scope_add`（当 `action = "expand-scope"` 时必填）：
  ```json
  {
    "scope_add": {
      "created": ["相对路径..."],
      "modified": ["相对路径..."],
      "removed": ["相对路径..."]
    }
  }
  ```
- 校验规则（fail-closed）：
  - `created` / `modified` / `removed` 三数组不能全为空；
  - 路径必须为非空相对路径，禁止绝对路径（`/`、`\`、`C:` 等）与含 `..` 的越界路径段；
  - 禁止同一路径在 `scope_add` 内部跨数组重复，也禁止与源任务既有 `scope` 跨数组冲突；
  - 同数组内重复路径幂等去重合并。

### 正向调用示例（原地扩域并恢复源任务为 `pending`）

入参：
```json
{
  "slug": "forge-first-pass-hardening",
  "local_id": "2.1",
  "decision": {
    "action": "expand-scope",
    "scope_add": {
      "modified": ["crates/forge-mcp/tests/settle_blackbox.rs"]
    }
  },
  "report": "归类：scope-mismatch。源任务改公开枚举 BlockKindArg，需同步调整黑盒测试文件；直接原地扩充 scope 恢复源卡执行，不派生 fix 卡。"
}
```

成功回执（纯文本三段，不含 JSON）：
```text
✓ 处置已执行：forge-first-pass-hardening/2.1（expand-scope）
- 任务键：forge-first-pass-hardening/2.1
- 动作：expand-scope
- 新增范围路径：1 条
- 源任务状态：已恢复为 pending，未派生修复卡

下一步：调用 claim_task(slug="forge-first-pass-hardening") 或直接结束本轮，并按回执派发 worker
```

### 负向错误契约

| 场景 | 返回 `data.code` | 数据库副作用 |
|---|---|---|
| 源任务非 `blocked` 态或无有效 `triage.requested` | `ERR_TRIAGE_NOT_PENDING` | 全库零写入 |
| `action` 不在五动作封闭枚举内 | `ERR_TRIAGE_ACTION_INVALID` | `task_tasks` / `task_records` 零写入；记 `triage.submitted(report_invalid, counted=true, cached=false)` |
| `scope_add` 缺席、三数组全空、含绝对路径/`..` 越界或内部跨数组重复 | `ERR_TRIAGE_REPORT_INVALID` | `task_tasks` / `task_records` 零写入；记 `triage.submitted(report_invalid, counted=true, cached=false)` |
| `scope_add` 与源任务既有 `scope` 跨数组冲突 | `ERR_SCOPE_INVALID` | 事务回滚（`task_tasks` / `task_records` 零写入）；记 `triage.submitted(report_invalid, counted=true, cached=false)`，不触发缓存重放 |

---

## 3. `mcp_forge_query_impl_checkpoints`（`fixDensity` 校准）

### 变更点
- 入参 schema 与返回文本格式**保持不变**（零破坏性变更）。
- 指标行 `- metrics: firstPassRate=... reworkRatio=... reviewWaves=... fixDensity=...` 的 `fixDensity` 改为按容器单次 JOIN 查询结算流水（新行读 `task_settlements.fix_root_id`，历史 `NULL` 行沿 `task_tasks.fix_of_task_id` 回退推导根任务 id）计算：
  - 分子：按修复链根任务 id 分组，取每条修复链最新一条带 `commit_hash` 的 `success` 结算行，对 `commit_hash` 去重后的数量；
  - 分母：容器内非复核来源（`evidence_json.source != "review"`）的已结算唯一任务数（分母为 0 时取 `0.00`）。

### 典型调用示例

入参：
```json
{
  "slug": "forge-first-pass-hardening"
}
```

返回（含真实非零 `fixDensity`）：
```text
✓ 检查点流水：forge-first-pass-hardening（1 行）
- forge-first-pass-hardening first-pass-complete @ 2026-12-30T08:00:00.000Z base=a1b2c3d...
- metrics: firstPassRate=0.75 reworkRatio=0.20 reviewWaves=0 fixDensity=0.25

下一步：收口复盘看四项指标；跨容器盘点去掉 slug 再查
```
