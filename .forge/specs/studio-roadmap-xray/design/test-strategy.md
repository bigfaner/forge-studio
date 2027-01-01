# 测试策略：Studio Roadmap 透视与里程碑视图（studio-roadmap-xray）

无本 spec 专属 function AC（highlight/graph 正本在 shell-common），function 档只在集成/走查中验证「调用方喂入正确」。验证层：internal-api → 集成，ui → e2e 走查（1600×900）。

## 1. 按 AC 档位的验证方式表

| AC（前 20 字） | 档位 | 验证层 | 具体断言 |
|---|---|---|---|
| 按「区块清单」逐行验收… | ui | e2e 走查 | §4 场景对应区块清单 6 行，每行 1600 宽截图 |
| 两栏 224 / 1fr；页头 .seg 切换… | ui | e2e 走查 | xray-grid：ExpectWidth 224 + Snapshot（seg、标题、状态 pill、计数行四项） |
| 四列网格 minmax(190px,1fr)… | ui | e2e 走查 | xray-grid：Snapshot（列头计数、NodeCard caret 折叠——ClickUntil caret 后 Snapshot） |
| 连线用 WireCanvas：AC 行 → … | ui | e2e 走查 | 两条路径各一张：xray-grid（模块 AC 路径，数据落地后）/ xray-degraded（降级路径：产品 AC 行 → 里程碑卡 → Spec 卡） |
| 悬浮高亮由 highlight 纯函数驱动… | ui | e2e 走查 | xray-hover-product-ac / -module-ac / -task：Hover 三种锚点 → settle → Snapshot（上游染色 / 下游蓝 / dim .22 可见） |
| 数据经内核读面 query_roadmap… | internal-api | 集成 | 临时库造 Roadmap + 里程碑（ac_json 含模块 AC）+ Specs + Tasks → 断言 query_roadmap（含 achievement）、query_milestone 的 ac_json 四字段（编号/文案/address/挂接 Spec/met）、list_specs 归属 |
| 模块 AC 字段落地后增强 AC… | ui | e2e 走查 | 后置：xray-grid 增强截图（模块 AC 行连线 + 文案） |
| 里程碑四张卡… | ui | e2e 走查 | milestone-header / -roadmap-ac / -ac-spec / -bugs：各 Snapshot；AC↔Spec 两列连线（1.15fr/0.95fr、列距 56）ExpectWidth |
| 数据经 query_milestone、list_specs… | internal-api | 集成 | 临时库 → query_milestone 断言页头卡数据；list_specs 按里程碑筛选断言子集；list_bugs 按 Spec 过滤断言（bug 内核落地前只验空集行为，见 §6） |
| 节点摘要弹窗五类… | ui | e2e 走查 | xray-dialog-product-ac/-module-ac/-milestone/-spec/-spec-ac：各 Snapshot（stacked 690 ExpectWidth）；里程碑/Spec/Spec AC 带「进入…」→ ExpectState NavTarget |
| release 构建 1600 宽覆盖… | ui | e2e 走查 | 收口轮 --release |

## 2. function 档

无新增。消费契约（不重测正本，只测接线）：① 页面把内核状态映射为 sort 秩（在集成里断言读面输出序）；② highlight 输入的边表由页面组装——走查悬浮三锚点覆盖三类派生路径，即是对接线的黑盒验证。

## 3. internal-api 档：集成组装

落点：`crates/forge-ui/tests/xray_kernel.rs`。组装：tempfile 临时库 → `forge_spec::service::create_spec` 建 Roadmap/里程碑/Spec → `forge_spec::service::transition_milestone` 置状态 → 里程碑 ac_json 经 create_spec/add_task 写径携带模块 AC 字段 → 直调内核读面断言。用例：① query_roadmap achievement 聚合（多里程碑）；② ac_json 四字段往返；③ list_specs 按里程碑筛选；④ 无模块 AC 里程碑 → 读面返回空 ac_json（降级路径数据前提）。全真实模块，无替身。

## 4. ui 档：走查场景清单（1600×900）

| 区块清单行 | 场景名 | 期望锚点 / 截图 |
|---|---|---|
| 透视四列全展开 | xray-grid | Snapshot + 列头计数 |
| 悬浮三锚点 | xray-hover-product-ac / xray-hover-module-ac / xray-hover-task | Hover → settle → Snapshot；ProbePixel 上游绿 / 下游蓝取样 |
| 降级连线 | xray-degraded | Snapshot（无模块 AC 里程碑夹具） |
| 节点弹窗五类 | xray-dialog-* | 各 Snapshot + ExpectWidth 690 |
| 里程碑四区块 | milestone-header / milestone-roadmap-ac / milestone-ac-spec / milestone-bugs | 各 Snapshot |
| 修订记录卡 | xray-history | Snapshot（复用 fx_history） |

悬浮模拟：`Step::Hover { at: Anchor::By(节点卡 id) }`——要求 NodeCard 根元素带稳定 ElementId（harness 需要的约定，见 §8 汇总）。

## 5. 夹具

复用 shell-common：`fx_multi_roadmap`（多 Roadmap/里程碑/Spec、含 >5 子节点）、`fx_task_chain`（Task 列连线）、`fx_history`（修订记录）。本 spec 新增：`fx_module_acs()`——里程碑 ac_json 含模块 AC（编号、文案、address、挂接 Spec、met 部分真部分假），经 create_spec/add_tasks 写径构造；`fx_degraded_milestone()`——ac_json 为空的里程碑（降级路径）。Bug 卡（相关 Bug）在 bug 内核落地前空态。

## 6. 缺口数据下的可测性

- **模块 AC 字段**（query_milestone ac_json）：开工前真机核销——落地前走查只能跑降级路径（xray-degraded）+ 弹窗里模块 AC 空态；落地后补 xray-grid 完整连线与增强 AC 截图。
- **相关 Bug 卡 / list_bugs 过滤**：bug 内核落地前只验「无 Bug 不渲染」；落地后补 milestone-bugs 有值截图与集成过滤断言。

## 7. 不测什么

- highlight/graph 纯函数本体（shell-common 正本已单测，本页不重复）；
- 里程碑页头卡的 MiniBar/StatusPill 组件内部（gpui-kit / L2 归属）；
- 过渡动画、盒阴影、已裁决偏差。
- 预算：读面集成 4 用例进提交门禁；走查 12 张截图收口轮取证。
