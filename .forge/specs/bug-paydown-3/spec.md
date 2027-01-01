# Bug 清偿批次 3：台账全部 open 缺陷（57 条）

## 目标

把 Bug 台账当前全部 57 条 open 缺陷按「问题类型」归为 11 个 Goal 清偿。每条 AC 只对应一条 bug（同一 bug 可按档位拆多条 AC），判据内带 bug 短 id；修复落地后按 id `resolve_bug` 回填 `fixed`，拆侧面的 bug（`c69afd4d`、`866fede5`）须其全部 AC 达标才可关单。跨仓库的按卡注明处置方式。

归组只决定任务相邻，不承诺单一改动点：经 design-reviewer 核实，`node_card` 有两份实现（`common/wire.rs:1806` 与 `roadmap_xray.rs:1017`），各 Goal 的实际落点写在 Goal brief 与 AC 里；合并两份 `node_card` 归 structure-dedup 另开，不在本批。

```mermaid
flowchart LR
  subgraph 共用落点
    R[TreeRailState<br/>wire.rs:360] --> G2[② 左树装配与面包屑]
    ND[common node_card<br/>wire.rs:1806] --> G4[④ 版式]
    XN[透视 node_card 复制品<br/>roadmap_xray.rs:1017] -.另行点名.- G3[③ 去 uuid]
    DD[DetailDialog<br/>dialogs.rs] --> G5[⑤ 弹窗]
    HC[history SQL + history_card] --> G7[⑦ 修订记录]
  end
  G1[① 路径解析] -.前置.- G5
```

## 分组

| Goal | 类型 | 实际落点 | bug | AC |
|---|---|---|---|---|
| 1 | 路径解析：按项目工作区根锚定 | `studio_read.rs` 取根入口穿透 8 处；`common/opener.rs` 新建 | 5 | 7 |
| 2 | 左树装配与面包屑 | `ledger.rs:1095`、`milestone.rs:236` 补 `set_model`；`lints/`；`crumbs.rs` | 6 | 7 |
| 3 | 去 uuid：统一用序号与文本 | 透视 `node_card`、`milestone.rs:442`、`roadmap_xray.rs:446` | 4 | 6 |
| 4 | 版式：对齐、宽度、裁切、连线 | `common/wire.rs` 卡与连线、`command_row`、Hooks/MCP 左栏、`ledger.rs` | 11 | 12 |
| 5 | 弹窗：详情弹窗与文档弹窗 | `common/dialogs.rs`；页面侧 `node_dialog` / Bug 弹窗装配 | 7 | 7 |
| 6 | 空态与读失败可区分 | `read_doc_file`；里程碑空态文案 | 2 | 3 |
| 7 | 修订记录：本级、带说明 | `studio_read/mod.rs:448-499` + forge-spec `PROJECT_TRANSITIONS_SQL`；`history_card` / `task_dialog` | 2 | 3 |
| 8 | 选择器与首屏交互 | gpui-component 1.0.0 `Select` 分组/搜索；启动装配 | 3 | 3 |
| 9 | 语义标注与措辞 | 证据行元素；dsh-forge 提示词 | 2 | 2 |
| 10 | Bug 台账列表：列结构与分页 | `ledger.rs` 表格装配；内核 `list_bugs` 分页 | 2 | 3 |
| 11 | 工程质量与 lint 清偿 | 读面 / 常量 / 测试；`forge-studio/design/ui-design.md` 同步 | 15 | 15 |

## 前置约束

- Goal 1 的工作区根是 Goal 5 文档弹窗与证据产物的共同依赖，拆解时排首位；`decision_doc_root` 穿透调用点已写入 Goal brief，实现不得临时扩散。
- Goal 2 的 ast-grep 规则进 `lints/`（受保护文件，提交需用户批准）。
- Goal 8 的 `Select.searchable` 走查驱动零先例，拆解时先在 `scenarios/support` 验证并落助手，再派选择器任务。
- 几何类 AC 一律以 bounds 相对关系断言，截图比对只作兜底。
- bug `13a48f6b` 修复目标在 dsh-forge 仓库，本仓库关单时 `close_reason` 记录对方提交引用。

## 验收总览

每条 AC 对应一条 bug、只承诺一件事、可独立判定；全部 AC 达标即批次完成。

## 档位词表

| 档位 | 判定方式 |
|---|---|
| ui | 走查场景起真实应用，bounds 相对关系与快照文本断言；截图比对只作兜底 |
| internal-api | 进程内组装真实模块 / 临时库的集成测试 |
| function | 白盒单测，替身注入 |
| chore | 质量门与逐条判据（lint 规则带 rule-tests 正反用例） |
| docs | 人工核对文档与代码一致 |

过程性承诺（如核实数据侧 vs 读面）写在 Goal brief 的结算要求里，不进 AC。
