# submit_task 工具改动

文件：`crates/forge-mcp/src/tools/task_settle_tools.rs`（参数与处理）、`crates/forge-task/src/errors.rs`（文案）。

## 1. 新增参数 `preflight`

```rust
pub struct SubmitTaskArgs {
    // …既有字段不变…
    #[schemars(description = "Validate only: return the minimal legal skeleton for this card and per-field check results; nothing is written.")]
    #[serde(default)]
    pub preflight: Option<bool>,
}
```

处理：`preflight == Some(true)` 时在 `task_db_call!` 内只做 `query_task` 读定义 → `expected_shape(definition)` → 返回回执；**不调用 `submit_with_hook`**。回执形态：

```text
⚠ preflight：studio-ui-kit-reuse/1.1（未落账）
json: {"slug":"…","localId":"…","acCount":1,"tiers":["ui"],"unmet":["evidence.face","evidence.artifacts"]}
骨架（照填判断性字段后提交）:
submit_task({ slug:"studio-ui-kit-reuse", local_id:"1.1", result:"success",
  summary:"<一句话结果>",
  ac_results:[{met:true,evidence:"<一行证据>"}],
  gate:{compile:true,fmt:true,lint:true,test:true},
  evidence:{face:"ui",artifacts:["<截图/报告路径>"]} })
```

## 2. 期望形状单一来源

```rust
/// 本卡的最小合法 evidence 形状；骨架生成与拒修法回显共用，不另写第二份。
fn expected_shape(tiers: &[String], ac_count: usize) -> ExpectedShape;
```

| tiers | evidence 最小形状 |
|---|---|
| 含 ui | `{face:"ui", artifacts:[…]}` |
| 含 public-api | `{face:"public-api", artifacts:[…]}` |
| 含 internal-api | `{artifacts:["<集成测试路径>"], tiers:{integration:["<同路径>"]}}` |
| 含 function | `{artifacts:["<单测路径>"], tiers:{unit:["<同路径>"]}}` |
| 仅 chore / docs | 省略 evidence |

多档合并（如 ui + function）：face + artifacts，`tiers.unit` 路径同时列入 artifacts。

## 3. 拒收文案带修法

| 触发 | 现文案 | 新文案（追加修法与回显） |
|---|---|---|
| ac_results 条数 | `ac_results 条数不符：N 项，任务定义 M 条判据——同数同序逐条对齐` | 追加：`应为 ac_results:[{met,evidence}] × M；一条判据拆成多条 met 时合并为一条` |
| tiers 路径未入 artifacts（`EvidenceTierPathsMissing`） | `evidence tier paths missing from artifacts: […]` | 追加：`把该路径同时加入 evidence.artifacts（骨架见 preflight）` |
| 档位证据缺失（`RuntimeEvidenceRequired`） | `runtime evidence required for tiers: [ui]` | 追加按档最小形状（取自 `expected_shape`）：`最小形态：{face:"ui",artifacts:[…]}` |
| ui/public-api 卡缺 face | `evidence.face / evidence.artifacts — expected both given together` | 追加：`ui → face:"ui"；public-api → face:"public-api"` |
| 缺 slug / local_id（schema 层） | `invalid arguments: missing required property "local_id"` | 工具描述补「取自任务简报首行的 slug/local_id」；schema 层拿不到本卡上下文，派发侧在简报末尾预填属 dsh-forge 插件事项（见交接文档 F3），不在本 spec |

## 4. 参数 schema 优化（单层、宿主兼容；用户裁决 2026-12-20）

放弃 `#[serde(untagged)]` 双形态：schemars 1.2.3 对 untagged 枚举恒生成 `anyOf`，与 `mcp_contract.rs` 宿主兼容断言（禁 anyOf / oneOf / $ref 等）硬冲突，为一张卡放宽断言会破「面向所有 agent」。schema 只做单层 object 能表达的：

| # | 改动 | 消掉的拒收类型（本轮实测） |
|---|---|---|
| S6 | `GateArg` 四布尔 `compile / fmt / lint / test` 由 `Option<bool>` 改 `bool` 必填（`coverage` 保持 Option） | gate 四项缺一 |
| S7 | 每字段 `#[schemars(description)]` 带具体示例值；`ac_results` 描述写「条数 = 本卡 AC 数，不含 criterion」；`result` 必填不变 | 条数错 11、缺 slug/local_id 7 |
| S8 | `evidence` 描述写明「ui/public-api 卡必给；tiers 路径须同时列入 artifacts」 | face/artifacts 缺一 2 |

success / blocked 的字段互斥（S5）仍由运行时校验与 preflight 骨架守，不在 schema 表达；files → commit_hash 依赖、tiers 路径 ⊂ artifacts 同理。工具描述补「先 preflight: true 取本卡骨架」。

## 5. 测试

- 集成（真实临时库）：preflight 前后 `task_settlements` 行数不变、任务状态不变；骨架原样提交成功。
- 集成：四类拒收各一条用例断言新文案含修法片段。
- 单元：`expected_shape` 对六档各一例；多档合并一例。
- schema：对 `tools/list` 的 inputSchema 快照断言双形态与 gate 必填字段（照 `mcp_contract.rs::tool_schemas` 范式）。
