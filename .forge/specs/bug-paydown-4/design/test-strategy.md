# bug-paydown-4 测试策略

> AC 编号回溯：query_spec 未提供稳定 AC 编号，本文以「G{goal}·{bug_id}」定位（每条 AC 括号内已带 bug_id 与验证方式），与 spec 目标/AC 列表一一对应。档位语义按 DELIVERY_TIER_MEANINGS：`function`=单元白盒、`internal-api`=集成灰盒、`ui`=走查黑盒、`chore`/`docs`=不设测试层，以质量门与逐条判据验证。

## 0. 总则

- 分层判据从装配位置出发：能在单元断言的不进集成，能在集成断言的不进走查。走查场景是最贵的层，只收端际联动与像素可观察面。
- 预算配比按三条判据自评：精确执行（改动面 = 执行面）、全量走查仅属回归面（Goal 7 收口、批次收口两处）、CI 门禁分层（lint/ast-grep/单元/集成进 `cargo gate`，走查只在结算与收口跑）。
- 替身位置：单元/集成替身全部在测试进程内经测试侧组合根注入（临时 FORGE_HOME、慢读注入、注入失败夹具）；走查起真实窗口、临时 FORGE_HOME（隔离）或预置库（`FORGE_VISUAL_PRESEEDED_HOME`），替身只在进程外（夹具文件系统），正式装配组合根零测试痕迹。
- 每条走查 AC 的断言锚必须可红：元素在场 / bounds 关系 / 像素探针 / 文本等于词表值，不接受「截图即证据」。

## 1. function 单元层（白盒，进程内替身）

| 条目 | 测什么 | 夹具/替身 | 断言 |
|---|---|---|---|
| G3·common 词表 status_label | 规格七态、任务八态、里程碑态全枚举 → 中文 | 纯函数，无替身 | 遍历全部枚举值，输出 = 词表期望值；无缺臂（穷尽 match） |
| G3·内核类型页面侧 From 映射 | 内核状态 → 显示枚举 | 纯函数 | 每内核变体映射正确、无 Default 兜底吞变体 |
| G3·b8c74d6c 映射函数 | 标识（uuid → 标题领头/次要）、时间（本地短格式）、事件名、报告人 | 纯函数 + 合成输入 | 全分支覆盖：有标题/无标题、ISO/本地、已知/未知事件名 |
| G5·2a58f834 选项构造 | Hooks 下拉选项三种 matcher 情形 | 纯函数 | 有 matcher / 空 matcher（→「任意」）/ 多 matcher：文案 = `事件名 · matcher · 命令摘要` |
| G5·ecd2aed1 折叠组件 | 前 N 条折叠 +「查看更多」展开回缩 | 组件单测（进程内组装） | 默认可见 = 5；展开后 > 5；再收起恢复；AC 数 ≤ 5 时无「查看更多」 |

单元层替身清单与 code-master 接口清单对应：以上均为纯函数或进程内组件，无外部依赖缝；若映射函数需要读配置，须由实现方案提供注入点，否则测试即构造字面输入。

## 2. internal-api 集成层（灰盒，测试进程内组装真实模块）

| 条目 | 测什么 | 夹具 | 断言 |
|---|---|---|---|
| G1·fa5ab96c 树实体同实例 | 导航前后 TreeRailState 为同一实例、`load_tree_rail` 调用数为 0 | 测试进程内组装 Studio 壳 + 两个页面模块，loader 打桩计数（进程内替身） | 前后 Arc/指针相同；loader 计数 = 初始 1 次，导航后不增 |
| G6·c40052ec 聚合口径 | 左树、KPI、各区块、导航徽标对同一夹具同数 | 预置合成库夹具（已知各状态条数） | 四个读面对同一字段计数值两两相等，且等于夹具真值 |
| G6·718923e7 壳计数 +1 | 写径失效后 loader 重读恰好 +1、不回归 | 进程内组装 + 写径触发器 + 计数桩 | 失效→重读计数恰 +1；二次失效同样 +1（既有 `shell_counts_invalidation` 保持全绿） |
| G6·37cf9712 核实 | bug 修订含库查询证据；库内有承接 AC + 修订则页面读面与库一致 | 真实库只读拷贝作夹具，按只读查询出证 | 两个分支按实际库况取其一落档：①读面=库（集成断言）②改判数据缺失 + 核实证据入修订；核实记录无条件在场 |
| G9·5af4afde③ 计数口径 | 左树与列表的 Bug 计数相等 | 同 c40052ec 夹具 | 两处读出相等；不等则文案旁注（断言旁注元素在场） |

