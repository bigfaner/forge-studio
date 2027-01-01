# studio-ui-kit-reuse 设计

Spec：[spec.md](../spec.md)（已批准，档位 ui + function）。本文件汇总三份设计面，逐 Goal 对齐 AC；细节以各设计面文档为正本，这里不复述。

## 设计面文档

| 文档 | 所辖面 | 作者 |
|---|---|---|
| [architecture.md](architecture.md) | 页面 / widgets / gpui-kit 三层与进出规则、G2 六函数签名、两条 ast-grep 规则、常驻状态归属、提交切分 | architect |
| [ui-usage.md](ui-usage.md) | 九个替换对的可见变化裁决与目标值、六态徽标语义、ListItem 多行摆放、Tree 与侧栏交互口径、走查对齐判据 | ui-designer |
| [test-strategy.md](test-strategy.md) | 逐 AC 分层落位、掩膜比对实现与可红性反例、回调路由单测夹具、规则骨架与用例、基线场景清单、预算 | test-master |

## 前置依赖

本 spec 以两个进行中 spec 的产物为起点，对应提交在其完成之后才开：

- `studio-capability-edit` 的 ui-2（宽度/按钮行/开关对比度）、ui-3（toast）、ui-4（滚动容器换 `*_scrollbar`）；G5 的拦截规则在 ui-4 之后才启用
- `structure-dedup-1` 的 hooks/mcp helper 提入 widgets；G2-AC3 以落在 widgets 里的 helper 为输入

## 结构

```mermaid
graph TD
    P["页面层<br/>skills / experts / hooks / mcp / integration / shell"]
    W["widgets/ 目录模块<br/>Studio 通用组件：在 gpui-kit 之上固化预设"]
    G["gpui-kit<br/>Tag · DescriptionList · Clipboard · ListItem<br/>Empty · Alert · GroupBox · Tree · Sidebar"]
    P -->|只用 widgets::| W --> G
    P -.->|有预设的组件不得直接取用| G
    style W fill:#bbf7d0
```

- widgets 是 Studio 通用组件的唯一入口：目录模块 `crates/forge-ui/src/widgets/`，`mod.rs` 只做函数与类型的 re-export，页面引用路径不变
- 页面只传语义不传样式；预设函数签名不接收样式参数（编译期证据），样式值即 ui-usage.md 的裁决值
- widgets 不 import 页面模块；对页面的回传只走泛型闭包，页面把自己的 `Entity` 闭进闭包传入
- 页面之间不互相 import；共享的东西只沉到 widgets
- gpui-kit 无等价物的 `page_header`、`mono_text_block`、`floating_note_panel` 留在 widgets
- 子模块划分、八个预设的签名、`StatusTagKind` 七档枚举见 architecture.md 第 1、2.5 节

### 机械规则矩阵

| 规则 | 判定 | 守什么 |
|---|---|---|
| G0 规则组（import 面） | 页面文件对七个有预设组件的直接 `use` 或全限定路径取用 | 组件必须经 widgets |
| G2 结构规则 A | 页面文件内 `v_flex` 链同时带选中态底色、`on_click`、`border_b_1` 三特征 | 不用组件名的手写同构卡片 |
| G5 三条 method_call | `overflow_y_scroll()` / `overflow_x_scroll()` / `overflow_scroll()` | 滚动容器必须带滚动条 |

已知漏报边界（宏定义体、页面内间接函数）由规则 A 与评审兜；将来出现合法直用走显式豁免清单加评审，不放宽特征。

## 逐 Goal 对齐

### G0 Studio 通用组件层

拆目录模块（证据：diff 不含页面文件、既有单测零修改全绿、`mod.rs` 结构规则）；固化八个预设；规则随预设上线，Tree 与 Sidebar 在 G4 固化时同步加入。验证落位见 test-strategy.md 第 1 节 G0 三行。

### G1 展示原子换用 gpui-kit

widgets.rs 内换实现、签名不变。裁决要点（正本在 ui-usage.md 第 1 节）：

- chip 一律 `Tag` + `.rounded_full()`；Default→secondary 实底、Green/Amber/Red→success/warning/danger、Accent→`Tag::custom`、Gray→secondary outline
- 键值行 `DescriptionList::horizontal().columns(1)`，`bordered(false)` + 84px 用于 kv_row，默认带框 + 150px 用于 frontmatter 表；标签底色与字色走新增主题令牌
- 复制按钮 `Clipboard`，小号，补 tooltip 与无障碍标签；勾选反馈是接受的正向变化
- 验证按 G1-AC1 口径：像素比对为**收口整批**（七类预设随 G2 节一次落地，收口时对开工前归档比对一次，掩膜列全七类有意变更区、每场景 ≤15%；用户裁决 2026-12-20）；单组件卡靠进程内结构断言 + 可红反例 + 同尺寸双跑零差异（test-strategy.md 第 1、2 节）

