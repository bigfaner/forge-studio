# UI 复核补遗：studio-shell-common

复核范围：`design/ui-usage.md`（含 §0 公共层）、`design/components.md` vs `spec.md`，对照契约 `forge-studio/design/project-management.md`（裁决 1–20）与原型 `studio-v4.html`。只读复核，未改任何正本。

## 结论

补遗 **1** 条（中危，交互语义）。

## 补遗项

### 1. 「展开更多」的展开语义：spec/契约与手册不一致
- 位置：`design/ui-usage.md` §4 量控（L184）vs `spec.md` G5 AC「子节点每批 5 个、「展开更多（还有 n 项）」逐步展开」（L39）vs 契约裁决 17「逐步展开」。
- 现状：手册与原型是**点一次全展开**——原型 `showKids` 以 `treeMore[key]` 一次性显示剩余全部（studio-v4.html L1244–1248）；spec AC 与裁决 17 写的是「逐步展开」（按批逐次展开）。
- 期望：统一口径。若以原型为准（点一次全展开），spec AC 与裁决 17 措辞应改为「点一次展开全部剩余项」；若坚持逐批展开，手册 §4 与实现需改为每次点按再露 5 个。三处文案必须收敛到同一句，避免实现者各取一词。

## 已核对清单（无补遗项）

- 壳三区尺寸与顺序：顶栏 42 / 图标栏（折叠 48，裁决 20 已声明偏差）/ 状态栏 24，区块内容与原型 `renderChrome` 一致。
- 项目切换弹层 324、三类徽标、当前项高亮、点外关闭（§2.1 ↔ 原型 `.proj-pop`）；面包屑序列与等宽/字重规则（§2.3）一致。
- 文档序列弹窗：宽 1200 / 94vw / 80vh、N/M + 首末禁用、←/→ 翻页、元信息块（路径可点开文件夹）、图片 1:1 与「截图文件未找到」占位、底部 chip 列表——与原型 `openDocSequenceDialog` 逐位一致（studio-v4.html L1830–1885）。
- 状态流转弹窗：宽 460、三段正文、禁用边内联红字、无边终态文案、footer 禁用条件——与 `openTransitionDialog`（L2062）一致；只读弹窗无 footer 的规则全程一致。
- 节点弹窗两型 690/800、键列 68、修订记录卡形态（`renderHistoryCard` L1803）一致。
- 左树三区、缩进 6/20/62、树线 13/47、状态点映射（completed 绿 / awaiting_acceptance 琥珀 / in_progress 转圈）、独立 Spec 空态「暂无独立 Spec」——与 `renderProjectTreeRail`（L1560–1625）一致。
- 连线画布：只跨卡片、零尺寸边不画、四态色对、dim .22、DAG 分层与 26px/7px 几何——与 `drawBipartiteWires` / `drawDagWires` 一致；悬浮不走画布命中已写明。
- 状态词汇与染色：只有「等你」琥珀、「完成」绿、失败/Bug 红的原则（§0.D）全程贯彻；排序秩表与裁决 18 一致。
- tooltip 全部走 gpui-kit `Tooltip`、墨底经覆写，与组件体系 `StudioTooltip` 单入口一致；弹窗 footer 规则（只读无 footer / 动作只放一个）跨节一致。
- spec 区块清单 14 行每行在手册有落点，手册未写清单外的新区块；components.md 分层与 ui-usage §0.C 相互引用一致（Pill 20→21、KvRow 84→68 的对齐注记已声明）。
