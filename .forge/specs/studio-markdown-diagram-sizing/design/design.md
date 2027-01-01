# 设计：Studio Markdown 中 mermaid 图的尺寸契约与完整可见

- spec：[../spec.md](../spec.md)（已批准）
- 档位：ui / function / docs / chore；本设计只出文档，不做线框图与原型
- 专家产出：[architect.md](architect.md)（架构）、[ui-usage.md](ui-usage.md)（界面使用方式）、[test-strategy.md](test-strategy.md)（测试策略）

本文按 Goal 汇总上述三份产出，与裁决逐条对齐；专家原稿与裁决不一致处，以本文「裁决」节为准。

## 1. 模块与依赖方向

```mermaid
graph LR
  subgraph ui["crates/forge-ui"]
    tw["diagrams/text_width.rs 新<br/>估宽纯函数"]
    sz["diagrams/sizing.rs 新<br/>尺寸契约换算纯函数"]
    rd["diagrams/render.rs<br/>svg_size / DIAGRAMS_LIB_VERSION"]
    md["diagrams/mod.rs<br/>gpui 装配 svg_element"]
    ca["diagrams/cache.rs<br/>CacheKey 不变"]
    ts["tests/diagrams/*<br/>断言 / 夹具 / 红快照 / golden"]
  end
  subgraph vd["vendor/mermaid-rs-renderer"]
    p["补丁 forge.3"]
    fp["FORGE-PATCHES.md"]
  end
  md --> sz --> rd
  md --> rd
  ts --> tw
  ts --> rd --> p
  p -.-> fp
```

- 估宽、尺寸换算、最小字号解析均为零 gpui 依赖的纯函数；gpui 装配只留在 `mod.rs::svg_element`。
- 依赖方向不变：forge-ui 内部依赖仍只有 forge-agents 与 forge-mcp，由 forge-lints 既有边界检查守卫，不新增检查、不新增 crate。
- 详见 architect.md §0。

## 2. G1 渲染器画布完整

### 2.1 断言与估宽函数（AC1）

- 估宽函数 `estimated_text_width(content, font_size)` 落 `src/diagrams/text_width.rs`，系数表（CJK 1.0em / ASCII 字母数字 0.6em / ASCII 窄标点 0.35em）由单测锁定；未知类别按 1.0em 保守高估。
- 断言落 `crates/forge-ui/tests/diagrams_fixtures.rs`：解析根 viewBox，对每个 `<text>` 按 text-anchor 三分支取边界，越界超出 `0.15 × 估宽 + 2px` 即红；失败消息携带文本内容与坐标。
- 断言只依赖 SVG 输出，不引用 vendor 内部布局结构——任何修法在断言面前等价。

### 2.2 红转绿的提交编排（AC2、AC3）

```mermaid
gitGraph
  commit id: "B0 渲染器基线（补丁前）"
  commit id: "A 估宽函数+断言+夹具+红快照+golden（冻结）"
  commit id: "B vendor 补丁 forge.3 + 版本常量 + 快照更新"
  commit id: "C svg_size 属性级解析"
  commit id: "D 显示侧尺寸契约"
```

- 提交 A 在 B0 上跑出红，越界快照与 golden 落 `tests/diagrams/baseline/`，随测试代码入库；此后估宽函数与断言冻结。
- 提交 C、D 与修复分离，避免污染「只差补丁」口径。

**裁决：AC3「只差渲染器补丁文件」按逻辑修复 diff 核验**——断言与估宽函数零改动、非 vendor 文件零逻辑改动（`render.rs` 仅版本常量行）；快照更新是被动的比对产物，随同一提交入库并在结算记录注明。核验命令口径：`git diff A..B --stat`，tests 路径下除快照数据外无逻辑改动。

### 2.3 逃逸路径与扩边时机（AC3）

两条候选在源码中的位置：

