# UI 复核补遗：studio-roadmap-xray

复核范围：`design/ui-usage.md` vs `spec.md`，对照契约裁决与原型 `studio-v4.html`（`renderRoadmapXray` L2417–2546、`renderMilestoneView` L2227–2318）。只读复核。

## 结论

补遗 **2** 条（低危：一处偏差声明缺失、一处空态文案缺失）。

## 补遗项

### 1. 四态边框「阴影」未标注不实现（裁决 20 已接受无盒阴影）
- 位置：`design/ui-usage.md` §1（L32：「均带 `0 1px 4px rgba(…,0.08)` 阴影」）。
- 现状：原型四态确有盒阴影（studio-v4.html L424–427 `.xr-node.hl*`），但裁决 20 与 shell-common 手册 §5（L194）已声明「阴影不实现」；本手册照录阴影值却**没有附「不实现」注记**。实现者按本节逐位对照时会把这个当实现目标，或走查时误判为偏差。
- 期望：L32 补注「阴影不实现（裁决 20），正本注记见 shell-common 手册 §5」。

### 2. 透视列空态文案未写入手册
- 位置：`design/ui-usage.md` §1 节点表（L17–22）。
- 现状：Spec 列无挂接时原型显示「暂无挂接 Spec」、Task 列无任务时显示「暂无任务」（studio-v4.html L2520、L2533，12px `--tx-4`）；手册未写这两处空态。
- 期望：手册 §1 补一行：Spec / Task 列空态文案分别为「暂无挂接 Spec」「暂无任务」，样式按 §0.D 空态（灰字）。

## 已核对清单（无补遗项）

- 页头：`.seg` 切换 Roadmap（slug）+ 标题 + 状态 pill（可点流转弹窗）+「N 产品 AC · N 里程碑 · N Spec · N 任务」，与原型 L2461–2470 一致。
- 四列 `minmax(190px,1fr)`、列距 28、列头带计数；四类节点头结构（caret / 名称 / slug / 状态 pill）、Task 节点无 caret、任务 AC 行无状态点——与原型逐位一致。
- 连线路径：只跨卡片的三类边 + 无模块 AC 降级路径（产品 AC → 里程碑卡 → Spec 卡），spec 两条路径各有截图要求；默认 `#cbd5e1` 1.3px、零尺寸边不画，与 `drawBipartiteWires` 边表（L2427–2444）一致。
- 悬浮高亮：上游按来源状态染色（completed 绿 / blocked 红 / 其它琥珀）、下游 `#93c5fd`、兄弟仅悬浮子节点、亲缘只向上、dim .22（AC 行 .3）——与 shell-common `highlight` 正本一致，无重复定义冲突。
- 节点摘要弹窗五类字段（产品 AC / 模块 AC / 里程碑 / Spec / Spec AC）与「进入…」动作 footer 规则（§3）一致；里程碑 / Spec 视图四张卡顺序与裁决 12（修订记录卡置底）一致。
- 里程碑页头卡（mini-bar + n/m AC + 状态 pill）、「承接的 Roadmap AC」行、「AC ↔ Spec」两列 `1.15fr / 0.95fr` 列距 56、「相关 Bug」仅非空显示——与 `renderMilestoneView` 一致。
- 状态词汇与染色规则无越界；spec 区块清单 6 行每行在手册有落点，无手册写了但 spec 未承诺的区块。