## 3. chore 层（不设测试层，质量门 + 逐条判据）

| 条目 | 验证方式 |
|---|---|
| G3·lint 规则 | `ast-grep test` 正反例（拼内部值入文案 / Debug-Display 直渲 各一组正例报、负例不报）；已知漏报面登记 lints/README |
| G4·d7bdd03c 跨页 import 收口 | ast-grep scan 通过 + lint 规则 ignores 无死豁免（删条目后全量 scan 无新增命中） |
| G4·e5c4cdb3 结构守卫 | 泳道卡与连线卡引用同一 common 组件——代码断言（路径引用检查）或 lint，可红方式：拆回两组件即红 |
| G5·ecd2aed1 结构守卫 | 四列（Roadmap/Milestone/Spec/Task）引用同一折叠组件，同上 |
| G7·a0e7d7ca① hash 比对 | harness 自测：合成两次同字节图喂比对函数断言报 FAIL；另在重跑全量后核对 hash 报告为零 |
| G7·a0e7d7ca② 收敛等待 | harness 自测 settle 语义（恒真条件可红）+ 弹窗/弹层/toast 场景子集重跑无「装配中」图（看图项，见 §6） |
| G7·健康度核对 | harness 启动自检：场景数 = `scenario(` 总数、每目录新时间戳 PNG、每场景 ≥1 断言，不满足即红——红线在 harness 启动路径，走查全量复跑时自然验证 |
| G7·豁免清单清零 | 两次连续全量 failures.md 为空后删清单，判据=文件为空 |

## 4. ui 走查层：场景分配表

规则：到达页面一律真实点击入口（AGENTS.md 防假绿表）；拖拽类 AC 用 `Drag`/`DragBy` 步骤；悬停类须有默认态/悬停态两图对照。

### G1 装载与树
| AC | 场景 | 新建/扩展 | 断言锚 |
|---|---|---|---|
| G1·3afaeee2 | shell-startup-load | 扩展 | 启动后概览卡片非空态元素在场；真实点击切换项目 → 新项目数据元素入场 |
| G1·fa5ab96c（走查半） | shell-tree-stability | 新建 | 点树节点换页前后树根元素 bounds 一致 |

### G2 入口导航
| AC | 场景 | 新建/扩展 | 断言锚 |
|---|---|---|---|
| 616c1b8e | shell-proj-pop（扩展） | 扩展 | 徽标 bounds.right ≤ 导航行内容区右缘 |
| 3947a26c | shell-titlebar | 扩展 | 按钮元素不在场；⌘K 触发保留（键盘步骤后浮层在场） |
| 8932865f | shell-proj-pop | 扩展 | 零项行无「清空」文本 |
| cb54a52c | nav-breadcrumb | 扩展 | 选到任务后面包屑节点数 ≤ 4 |
| ea92ea48 | nav-spec-group | 扩展 | 分组间距 = 常规组距（bounds 差） |
| f2cd98fb | nav-milestone-row | 扩展 | 里程碑行无计数文本 |

### G3 人话
| AC | 场景 | 新建/扩展 | 断言锚 |
|---|---|---|---|
| 69d27e79 | spec-detail-capsule | 扩展 | 胶囊文本 = 词表值（页面侧再验词表接线） |
| bf1ec84c | dialog-title-row | 新建 | 胶囊 bounds.right < 关闭图标 bounds.left |
| b8c74d6c 接线 | ledger-readable / overview-readable / dialog-readable 抽查 | 各扩展一面 | 行首非 uuid（元素文本断言）；时间列不含 ISO 串 |

### G4 同对象同卡
| AC | 场景 | 新建/扩展 | 断言锚 |
|---|---|---|---|
| d7bdd03c 走查半 | roadmap-task-dialog | 扩展 | 点 Task 卡（真实点击）浮层在场；Spec 对话框补区块在场 |
| b734d33e | roadmap-dialog-title | 扩展 | 标题非 uuid；字段区块 ≥ 路线图卡集合 |
| 7ec1edb3 | milestone-dialog | 扩展 | 三区块在场 |
| e5c4cdb3 空泳道 | swimlane-empty | 新建 | 空泳道高度 = 头部一行 |
| 8ef28c91 | wire-card-line2 | 扩展 | 第二行不含 40 位十六进制（文本断言） |
| 1e74c812 | wire-ac-card | 扩展 | 无「暂无证据」文本；正文高度 ≤ 两行 |
| 6818d585 | wire-ordinal-align | 新建 | 编号与正文首行 top 差 < 1 逻辑像素 |
| 15f9ef2c | doc-dialog-frontmatter | 新建 | frontmatter-table 元素在场 |
| 13a2e4c5 | doc-dialog-mermaid | 扩展 | 像素探针命中非背景色 |

