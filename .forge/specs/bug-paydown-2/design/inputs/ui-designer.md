# bug-paydown-2 · UI 设计方案（逐 AC）

> 基准：`.forge/specs/forge-studio/design/ui-design.md`（总设计）+ 现状源码逐位核对（overview.rs、shell.rs、integration_page.rs、project_list.rs）。全部复用既有组件，不新造。

## G3-AC1 概览页读面失败兜底态

### 现状（源码依据）

六处读装配 `.ok()` 后把失败折成空数据：

- `overview.rs` reload_overview（KPI + 首条路线图）、reload_workers、reload_attempts、reload_timeline、reload_audit、reload_specs、reload_bugs、reload_worker_detail（bug 记录的 394/516/534/614/641/688 各点）
- 仅待裁决面已有 `decisions_failure: Option<LoadFailure>`（overview.rs:263），但**尚未接入渲染**，需一并落地

### 失败态形态（复用 milestone.rs:1014-1029 的三态互斥范式）

每个读面区块（KPI 格 / 待裁决卡 / 进行中各分段 / 规格进度卡 / Bug 卡 / 右栏）统一三态互斥：**装配中（Skeleton）→ 已加载（数据）→ 读失败（兜底态）**。

失败态结构（区块体内一行）：

```text
[红点字形]  读取失败，请重试   [重试]
```

- 红点：`dot_color(DOT_RED)` 圆点 7px（状态词汇表 §5「红点=失败」；这是与空态区分的关键字形）
- 文案：`读取失败，请重试`，12px `muted_foreground`（与 milestone.rs 逐字一致）
- 重试按钮：`Button::xsmall().outline().label("重试")`，id 前缀 `ov-retry-{face}`，点击 = 清 failure 标记 + 重调该读面的 reload 函数（milestone.rs:1000-1011 同款闭包）
- 元素加 `.test_support()`（id：`ov-failure-{face}`），供走查断言兜底态出现

### 空态与失败态的区分

| | 空态 | 失败态 |
|---|---|---|
| 组件 | gpui-kit `Empty`（经 `common/widgets/empty.rs` 的 `empty_state`） | 手组一行：红点 + 文案 + 重试按钮 |
| 字形 | 无红点 | 红点 |
| 动作 | 引导动词（去创建） | 重试 |
| 文案 | 「还没有…」句式 | 恒为「读取失败，请重试」 |

空态文案维持现状不改（本 spec 只补失败态）。

### 各读面落位与重试出口

| 读面 | 失败态落位 | 重试出口（既有函数） |
|---|---|---|
| KPI（overview_summary） | KPI 格内 | `reload_overview` |
| 待裁决 | 待裁决卡体内（替换空行集） | `reload_decisions`（failure 分支已有） |
| 进行中·工人/尝试/时间线/审计 | 进行中卡对应分段体内 | `reload_workers / reload_attempts / reload_timeline / reload_audit` |
| 规格进度 | 规格进度卡体内 | `reload_specs` |
| Bug | Bug 卡体内 | `reload_bugs` |
| 右栏工人态 | 右栏详情区 | `reload_worker_detail` |
| 右栏项目配置 | 右栏默认态 | `reload_config` |

实现口径：六处 `.ok()` 改为 `match`，Err 时存 `Option<LoadFailure>` 字段（沿用 `decisions_failure` 命名法：`kpi_failure`、`workers_failure`…）；`LoadFailure` 的 typed code 不直接上界面（界面文案恒定，code 走 stderr 诊断 sink——与 studio_read.rs 组装根口径一致）。

## G3-AC2 待裁决写径后台化：进行中态与 toast

### 交互形态

