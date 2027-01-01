# UI 落地手册：Roadmap 透视与里程碑视图

```yaml
spec: studio-roadmap-xray
prototype: ../forge-studio/design/prototype/studio-v4.html
contract: ../forge-studio/design/project-management.md
shared: ../studio-shell-common/design/ui-usage.md §0（翻译规则 / 令牌→GPUI / 组件映射 / 行为规则，本文不重复）
depends: studio-shell-common（文档序列弹窗、流转弹窗、分页、tooltip）
```

> 原型锚点（函数名 / CSS 选择器）只用于打开源码对照事实；实现按 shell-common 手册 §0.C 找 gpui-kit 落点，按 §0.A/B 换算 px / hex。
## 1. Roadmap 透视页（`renderRoadmapXray`，两栏 224 / 1fr，无右栏）

- 页头 `.wb-head`：左 `.seg` 切换 Roadmap（slug）；`.wb-head-title` 路线图标题；状态 pill（可点 → 流转弹窗）；`.pill`「N 产品 AC · N 里程碑 · N Spec · N 任务」。
- 画布：`.card` 包 `.xr-canvas`（padding 14，可滚动）= 绝对定位 `.xr-svg` + `.xr-grid`（四列 `minmax(190px,1fr)`，列距 28）。列头 `.xr-col-h`：`Roadmap / Milestone / Spec / Task` + 右侧计数。

| 列 | 节点 `.xr-node`（边 `--bd-2`、圆角 8） | 头 `.xr-node-h` | 下属区 `.xr-acs` |
|---|---|---|---|
| Roadmap | 一张 | `.xr-caret` ▾ + 名称 600 12.5 + slug 等宽 11 + 状态 pill | 产品 AC 行 `.xr-ac`：`状态点 · R-ACn(等宽 10.5) · 文案` |
| Milestone | 每里程碑一张 | caret + 标题 + `M3` + 状态 pill | 模块 AC 行（同上，`M3-ACn`）；无模块 AC 则为空 |
| Spec | 每挂接 Spec 一张 | caret + 标题 + slug + 状态 pill | Spec AC 行 `AC-x.y` |
| Task | 每任务一张 | 标题 + `slug#id` + 状态 pill（无 caret） | 该任务覆盖的 AC 行：`AC-x.y · 文案`（无状态点） |

- `.xr-ac`：padding 5×10、11.5px `--tx-2`、hover / `hl` 底 `#eff6ff`、`dim` 透明度 .3；`.xr-caret` 18×18 折叠下属区。
- 连线（`drawBipartiteWires`，attr `data-xr-anchor`）：**只跨卡片**——`产品 AC 行 → 模块 AC 行`、`模块 AC 行 → Spec 卡片`（无模块 AC 时 `产品 AC 行 → 里程碑卡片`、`里程碑卡片 → Spec 卡片`）、`Spec AC 行 → 任务卡片`。曲线 `M x1 y1 C cx y1, cx y2, x2 y2`（cx = 中点），默认 `#cbd5e1` 1.3px；两端尺寸为 0 的边不画。
- 悬浮高亮（种子 = 悬浮锚点）：
  - 上游（归属方向闭包）边按来源状态染色：completed `#4ade80`、blocked `#f87171`、其它 `#fbbf24`，宽 1.4；上游节点类 `hl-pass / hl-block / hl-wait`。
  - 下游（产出方向闭包）边 `#93c5fd` 1.4；节点类 `hl`。
  - 兄弟：仅当悬浮的是子节点时，与它同父的其它子节点一起亮；悬浮父节点不向同级扩展。
  - 亲缘只向上：行亮 → 所属卡片亮；卡片因连线而亮不反推其它行；直接悬浮卡片本体时卡内行同亮。
  - 其余节点 `dim`（.22）、边 `#e5e7eb` 1px。卡片级 `mouseenter` 只在事件目标是卡片本身时处理（行内悬浮不抢权）。