### G5 密度
| AC | 场景 | 新建/扩展 | 断言锚 |
|---|---|---|---|
| fa54b10e | xray-roadmap-select（扩展，既有失败收口） | 扩展 | Select 宽度 < 列宽 1/4；选项文本非 slug |
| ecd2aed1 | card-ac-collapse | 新建 | 默认可见 AC 行 = 5；点击后 > 5 |
| 1ab4d3f1 | artifacts-dir-rows | 新建 | 各行标签 bounds.left 相等；路径列不在场；悬停 tooltip 在场 |
| d87e4af5 | evidence-chip-order | 扩展 | 前序 chip 为 .png/.log/.md |
| 2a58f834 走查半 | hooks-select-options | 扩展 | 无「—」选项 |
| 71e262a5① | evidence-image | 扩展 | 打开 .png 后图片元素在场 |
| 71e262a5② | evidence-pager | 扩展 | 箭头 bounds 贴弹窗左右内缘；元数据字段非「—」 |

### G6 空态与数字
| AC | 场景 | 新建/扩展 | 断言锚 |
|---|---|---|---|
| ef765547 | milestone-ac-spec（既有失败收口） | 扩展 | SPEC 列非空；连线像素探针命中 |
| aafd04b2 | spec-dir-open | 扩展 | 点击裁决项 spec.md 后弹窗显示正文 |
| f80326dc | wire-canvas（既有失败收口） | 扩展 | 列窗口首帧 ≤ 上限、放量步长断言 + 连线色探针 |
| d174dbbe | spec-kpi-filter | 新建 | 点「阻塞」后仅 blocked 任务在场；连线探针命中 |
| 46270f16②③④ | empty-loading / empty-error / empty-filter | 新建×3 | 注入慢读 → 骨架在场、空态文本不在场；错误条+重试在场；清除筛选入口在场并可点 |
| c40052ec 页面半 | shell-count-consistency | 新建 | 等全部区块收敛后一条端际计数一致断言；翻页后首行文本变化 |
| 5429236f | overview-decision-write（既有失败收口，预置库） | 扩展 | 验收后行退场、其余行不动、toast 文案 |

### G8 流程可信
| AC | 场景 | 新建/扩展 | 断言锚 |
|---|---|---|---|
| 07bcfc2d① | skill-toggle-consistency | 扩展 | 切开关后列表/详情头/toast 三处状态文本一致 |
| 07bcfc2d② | skill-detail-header | 扩展 | 文案 bounds 与按钮 bounds 不相交 |
| 07bcfc2d③ 机械半 | skill-toggle-track | 扩展 | 轨道元素在场（可辨性→看图清单） |
| 07bcfc2d④⑤ | install-report / toast-copy | 扩展 | 报告行数 = 勾选 Agent 数；三类 toast 文案 |
| 3f321ada | import-dialog-error | 扩展 | 错误文案在场 +「导入」禁用；修正后恢复 |
| 186e62bc①② | spec-right-rail / spec-sticky-header | 新建×2 | slug 不在右栏；滚动后列头在视口 |
| 186e62bc③④ | doc-pager-fixed | 扩展 | 两页间箭头 bounds 相同；1:1 标识在场；toast 在场 |

### G9 图表与列表
| AC | 场景 | 新建/扩展 | 断言锚 |
|---|---|---|---|
| 5af4afde① | ledger-chart-labels | 新建 | 注册为可查询元素的标签 bounds 两两不相交 |
| 5af4afde② 机械半 | ledger-chart-tooltip | 扩展 | tooltip bounds 与柱顶数值 bounds 不相交 |
| 3f79fcde | hooks-copy-button | 扩展 | 复制按钮 bounds 在卡片内；tooltip 全文在场 |
| 60cf9ad2 | skill-mermaid | 扩展 | 探针命中非背景色；窄宽场景横向滚动断言 |
| 75354c4b | ledger-columns | 新建 | 表宽 = 内容区宽；两新列表头在场 |
| aa0e8a27 | ledger-pager | 扩展 | 页大小/翻页控件间距 < 常规间距 |
| f3752fa0 | ledger-top-gap | 新建 | 首统计卡 top 与内容区顶差 ≤ 常规内边距 |