- 五个写动作（验收通过 / 打回 / 派生修复卡 / 转中断 / 规格流转）全部进 `cx.spawn`；UI 线程零落盘、零事务（forge-ui/AGENTS.md「写」条款）。
- **进行中状态**：`OverviewPage` 增 `decision_inflight: Option<DecisionActionKey>`（键 = 动作 stem + item.key / slug）。该行动作组内所有按钮置 `.disabled(true)`，主动作按钮 label 前加转圈字形「⟳」（gpui-kit Icon spinner，状态词汇表「转圈=工作中」）；其余行的按钮不受影响（允许并行处理不同裁决项；同一行禁用全部防重复提交）。
- 打回 / 流转弹窗（`TransitionDialogData.on_confirm`）：确认后**立即关窗**，写径入后台 Task，来源行的按钮进禁用态——不弹第二个「进行中」对话框（原则 1：健康过程不占地方）。
- **toast 回流**（复用 `window.push_notification(Notification::…)`，与现状同 API）：
  - 成功：`已验收通过 {title}` / `已打回 {slug}` / `已派生修复卡 {local_id}` / `已转中断 {title}` / `已流转 {slug} → {目标态}`（文案与现状逐字一致）
  - 失败：`{动作名}失败：[code] detail`（studio_read.rs:129 写径契约 `[code] detail`）
  - 成功后 `after_decision_write` 失效链不变（壳计数 + 待裁决行 + KPI 重读）

### 状态词汇

禁用态按钮：中性灰 + 转圈，不染色；失败 toast 用 Notification::error（红），成功用 success（绿）——与现状词汇一致。

## G4 三项界面小修

### G4-1 安装对话框「取消」（integration_page.rs:742）

- 形态不变：`DialogFooter` + 左「取消」（small ghost）+ 右「执行安装/卸载 (N)」（primary small），与专家团页、技能页已改的 common footer 逐位一致。
- 行为契约：点「取消」= 关闭对话框 + `cancel_confirm` 清 pending 态；**无 toast、无写径**。实现须走已验证可关闭的点击通路（bug 记录指出 `DialogClose` 包装层点击可疑——落实现时以 Esc 同效的关闭回调为准），设计侧只锁行为：**取消必须关闭且无副作用**。

### G4-2 项目切换弹层行（shell.rs:851-936，project_list.rs ProjectRow）

- `ProjectRow` 增 `path: String` 字段；`studio_read::list_projects`（:791-803）从 summary 的工作目录填充（注释已注明「键 / 名称 / 主工作区」三字段可得）。
- 行结构（两行左列 + 右 pills 不动）：
  - **首行：项目名称**（`row.title`，非空时；title 为空回退 `row.key`）——等宽 SEMIBOLD 12.5px，text_ellipsis（维持现状样式）
  - **次行：工作目录路径**（`row.path`）——11px `muted_foreground`，等宽字体，text_ellipsis + whitespace_nowrap
  - 次行恒渲染（path 空时显示 `—`），不再用 `when(!title.is_empty())` 条件挂第二行
- pills（待裁决/清空/Bug/⟳）落位、active 高亮、点击切换关闭弹层：逐位不变。

### G4-3 侧栏待裁决徽标裁切（shell.rs:608-618、:724、:1011）

- **展开侧栏**（`SidebarMenuItem.suffix(nav_badge)`）：菜单行右缘为徽标预留空间——suffix 容器加右内边距（徽标右缘距菜单行边界 ≥ 6px）；`nav_badge` 保持 `count/max(99)/small/DOT_AMBER`，两位数与 99+ 时徽标宽度自适应、不缩字、不裁切。
- **折叠图标栏**（`render_rail_button`）：徽标绝对定位由 `right(px(-2.))` 改为收纳在栏内（右缘不出 48px 栏边界，建议 `right(px(2.))` 且按钮容器不裁溢出）；徽标圆点形态保持 small，两位数时向左扩展不向下挤图标。
- 走查断言（spec AC）：以徽标 bounds 宽度断言覆盖展开态与折叠态两位数形态。

## 复用清单（零新造组件）

| 需求 | 复用 |
|---|---|
| 失败兜底态 | milestone.rs 三态互斥范式 + `dot_color(DOT_RED)` + gpui-kit Button（outline/xsmall） |
| 空态 | `common/widgets/empty.rs::empty_state`（现状，不动） |
| 装配中态 | gpui-kit Skeleton（现状 KPI 已用） |
| toast | `window.push_notification(Notification::success/error)` |
| 流转弹窗 | `common/wire.rs` TransitionDialogData/State（现状，仅确认回调改异步） |
| 项目行 pills | `pill_preset(PillVariant::…)`（现状，不动） |
| 徽标 | gpui-kit `Badge`（现状，只调定位/内边距） |
| 对话框 footer | gpui-kit `DialogFooter` + `DialogClose` + `DialogAction`（现状） |
