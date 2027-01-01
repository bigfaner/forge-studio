# UI 落地手册：规格详情与任务详情弹窗

```yaml
spec: studio-spec-detail
prototype: ../forge-studio/design/prototype/studio-v4.html
contract: ../forge-studio/design/project-management.md
shared: ../studio-shell-common/design/ui-usage.md §0（翻译规则 / 令牌→GPUI / 组件映射 / 行为规则，本文不重复）
depends: studio-shell-common（文档序列弹窗、流转弹窗、修订记录卡、节点弹窗、左树、连线画布）· studio-roadmap-xray（悬浮高亮规则正本 §1）
```

> 原型锚点（函数名 / CSS 选择器）只用于打开源码对照事实；实现按 shell-common 手册 §0.C 找 gpui-kit 落点，按 §0.A/B 换算 px / hex。
## 3. 规格详情页（`renderSpecDetail`，三栏 224 / 1fr / 310）

- 页头：标题 + `slug · 路线图 › 里程碑` + 右侧「打回」/「✓ 验收通过」（仅待验收时；两按钮都打开状态流转弹窗并预选对应边，不直接写库——与「不设一键验收」一致）。
- KPI 五格作任务筛选：任务总数 / 已完成 / 执行中 / 阻塞 / AC 达标（点击过滤下方视图的 `filteredTasks`，再点回全部）；数字染色：已完成绿、阻塞红、AC 达标未全绿时琥珀，其余中性；选中态浅灰下划线。
- `.card` 头：标题随视图切换——`AC ↔ Task 连线 / Goal 与 AC 证据 / 任务 DAG / 任务泳道`；右侧 `.seg` 四视图 `AC 连线 · AC 证据 · DAG · 泳道`（默认 AC 连线）。

### 3.1 AC 连线（`#acLinkCanvas`，`drawBipartiteWires` attr `data-ac-anchor`）
- `.link-grid` 两列：左 Goal AC `.link-node`（`AC-x.y` 等宽 + 状态 pill，下方文案 12px `--tx-2`），右「关联任务」`.link-node`（`id` 等宽 + 状态 pill；标题 500；`专家 · 提交` 11px `--tx-3`）。
- 边 `AC → 任务`，一条 AC 可引出多条；悬浮规则同 studio-roadmap-xray 手册 §1（兄弟扩展 = 同 AC 的其它任务）。
- 节点点击 → 任务详情弹窗。

### 3.2 AC 证据
- 按 Goal 分块 `.goal-blk`：`.goal-head`（`G1 · 标题` 600 + 右侧绿 pill `n/m AC`）；每条 AC 一行 `.ac-row`（网格 `16px 1fr`）：状态点 + `AC-x.y` 等宽 + 文案；下方**按任务分组**多行 `.ac-ev`（间距 4）：`任务 pill(可点→流转弹窗)` + `提交哈希 pill(等宽)` + `gate: PASS pill(绿)` + 该任务的证据 chip（`.chip-file`「⌁ 日志名」/「▣ 截图名」）+ `欠账 pill(琥珀)`。
- AC 与任务多对多：一条 AC 下可有多组任务；AC 状态点 = 全部命中任务最新结算的聚合。
- 证据 chip 点击 → 文档序列弹窗（shell-common 手册 §3.1），序列 = 该 AC 全部任务的产物并集，从点中的开始；元信息含「关联 AC」「关联任务」。不显示「检视」。

### 3.3 DAG（`#dagCanvas`，`drawDagWires`）
- `.dag-wrap`（padding 16×14）= 绝对 `.dag-svg` + `.dag-rows`（行距 36）；每行 `.dag-row` 居中、间距 16；节点 `.dag-node` 215 宽、padding 9×11、边 `--bd-2` 圆角 8：`id(等宽) + 状态 pill` / 标题 12.5 500 / `专家 · 提交` 11px。
- 分层：按依赖最长路径（无前置 = 0 层），同层按前置在上一层的顺序排。
- 边：`前置底边中心 → 后继顶边中心 − 7px`，多入 / 多出时端点横向错开 26px；默认色按前置状态（completed `#4ade80` / blocked `#f87171` / 其它 `#94a3b8`）1.15px，线尾空心三角箭头。
- 悬浮：上游链按来源状态染色（绿 / 琥珀 / 红），下游链 `#93c5fd`，其余淡灰；节点四态同 studio-roadmap-xray 手册 §1；离开画布清除。

