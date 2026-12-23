# bug-paydown-4 设计

规格：[spec.md](../spec.md)（10 Goal / 73 AC，档位 ui / internal-api / function / chore）。

本文件是汇总入口，设计内容在三份专题文档里，按 Goal 对照阅读：

| 文档 | 作者 | 回答什么 |
|---|---|---|
| [architecture.md](architecture.md) | architect | 落在哪一层、哪个文件、依赖方向、实施顺序 |
| [ui-shape.md](ui-shape.md) | ui-designer | 长什么样、怎么操作、操作后看到什么；共用件视觉规格；反馈文案 |
| [ui-usage.md](ui-usage.md) | ui-designer | 使用方视角：六件事各步屏幕所见；逐页空态文案；人工目视清单 |
| [test-strategy.md](test-strategy.md) | test-master | 每条 AC 用哪层测试、落哪个场景、断言锚、预算与脆断言容差 |

## 总览

```mermaid
flowchart LR
  H["Goal 7 harness 机制<br/>先修验证工具"] --> L["Goal 3 common 词表 + lint"]
  L --> T["Goal 1 左树上收到 Studio"]
  T --> C["Goal 4 共用件下沉 common"]
  C --> W["Goal 10 分栏可拖动"]
  W --> A["Goal 6 聚合口径钉住"]
  L -.供词表.-> G2["Goal 2 · 5 · 8 · 9<br/>各页接线与形态"]
  C -.供组件.-> G2
```

全部改动落在 forge-ui 既有三层（shell / common / pages），不新增 crate。共用件下沉的判定：被两个及以上页面消费才进 `common/widgets/`。

## 逐 Goal 对照

| Goal | 落点与结构（architecture） | 形态（ui-shape） | 验证（test-strategy） |
|---|---|---|---|
| 1 选中即装载、不重建左树 | §Goal 1：`TreeRailState` 由 Studio 持有（`shell.rs:108`），`select_project_default` 装载后 `set_model`；删除五处页面自建树 | — | §4 G1、§2：树同实例集成测试；走查 bounds 跨页一致 |
| 2 入口与导航可读 | — | §1：徽标、面包屑四级、独立 Spec 位置、命令面板隐藏 | §4 G2：共享场景 `shell-proj-pop` 等 |
| 3 状态与标识用人话 | §Goal 3：新 `common/labels.rs`，页面侧 `From<内核枚举> for StatusLabel`；lint `forge-ui-no-raw-status-display` 三类形态，漏报面登记 lints/README | 词表即 ui-design §5；时间与事件名的显示口径 | §1：词表穷尽枚举、映射全分支；§4 G3 每面一条抽查 |
| 4 同对象同卡、同弹窗 | §Goal 4：任务浮层、AC/任务卡、Markdown 入口下沉 `common/widgets/`；删 `task_dialog.rs` 同步收 lint 豁免 | §0.1–0.3：标题行、卡片、对话框壳规格；§2 逐 AC | §1 折叠组件口径、§3 结构守卫、§4 G4 |
| 5 信息密度由用户掌控 | — | §3：筛选框、5 条 AC 折叠、产物目录行、证据 chip 排序、Hooks 选项文案、证据弹窗 | §1 选项构造函数；§4 G5 |
| 6 空态与数字可信 | §Goal 6：`tests/read_aggregation.rs` 四路读面对照式断言；37cf9712 核实记录落 bug 卡修订 | §0.5 三态模板；§4 逐 AC | §2：聚合、壳计数 +1、37cf9712 两分支；§4 G6 |
| 7 验证机制 | §Goal 7：hash 比对进 `harness.rs snapshot()`；收敛复用 `settle_when`/`settle_stable`；新增 `harness::health_check` 接在 `write_index` 前 | — | §7：harness 自测红路径 + 重跑双证 |
| 8 流程可信 | — | §5 与 §8：三处状态一致、导入错误、打开文件夹反馈、toast 用语 | §4 G8；人工目视清单 §6 |
| 9 图表与长文本、列表承载判断 | 补节：`fix_approach` 已随 bug 行返回，读面零改动；不用 `close_reason` | §6：Bug 列表两列、错误类型图改横向条形、命令行与分页 | §2 计数口径集成；§4 G9 |
| 10 布局宽度由用户掌控 | §Goal 10：一套机制（gpui-kit `resize_handle`），三个持有者，不下沉通用 Splitter | §0.4、§7：手柄与最小宽度 | §4 G10；拖拽步骤降级环境先做探针 |

## 已定事项

- 左树重读的根因是每页自持 `TreeRailState`，修法是所有权上收，不走读模型缓存。
- 状态词表落 forge-ui common，页面侧 `From` 映射；内核不改。
- 共用件一律 `common/widgets/`；删 `task_dialog.rs` 时同步收 lint 豁免。
- 「修复方式」列取 `fix_approach`，空则显示「—」。
- 分栏最小宽度以源码为准：项目树 200、导航收起 48、右栏新增最小 260；ui-shape 建议的导航展开 180 不采纳（源码展开域 [54, 320]、默认 168）。
- 错误类型图改横向条形、按数量排序、单色；版位保持一行三卡（用户裁决方案 B），只显示前 10 类 + 「其余 N 类合计」行，合计行可点展开。

## 未决事项

| # | 事项 | 归属 |
|---|---|---|
| 1 | gpui-kit `Dialog` 若无拖动/改宽钩子，需给 vendor 包打补丁，可行性未实测 | Goal 10 首卡探针 |
| 2 | 连线卡共用的结构守卫并入 Goal 3 lint 文件还是独立规则 | 实现时定 |
| 3 | Goal 7 弹层收敛的机械兜底强度（bounds 与上一帧相同即告警）是否够用 | 首轮实跑校准 |
| 4 | 37cf9712 两分支按真实库查询结果取一 | 实现卡先取证 |
| 5 | 像素容差常量落点（harness 还是 support.rs） | code-master |
| 6 | Goal 10 拖拽步骤在降级环境的可复现性 | 探针入 `.forge/probes/` |
| 7 | 弹窗/弹层/toast 稳态外观本轮无可靠截图，a0e7d7ca 修复后须补看 | 看图清单 |
| 8 | 空态逐页文案为拟定稿，以人工目视结论为准 | 看图清单 |
