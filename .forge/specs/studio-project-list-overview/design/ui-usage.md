# UI 落地手册：概览页与右栏项目配置

```yaml
spec: studio-project-list-overview
prototype: ../forge-studio/design/prototype/studio-v4.html
contract: ../forge-studio/design/project-management.md
shared: ../studio-shell-common/design/ui-usage.md §0（翻译规则 / 令牌→GPUI / 组件映射 / 行为规则，本文不重复）
depends: studio-shell-common（壳、项目切换、面包屑、公共弹窗）
```

> 原型锚点（函数名 / CSS 选择器）只用于打开源码对照事实；实现按 shell-common 手册 §0.C 找 gpui-kit 落点，按 §0.A/B 换算 px / hex。

## 1. 概览页（`renderProjectOverview`，三栏 `.wb-body` = 224 / 1fr / 310）

### 1.1 左树 `.wb-rail`
所有项目页共用，正本在 shell-common 手册 §4（三区结构、三级树、缩进与树线、每批 5 个、未完成在前、折叠保持、行点击发 NavTarget）；本页只承接第一区「概览」行的高亮态与「Bug 台账」计数。

### 1.2 中画布 `.wb-canvas`
- padding 14×16，区块间距 12，背景 `--bg-app`，纵向滚动。区块顺序与条件：

| # | 区块 | 显示条件 | 卡头 `.card-head` |
|---|---|---|---|
| ① | `.kpi-strip` | 总是 | 无卡头 |
| ② | `.card.dec-card` 待裁决 | 有待裁决 | 「● 待裁决 (N)」琥珀点；卡头琥珀底、卡边 `--amber-bd` |
| ③ | `.card` 进行中 | 总是 | 「进行中」+ 右侧 `.seg` 四分段 |
| ④ | `.card` 规格进度 | 总是 | 「规格进度」(按里程碑筛选时 `· M3`) + `.sub` 「N 份」 |
| ⑤ | `.card` 待修复 Bug | 总是 | 「待修复 Bug」+ `.btn.xs`「全部 (N) ›」 |

**① KPI**（`.kpi-strip` 五等分网格，间距 8；`.kpi` padding 8×11、边 `--bd-1`、圆角 7、白底、左对齐纵向：`small 11px --tx-3` 标签 + `strong 等宽 600 15.5px`；hover 边 `--bd-2`；有非健康项时 `amber / red` 类给数字染色，否则 `green`）

| 格 | 标签 | 值 | 点击 | tooltip |
|---|---|---|---|---|
| 1 | 待裁决 | 待裁决总数（琥珀/绿） | 滚动到 ② | 点击定位到下方「待裁决」区 |
| 2 | 待验收规格 | `awaiting_acceptance` 规格数（非零琥珀） | 清里程碑筛选回概览 | 点击查看全部规格进度 |
| 3 | AC 达标 | `met/total`（绿） | 打开第一条 Roadmap 透视 | 点击打开 Roadmap 透视，逐条查看 AC |
| 4 | 未闭环 Bug | open 数（非零红） | 跳 Bug 台账 | 点击打开 Bug 台账 |
| 5 | 正在执行的任务 | `运行中/槽位` | 滚动到 ③ | 点击定位到下方「进行中」区 |

筛选态（KPI 作为筛选器时）`active`：边框 `--bd-2`、数字下浅灰下划线（offset 4px），**不加黑边**。

**② 待裁决**（`.dec-row`：上下 padding 9、左右 14、下边线；左 `.dec-body`：`.dec-title` = 琥珀 pill 阶段 + 标题 600 12.5px，`.dec-desc` 12px `--tx-2` 行高 1.45，`.dec-refs` 一排 `.chip-file`「⌁ 文件名」；右 `.dec-actions` 按钮组）。动作：核对 AC → 进该 Spec 的 AC 证据视图；验收通过 / 打回 / 批准派生修复卡 / 转中断 → 调对应内核边，成功后 toast。参考文件 chip → 文档序列弹窗（序列 = 该裁决项全部参考文件，元信息「裁决项 dec-id · 标题」）。

