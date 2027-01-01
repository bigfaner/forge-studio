# Studio 壳与公共组件

档位：ui / function / internal-api / chore（任务档位须为其子集）

落地手册：[design/ui-usage.md](design/ui-usage.md)（§0 翻译规则 / 令牌→GPUI / 组件映射 / 行为规则为五份 Studio 手册共用；§1 壳、§2 项目切换与面包屑、§3 公共弹窗、§4 左树、§5 连线画布与悬浮高亮、§6 架构落点）；契约：[../forge-studio/design/project-management.md](../forge-studio/design/project-management.md)。

走查约定（五份 Studio spec 共用）：窗口 1600 宽（harness 逐场景尺寸）；夹具经生产写径构造于临时库（create_spec / add_tasks / record_bug / 状态流转），页面经真实读面装配，不手工灌视图模型；悬浮态每页至少一张「悬浮锚点态」截图。读面口径：各 spec AC 中的 `query_* / list_* / forge_dirs` 指 forge-mcp 工具背后的领域内核服务函数，forge-ui 直调内核，不经 MCP 层。

## Goals

1. G1 主题与公共组件
   - AC: 注册 Studio 主题替换现有「Studio V2 Light」（不并存）：令牌表 22 个颜色映射到 ThemeColor 字段，radius 7 / radius_lg 10，font_size 13px，中文字体族含 `Microsoft YaHei UI`，等宽 `ui-monospace / Consolas`；例外色（TYPE_PALETTE、四态色对、状态三色）收在 `theme.rs` 常量模块，页面模块不写裸 hex（ui）
   - AC: 主题注册后逐组件截图核对：Button（primary / ghost / danger / success / warning）、Tag 四色、Input、Dialog、TabBar、Pagination、Tooltip 各一张，取色与原型一致（ui）
   - AC: 悬浮提示一律走 gpui-kit `Tooltip`，墨底白字 12px，不出现原生气泡；hover 用 `--bg-hover` 或 `--bd-2`，不用黑描边（ui）
   - AC: 排序 helper（`common::sort`，不依赖内核）：接收秩值，同级未完成在前（秩 0 待评审 / 待验收 / 阻塞 / 待修复 → 1 进行中 / 无法复现 → 2 待开始 / 草稿 → 3 已完成 / 已修复 / 已关闭 / 已废弃），同级保持原序；字符串 / 枚举 → 秩的映射由各页提供（function）
   - AC: 分页窗口 helper：给定 total / page / size=10 返回 offset、总页数、首末页标记，边界（0 条、恰好整页、超界 page）有单测（function）
   - AC: 列表分页组件：容器最大高 392px 内滚动（`DataTable` 例外 460px，表头固定），多页时底部「第 i / n 页」+ `Pagination`（首末禁用），单页不渲染分页；计数放卡头右上（ui）
2. G2 应用壳
   - AC: 顶栏高 42：品牌、项目切换、面包屑、「命令面板」按钮 + `Kbd` ⌘K（按钮保留无动作，命令面板不在范围）（ui）
   - AC: 图标栏 `Sidebar` 折叠态宽 48（已裁决接受与原型 52 的偏差）：项目管理（琥珀 `Badge` 计数 = 全部项目待裁决之和）、分隔、专家团、技能清单、Hook、MCP、知识库，底部设置；`.nav-btn` 36×36、图标 17px（ui）
   - AC: 状态栏 `StatusBar` 高 24：左「待裁决 N」（非零琥珀，点击回概览）、「N 个工人运行中 · M 槽位」；右 `forge.db`、`⌘K 命令面板`（ui）
   - AC: 壳级计数（徽标 / 状态栏 / 项目切换行）读模型 `shell_status` 仅在写径失效后重读一次，无定时器、无周期刷新；集成断言：挂壳静置 5 s 计数不变，一次规格流转后重读恰 +1（ui/internal-api）
3. G3 项目切换与面包屑
   - AC: 项目切换弹层 324px（`Popover`）：每项目一行名称、描述、待裁决（琥珀）/ Bug（红）/ 运行中徽标，当前项目高亮，点击切换，点外部关闭（ui）
   - AC: 项目切换的清单来自已登记项目的读面；读面未落地前枚举 project.runtime_dir 下已有项目（internal-api）
   - AC: 项目切换后：清空已挂载视图、重置各页 state、面包屑回「概览」（ui）
   - AC: 面包屑序列生成（`common` 纯函数）：导航栈 → 节点序列（概览 / 路线图 slug / 里程碑 / Bug 台账 / spec，独立 Spec 显示「独立 Spec」，文档末级追加文件名），非末级可点（function）
   - AC: 面包屑 `Breadcrumb` 渲染：当前项 600 字重，slug / 文件名等宽，单级最长 180 / 220px 省略，点击回跳（ui）
