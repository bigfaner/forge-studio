# Studio 界面组件收敛：最大化复用 gpui-kit

## 背景

对 `crates/forge-ui/src` 做了一次只读复用审计。结论：交互控件层（Button、Select、Switch、Checkbox、Dialog、Input、Textarea、DataTable、Sidebar、TabBar、resizable、StatusBar）复用充分且用法正确；**展示原子层几乎全是手写**——chip、键值行、复制按钮、列表项卡片、空状态、提示条、分组框，这些 gpui-kit 都有（Tag、DescriptionList、Clipboard、ListItem、Empty、Alert、GroupBox），forge-ui 一处都没用。同时 skills_page.rs（2755 行）与 experts_page.rs（2188 行）有七对逐字重复的渲染函数，hooks/mcp/integration 各有一份手写条目卡片。

用户走查暴露的滚动条缺失、对话框按钮行不统一、报告行堆积、开关对比度低，根因都落在这一层。

## 范围

- widgets 拆为目录模块，并在 gpui-kit 之上固化语义预设（页面只传语义不传样式），配套「有预设的组件不得绕开」的 ast-grep 规则
- 在 widgets 内换实现、不改调用方签名的低风险替换
- 页面间重复渲染的收敛，再收敛到 gpui-kit 组件
- 其余反馈组件（Alert / Empty）；对话框按钮行与 toast 归 capability-edit
- 结构组件（分组框、文件树、侧栏折叠）
- 机械拦截：禁止再引入 gpui 原生无滚动条的滚动容器
- 长列表承载口径：按 GPUI 渲染模型确定「哪些列表必须走虚拟列表」（见下节）

## 不在范围

- 18 处 `overflow_y_scroll()` 的替换、对话框按钮行统一、维护操作走 toast：由 `studio-capability-edit` 的 ui-2 / ui-3 / ui-4 承担，本 spec 依赖其完成，只加 lint 防复发
- hooks/mcp 页面 helper 提入 widgets：`structure-dedup-1` 已做
- `page_header`、`mono_text_block`、`floating_note_panel`（自由拖拽面板）：gpui-kit 无等价物，保留
- 新增任何页面或业务能力

## 依据

- gpui-kit 本地源码 `Z:\project\github\gpui-kit\crates\component\src\`：tag.rs、description_list.rs、clipboard.rs、list/list_item.rs、empty.rs、alert.rs、group_box.rs、tree.rs、sidebar/mod.rs、notification.rs
- 写界面前必查 gpui-kit 本地源码的真实签名，不凭记忆
- 样式调整的三个层次：主题层（`apply_studio_theme` 加载的 Studio 主题令牌，组件全局跟随）、变体层（`Tag::success/danger/custom(bg, fg, border)` 等语义或自定义变体）、实例层（`Styled` 链式覆盖外层容器的圆角、间距、文字色）。组件**内部**细节（悬停色取值、字号、内边距）实例层改不到，只能走主题令牌或接受组件默认；替换后若内部色与设计稿不符，解法是加主题令牌或对齐组件默认，不硬改
- 预设值即设计裁决值；Tree 与 Sidebar 在 G4 固化预设时同步加入规则组，此前页面直接取用不报
- 组件风格统一只守「有预设的不许绕开」，不做全禁：没有预设的组件直接用 gpui-kit 不限

## 渲染模型与性能约束

GPUI 的按需渲染分三层，复用 gpui-kit 组件时按此约束：

| 层级 | 是否按需 | 对本 spec 的约束 |
|---|---|---|
| 窗口 / 帧 | 是 | 无定时渲染循环；只有 `cx.notify()` 或用户输入才画帧，同帧多次 notify 合并为一次。组件不得为「刷新」引入定时器；状态变更后必须 notify，否则界面不更新 |
| 页面 | 是 | 不在当前视图树里的页面 `render()` 不被调用；切页只挂当前页 |
| 组件 / 子树 | 否 | 一次 notify 重建整页视图树，无局部重绘。性能手段只有两个：让 notify 更稀（派生结果未变不 notify）、让每帧更便宜（限制首帧节点数、只 layout 可见行） |

帧内唯一的按需是**列表虚拟化**。超过视口行数的列表必须经 gpui-kit 虚拟列表承载，禁止用 `v_flex` 逐行堆全量条目（每帧全量 layout）：

- `uniform_list`：等高行；`Tree` 内部即此（`base/src/tree.rs:510`），`DataTable` 同（`table/state.rs:3538`）
- `v_virtual_list`：变高行（`base/src/virtual_list.rs`）
- `List` + `ListState`：带 delegate 的可选中列表（`component/src/list/list.rs`）

本 spec 的落点：G4 `file_list` → `Tree` 天然虚拟化；G2 条目卡片用 `ListItem` 不配 `ListState` 的前提是条目量为视口级（skills / experts / hooks / mcp / integration 现状条目数），条目可增至数百的列表改 `List`（见 architecture.md 第 4 节）。

## 台账

e291a1e1（对话框按钮行）、08350d37（Agent 行整行可点）、fe53aa0b（开关对比度）、d037c326（维护操作走 toast）、bd6668f6 / 09ca7260（滚动，由 capability-edit 修）。
