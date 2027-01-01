# submit_task 契约使用说明：key_decisions 与 notes

> 适用：bug-paydown-2 G2-AC3 落库分支实施后。调用方（worker / 主 agent）只凭本文档即可正确使用。

## 结论

`submit_task` 的 `key_decisions` 与 `notes` 是**有效入参**：填写后随结算行持久落库（存于结算行的 evidence_json 载荷），并可从结算读面读回；回执不回显这两项。

## 字段契约

### key_decisions: string[]（可选）

- 语义：从 summary 拆出的关键决策——取舍、假设、降级。
- 填写规则：每条独立可读，只写结论，不写过程叙事；可为空数组或省略。
- 持久化：原样存入结算行，读面按提交顺序返回 `key_decisions: string[]`；未填写时读面返回空数组。
- 无校验门槛：不参与结算门（不拒收、不进 preflight 骨架校验），仅透传落库。

### notes: string（可选）

- 语义：结算补充说明——不属于 AC 核销、不属于 summary 一句话口径的补充信息（如环境差异、已知残留）。
- 填写规则：自由文本，可为空或省略。
- 持久化：原样存入结算行；未填写时读面返回 `notes: null`。
- 无校验门槛：同上，仅透传落库。

## 调用示例

```
submit_task(
  slug: "loop-efficiency-1",
  local_id: "2.1",
  result: "success",
  summary: "已完成：审计读面补 actor 列并过 cargo gate",
  key_decisions: [
    "actor 仅投影 task_records.actor，dispatch 事件无操作者显示 `-`",
    "零 SQL 迁移：actor 列已存在于 task_records"
  ],
  notes: "Windows 下时间戳排序依赖 (created_at, id)，未改归并键",
  ac_results: [ { met: true, evidence: "cargo test -p forge-dispatch -- --test ok" }, ... ],
  gate: { compile: true, fmt: true, lint: true, test: true }
)
```

## 读回

结算行读面（容器结算记录读面，`forge-task` list 的 `ContainerSettlementRow`）每行携带：

- `key_decisions: string[]` —— 本次结算提交的关键决策，按提交顺序；
- `notes: string | null` —— 本次结算的补充说明。

读回途径：任务卡结算读面 / Studio 任务详情。**不回显在 submit_task 回执中**——回执仍是 task_id / status / settlement_id / seq 最小形；需要回看决策内容时走读面，不走回执。

## 明确不做的事

- 不要把 AC 判据写进 key_decisions——AC 结论走 `ac_results`，两者互不替代；
- 不要把受阻原因写进 notes——受阻走 `result: "blocked"` + `blocked.reason`；
- key_decisions / notes 不进入 review_task_ac 的 sources 对齐面，核销对齐只认 ac_results 与判据原文。

## 历史说明（迁移）

实施本契约前（bug 02c26452），这两个入参被工具静默丢弃：不入库、不回显。实施后：

- 已有的历史结算行不含 `keyDecisions` / `notes` 载荷，读面对应字段为空数组 / null，无需回填；
- schema 与 submit-task 技能（`assets/skills/submit-task/SKILL.md`）的字段指引自实施起即为真契约，技能无需变更；
- preflight 骨架不包含这两个字段（它们非门校验字段），按本文档自行填写即可。