4. G4 公共弹窗
   - AC: 文档序列弹窗布局与翻页：`Dialog` 宽 1200（上限 94vw），高随内容上限 80vh 超出滚动，翻页不改宽；头部文档名 + N/M + 上一个 / 下一个（首末禁用，单文件不显示）+ ×；←/→ 键盘翻页（ui）
   - AC: 文档序列弹窗元信息块：路径（可点 → 经可注入的 opener 发出「打开所属文件夹」请求，UI 档只验点击后请求状态正确，裁决 23）、类型 / 更新 / 大小、关联 AC 与任务或裁决项（ui）
   - AC: 文档序列弹窗内容：markdown 限宽 860 居中；图片 `Image::from_bytes` + `img` 按宽自适应、高 ≤ 80vh − 190px，点击 1:1 后内滚动，解码失败显示「截图文件未找到 + 路径」占位；翻页复用同一 Markdown 实体，已解码图片按路径 LRU 缓存 ≤ 32（ui）
   - AC: 文档序列弹窗底部 chip 列表：多文件时每文件一枚，当前项墨色边，点击直达（ui）
   - AC: 节点详情弹窗两型：`stacked` 宽 690 单列（键列 68px，值不折行）、`wide` 宽 800 两列；只读无 footer，有「进入…」动作时 footer 只放该动作（ui）
   - AC: 修订记录卡（透视 / 里程碑 / 规格详情复用）：from → to 状态 pill、复核 verdict、操作者、备注、时间（ui）
   - AC: 状态流转弹窗渲染：`Dialog` 宽 460，「审核证据核验」检查项（通过绿 / 未过琥珀）+ 参考文档 chip（→ 文档序列弹窗）；「可选目标状态」`Radio` 单选卡（当前 → 目标、可切换 / 须填说明 / 不满足前置条件 pill、边说明、禁用边内联阻断原因）；必填理由 `Textarea` 高 64；footer 取消 + 确认切换（无选中 / 禁用 / 理由为空时禁用）（ui）
   - AC: 状态流转写径守卫：人专边与必填理由边在真实临时库上按内核规则拒收，返回 typed 错误码且零落库；合法边落库并写审计（internal-api）
5. G5 左树（项目上下文栏，所有项目页共用）
   - AC: 宽 224，三区（概览 / Bug 台账 计数行、Roadmap → 里程碑 → Spec 三级树、独立 Spec），缩进 6/20/62、树线 13/47px，状态点与 AC 计数，折叠状态会话内保持（ui）
   - AC: 同级未完成在前；子节点每批 5 个、「展开更多（还有 n 项）」点一次全展开（ui）
   - AC: 数据经 forge-spec 内核读面：list_roadmaps、里程碑、list_specs 及其归属（internal-api）
   - AC: 行点击发出 `NavTarget`（Roadmap / Milestone / SpecDetail / Overview / Ledger），不在树内直接挂载页面（ui）
6. G6 连线画布与悬浮高亮（透视 / 里程碑 / 规格详情共用）
   - AC: 连线画布元素：节点卡（圆角 8、边 `--bd-2`）+ `canvas` 三次贝塞尔连线（控制点取中点垂直切线，箭头小三角）；只跨卡片画线，两端尺寸为 0 的边不画；默认 `#cbd5e1` 1.3px（ui）
   - AC: 悬浮高亮纯函数（`common::highlight`，不依赖 gpui）：输入边列表 + 悬浮锚点 + 亲缘父链，输出每条边颜色类与每个节点态——上游闭包 / 下游闭包 / 兄弟仅在悬浮子节点时扩展 / 亲缘只向上 / 其余 dim；单测覆盖四类用例（function）
   - AC: 四态渲染：`hl #93c5fd/#f8fbff`、`hl-pass #86efac/#f6fef9`、`hl-wait #fcd34d/#fffdf5`、`hl-block #fca5a5/#fff8f8`；上游边按来源状态 `#4ade80 / #f87171 / #fbbf24` 1.4，下游与兄弟边 `#93c5fd` 1.4，其余 `#e5e7eb` 1；dim 节点 .22、AC 行 .3（ui）
   - AC: 悬浮不走画布命中：节点 `on_mouse_enter/on_mouse_leave` 写页面 state → 纯函数派生 → `cx.notify()` 整块重绘；卡片级 mouseenter 只在事件目标是卡片本身时处理（ui）
   - AC: DAG 分层纯函数（`common::graph`）：依赖最长路径分层、同层按前置顺序排；端点错开 26px、终点抬高 7px 的几何计算有单测（function）
   - AC: `highlight` 为邻接表 BFS，单次 O(V+E)；1000 节点 / 2000 边图单次调用 < 1 ms（release），锚点与边集版本未变时复用上次结果（function）
   - AC: 节点列窗口：透视任务列 / Spec 列、DAG、泳道默认渲染前 20 个节点，超出「展开更多」逐批放量，首帧渲染节点数与总量无关（走查 scale 场景取证）（ui）