- 收夹失效：`bounds_with_edges` / `normalize_layout` 只计入中心标签（vendor layout/mod.rs:597-600、763-766），端点标签在画布定稿后落位（finalize.rs:25→54，label_placement.rs:153、2539、3320-3325）；标签半宽超过画布半宽时中心收夹对矩形无效。
- 估宽不一致：渲染器测量路径与 SVG 字形宽的系统性偏差，超出容差才触发。

设计不预设机制：修法 A 在 `resolve_all_label_positions` **之后**按端点标签矩形扩边并重写 width/height；修法 B 收敛 vendor 测量路径。扩边时机约束落为 vendor 侧测试（扩边放进落位前即红），不靠注释。

### 2.4 回归比对与缓存版本（AC4）

- golden：补丁前对 `vendor/mermaid-rs-renderer/tests/fixtures/` 全部夹具与 run-tasks 基准图提取坐标入库；补丁后逐项 diff，经归因分类器判定。放行：画布边界变化、随 viewBox 原点的整体平移、与估宽修正自洽的 `<text>` 及其标签底色 rect 位移；节点 rect、路径 d、字号零容差。分类器自身单测锁定。
- 缓存：`DIAGRAMS_LIB_VERSION`（render.rs:6）单点升 `0.2.2+forge.3`，`CacheKey` 不变；补一条钉住旧字面量 `0.2.2+forge.2` 不命中的单测。

### 2.5 svg_size 属性级解析（AC5）

- 先截根 `<svg …>` 开标签，在标签内按 `name="value"` 序列解析；width/height 缺失回落 viewBox；再缺失显式报错。
- **裁决：报错形态为 `Result<(f32, f32), Fallback>`**，走既有回退态（fail-closed），删除 `(400., 300.)` 兜底；调用点 `mod.rs:68` 适配。
- 变红用例：`<svg data-width-hint="1" width="120" height="80">` 在旧实现红、新实现绿；另覆盖带单位值与脏 token。

## 3. G2 显示侧尺寸契约

### 3.1 纯函数（AC1）

```rust
pub struct Sizing { pub display_w: f32, pub display_h: f32, pub min_font_px: f32 }
pub const MAX_DISPLAY_WIDTH: f32 = 900.0;
pub const MIN_EFFECTIVE_FONT_PX: f32 = 11.0;
pub fn diagram_sizing(svg: &str, inherent: (f32, f32), container_w: f32, viewport_h: f32, default_font_size: f32) -> Sizing
```

- 显示宽 = `clamp(container_w, equivalent_w, min(inherent_w, MAX_DISPLAY_WIDTH))`；等效宽 = `inherent_w × MIN_EFFECTIVE_FONT_PX ÷ min_font_px`。
- 最小字号解析与 `svg_size` 并列，从缓存命中的 SVG 字符串取；无显式字号或为零回落默认字号。缓存值仍为 SVG 字符串，`CacheKey` 逐字不变。
- 显示高 = 显示宽 × 高宽比；超过 `viewport_h × 0.8` 时按高缩宽，缩宽不低于等效宽，否则保持宽度随页纵向滚动。

**裁决：高封顶的按高缩宽受字号下限约束。** ui-usage.md §4.2 第 1 条「宽被压到等效宽以下时出横滚条」不成立，以该文 §3 判定图与 §5 状态表为准。

### 3.2 装配（AC2–AC4）

`mod.rs::svg_element` 改用 `diagram_sizing`：`img().w(px(display_w)).aspect_ratio(w/h)`，去掉 `w_full()`；横向滚动容器 `overflow_x_scrollbar` 沿用。

### 3.3 界面行为

三档窗口宽下的呈现、两层滚动的嵌套关系、状态词汇表（S0–S5b）、走查自检用法见 ui-usage.md §3–§6。走查入口取技能详情只读态，容器宽一律以元素树实测为准。

三条已知限制（降采样变虚、高密度屏偏软、8192px 光栅化上限）均不向用户提示：没有用户可执行对策，可读性由字号下限与走查取证承担（ui-usage.md §7）。

### 3.4 README（AC5）

