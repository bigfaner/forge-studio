# diagrams 模块规范

Markdown 预览中 ` ```mermaid ` 代码块的统一渲染入口：输入 mermaid 源文本与主题 token，输出可渲染元素。仅在图类型不支持、源超限或解析/渲染失败时回退为等宽代码块加一行提示 pill。

## 1. 渲染架构与引擎

```mermaid
flowchart LR
    IN["render(window, cx, source)"] --> CACHE{"LRU 缓存命中?"}
    CACHE -->|"命中"| SVG["svg_element 尺寸适配并展示"]
    CACHE -->|"未命中"| FAIL{"FAILED 表命中?"}
    FAIL -->|"命中"| FB["fallback_element 回退"]
    FAIL -->|"未命中"| CLS{"parse::classify"}
    CLS -->|"Unsupported"| FB
    CLS -->|"Supported"| PH["返回渲染中占位<br/>IN_FLIGHT 去重"]
    PH --> BG["background_executor<br/>merman 0.14.0 渲染"]
    BG -->|"Ok(svg)"| PUT["写入 LRU 缓存<br/>window.refresh()"]
    BG -->|"Err(fallback)"| FPUT["写入 FAILED 表<br/>window.refresh()"]
```

- **渲染引擎**：`merman 0.14.0`（启用 `all-diagrams`、`svg`、`parity-svg`、`layout-shoal`、`system-fonts`，不启用 `layout-elk`）与 `merman-export 0.14.0`（启用 `system-fonts`）。
- **版本常量**：`DIAGRAMS_LIB_VERSION = "merman-0.14.0"`（`render.rs`）。
- **请求配置**：启用 `with_auto_output_profile()`（兼容含 `<br/>` 折行标签的流程图）与 `with_prefer_shoal_layout(true)`（优先使用 Shoal 布局），并注入应用主题与画布底色。
- **单例与后台预热**：
  - 进程级 `OnceLock` 复用 `merman::Renderer` 与 `SvgEnvironment`（内含 `NativeFontOptions::default().with_system_fonts(true)` 加载的 `NativeFontContext`）。
  - 应用启动时调用 `diagrams::warm_up(cx)`，在 `cx.background_executor()` 后台线程用最小流程图（`WARMUP_SOURCE`）完成系统字体加载与渲染器预热，不阻塞 UI 主线程。
- **异步渲染**：缓存未命中且通过关键字分类后，经 `IN_FLIGHT` 去重派发至后台线程渲染，主线程先显示「渲染中…」占位；完成后回主线程写入缓存或 `FAILED` 表并触发 `window.refresh()`。

## 2. 支持清单（35 种图族）

支持判定按源文首个非空行首关键字查静态表（`parse.rs::classify`），完整覆盖 `merman` `all-diagrams` 全部 35 种图族及其别名：

| # | 图族主关键字 | 别名关键字 | 支持态 |
|:--|:--|:--|:--|
| 1 | `agentflow` | `agentflow-beta` | 支持 |
| 2 | `architecture-beta` | `architecture` | 支持 |
| 3 | `block-beta` | `block` | 支持 |
| 4 | `C4Context` | `C4Container`、`C4Component`、`C4Dynamic`、`C4Deployment`、`c4-beta` | 支持 |
| 5 | `classDiagram` | `classDiagram-v2` | 支持 |
| 6 | `cynefin-beta` | — | 支持 |
| 7 | `erDiagram` | — | 支持 |
| 8 | `eventmodeling` | — | 支持 |
| 9 | `flowchart` | `flowchart-v2`、`flowchart-elk`、`graph` | 支持 |
| 10 | `gantt` | — | 支持 |
| 11 | `gitGraph` | — | 支持 |
| 12 | `info` | — | 支持 |
| 13 | `ishikawa-beta` | `ishikawa` | 支持 |
| 14 | `journey` | — | 支持 |
| 15 | `json` | `json-beta`、`yaml`、`yaml-beta` | 支持 |
| 16 | `kanban` | — | 支持 |
| 17 | `mindmap` | — | 支持 |
| 18 | `packet-beta` | `packet` | 支持 |
| 19 | `pie` | — | 支持 |
| 20 | `quadrantChart` | — | 支持 |
| 21 | `radar-beta` | — | 支持 |
| 22 | `railroad-beta` | `railroad-ebnf-beta`、`railroad-abnf-beta`、`railroad-peg-beta` | 支持 |
| 23 | `requirementDiagram` | `requirement` | 支持 |
| 24 | `sankey-beta` | `sankey` | 支持 |
| 25 | `sequenceDiagram` | — | 支持 |
| 26 | `stateDiagram-v2` | `stateDiagram` | 支持 |
| 27 | `swimlane-beta` | — | 支持 |
| 28 | `timeline` | — | 支持 |
| 29 | `treeView-beta` | — | 支持 |
| 30 | `treemap` | `treemap-beta` | 支持 |
| 31 | `usecase-beta` | — | 支持 |
| 32 | `venn-beta` | — | 支持 |
| 33 | `wardley-beta` | — | 支持 |
| 34 | `xychart-beta` | `xychart` | 支持 |
| 35 | `zenuml` | — | 支持 |

- 其余未识别关键字返回 `Verdict::Unsupported("无法识别图类型")`。

## 3. 回退规则

四类原因枚举（`fallback.rs::Fallback`），命中任何一类均以等宽代码块显示源文，附一行 pill 提示；不静默吞掉，不降级为其它图形形态：

| 原因 | 归属 | 提示文案 | Pill 样式 |
|:--|:--|:--|:--|
| `Unsupported(reason)`：关键字不在支持清单 | 不支持 | 原因原文（如「无法识别图类型」） | Default |
| `TooLong`：源超过 32 KiB | 不支持 | 「源超过 32 KiB 上限」 | Default |
| `Parse(message)`：SVG 尺寸/头解析失败 | 渲染失败 | 「解析失败：{message}」 | Red |
| `Render(message)`：渲染或字体环境初始化失败 | 渲染失败 | 错误信息原文 | Red |

- 「不支持」与「渲染失败」的区分：前者在分类或长度校验阶段即可判定，后者发生在引擎处理或 SVG 解析阶段。

## 4. 主题映射表

- `DiagramTheme::from_app(cx)`（`theme.rs`）从 `cx.theme()` 采集 token，按 `background.l < 0.5` 判定 `Appearance::Dark` / `Appearance::Light`。
- `to_lib_theme()` 组装 `schema_version: 2`、继承 `BuiltinPreset::Studio` 的 `ThemeDocument`（异常时回落 `ThemeSelection::preset(BuiltinPreset::Studio, Some(appearance))`），并调用 `.with_background(background_color)`。
- 所有颜色以画布底色为底做 `background.blend(color)` 后量化为 6 位不透明十六进制 `#rrggbb`（或 `Color::rgb`），无硬编码色值。
- **边标签遮线**：设置 `form.edge_label_bg = "canvas"`，使边标签背景 rect（`merman-edge-label-background`）以不透明画布底色绘制在 `edgePaths` 之后、标签文字之前，遮住下方连线。

