# studio-markdown-diagram-sizing 架构设计

对齐 spec 四个 Goal 与验收 AC（query_spec 全文），引文均标 `file:line`。

## 0. 模块图与依赖方向

```mermaid
graph LR
  subgraph crates/forge-ui
    mod.rs[diagrams/mod.rs<br/>gpui 装配: svg_element / render]
    sizing[diagrams/sizing.rs 新<br/>纯函数: 尺寸契约换算]
    render[diagrams/render.rs<br/>render_svg / svg_size / DIAGRAMS_LIB_VERSION]
    cache[diagrams/cache.rs<br/>CacheKey 不变]
    readme[diagrams/README.md]
    fixtures[tests/diagrams/*<br/>红断言 + 估宽函数 + 基线快照]
  end
  subgraph vendor/mermaid-rs-renderer
    patch[vendor 补丁 forge.3<br/>bounds/标签落位/估宽修正]
    patchesmd[FORGE-PATCHES.md]
  end
  fixtures --> render
  mod.rs --> sizing
  mod.rs --> render
  mod.rs --> cache
  render --> patch
  patch -.->|forge.3 条目| patchesmd
```

- 依赖方向不变：`forge-ui` 内部依赖仍只有 forge-agents 与 forge-mcp（forge-lints 既有边界检查守卫，studio-ui-kit-reuse G6 已确认该机制存在，不新增检查）；vendor 副本经根 `Cargo.toml` `[patch.crates-io]` 引入（diagrams/README.md:7）。
- **纯函数与 gpui 装配分离**：估宽函数、尺寸契约换算、最小字号解析均不接收任何 gpui 类型，签名为 `(&str, f32) -> f32` 一类；gpui 侧装配只留在 `mod.rs::svg_element`（mod.rs:66-80）。现状 `svg_size`（render.rs:23-44）已是纯函数，G2/G1-AC5 只改其实现，不改此分层。

## 1. G1 渲染器画布完整（逐 AC）

### AC1 视图框内文本断言 + 估宽函数冻结

- 断言放 `crates/forge-ui/tests/diagrams_fixtures.rs`，复用现有解析骨架：`text_nodes`（diagrams_fixtures.rs:95-111）、`attr_value`（:75-80）、`root_svg_tag`（:128-133）。新增断言：解析根 svg 的 viewBox，对每个 `<text>` 按 text-anchor 三分支取边界，与 viewBox 判交。
- 估宽函数放 **forge-ui**（建议 `src/diagrams/text_width.rs`，`pub fn estimated_text_width(content: &str, font_size: f32) -> f32`），系数表（CJK 全角 1.0em / ASCII 字母数字 0.6em / ASCII 窄标点 0.35em）配单测锁定。**不放 vendor**：放 vendor 会让「红绿两次运行只差渲染器补丁文件」（AC3）在提交层面无法成立（见 §2）。现有测试里的 `estimated_width`（diagrams_fixtures.rs:54-56，每字符 1em 的朴素版）被新函数替换。
- 替换现有 `assert_label_not_clipped`（diagrams_fixtures.rs:197-233）中与父 rect 的宽松比对，收敛为统一的 viewBox 断言。

### AC2 基线红跑 + 快照入库

- 基线取「vendored 补丁前一次提交的渲染器」——即 forge.2 已入、forge.3 未入的 HEAD 渲染器。
- 越界快照落 `crates/forge-ui/tests/diagrams/baseline/`（新增目录，随测试代码入库）：每张跑红的夹具一条记录（fixture 名、越界 text 内容、x/y/anchor、估宽、viewBox）。目录与 `tests/diagrams/fixtures/`（现有 11 张 .mmd）平级，`include_str!`/`include_bytes!` 引用，无运行时 IO。

### AC3 真实逃逸路径 + 扩边时机

从代码定位，两条候选机制在现源码中的对应位置：