### G10 拖宽
| AC | 场景 | 新建/扩展 | 断言锚 |
|---|---|---|---|
| 31457423 | dialog-drag-resize | 新建 | Drag/DragBy 后对话框 bounds 变化（共用壳一处覆盖各对话框类型参数化） |
| b0927c0f | nav-collapse-drag | 新建 | DragBy 后侧栏宽度变化 + 菜单文字在场 |
| b828d817 | tree-rail-drag | 新建 | 两栏 bounds 变化；跨页后宽度不变 |

### G7 收口类
| AC | 场景 | 验证 |
|---|---|---|
| c5140c35 | xray-* 16 场景 | 全量重跑 failures.md 无 xray-* |
| b7a49dcf | wire-canvas | 场景断言通过 |
| 57f8d045 | failures.md 对照 | 24 项逐条有处置（修/改场景并说明/登记），无新增 |
| 看图两条 | — | 见 §6 |

## 5. 共享场景分组与单卡复跑

| 共享场景 | 覆盖 AC | 分组理由 |
|---|---|---|
| shell-proj-pop | G2·616c1b8e + G2·8932865f + G1·3afaeee2（切换半） | 同一弹层一次装配 |
| wire-canvas | G6·f80326dc + G7·b7a49dcf | 同一画布，既有失败收口 |
| spec-kpi-filter | G6·d174dbbe + G9·5af4afde② 若同页 | 同页交互 |
| overview-decision-write | G6·5429236f + G8·toast（动作反馈半） | 同一写径端际 |
| xray-16 场景族 | G7·c5140c35 + 各透视页 AC 的挂靠点 | 一族一收口 |
| evidence-image + evidence-pager | G5·71e262a5 两条 | 同一对话框两次断言 |

单卡结算复跑：改动面只涉本卡场景时 `FORGE_VISUAL_ONLY=<场景名>`（`--profile walkthrough`），出图后按 §6 看图档执行；涉共享场景的多卡改动按改动面并集逐场景单跑，不跑全量。全量只在 Goal 7 收口、批次收口、送验收三处跑。

## 6. 人工目视清单（非产出者执行，六类：遮挡/裁切/对齐/可读/用色/结构）

| 项 | 判定要点 | 谁看 | 记录 |
|---|---|---|---|
| 每张 ui 卡结算看图（G7 AC） | 本卡全部截图逐张六类结论 | 非本卡产出者（read_image） | 结算 notes 六类逐图结论；主会话抽查首图 |
| 语义类「是否人话」（G3·b8c74d6c 页面半、G4·8ef28c91 可读性半） | 文案读起来是标题领头/时间短格式/事件中文 | 结算看图者 | notes 可读类结论 |
| G3·46270f16① 空态文案 | 一句现状 + 一句可点下一步 | 结算看图者 | notes 可读类结论 |
| G9·5af4afde② 柱色/遮挡半 | 柱体单色、tooltip 不压数值 | 结算看图者 | notes 用色+遮挡结论 |
| G8·07bcfc2d③ 开关轨道可辨 | 关闭态轨道肉眼可辨 | 结算看图者 | notes 用色结论 |
| a0e7d7ca 修复后弹窗/弹层/toast 子集稳态复看 | 逐图确认非动画中间帧、无鬼影遮挡 | 收口执行者（非产出者） | 收口报告「未覆盖项」段逐图结论 |
| 批次收口全量报告 | ui-verify 四段齐 + 矩阵 + GAP/待人工逐项豁免理由 | 主会话（隔离复核） | `.forge/tmp/ui-verify-<日期>/report.md` |

原则：产出自截图自判不算；判定不了的记「待人工」，不记「通过」。

## 7. Goal 7 harness 增量的验证方式

- hash 比对（a0e7d7ca①）：harness 单测红路径（同字节两图 → FAIL）+ 全量重跑后 hash 报告为零双证；归 harness 自测，不走走查红线。
- 收敛等待（a0e7d7ca②）：settle 语义的 harness 自测（恒真条件必须可红）+ 弹窗子集重跑出图人工确认非中间帧（看图项）。
- 健康度核对：harness 启动路径红线（场景数/PNG 时间戳/断言数三条），全量跑自然触发；另以合成坏夹具单测确认可红。
- 失败清单收口（c5140c35/57f8d045）：验证口径是 failures.md ⊆ 已登记处置且无新增——按 24 项基线逐条对照，产品缺陷走 record_bug 修复，断言陈旧改场景并在处置记录写明。