**③ 进行中**（`.seg` 分段：`工人 (n/槽位)` `尝试 (n)` `时间线` `审计`，默认「工人」；正文 `.list-cap` + `.pager`）
- 工人行 `.dense-row`：`strong` = `任务标识(等宽) + 标题`，`small` = `专家 · 会话号 · 开始时间`；右侧状态 pill；点击 → 右栏切到该工人详情。
- 尝试行：`att-id(等宽) + 任务` / `专家 · 时间 · 结果` / 状态 pill；有工人时点击同上。
- 时间线行：事件文案 / `stream=…`(等宽) / 右侧时间等宽。
- 审计行：`动作(等宽) + 对象` / 操作者 / 右侧时间。
- `.dense-row`：网格 `1fr auto auto`，padding 9×14，下边线，hover `#fafbfc`，selected `--bg-active`。空态：工人分段无工人时「空闲」；尝试 / 时间线 / 审计分段空列表不渲染空态行（时间线 / 审计读面未落地前显示「暂无数据」）。

**④ 规格进度**：按里程碑筛选后未完成在前、分页；行 `.dense-row`：`slug(等宽) + 标题` / `路线图 › 里程碑 或 独立 Spec · 完成/总 任务 · 欠账 N` / 右侧 `.mini-bar`（58×5 绿条）+ `met/total AC`(等宽 11.5) + 状态 pill（可点 → 流转弹窗）。行点击进 Spec 详情。

**⑤ 待修复 Bug**：open Bug 前 3 条：`BUG-xx(等宽) + 摘要` / `首发任务 · 报告人 · 前序 X` / 右侧错误类型 pill + 状态 pill；行点击开 Bug 详情弹窗；无则「无待修复 Bug」。

### 1.3 右栏 `.wb-inspector`（`renderOverviewInspector`）
- 宽 310，白底，左边线，padding 12，纵向滚动。两种态：
- **工人态**（选中了工人）：`.ins-head` = 「dispatch_events · 专家」+ `× 关闭`；`.ins-box` 键值：状态 / 任务 / 会话号 / 开始时间（数据：调度运行态）；第二个 `.ins-box`「事件流」：`.trace-row` 列表（`工具名(等宽) + 时间` / `stream=…` / `.trace-detail` 等宽 11px 灰底块），数据：该工人尝试的 dispatch 事件流。
- **默认态 = 项目配置（只读）**（`renderProjectConfigCard`）：`.ins-head` 项目名（无 pill）；五张 `.ins-box`：
  1. **产物目录**：`.kv` 行（label `--tx-3` / 值等宽右对齐 `.cfg-path` 最长 170 省略）：文档根 `.forge/`、规格 `.forge/specs/`、ADR `.forge/adr/`、探针 `.forge/probes/`、Spike `.forge/spikes/`、圆桌纪要 `.forge/roundtables/`、临时区 `.forge/tmp/`、Worktree `.forge/worktrees/`、知识库 `.knowledge/`、Lint `lints/`。数据：`forge_dirs` 注册表解析。
  2. **项目专家**：卡头右显示来源目录（宿主落点，如 `.claude/agents/`）。
  3. **项目技能**：来源 `.agents/skills/`（按宿主）。
  4. **MCP 服务**：来源 `.mcp.json`（按宿主）。
  5. **Hook**：置最下，只列「类型 + 名称」。
  - 2–4 条目行 `.cfg-row`：`名称 | 描述`，描述单行省略（`.cfg-desc` 11.5px `--tx-3` 右对齐），tooltip 全文；hover `--bg-hover`。
  - 空列表文案：暂无项目专家 / 暂无项目技能 / 未配置 MCP / 未托管 Hook；项目无三宿主产物时四卡显示「未识别到支持的宿主应用」。
  - 宿主应用按项目目录下已有产物识别（`.claude` `.codex` `.agents`），落点表以 `host-descriptions` 为单源；只支持三宿主，已裁决不做 DSH（无三宿主产物时四卡显示「未识别到支持的宿主应用」）。
  - 点击任一条目 → **宿主条目详情弹窗**（`openHostItemDialog`，`wide` 800px 两列元信息）：头部 `名称 + pill「宿主 · 类别」+ ×`；元信息：名称 / 类型 / 文件（完整路径）；正文「说明」markdown；无 footer。

## 2. 响应式
- 主区宽 < 1120：右栏隐藏，左树收至 200，KPI 五格变三列，图表网格变单列。

## 3. 数据缺口（开工前确认，正文见 project-management.md §5）
- 待裁决聚合读面、已登记项目读面、DSH 落点核对。
- 「进行中」的时间线 / 审计分段：无内核读面，未落地前显示空态。