1. **收夹失效**：端点标签在画布定界**之后**落位——`finalize_graph_layout` 先 `normalize_layout`（finalize.rs:25）再 `bounds_with_edges` 出 width/height（finalize.rs:54-60）；`resolve_all_label_positions` 拿到的 bounds 就是这份定稿尺寸（label_placement.rs:153 `let bounds = Some((layout.width, layout.height))`），端点标签在 `resolve_endpoint_labels`（label_placement.rs:2539 起）落位并被 `clamp_label_center_to_bounds`（label_placement.rs:3320-3325）夹回。而 `bounds_with_edges` 与 `normalize_layout` **只计入 `edge.label`/`label_anchor`**（mod.rs:597-600、mod.rs:763-766），`start_label_anchor`/`end_label_anchor` 完全不在边界计算里——端点标签必然可越界；且标签半宽超过画布半宽时，中心被夹进 `[pad, max−pad]` 后标签矩形仍伸出边界，收夹对矩形无效。**这是结构性缺陷，不依赖具体图例**。
2. **估宽不一致**：渲染器测量路径（forge.1 的 fontdb 真实测量，FORGE-PATCHES.md forge.1）与 SVG `<text>` 实际字形宽之间的系统性偏差；断言容差 0.15 × 估宽 + 2px 吸收正常误差，只有系统性超差才触发。

**设计不预设单一机制**：断言只判「text 边界 ⊆ viewBox（容差内）」，不引用任何内部布局结构；两种修法都能转绿——

- 修法 A（收夹侧）：落位后按端点标签实际矩形**扩边**。约束：扩边必须发生在 `resolve_all_label_positions` **之后**、render 输出 viewBox 之前（可在 finalize 末尾对 `start/end_label_anchor` 重跑一次 `bounds_with_edges` 变体并重写 layout.width/height）。
- 修法 B（估宽侧）：修 vendor 测量路径使估宽与字形宽收敛进容差。

结算记录写明定位结果；若两条并存则分列。

### AC4 全夹具坐标级回归 + 缓存 lib_version

- 回归比对：集成测试遍历 `tests/diagrams/fixtures/*.mmd` 全部 11 张 + run-tasks 基准图，把修复前基线 SVG（§2 提交 A 生成的快照，同入 `tests/diagrams/baseline/`）与修复后输出做坐标集合比对：节点/边/文本坐标差只允许为「画布边界扩张引起的整体平移/缩放」或「估宽修正引起的标签位移」，其余扰动即红。比对逻辑为纯函数，快照为静态数据，无常驻 IO（fixture 目录已是 `include_str!` 惯例）。
- 缓存：`DIAGRAMS_LIB_VERSION`（render.rs:6）升为 `"0.2.2+forge.3"`。`CacheKey`（cache.rs:7-11）结构不变，`lib_version` 变化即未命中——失效机制已存在（README.md:85）；新增单测断言**字面量旧版本** `"0.2.2+forge.2"` 的条目不再命中（cache.rs 现有 `miss_on_changed_source_or_version_or_theme` 用的是泛化 `"other"`，需补钉住具体旧值的用例防常量漏升）。

### AC5 render.rs SVG 尺寸解析

- 现 `svg_size`（render.rs:23-44）按 `svg.split(name)` 子串匹配，`<svg fill="url(#width...)">` 一类属性即可误命中；末尾 `(400., 300.)` 静默兜底（render.rs:43）。
- 改法：先截取根 `<svg …>` 开标签（测试侧已有同形逻辑 `root_svg_tag`，diagrams_fixtures.rs:128-133，可提为共享纯函数），在标签内做**属性级**解析（扫描 `name="value"` 序列）；width/height 缺失回落 viewBox（现有路径保留但同样属性级）；再缺失**显式报错**——签名改 `Result<(f32, f32), Fallback>`，走 `Fallback` 枚举（建议新增变体或复用 `Fallback::Render`），调用点 `mod.rs:68` 适配；删除 `(400., 300.)` 兜底与对应断言（render.rs:68）。
- 能变红的用例：`<svg data-width="999" viewBox="…">` / `<svg card-width="12" width="80" height="40">` 类开标签，旧实现误匹配、新实现正确。

## 2. 红转绿的实现与提交组织（问题 2）

按「估宽函数与断言先合入冻结、修复补丁独立」编排为四次逻辑提交（对齐 git 红线「分批提交、指名路径 add」，AGENTS.md 红线 8）：

| 提交 | 内容 | 涉及路径 |
|:--|:--|:--|
| A（冻结） | 估宽函数 + viewBox 断言 + run-tasks 夹具（include_str! 正本）+ 基线快照生成脚本/说明 | `src/diagrams/text_width.rs`、`tests/diagrams_fixtures.rs`、`tests/diagrams/baseline/`、fixtures |
| B（修复） | vendor 补丁 forge.3 + FORGE-PATCHES.md forge.3 条目 + `DIAGRAMS_LIB_VERSION` 升级 + 缓存旧版本未命中单测 + 全夹具坐标回归快照更新 | `vendor/mermaid-rs-renderer/**`、`render.rs`（仅版本常量）、`cache.rs`（仅测试）、baseline 快照 |
| C（解析） | svg_size 属性级解析 + 显式报错 + 变红用例 | `render.rs`、`mod.rs`（调用点）、`fallback.rs` |
| D（显示侧） | sizing 纯函数 + mod.rs 装配 + README + 走查 | 见 §3 |