### 3.4 泳道
- `.swim-cols` 四列（间距 8，padding 12×14）：待开始 / 进行中 / 阻塞 / 已完成；每列 `.swim-col` 灰底圆角 7 内边距 8；列头 `.swim-col-h` 名称 + 计数；卡片用 `.link-node`（9×11、圆角 8）：`id` 等宽 + 标题，**无状态 pill、无专家 / 提交行**；点击开任务详情。

### 3.5 Bug 卡（仅该 Spec 有 Bug 时显示）
- 卡头「Bug」+ `.sub`「N 条」；`.dense-row`：`BUG-xx(等宽) · 摘要` / `首发任务 · 报告人 · 前序 X` / 右侧错误类型 pill（等宽）+ 状态 pill；行点击开 Bug 详情。位于四视图卡与修订记录卡之间。

### 3.6 修订记录卡（`renderHistoryCard`）
- `.card-head`「修订记录」+ `.sub`「N 条」；每条 `.dense-row`（不可点）：左 `from pill → to pill` 或 `review · passed/failed pill`，下行为备注；右侧操作者 + 时间。

### 3.7 右栏 `.wb-inspector`（`renderSpecInspector`）
- `.ins-head`：slug 600 + 状态 pill。
- `.ins-box`①：标题 600；里程碑；档位（`.tier-chip` 等宽 11px 多枚）；AC 达标 `met/total (pct%)`。
- `.ins-box`②「检查点指标」：检查点 / 任务数 / 提交数 / 修复数 / 证据欠账。
- `.ins-box`③「文档」：只列规格与设计（`⌁ spec.md · 规格`、`⌁ design.md · 设计`），点击 → 文档序列弹窗（单文件）。**不含证据、不设「一键验收」。**
- 数据：`query_spec include=goals,acProjection,latestReviews,transitions`、`query_impl_checkpoints`。

## 4. 任务详情弹窗（`openTaskDetailDialog` → `openNodeDialog wide`，宽 800，两列元信息）

- 头：`任务 slug#id` + 状态 pill（可点 → 流转弹窗）+ ×；下一行标题 13px 600。无 footer。
- 元信息 `.meta-grid` 两列（列距 24，行距 6；`meta-k` 68px `--tx-3`，`meta-v` 等宽）：任务标识 / 所属 Spec / 专家 / 交付档位（tier chip）/ 优先级 / 复杂度 / 修复来源（可点 pill）/ 挂接会话数 / 实际耗时（分钟）/ 创建时间 / 更新时间。**不显示 task_type。**
- 正文 `.ins-box` 分段，有则显示（段间 1px 分隔线 + 段头 `.dlg-sec-h` 11px 600 大写）：
  1. 任务简报（markdown）
  2. 验收标准：`● 已达标 · 文案` 列表，文案回查 Goal AC
  3. 范围：新建 / 修改 / 删除 三组路径
  4. 上下文：`KEY = VALUE` 行
  5. 依赖关系：前置任务 / 后继任务，各为可点状态 pill 列表
  6. 最近结算：结果 / 提交哈希 / 质量门（`compile · fmt · lint · test · 覆盖率 n%`，通过绿）/ AC 汇总 / 改动文件 / 证据欠账 / summary / 「第 N 次 · 时间」
  7. 运行证据：验证面 / 产物 / 集成测试 / 单元测试 / 备注
  8. 挂接会话：会话号（等宽）+ 派发会话 / 执行会话
  9. **修订记录**（置底）：`.trace-row` 列表：`verb(等宽) · 时间` / `from → to` 状态 pill / loop 标记 / actor / 会话 / note
- 数据：`query_task`（prerequisites / waiting_on_me / records / sessions 四节 include）+ 最近一条 settlement（`task_settlements` seq 最大）。