## 8. 预算配比

| 维度 | 估算 | 依据 |
|---|---|---|
| 任务卡数 | 约 12–14 张：G1(1) G2(1) G3(2：词表+lint / 页面接线) G4(2：组件下沉 / 对话框补齐) G5(1–2) G6(2：空态写径 / 聚合计数) G7(2：harness / 收口) G8(1) G9(1) G10(1) | 同页面同根因合并 |
| 新建场景 | 约 18 个；扩展既有场景约 35 处；净增场景数约 135 → 153 | §4 分配表 |
| 单卡平均场景数 | 2–4；单卡结算 `FORGE_VISUAL_ONLY` 3–6 次复跑 | 共享场景分组收敛 |
| 编译/运行 | 单场景：`--profile walkthrough` 增量编译 + 热态 2s，分钟级；全量收口 2–3 分钟（基线 135 场景，234 图） | quality-gate + 实测基线 |
| 全量次数 | 3 次：Goal 7 harness 落地后一次、批次收口一次、送验收一次（与豁免清零的「连续两次」可合并为后两次） | 全量仅属回归面 |
| 机器约束 | 全部兼容：单元/集成进 `cargo gate` 快层；走查 `--profile walkthrough` + jobs=2，单场景失败不 abort（9948373）允许长尾；不跑 debug 档 | AGENTS.md/quality-gate |

快层（lint、ast-grep、单元、集成、harness 自测）全部进 `cargo gate --changed` 提交门禁；慢层（走查）只在结算与收口，不为安全感堆用例。

## 9. 风险：脆断言清单与容差口径

| 脆断言 | 风险 | 容差口径 |
|---|---|---|
| 像素探针取色（13a2e4c5、60cf9ad2、f80326dc、ef765547、milestone-ac-spec） | 抗锯齿/主题色偏差致假红；既有 theme-components 失败即此型 | 探针点选色块中心；期望色按 ±10/通道容差或在探针辅助函数集中定义容差常量；命中区允许小邻域采样 |
| bounds 等值（6818d585 top 差 < 1 逻辑像素、186e62bc④ 两页箭头 bounds 相同、ea92ea48 间距 = 常规组距） | 亚像素取整抖动 | 用 `< 1 逻辑像素`/`≤ 常规内边距` 类相对容差，不做浮点全等；「常规间距/内边距」取 support 常量，不散落魔数 |
| 文本等值断言（69d27e79 词表值、07bcfc2d⑤ toast 文案、8932865f 无「清空」） | 文案改词即假红——但这正是守卫目的 | 保持等值断言，词表为唯一正本；文案变更走词表改动同步改断言，不算假红 |
| 计数等值（c40052ec、shell_counts_invalidation） | 夹具数据变动级联红 | 夹具真值集中在一个常量模块，读面断言引用同源 |
| 收敛等待 2s 超时 | 真实库大数据面慢读假红（既有 xray-* 17 连败属装配缺陷而非超时容量） | 收敛条件读真实状态；确属超时容量问题在处置记录写明并调 `describe` 条件，不静默放宽超时 |
| 元素「不在场」断言（3947a26c、186e62bc①、f2cd98fb、1e74c812） | 选择器写错时恒真假绿 | 断言前先 `try_find` 对照元素确认选择器拼写可命中同类元素（AGENTS.md 排障规则） |
| 预置库场景（5429236f、37cf9712） | 依赖库拷贝内容漂移 | 场景头部断言预置前提在场，前提缺失报「夹具失配」而非产品红 |

## 10. 未决事项

1. 37cf9712 两分支取哪支，须待真实库只读拷贝上的查询结果——实现卡动手时先出证再选分支（spec 已允许二选一）。
2. 像素探针容差常量（±10/通道）是新约定，落点（harness 还是 support.rs）归 code-master 实现方案裁决；本方案只定口径。
3. 「常规间距/内边距」support 常量的具体数值，依赖 ui-design.md 布局参数，实现时对齐。
4. 折叠组件「默认 5 条」若 ui-design 裁决改值，单元断言同步改；本方案按已裁决 5 条落。
5. G10 拖拽步骤在无头/剪贴板降级环境下的可复现性未实测，实现首卡需先做一次探针验证（探针结论入 `.forge/probes/`）。