- **基线留痕**：提交 A 在补丁前基线上跑红，红输出与基线坐标快照**随测试代码入库**（AC2 明文要求入库，非过程产物），落 `tests/diagrams/baseline/`。生成方式：在未打 forge.3 的 checkout 上运行测试的快照更新模式，产出文件后原样提交。
- **「红绿两次运行只差渲染器补丁文件」的成立方式**：提交 A 之后冻结（断言与估宽函数不再改动）；提交 B 的 diff 中，逻辑改动收敛在 `vendor/mermaid-rs-renderer/**` + 版本常量；基线快照的更新是同一提交里被动的比对产物，结算记录中注明——严格字面上快照文件也属 diff，见待裁决 1。

## 3. G2 显示侧尺寸契约（逐 AC）

### AC1 纯函数

- 新文件 `crates/forge-ui/src/diagrams/sizing.rs`，零 gpui 依赖：

```rust
pub struct Sizing { pub display_w: f32, pub display_h: f32, pub min_font_px: f32 }
pub const MAX_DISPLAY_WIDTH: f32 = 900.0;
pub const MIN_EFFECTIVE_FONT_PX: f32 = 11.0;
pub fn diagram_sizing(svg: &str, inherent: (f32, f32), container_w: f32, viewport_h: f32, default_font_size: f32) -> Sizing
```

- 显示宽 = `clamp(container_w, equivalent_w, min(inherent_w, MAX_DISPLAY_WIDTH))`；等效宽 = `inherent_w × MIN_EFFECTIVE_FONT_PX ÷ min_font_px`。
- 最小字号解析与 `svg_size` 并列放在 `sizing.rs`（同文件纯函数簇），从 SVG 文本扫 `font-size` 属性取最小；无显式字号或解析为零回落默认字号（`theme.font_size`，README.md:72 已有该 token）。**在缓存命中的 SVG 字符串上解析，不触渲染器**——缓存值即 SVG 字符串（README.md:84），`CacheKey`（cache.rs:7-11）逐字不变。
- 常量落 `sizing.rs`，调参只动常量。

### AC2-AC4 装配

- `mod.rs::svg_element`（mod.rs:66-80）改用 `diagram_sizing`：`img().w(px(display_w)).aspect_ratio(w/h)`，**去掉 `w_full()`**（mod.rs:75，撑宽根因）；横向滚动容器已有（mod.rs:71 `overflow_x_scrollbar`，且属 `*_scrollbar` 放行版本，G5 规则不拦）；高度封顶 `viewport_h × 0.8` 超限时先缩宽。
- 走查断言入 `tests/visual/`（harness.rs / scenarios.rs 既有框架），三档窗口 600/1180/1600，元素树读显示宽/字号/图高，ProbePixel 网格采样复用现有比对设施。

### AC5 README

写入 `diagrams/README.md` 新节「尺寸契约与已知限制」：两责任方边界（渲染器保证 viewBox 包墨迹 + 固定像素尺寸，显示侧只适配不猜尺寸）、契约公式、三条已知限制（1.0× 光栅化降采样越缩越虚、高密度屏先天偏软、光栅化 8192px 上限）、可读性靠走查取证。归属显示侧任务（G2），与 FORGE-PATCHES.md（归 G1/G4）不混。

## 4. 逃逸路径修法形态与「不预设机制」（问题 3）

- 断言面只依赖 SVG 输出（text ⊆ viewBox、容差），不 import vendor 内部类型——两条修法在断言面前不可区分，转绿资格等价。
- 约束「扩边必须在标签落位之后」落为 vendor 侧测试：构造端点标签跨越原画布边界的夹具，断言扩边后的 viewBox 覆盖标签矩形；若实现把扩边放进落位前的 `bounds_with_edges`（mod.rs:570），该测试红——时机约束由测试钉住而非注释约定（coding.md 约束落地优先级：程序实现 > lint > 文字）。
- 结算记录义务落在 AC3 文本，不进代码——不在渲染器里为「可能的估宽不一致」预埋修正开关；修法 B 只在红断言实际定位到它时实施。

