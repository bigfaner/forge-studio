---
name: to-design
description: 为已批准的 Spec 组织设计：按内容与档位委派子代理产出，主会话汇总成文，落在 Forge 的 spec 库的设计目录。
---

# to-design（Spec 设计阶段）

<HARD-GATE> 本技能是流程，不是设计者：各设计面的内容由子代理产出并写到主会话指定的位置；design.md 由主会话汇总各子代理产出成文，不含主会话自己的设计。禁止写代码或执行任何实现动作。 </HARD-GATE>

## 流程

```mermaid
flowchart LR
    t1["1 读 Spec"] --> t2["2 拟产物清单与子代理名单"]
    t2 -->|"用户确认"| t3["3 委派"]
    t3 --> t4["4 复核"]
    t4 -->|"清单齐备"| t5["5 成文"]
    t4 -->|"取舍"| U["问用户"]
    t5 --> t6["6 呈交"]
```

1. 读 Spec：调 `mcp__forge__forge_resolve_path`（dest = `spec.dir`，slug = 本次 spec 的 slug）得到规格目录，读其下 spec.md 的方案、改动范围、tiers、Goals/AC；设计文档落同目录的 `design/`。
2. 拟产物清单与子代理名单：必出项 = design.md，加档位对应的使用方式文档（ui → ui-usage.md，public-api → api-usage.md，其余档位无附加产物）；再按内容提候选产物（见「产物」），只提最小必要的。每项产物指定一位对口子代理，主会话不兼任。经 `request_user_input` 请用户确认清单与名单；用户确认的产物必须交付，用户增删即照改。
3. 委派：每位子代理按名点名委派。任务简报写明三项——所辖面；要回答的问题；要交付的产物（`design/` 下的具体路径与形态）。设计原则不写进简报：子代理按自己的档案行事。子代理把产出直接写到该路径；只读代码、不改码。
4. 复核：汇总前对照用户确认的产物清单逐项核对已生成，缺项不成文、不自行补写；取舍是决策，归纳后经 `request_user_input` 问用户。
5. 成文：主会话按各子代理产出汇总成文 design.md，逐 Goal 对齐 AC、不留过程叙事；只引用子代理产出，不补写自己的设计。
6. 呈交：列出产物路径与未决事项，交用户审阅；如需在开工前做机制正确性与边界周密性评审，经用户确认后可委派 `design-reviewer` 评审 `design.md`；不自行 add，由用户决定是否入 git。

## 子代理分工（按档位必选，按内容加选）

- 任意档位：架构与设计（architect）——方案落地的结构与边界。
- 含第三方库引入：architect 出选型对比（候选、取舍、理由），呈用户裁定，落 design.md。
- 含数据库表：architect 出表结构与迁移设计，落 design.md；依赖的漏洞面由 security-auditor 按内容加选。
- 含 ui：ui-designer。
- 含 public-api 或 internal-api：architect（含 public-api 时承担 API 契约侧）。
- 含 function：test-master 默认在场，出单元层测试策略。
- 测试策略由 test-master 承担并遵循测试分层——能单元覆盖的不写集成，能集成覆盖的不写 e2e；不按内容加选临时兼任。
- 其余按内容加选：设计成稿后按需加选 `design-reviewer` 做机制与边界评审；核心状态机/高危逻辑按需加选 `formal-verifier`。

## 产物

产物均落规格目录下的 `design/`：

- **必出**：design.md（主会话汇总成文）；ui 档位的 ui-usage.md；public-api 档位的 api-usage.md；其余档位无附加产物。
- **候选**（经用户确认才出）：ui 档位的 wireframe.md、prototype/index.html；public-api 档位的 api-handbook.md；其它按内容需要。不为凑数而提。
- 每项产物由哪位子代理写，在任务简报里写明，不在本技能固定。
- 只出设计文档：只落 design.md 与档位对应的使用方式文档，不出候选产物。交付范围只影响产物，不影响子代理挑选与委派。
- 用户未授权做设计则不做，agent 不自行决定。