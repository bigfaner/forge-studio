# UI 落地手册：读面接入切换（G4）

```yaml
spec: studio-read-faces
scope: 仅覆盖三处数据源切换后的画面差异与对应走查场景；不新增任何布局、尺寸、组件
audience: 实现 G4 切换（chore + ui）的 agent
consumers: ../studio-shell-common/design/ui-usage.md、../studio-project-list-overview/design/ui-usage.md（正本，本文只引用节号）
shared: ../studio-shell-common/design/ui-usage.md §0.A（CSS → GPUI 翻译规则）、§0.B（令牌）、§0.C（组件映射）、§0.D（行为规则）；组件分层与 id 约定见 ../studio-shell-common/design/components.md（§7 分层、§8 ElementId）
```

## 1. 范围声明

本手册只覆盖读面落地后的**三处数据源切换**（spec G4：forge-ui 壳徽标 / 项目切换 / 概览「时间线 / 审计」分段改走正式读面，过渡口径删除）。三处的布局、尺寸、组件选型、染色与交互行为一律以消费方正本为准，本文不复述、不复制：

- 壳图标栏徽标与状态栏：shell-common 手册 §1（图标栏 / 状态栏行）+ §0.C `.nav-btn` / `.nav-badge` 行。
- 项目切换弹层：shell-common 手册 §2.1（正本：每项结构、三 pill 形态、active 行为、宽 324）。
- 概览「进行中」四分段与 `.dense-row` / `.list-cap` / `.pager`：overview 手册 §1.2 ③ + shell-common §0.C `.dense-row` / `.list-cap` / `.pager` 行。

切换只改**数据来源**，不改形态——原型锚点、组件落点、像素值逐位沿用正本，无任何视觉变更。

## 2. 三处切换后的画面差异

### 2.1 壳图标栏「项目管理」徽标 + 状态栏「待裁决 N」

- 数据源：`pending_decision_counts(&[project_key])`（forge-dispatch），壳层对全项目**求和**，替代旧「分项查询再求和」的过渡口径。
- 显示形态不变：`Badge::new().count(n).max(99).color(rgb(0xd97706))`（正本 §0.C）。
- 顶栏状态栏「待裁决 N」（`.sb-btn`，非零琥珀底）**与徽标同源同值**——同一份 `pending_decision_counts` 求和，两处不得各自查询。
- 集合不变式：求和值与 `pending_decisions(project_key)` 逐项目返回的事项条数一致（G1 计数投影保证）。

### 2.2 项目切换弹层每行三类计数

- 项目清单：`list_projects()`（forge-project，读 `projects` 表），替代枚举 `project.runtime_dir` 的过渡口径；行数 = 已登记项目数。
- 每行右侧三 pill（形态见正本 §2.1）：`N 待裁决` 琥珀、`N Bug` 红（仅非零）、`N ⟳` 运行中（仅非零）——三类计数改读 `list_projects()` 附带计数（待裁决 = `pending_decision_counts` 投影、运行中工人 = forge-task `task_stats`），替代枚举目录后的分项查询。
- **Bug 计数在 bug 内核落地前显示 0 并标灰**：来源不可用，不渲染红色 pill（0 非零即不渲染，与正本「仅非零」规则一致）；计数旁以 `--tx-4` 灰字标注「来源不可用」（见 §4）。bug 内核落地后改为真实计数，标注移除。

### 2.3 概览「进行中」：时间线 / 审计分段由空态变有数据态

- 数据源：`list_timeline(project_key, &TimelineFilter, offset, limit)` 与 `list_audit(project_key, offset, limit)`（forge-dispatch），分页由内核承担，页面走 `ListCap` / `Pager`（正本 shell-common §0.C `.list-cap` / `.pager` 行；offset/limit 每页 10、容器 392 内滚动，§0.D）。
- 行结构沿用正本 overview §1.2 ③：
  - 时间线行：事件文案 / `stream=…`（等宽）/ 右侧时间等宽；
  - 审计行：`动作(等宽) + 对象` / 操作者 / 右侧时间；
  - 排序按内核 `(created_at DESC, id DESC)` 直接渲染，页面不重排。
- 「尝试」「工人」两分段不改（本 spec 不涉及）。
- 旧空态文案「暂无数据」仅在读面失败兜底时保留（见 §4），正常有数据态不再出现。

## 3. 走查场景表

与消费方 test-strategy §4 同口径（窗口 1600×900、`--release` 收口取证、Anchor 只按 ElementId 定位，id 形式见 components.md §8）。以下场景是消费方同名场景在切换后的**唯一差异点**，其余期望逐位沿用消费方区块清单：

| 场景名 | 窗口 | 锚点（ElementId） | 期望（相对消费方同名场景的唯一差异） |
|---|---|---|---|
| shell-rail-collapsed | 1600×900 | `nav-projects`（SidebarMenuItem） | 琥珀徽标计数 = 夹具两项目 `pending_decision_counts` **求和值**（旧口径为分项求和，数值应一致，断言来源为聚合读面） |
| shell-statusbar | 1600×900 | `sb-decisions`（StatusBar 左侧） | 「待裁决 N」数值与徽标同源：ExpectState 断言两处读同一份求和 |
| shell-proj-pop | 1600×900 | `proj-switch` → `proj-pop` 行 | 每行三 pill 数值来自 `list_projects()` 附带计数；Bug 计数显示 0 + 灰色「来源不可用」标注（bug 内核落地后改为红 pill、标注移除） |
| overview-active-timeline | 1600×900 | `seg-active` 切时间线 + `row-timeline-{id}` | 分段**有数据行**（旧：空态文案）；行结构 / 排序 / 分页沿正本 §1.2 ③ |
| overview-active-audit | 1600×900 | `seg-active` 切审计 + `row-audit-{id}` | 同上：有数据行；时间线 / 审计均验证 `ListCap` + `Pager` 分页状态 |

场景名与消费方一致，属**增强**而非新增：overview 两场景即 overview spec test-strategy §4「读面落地后增强」所指场景；shell 三场景沿用 shell-common §4 同名场景，期望按本表差异点替换。

## 4. 空态 / 错误态

| 情形 | 表现 |
|---|---|
| 读面调用失败（时间线 / 审计拉取错误） | 分段正文保留正本空态形态：居中一行灰字 13px `--tx-3`、padding 14px（shell-common §0.D），文案「读取失败，请重试」+ 重试动作 |
| 计数来源不可用（bug 内核未落地） | 项目切换弹层行 Bug 计数显示 0，行内右侧 `--tx-4` 灰字标注「来源不可用」；不出现在待裁决 / 工人计数上（这两类来源已落地） |
| 徽标 / 状态栏读面失败 | 计数位回退显示 0（徽标 `count(0)` 不渲染、状态栏 `.sb-btn` 非零琥珀底不出现），不弹错误通知——与 §0.D 染色规则一致，红只用于失败 / Bug，此处不标红 |
| 时间线 / 审计过滤后空集 | 沿用 §0.D 空态形态，文案「暂无数据」 |