`crates/forge-ui/src/diagrams/README.md` 新增「尺寸契约与已知限制」节：契约公式、两责任方边界、三条已知限制、可读性靠走查取证。归显示侧任务。

## 4. G3 验收夹具

- run-tasks 调度流程图经 `include_str!` 取自 `assets/skills/run-tasks/SKILL.md` 的 mermaid 块；测试侧解析源文取标签全集，断言每个串在某 `<text>` 中出现。
- 走查单场景内三档 `Step::Resize`（600 / 1180 / 1600），每档读正文滚动容器实际宽，断言显示宽、显示字号、图高三项上限。
- 弱断言「宽 > 100、高 > 50」替换为网格采样：图 bounding box 内不少于 5×5，非 SVG 画布底色占比不低于 2%；判定逻辑下沉单元层，harness 新增 `Step::ProbeGrid` 承接。
- 显示字号无元素树观察面，走查用推导式「最小字号 × 显示宽 ÷ 固有宽」，与集成层同一解析函数，不做第二实现。
- 连线不穿节点：边路径每段不少于 8 点采样，圆角矩形命中区按 rect 的 rx，排除阴影区与标签文字区，两端锚定节点与自身标签豁免；判定器为纯几何单元测试，对基准图的接入为集成测试。

详见 test-strategy.md §1、§2、§5。

## 5. G4 质量门

- `cargo gate` 全绿；vendor 补丁过 cargo deny；FORGE-PATCHES.md 新增 forge.3 节（位置 → 改动 → 为什么），归 G1 修复任务。
- **裁决：G4-2 的 AC 已修订。** studio-ui-kit-reuse 的 G6 已收口，其掩膜机制按被替换组件的 ElementId 声明，图区域在结构上挂不进去，因此不动掩膜；本 spec 结算记录注明 G6 已收口，并对技能详情页的图区域单独做一次修复前后截图比对，确认变更只落在图区域。
- 新增 `Step::ProbeGrid` 属走查 harness 增量，不是界面面，不进掩膜核对。

## 6. 测试分层与预算

| 层 | 覆盖 | 用例数（估） |
|---|---|---|
| 单元 | 系数表、anchor 三分支、容差、svg_size 解析、最小字号解析、尺寸换算、常量 pin、缓存旧版本、几何采样器、占比分类器、diff 归因分类器 | ≈32 |
| 集成 | 基准图文本层断言、标签全集、色与 foreignObject、边穿越、全夹具 golden 回归 | ≈8 组 × 夹具数 |
| 走查 | 三档 Resize 上限、横滚、ProbeGrid、图高封顶 | 1 场景 ≈12 步 |

替身清单为空：渲染器是 vendored 源码，测试进程内真实调用，无进程外依赖。逐 AC 归层见 test-strategy.md §1。

**裁决：只要求产品行为跨平台。** 估宽依赖 fontdb 系统字体，红快照与 golden 仅取证机有效，评审复跑限同机；不给 vendor 测试注入捆绑字体。

## 7. 沿用的默认取值

以下各项专家有明确倾向且不越界，按默认取值：

- `DIAGRAMS_LIB_VERSION` 旧值 pin 是变更强制器，不加 lint。
- 回归白名单若因真实修法需动节点几何，届时在结算中扩并留记录。
- 估宽系数表在红基线跑完后复核实测偏差再冻结。
- 横滚条沿用 gpui-kit 既有形态，外观不设判据，走查只断在场且可滚。
- 小图在宽档保持左对齐。
- 高封顶随页滚动后横滚条移出视口的可发现性，登记待走查。
- 显示尺寸换算每帧对缓存 SVG 重解析，暂不优化，走查暴露帧成本再改。

## 8. 交付物清单

| 产物 | 执笔 | 状态 |
|---|---|---|
| design/design.md | 主会话汇总 | 本文 |
| design/architect.md | architect | 已交付 |
| design/ui-usage.md | ui-designer | 已交付 |
| design/test-strategy.md | test-master | 已交付 |