## 5. 缓存 lib_version 与回归比对落位（问题 4）

- 版本常量单点：`render.rs:6`，`mod.rs:31` 引用同一常量构造 CacheKey——升一处即全局失效，无第二处需要同步（grep 全库仅此两点 + README 文档引用）。
- 旧版本未命中单测落 `cache.rs` tests（钉字面量旧值，见 §1 AC4）。
- 坐标级回归落 `tests/diagrams_fixtures.rs`（或同目录新集成测试文件），基线快照落 `tests/diagrams/baseline/`，随代码入库。

## 6. G4 质量门与时序（问题 5）

- **不新增 crate / 依赖**：本设计全部改动落在既有 forge-ui 与 vendor，依赖守卫由 forge-lints 既有依赖边界检查承担（studio-ui-kit-reuse G6 AC2 已确认其存在），不新增检查——AC 措辞「不新增 crate，forge-ui 的内部依赖仍只有…」是现状保持断言，`cargo gate` 全绿即证据。
- **FORGE-PATCHES.md**：新增 forge.3 节，沿用现格式（位置 → 改动 → 为什么，FORGE-PATCHES.md:15-26），归 G1 修复任务写入；README.md:7-9 的版本号与补丁摘要同步。
- **diagrams/README.md**：归 G2 显示侧任务写入（§3 AC5）。
- **与 studio-ui-kit-reuse G6 时序**：该 spec 状态 awaiting_acceptance，G6 已标 met。其掩膜机制「绑定被替换预设组件的 ElementId 且必须与该元素 bounds 相交」（studio-ui-kit-reuse G1 第一条）——**diagrams 图区域不属于任何被替换预设，掩膜机制在结构上装不下它**；可行路径只有「本 spec 图尺寸改动在其收口整批比对之前完成」。见待裁决 3。

## 待裁决事项

1. **「只差渲染器补丁文件」的字面边界**：提交 B 的 diff 除 vendor 补丁外还含 `DIAGRAMS_LIB_VERSION` 升级与基线/回归快照文件的更新，严格字面上超出「渲染器补丁文件」。建议裁决：该口径限定为**逻辑修复 diff**（断言与估宽函数零改动、非 vendor 文件零逻辑改动），快照更新与版本常量随同提交并在结算记录注明；否则基线快照入库（AC2 明文要求）与该表述互斥。
2. **估宽函数落点**：AC1 要求估宽函数「先于渲染器修复单独合入」并被断言使用；若放 vendor 则与 AC3「只差渲染器补丁文件」矛盾。本设计放 forge-ui（`src/diagrams/text_width.rs`，纯函数 + 系数表单测）。若裁决者认为测试专用代码不应进 src，可改落 `tests/diagrams/` 共享 helper——二者均满足 AC，需拍板一个。
3. **G4 掩膜时序的实际可行性**：studio-ui-kit-reuse 掩膜按被替换预设 ElementId 声明且须与该元素 bounds 相交，图区域无法作为掩膜条目挂入；且该 spec 已 awaiting_acceptance、G6 已 met。需裁决：其收口整批比对是否已实际执行——已执行则本 spec 后合入无冲突（结算注明即可）；未执行则本 spec 的 forge.3 与显示侧改动必须排在其收口比对之前，任务拆解需体现该硬顺序。
4. **`svg_size` 显式报错的通道形态**：现签名 `(f32, f32)` 无错误通道，兜底 `(400., 300.)`（render.rs:43）删除后需显式失败路径。本设计建议 `Result<(f32, f32), Fallback>` + 复用/新增 `Fallback` 变体；AC 只说「显式报错」未定形态，若裁决要求 panic（渲染器保证输出尺寸、缺失属不变量破坏），调用点与测试需相应调整。
5. **显示尺寸换算的重复执行成本**：`svg_element` 每帧调用（GPUI 一次 notify 重建整页视图树，studio-ui-kit-reuse 渲染模型节），缓存命中的 SVG 字符串每帧重扫 font-size 与属性解析，成本未证。候选优化是把缓存值从 `String` 改为 `{ svg, sizing }` 结构（`CacheKey` 不变，AC 允许）；本设计按最小必要先不做，走查若暴露帧成本再改。是否预先接受该改法，待裁决。