- 四态边框：`hl` 边 `#93c5fd` 底 `#f8fbff`；`hl-pass` `#86efac / #f6fef9`；`hl-wait` `#fcd34d / #fffdf5`；`hl-block` `#fca5a5 / #fff8f8`；原型带 `0 1px 4px rgba(…,0.08)` 阴影，不实现（裁决 20，正本注记见 shell-common 手册 §5）。
- 空态：Spec 列无挂接时「暂无挂接 Spec」，Task 列无任务时「暂无任务」（灰字）。
- 点击：产品 AC 行 / 模块 AC 行 / 里程碑卡 / Spec 卡 / Spec AC 行 / 任务卡 → 对应摘要弹窗（§3）。画布下方「修订记录」卡（§4）。
- 数据：`query_roadmap include=achievement`、里程碑模块 AC、`list_specs`、`list_tasks`。

## 2. 里程碑视图（`renderMilestoneView`，两栏 224 / 1fr）

自上而下四张卡（无 KPI、无页头按钮）：
1. **页头卡**（`.card` padding 12×16，两端对齐）：左 `标题 14.5px 600` + 下一行备注 12px `--tx-3`；右 `.mini-bar`（58×5 绿条，宽 = `acDone/acTotal`）+ `n/m AC`（等宽 12px）+ 状态 pill（可点 → 流转弹窗）。
2. **「承接的 Roadmap AC」**：卡头 + `.sub`「路线图 slug · N 条」；每条 `.dense-row`（`R-ACn(等宽) + 文案` / 右侧 已达标 / 待达标 pill），行点击 → 产品 AC 摘要弹窗。
3. **「AC ↔ Spec」**：`.sub`「N 条模块 AC · N 份 Spec」；`.link-wrap` 内 `.link-grid` 两列 `1.15fr / 0.95fr`、列距 56；列头 `MILESTONE AC` / `SPEC` 带计数。左列模块 AC `.link-node`（`M3-ACn` 等宽 11.5 + 右上「承接产品 AC」等宽 pill + 状态 pill；下方文案 12px），右列 Spec `.link-node`（slug 等宽 12 600 + 状态 pill；标题 12.5 500；一行 `mini-bar · n/m AC · n/m 任务` 11px）。连线与悬浮规则同 §1（`drawBipartiteWires`，attr `data-ms-anchor`，边 `模块 AC → Spec`）。
4. **「相关 Bug」**（仅该里程碑下属 Spec 有 Bug 时显示）：`.sub`「N 条」；`.dense-row`（`BUG-xx · 摘要` / `首发任务 · 报告人` / 错误类型 pill + 状态 pill），行点击开 Bug 详情。
5. 「修订记录」卡（§4）。
- 数据：`query_milestone`（标题、备注、状态、模块 AC 含 address / 挂接 Spec / met）、`list_specs` 按里程碑筛选、`list_bugs` 按 Spec 过滤。


## 3. 节点摘要弹窗（`openNodeDialog stacked`，宽 690）

- 头：标题 + 状态 pill + ×；元信息单列（`meta-k` 68px，值不折行，pill 列表单行）；正文可选。
- 产品 AC：所属路线图 / 承接里程碑。模块 AC：所属里程碑 / 承接产品 AC / 挂接 Spec。里程碑：标识 / 模块 AC `n/m` / 承接产品 AC / 挂接 Spec（可点 pill → Spec 摘要），动作「进入里程碑」。Spec：标题 / 里程碑 / 档位 chip / AC 达标 / 任务进度，动作「进入 Spec」。Spec AC：所属 Spec / 覆盖任务（可点 pill → 任务详情）/ 提交哈希 / 质量门，动作「进入 Spec」。
- 有动作时 footer 只放该动作按钮（`.btn.sm.primary`）。

## 4. 修订记录卡
- 用 shell-common `HistoryCard`（正本：shell-common 手册 §3.3），数据为该路线图 / 里程碑的 transitions + reviews；透视页与里程碑页各一张，置最下。