| `cx.theme()` token | `merman` ThemeDocument / 请求字段 | 说明 |
|:--|:--|:--|
| `background` | `seed.canvas`、`roles.canvas`、`with_background`、`form.edge_label_bg = "canvas"` | 画布底色、边标签不透明遮线底色，也是 blend 底色 |
| `foreground` | `seed.ink`、`roles.text.primary`、`roles.text.title` | 主文字与标题文字 |
| `primary` | `seed.accent`、`roles.status.info` | 强调色与信息态 |
| `popover` | `seed.surface`、`roles.surface.node` | 节点主体填充 |
| `muted` | `roles.surface.container` | 分组与容器底色 |
| `secondary` | `seed.callout`、`roles.surface.callout` | 标注/调用块底色 |
| `accent` | `roles.surface.emphasis` | 高亮表面 |
| `border` | `roles.stroke.border`、`roles.stroke.guide` | 边框线；`stroke.guide` 为 `border` 以 0.85 不透明度叠在背景上 |
| `muted_foreground` | `roles.text.muted`、`roles.stroke.connector` | 辅助文字；`stroke.connector` 为 `muted_foreground` 以 0.65 不透明度叠在背景上 |
| `secondary_foreground` | `roles.text.callout` | 标注/调用块文字 |
| `accent_foreground` | `roles.text.on_emphasis` | 高亮表面文字 |
| `primary_foreground` | （不映射，仅参与 `token_hash`） | 无对应主题字段 |
| `font_size` | `typography.base_size_px` | 夹紧在 `[10, 24]` px |

