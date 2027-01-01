# UI 落地手册：Bug 台账与 Bug 详情弹窗

```yaml
spec: studio-project-ledger
prototype: ../forge-studio/design/prototype/studio-v4.html
contract: ../forge-studio/design/project-management.md
shared: ../studio-shell-common/design/ui-usage.md §0（翻译规则 / 令牌→GPUI / 组件映射 / 行为规则，本文不重复）
depends: studio-shell-common（分页、tooltip、状态流转弹窗）
```

> 原型锚点（函数名 / CSS 选择器）只用于打开源码对照事实；实现按 shell-common 手册 §0.C 找 gpui-kit 落点，按 §0.A/B 换算 px / hex。
## 1. Bug 台账页（`renderBugLedger`，两栏 224 / 1fr）

### 1.1 三张分布图 `.chart-grid`（列 `230 / 230 / 1fr`，间距 10）
- 卡 `.chart-card`（padding 11×13，h4 11.5px 600 `--tx-3` 两端对齐）。
- **按状态分布**（环形图 `renderDonut`，SVG 72px，描边 12px，段间留 1.5px 缝，中心总数等宽 15px + 「条」）：四段固定顺序 待修复（红）/ 已修复（绿）/ 无法复现（琥珀）/ 已关闭（灰 `--tx-4`）；0 值不画弧但图例列出（淡点灰字）。图例右侧：`点 · 名称 · 计数(等宽 600)`，占比只在 tooltip。
- **复发链**（环形图）：复发（琥珀）/ 首次登记（绿）。
- **按错误类型分布**（纵向柱图 `renderTypeChart`，最右吃满）：
  - 左纵轴 `.vaxis` 22px：三档刻度 `最大 / 中值 / 0` 等宽 10px `--tx-4`；绘图区上留 14px（柱顶计数）+ 60px 柱高；三条网格线在 0 / 30 / 60px，0 线 `--bd-2`。
  - 柱 `.vbar` 最宽 28，高度 = 数量 ÷ 最大 × 60，从 0 线起；柱顶计数等宽 10.5；下方标签等宽 10.5 单行省略。
  - 颜色按类型排序序号取 `TYPE_PALETTE`（`#2563eb #7c3aed #0891b2 #059669 #d97706 #dc2626 #db2777 #4f46e5 #0d9488 #9333ea #ca8a04 #65a30d`），相邻不同。
  - 条数 = 容器宽 ÷ 56，上限 20；多出右下「另有 n 类未显示，可在下方筛选查看」。
- 点击：弧段 / 图例 → 状态筛选或复发筛选（再点取消）；柱 → 该类型加入多选（与下拉双向同步）；任何点击回第 1 页；选中项高亮、其余压暗。tooltip 带百分比。

### 1.2 全表 `.card`
- 卡头：`Bug 列表` + `.sub`「共 N 条」（按当前筛选）。
- 空态：筛选无命中时整行「无匹配 Bug」（居中灰字 padding 22px）。
- 筛选条 `.filter-bar`（padding 8×14，灰底 `#fafbfc`，间距 8）：`状态 .seg`（全部 / 待修复 / 已修复 / 无法复现 / 已关闭）→ `错误类型` 多选（`.msel-btn` 高 26；面板 `.msel-pop` fixed 定位于按钮下 6px、与按钮等宽、最大高 = 视口剩余高度 − 24（不低于 160）内滚动；首项固定「全部」，分隔线后列各类型 `复选 · 类型(等宽) · 计数`；勾选即生效、点外部关闭；按钮文案：未选「错误类型」，放得下（≤26 字）「错误类型：a、b」，放不下「错误类型：a、b 等 n」）→ `仅看复发链 (n)` `.btn.xs` → 搜索框 `.input` 220px「搜索摘要 / 描述 / 错误类型…」。
- 表格 `.tbl-cap`（最大高 460，表头 sticky 灰底）：列 编号 / 摘要 · 首发任务 · 疑似位置 / 错误类型 pill / 状态 pill / 前序 Bug（`↩ id` 琥珀）/ 报告人 / 提交哈希；行 hover `#fafbfc`、selected `--bg-active`；分页拉取每页 10、未闭环在前；行点击开 Bug 详情。
- 数据：`list_bugs`（status / search / offset / limit）、`get_bug`。

### 1.3 Bug 详情弹窗（`openBugDetailDialog` → `openNodeDialog wide`，宽 800，两列元信息）
- 头：`BUG-xx · 错误类型` + 状态 pill + ×；标题行 = 摘要。无 footer。
- 元信息中文：错误类型 / 首发任务（可点）/ 疑似位置 / 前序 Bug（可点 pill，无则「无 · 链根」）/ 报告人 / 修复人 / 提交哈希 / 分支 / 登记时间 / 更新时间。
- 正文分段：Bug 描述 / 复现步骤 / 预期行为 / 实际行为 / 修复方案 / 未解决原因 / 探针报告（markdown）。

