# diagrams 模块规范

Markdown 预览中 ```mermaid 代码块的统一渲染入口：输入 mermaid 源文本与主题 token，输出可渲染元素。库能渲染的图类型全部渲染，只有库不支持或解析/渲染失败才回退为等宽代码块加一行错误提示。

## 1. 支持清单

渲染库：mermaid-rs-renderer `0.2.2 + forge 补丁 5`（`DIAGRAMS_LIB_VERSION = "0.2.2+forge.5"`）。vendor 副本在 `vendor/mermaid-rs-renderer/`，经根 `Cargo.toml` 的 `[patch.crates-io]` 引入；补丁逐条说明见 `vendor/mermaid-rs-renderer/FORGE-PATCHES.md`（位置 / 改动 / 为什么，随补丁递增），forge.1 的 diff 正本在 `.forge/spikes/mermaid-rendering/mermaid-rs-renderer/upstream-pr.diff`（Spike 产物，不入 git）。

补丁内容：forge.1——CJK 文本测量从固定回退系数 0.568em 改为经 fontdb 真实测量，消除中文长标签溢出；forge.2——连线圆角/斜段平滑、开放箭头、线宽 1.5、成环回边的标签外抬与通道重建、标签绕行不穿节点、画布边界计入标签；forge.3——折行标签的整串单行占位在标签落位后计入画布右缘，多行标签经共享锚点量测不再越出 viewBox；forge.4——密集布线对相邻 rank 短边收紧候选长度上限，跨层避让由长边承担；forge.5——带标签短边禁用与自身标签障碍相交的斜向直连候选，settle 的盒-线相交判定修正为角点约定并对无 pad 盒残差推出；退出条件——上游发布版含等价修复后，删除 vendor 副本与 `[patch.crates-io]` 条目、改回 crates.io 依赖，并同步递增 `DIAGRAMS_LIB_VERSION`。

支持判定按源文首个非空行首关键字（`parse.rs::classify`）。矩阵即 Spike 实测结果（耗时列为 release、同进程 10 次渲染中位数；来源 `.forge/spikes/mermaid-rendering/mermaid-rs-renderer/report.md`）：

| 类型 | 支持态 | Spike report.md 行号 | 备注 |
|:--|:--|:--|:--|
| flowchart LR | 支持 | report.md:23 | 仓库正本主用类型 |
| flowchart TB | 支持 | report.md:24 | |
| subgraph | 支持 | report.md:25 | |
| 带条件标签的边 | 支持 | report.md:26 | 每次渲染 ≈15ms，疑似边标签测量未吃缓存，其余类型 0.02–0.47ms |
| sequenceDiagram | 支持 | report.md:27 | |
| classDiagram | 支持 | report.md:28 | |
| stateDiagram / stateDiagram-v2 | 支持 | report.md:29 | |
| erDiagram | 支持 | report.md:30 | |
| pie | 支持 | report.md:31 | |
| gantt | 支持 | report.md:32 | |
| journey | 支持 | report.md:33 | |
| timeline | 支持 | report.md:34 | |
| mindmap | 支持 | report.md:35 | |
| gitGraph | 支持 | report.md:36 | |
| xychart-beta | 支持 | report.md:37 | |
| quadrantChart | 支持 | report.md:38 | |
| sankey-beta | 支持 | report.md:39 | |
| kanban | 支持 | report.md:40 | |
| C4Context | 支持 | report.md:41 | 服务图标走内嵌 PNG |
| block-beta | 支持 | report.md:42 | |
| architecture-beta | 支持（已知瑕疵） | report.md:43 | 服务图标位渲染为字号 45 的占位 `?`，标签/布局/连线正常，照常渲染不回退 |
| requirementDiagram | 支持 | report.md:44 | |
| zenuml | 支持 | report.md:45 | |
| packet-beta | 支持 | report.md:46 | |
| radar-beta | 不支持 | report.md:47 | 解析 Ok 但输出 680×680 空白画布，按不支持回退 |
| treemap | 支持 | report.md:48 | |
| 其余任何关键字 | 不支持 | report.md:74 | 库无运行时支持清单 API，静态表即本矩阵 |

## 2. 回退规则

四类原因枚举（`fallback.rs::Fallback`），命中任何一类都以等宽代码块显示源文，附一行 pill 提示；不静默吞掉、不降级为其它图形形态：

| 原因 | 归属 | 提示文案 | Pill 样式 |
|:--|:--|:--|:--|
| `Unsupported(reason)`：关键字不在支持清单，或清单明列不可用（radar-beta、无法识别图类型） | 不支持 | 原因原文（如「库未实现 radar-beta，输出空白画布」「无法识别图类型」） | Default |
| `TooLong`：源超过 32 KiB | 不支持 | 「源超过 32 KiB 上限」 | Default |
| `Parse(message)`：库解析源文报错 | 失败 | 「解析失败：{message}」 | Red |
| `Render(message)`：布局/渲染阶段报错 | 失败 | 库错误信息原文 | Red |

「不支持」与「失败」的区分标准：前者在渲染开始前即可判定（关键字分类、长度检查），后者是库实际处理后的报错。已知瑕疵类型（architecture-beta）不回退。

## 3. 主题映射表

`DiagramTheme`（`theme.rs`）在渲染入口从 `cx.theme()` 取 token，经 `to_lib_theme()` 映射为库 `Theme` 字段。所有颜色以背景为底 `background.blend(color)` 后转十六进制（blend 接收者是底色，参数是叠于其上的色；底不透明时结果即参数色），全部走主题 token，无硬编码色值：

| cx.theme() token | DiagramTheme 字段 | 库 Theme 字段 | 说明 |
|:--|:--|:--|:--|
| popover | popover | primary_color、sequence_note_fill | 节点主体填充——库的 primary 是节点色（浅）非强调色 |
| primary | — | primary_text_color、primary_border_color | 节点文字与描边：primary 以 0.85 / 0.55 的不透明度叠在背景上的淡色（`tint`） |
| foreground | foreground | text_color | 通用文字与边标签文字 |
| border | border | cluster_border、sequence_actor_border、sequence_actor_line、sequence_note_border | 分组/序列图描边 |
| muted_foreground | — | line_color | 连线与箭头：muted_foreground 以 0.55 不透明度叠在背景上的淡色 |
| secondary | secondary | secondary_color、sequence_actor_fill | |
| muted | muted | tertiary_color、cluster_background | |
| accent / accent_foreground | accent / accent_foreground | sequence_activation_fill / sequence_activation_border | |
| background | background | background、edge_label_background | 画布底色与边标签底（遮线），也是 blend 的底 |
| primary_foreground / secondary_foreground | — | （不映射，仅参与 token_hash） | 无对应库字段 |
| font_size | font_size | font_size | |

无字体字段：库按 `Theme` 公开字段走统一字体栈（默认 `Inter,…,Segoe UI`），没有 per-主题字体注入点，设置字体无处生效；Spike 亦实测应用侧补救均无效（`recommendation.md` 第 6 条），故不映射字体。

## 4. 资源上限

- **源长度上限 32 KiB**（`render.rs::MAX_SOURCE_LEN`，按 UTF-8 字节数）：超限直接按「不支持」回退，不进入渲染。仓库正本单图均 <2 KiB，上限是防极端输入的自定值（ADR 决策 7）。
- **不设耗时上限**：同步渲染实测单图 0.02–0.47ms（带边标签流程图 ≈15ms），最慢样例仍比一帧预算低两个数量级；首次渲染 415ms 为 fontdb 系统字体扫描，由启动时后台预热（`warm_up` 预渲染最小流程图）消化。同步路径下无后台队列，超时无法判定也无触发场景（ADR 决策 6）。
- **不设并发上限、不熔断**：渲染在同一 UI 线程串行发生，不存在并发争用或连续超限场景（ADR 决策 12）。

## 5. 缓存与失效

- 进程内全局 LRU 缓存（`cache.rs`），容量 64 条，存渲染产出的 `Arc<Image>`（Image 载体是 SVG 字节，不是光栅化位图）；命中直接复用同一 Arc，零字节拷贝、不重建 Image。
- 缓存键三元组（`CacheKey`）：`source_hash`（源文本哈希）、`lib_version`（`DIAGRAMS_LIB_VERSION`）、`theme_hash`（全部主题 token + 字号的哈希）。任一变化即未命中，重新渲染。尺寸换算在读取时从缓存的 SVG 字节解析，`CacheKey` 不变。
- 失效仅由键变化驱动：源文本修改、库版本（含补丁）变更、主题切换或字号变化。无 TTL，不做持久化——SVG 可由源文本确定性重建，进程重启即冷缓存。
- 回退结果（不支持/失败/超限）不进缓存，每次重算。

## 6. 尺寸契约与已知限制

### 6.1 责任边界

尺寸分两方承担，各管一段：

| 责任方 | 职责 | 落点 |
|:--|:--|:--|
| 渲染器（vendor 补丁 forge.2 / forge.3） | viewBox 包住全部可见墨迹（含端点与边标签外沿、折行标签的整串单行占位），不裁切；输出固定像素 width/height + 完整 viewBox | `vendor/mermaid-rs-renderer/`（说明见 `FORGE-PATCHES.md`） |
| 显示侧 | 只做适配：按容器宽在 `[min_w, max_w]` 内等比缩放，不猜尺寸、不重排、不重渲染 | `mod.rs::svg_element` + `sizing.rs` |

`svg_size`（`render.rs`）从 SVG 头读固有尺寸：优先 width/height 属性，缺省时回落 viewBox 尾两个数——这正是渲染器「固定像素 + 完整 viewBox」契约的消费端。

### 6.2 尺寸公式

常量与公式全部在 `sizing.rs`：

- 常量：`MAX_DISPLAY_WIDTH = 900.0`、`MIN_EFFECTIVE_FONT_PX = 11.0`、`DEFAULT_FONT_SIZE_PX = 16.0`（无显式字号时的回落值）。
- 最小字号：`min_font_size` 取 SVG 中全部 `font-size` 值的最小正值，无则回落 `DEFAULT_FONT_SIZE_PX`。
- 等效宽（字号下限对应的下限宽）：`inherent_w × MIN_EFFECTIVE_FONT_PX / min_font`——缩到此宽以下时显示字号将低于 11px。
- 显示宽：先取 `min(inherent_w, MAX_DISPLAY_WIDTH)` 为上限，再与容器宽夹在等效宽与上限之间（字号下限可越过 900 上限，即 `floor_w > max_w` 时以下限为准）。
- 高度封顶：显示高超过 `viewport_h × 0.8` 时按比例收窄显示宽，收窄不破字号下限；破不下限就让超高交给页面滚动（`HEIGHT_VIEWPORT_FRACTION`）。
- 显示字号：`min_font × display_w / inherent_w`，随缩放同比例变化。

### 6.3 已知限制

SVG 按固有尺寸**一次性光栅化为位图**，显示侧只是对这张位图的等比缩放：

- 缩小是降采样：缩得越小文字越虚。「11px 可读」靠走查取证，不靠公式保证。
- 高密度屏上位图按 1.0× 光栅化，先天偏软，再缩小更差。
- 光栅化有 8192px 上限，超宽图在光栅化阶段就会失真，与显示侧缩放无关。

缓存层不得下沉到位图或预光栅化。