## 5. 资源上限与渲染耗时

- **源长度上限 32 KiB**（`render.rs::MAX_SOURCE_LEN`，按 UTF-8 字节数）：超限返回 `Fallback::TooLong`，不进入引擎渲染。
- **后台预热与异步耗时**：
  - `NativeFontContext` 系统字体扫描由启动期 `diagrams::warm_up(cx)` 在后台线程一次性消化，不阻塞 UI 启动与首帧。
  - 复杂中文流程图（如 `to-tasks`、`studio-schedule-manage`）经 `parity-svg` + `layout-shoal` + `NativeFontContext` 热渲染中位数约 121–125 ms；因渲染运行在 `background_executor` 且命中 LRU 缓存后零重算，不阻塞 UI 线程。
- **去重与无硬超时**：同一 `CacheKey` 通过 `IN_FLIGHT` 集合去重，避免并发重复渲染；不设硬超时与熔断。

## 6. 缓存与失效

- **LRU 图像缓存**（`cache.rs`）：进程内全局容量 64 条，存渲染产出的 `Arc<Image>`（SVG 字节）；命中直接复用同一 `Arc`，零拷贝、不重建 `Image`。
- **缓存键三元组**（`CacheKey`）：`source_hash`（源文本哈希）、`lib_version`（`DIAGRAMS_LIB_VERSION`）、`theme_hash`（全部主题 token + 字号哈希）；任一变化即未命中并重算。
- **失效策略**：仅由键变化驱动，无 TTL、不持久化，进程重启即冷缓存；尺寸换算在展示时基于缓存的 SVG 字节计算，不影响 `CacheKey`。
- **失败记录**：后台渲染返回的回退结果写入进程内 `FAILED` 表（不进 LRU 缓存），避免 UI 刷新时重复派发必然失败的渲染任务。

## 7. 尺寸契约与已知限制

### 7.1 责任边界

| 责任方 | 职责 | 落点 |
|:--|:--|:--|
| 渲染器（`merman 0.14.0`） | 产出含完整 `viewBox`（及/或 `width`/`height`）的 SVG | `render.rs` |
| 显示侧 | 只做适配：按容器宽在 `[min_w, max_w]` 内等比缩放，不猜尺寸、不重排、不重渲染 | `mod.rs::svg_element` + `sizing.rs` |

- `svg_size`（`render.rs`）从根 `<svg>` 标签读取固有尺寸：优先 `width`/`height` 数值属性，缺省或为百分比时回落 `viewBox` 尾两个数。

### 7.2 尺寸公式

常量与公式全部在 `sizing.rs`：

- 常量：`MAX_DISPLAY_WIDTH = 900.0`、`MIN_EFFECTIVE_FONT_PX = 11.0`、`DEFAULT_FONT_SIZE_PX = 16.0`（无显式字号时的回落值）。
- 最小字号：`min_font_size` 取 SVG 中全部 `font-size` 值的最小正值，无则回落 `DEFAULT_FONT_SIZE_PX`。
- 等效宽（字号下限对应的下限宽）：`inherent_w × MIN_EFFECTIVE_FONT_PX / min_font`——缩到此宽以下时显示字号将低于 11px。
- 显示宽：先取 `min(inherent_w, MAX_DISPLAY_WIDTH)` 为上限，再与容器宽夹在等效宽与上限之间（字号下限可越过 900 上限，即 `floor_w > max_w` 时以下限为准）。
- 高度封顶：显示高超过 `viewport_h × 0.8` 时按比例收窄显示宽，收窄不破字号下限；破不下限就让超高交给页面滚动（`HEIGHT_VIEWPORT_FRACTION`）。
- 显示字号：`min_font × display_w / inherent_w`，随缩放同比例变化。

### 7.3 已知限制

SVG 按固有尺寸**一次性光栅化为位图**，显示侧只是对这张位图的等比缩放：

- 缩小是降采样：缩得越小文字越虚，「11px 可读」靠走查取证，不靠公式保证。
- 高密度屏上位图按 1.0× 光栅化，先天偏软，再缩小更差。
- 光栅化有 8192px 上限，超宽图在光栅化阶段就会失真，与显示侧缩放无关。
- 缓存层不得下沉到位图或预光栅化。