### G2 页面重复收敛与列表项

- 六个函数的固定签名与回调注入形态见 architecture.md 第 2 节；`agent_render_block` 两页形状不同，抽成 `(unavailable, files)` 公共形状；`render_toolbar` 的差异经 `leading/trailing` 槽吸收
- 条目卡片换 `ListItem`：三行内容整体作 children、开关放 suffix 槽、选中与悬停色走 `list_active` / `list_hover` 令牌（ui-usage.md 第 3 节）；不引入 `ListState`
- 拦截规则：G0 的 import 面规则管组件级取用，G2 的结构规则 A（architecture.md 第 3 节）管不用组件名的手写同构，两者互补

### G3 反馈组件

空状态 `Empty`（接受虚线框）；错误行与提示 `Alert`（小号、不可关闭、全宽横幅用 `.banner()`）。对话框按钮行与 toast 归 capability-edit。

### G4 结构组件

- `section_block` → `GroupBox::outline()`，标题槽组合「标题 + 右侧工具」
- `file_list` → `Tree`：页面持编辑/只读两份 `Entity<TreeState>`，默认全展开，「＋ 文件」留在面板头部不进树，不启用右键菜单（ui-usage.md 第 4 节）
- 侧栏 → `SidebarCollapsible::Icon`：折叠宽度对齐组件常量 48px，**折叠再展开恢复用户拖出的宽度**（用户裁决），宽度须写进 Sidebar 的 style width

### G5 机械拦截

三条 `method_call` 规则精确匹配 `overflow_y_scroll()` / `overflow_x_scroll()` / `overflow_scroll()`，不用 regex；宏体漏报边界写进规则 note（test-strategy.md 第 4.1 节）。

### G6 防回归

- 快层（提交门禁）：单元回归 + 进程内结构断言 + 规则自测，增量 < 30 秒
- 慢层（收口一次）：8 场景 9 张基线快照的掩膜比对；三阈值 5% / 2% / 64 像素；可红性由三道反例钉住，含「换回手写组件必红」的临时分支演示（test-strategy.md 第 2、5、6 节）

## 落地顺序

architecture.md 第 5 节：C0（widgets 拆目录模块，纯移动）→ C1（G1 原子换实现）→ C2/C3（G2 去重）→ C4（G2 ListItem + 结构规则 A）→ C5（G3）→ C6a/b/c（G4）→ C7（G5，依赖 ui-4）→ C8（G6 收口）。预设与绕开预设规则随对应提交同批落地，预设生效与绕开即报同帧切换。每步独立 gate。

## 渲染模型与性能约束

GPUI 只在窗口 / 帧与页面两级按需；组件级一次 notify 重建整页视图树，无局部重绘。三条约束随 G4 / G2 落地：

- 虚拟列表：条目数可超过视口行数的列表必须经 `uniform_list` / `v_virtual_list` / `List` 承载，禁止 `v_flex` 逐行堆（architecture.md 第 4 节）；本 spec 的 `Tree` 与 `DataTable` 天然满足，`ListItem` 不配 `ListState` 以条目量视口级为前提
- notify 纪律：不为刷新引入定时器（与 shell-common 零定时器守卫同口径）；状态变更后必须 notify，派生结果未变不 notify
- 验证：虚拟列表承载为评审项（test-strategy.md 第 7 节），不新增测试层

## 已裁决

- 侧栏折叠再展开恢复用户拖出的宽度（用户裁决，2026-12-19）；ui-usage.md 第 1.9 节与第 5 节已同步
- 条目卡片的选中态以源码为准：整行浅蓝 `#E6ECF5`、无左条（ui-usage.md 第 3 节）
- widgets 拆为 crate 内目录模块，不另立 crate；组件风格只守「有预设的不许绕开」，不做全禁（用户裁决，2026-12-19）

## 未核实（实现时以 gpui-kit 源码为准）

各设计面文末列有清单，汇总：Tag 的精确像素与主题 rem 换算；新增主题令牌的 JSON 键名（description_list_label、list_active、list_hover、switch 轨道色）；Tree 的完整键位表与默认缩进；`image` crate 是否为 forge-ui 直接依赖；页面 `Entity` 能否脱离 Studio 在测试窗口独立构造；ast-grep rule-tests 能否跨 files 做 valid 证伪；`structure-dedup-1` 落在 widgets 里的 helper 最终命名。