7. G7 导航与架构
   - AC: `NavTarget` 枚举（Overview / Roadmap{slug} / Milestone{roadmap, id} / SpecDetail{slug, view} / Ledger + 既有 Selection）；`PageSeed` 携带 payload；Studio 根持有导航栈并驱动面包屑；页面模块之间零依赖（function）
   - AC: `PageId` / `PAGES` 改为可迭代注册表；项目管理组「一个图标入口 → 多个子页」的 `PageMeta` 归属字段；注册表测试随扩（function）
   - AC: 目录落位：`common/`（widgets / pager / sort / crumbs / highlight / graph / charts / dialogs / wire）只依赖 gpui-kit；`pages/project/{overview, roadmap_xray, spec_detail, ledger}` 只依赖 `common/` 与领域内核读面；现有 `widgets.rs` 迁入 `common/`（chore）
   - AC: 组件按 design/components.md 分层落位：L1 直接复用 gpui-kit 清单、L2 自研原子、L3 公共复合、L4 页面区块、纯函数五模块；页面只组合 L3 / L4，颜色只出自 theme.rs，状态词映射只在 StatusPill 与 sort 两处；走查用 ElementId 按 components.md §8 命名（ui）
   - AC: forge-ui 新增内部依赖边 forge-spec / forge-task / forge-dispatch / forge-agents / forge-infra，开工前在 `lints` 的 `internal_allowed()` 登记（chore）
   - AC: forge-ui `diagrams` 缓存值升为 `Arc<Image>`，命中路径零字节拷贝、不新建 Image（两次渲染返回同一 Arc）；单测覆盖（chore）
   - AC: forge-ui 结构守卫（借鉴 dsh-forge 第二轮 N-2/N-3/N-4/N-5）：源码零定时器、零周期刷新（grep 无 Timer / interval / sleep 循环），启动期不做任何派生预计算，首屏按需读；结构守卫进质量门（chore）
8. G8 走查夹具
   - AC: 走查夹具库：经 create_spec / add_tasks / record_bug（含 recurrence_of）/ 状态流转写径在临时库构造五份 spec 所需数据（多 Roadmap / 里程碑 / 模块 AC、多 Goal 多 AC、任务链与修复卡、20+ 错误类型、复发链、证据文件含截图），不手工种行、不设测试开关（internal-api）
9. G9 走查
   - AC: 按下方「区块清单」逐行验收（含壳三区、侧栏折叠、项目切换与切换后重置、两类弹窗各态、左树、连线悬浮态、逐组件取色）：每行有一张 1600 宽走查截图且与原型一致；偏差项记录并修复后复验（ui）

## 区块清单（验收逐行打勾，每行一张截图）

| 区块 | 手册节 | 截图场景 |
|---|---|---|
| 顶栏 | §1 | shell-topbar |
| 图标栏（展开 / 折叠） | §1 | shell-rail / shell-rail-collapsed |
| 状态栏 | §1 | shell-statusbar |
| 项目切换弹层 / 切换后概览重置 | §2.1 | shell-proj-pop / shell-proj-switched |
| 面包屑（概览 / 透视 / 里程碑 / spec / 文档末级） | §2.3 | shell-crumbs-* |
| 文档序列弹窗（首页 / 末页 / 单文件 / 图片 1:1 / 解码失败） | §3.1 | shell-doc-* |
| 状态流转弹窗（禁用 / 可提交 / 必填理由） | §3.2 | shell-transition-* |
| 节点详情弹窗两型 | §3.4 | shell-node-stacked / shell-node-wide |
| 左树三区 / 展开更多 / 折叠保持 | §4 | shell-tree / shell-tree-more / shell-tree-collapsed |
| 连线画布悬浮态 | §5 | shell-wire-hover |
| 逐组件取色 | §0.B | shell-theme-* |
