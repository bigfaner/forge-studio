# 测试策略：studio-markdown-diagram-sizing

> 岗位：test-master（方案层产物，不含测试代码）。被测面：渲染器画布契约（G1）+ 显示侧尺寸契约（G2）+ 验收夹具（G3）+ 质量门（G4）。
> 阅读基础：spec.md、`query_spec` Goals/AC 全文、`crates/forge-ui/src/diagrams/`（render.rs / mod.rs / cache.rs / markdown.rs / README.md）、`vendor/mermaid-rs-renderer/`（text_metrics.rs、tests/layout_suite.rs）、走查设施 `crates/forge-ui/tests/visual/harness.rs` 与 `scenarios.rs`、AGENTS.md 场景索引、docs/conventions/quality-gate.md。

## 0. 总体分层判断

判据是装配位置，不是工具习惯：

- mermaid 渲染器是 vendored 源码，经 `render_svg()`（crates/forge-ui/src/diagrams/render.rs:18）在**测试进程内**真实调用——没有任何进程外依赖需要替身。因此「渲染 SVG → 解析 → 断言」整链是**灰盒集成**（测试进程内组装真实 parse + layout + render 链），不是黑盒。
- 纯计算（估宽系数表、尺寸换算、属性级解析、几何采样器、像素占比分类器）是**白盒单元**。
- 只有「真实装配链上用户可观察的显示行为」（窗口尺寸 → 容器宽 → img bounds）必须走**进程内视觉走查（黑盒）**——本项目走查设施即 e2e 层（harness.rs:1「进程内视觉走查：真实 Application + 真窗口驱动场景」）。

**替身清单：全空**。被测链无进程外依赖、无网络、无文件 IO（fontdb 系统字体扫描在进程内，见待裁决 1）；无需任何注入缝，code-master 接口清单与本清单空对接。铁律自然满足：正式装配路径零测试痕迹。

## 1. 逐 AC 归层表

| AC | 验证层 | 理由（为何低层不够/为何不上走查） |
|---|---|---|
| G1-1 全部 `<text>` 落 viewBox + 估宽系数表 + text-anchor 三分支 + 容差 | 集成（断言本体）+ 单元（系数表、anchor 边界、容差公式锁定） | SVG 输出由进程内渲染链产生；走查只能看到光栅化位图，看不到 `<text>` 坐标，必须留在 SVG 文本层 |
| G1-2 修复前基线必红 + 越界快照入库 | 集成 + 流程纪律（见 §3） | 红证据来自同一集成测试在旧渲染器提交上的运行 |
| G1-3 修复后转绿、只差补丁文件 | 集成 + git 核验流程（见 §3） | 「只差补丁」是提交拓扑事实，用 git diff 核验，不是测试断言 |
| G1-4 夹具坐标级回归比对 + lib_version 缓存不命中 | 集成（golden 比对）+ 单元（缓存） | 比对是 SVG 字符串级操作；缓存不命中是 CacheKey 白盒行为（cache.rs:93 已有同型测试） |
| G1-5 render.rs 属性级解析 + 变红用例 | 单元（render.rs tests） | 纯字符串解析函数 svg_size（render.rs:23），白盒直测 |
| G2-1 尺寸换算纯函数 + 最小字号解析回落 | 单元 | 纯函数，零依赖；不上走查 |
| G2-2 不放大（显示宽上限） | 走查 | 上限行为最终由 gpui 布局（img().min_w/w_full/aspect_ratio，mod.rs:73-77）落实，公式单测锁不住布局结果 |
| G2-3 缩到字号下限 + 横滚 | 走查 | 缩放与滚动容器行为是装配链可观察面 |
| G2-4 图高封顶 viewport×0.8 | 走查 | 同 G2-2，bounds 是布局结果 |
| G2-5 README 契约文档 | docs 质量门核对项（§6） | 无测试层 |
| G3-1 run-tasks 图夹固化 + 标签全集在场 | 集成 | include_str! 取正本（assets/skills/run-tasks/SKILL.md:10-31），进程内渲染断言 |
| G3-2 三档窗口宽走查 | 走查 | Step::Resize 语义只有真窗口有 |
| G3-3 ProbePixel 网格采样 ≥5×5、非底色 ≥2% + 空白必红反例 | 单元（采样器与占比分类器）+ 走查（接入） | 采样器是纯像素函数，空白画布反例在单元层用合成图像即可必红，不必烧走查 |
| G3-4 边路径采样不穿节点 + 密度不足必红反例 | 单元（几何采样器）+ 集成（基准图接入） | 纯几何计算；反例「密度不足即红」是对采样器自身的单元测试 |
| G4-1 / G4-2 质量门与时序 | chore 质量门核对项（§6） | 无测试层 |

层间纪律核对：无一条 e2e 断言可被集成/单元覆盖后仍留在走查——网格采样与边穿越的**判定逻辑**下沉单元，走查只保留「真实窗口装配后触发」；反之显示宽/高/字号上限无任何低层能锁（布局是 gpui 干的），不降级。

## 2. 单元/集成层方案（逐断言）

### 2.1 估宽函数与 SVG 文本层断言（G1-1、G1-3、G3-1）

- **落点**：估宽与 SVG 解析是断言侧工具，进 forge-ui 的测试支撑代码（`#[cfg(test)]` 或 `pub(crate)` test-support 模块），**不进 vendor**、不新建 crate（G4-1 约束）。
- **系数表锁定**（单元）：CJK 全角 1.0em / ASCII 字母数字 0.6em / ASCII 窄标点 0.35em——每类一条代表性字符断言，混合字符串断言按字符逐个累加；空串与未知类别（如 emoji）定一条裁决规则（建议：未知按 1.0em 保守高估，宁红勿漏）。
- **text-anchor 三分支**（单元）：start→[x, x+w]、middle→[x−w/2, x+w/2]、end→[x−w, x]；缺失 text-anchor 默认 start。
- **容差公式**（单元）：越界判定 `boundary_outside = 距边界超出 0.15×估宽 + 2px`；常数用具名测试值走公式断言，不复制实现表达式。
- **集成断言本体**：`render_svg(run-tasks 调度流程图)` → 解析全部 `<text>`（x/y/text-anchor/字号/font-family 内联属性）→ 逐个对照根 viewBox（含 0.15×w+2 容差）→ 任一越界即红，失败消息携带文本内容与坐标（红快照的取材来源，见 §3）。
- **标签全集在场**（集成，G3-1）：从 SKILL.md 正文的 mermaid 源提取节点/边标签字符串全集（测试侧解析源文，不手抄），断言每个串作为某 `<text>` 的内容出现。
- **文字色 ≠ 背景色、无 foreignObject**（集成）：文本 fill 与画布底色（theme.rs 映射的 background）字符串比较；`assert!(!svg.contains("foreignObject"))`。
- **无 foreignObject 也是结构 pin**：它同时防渲染器将来改走 HTML 溢出走私有通道。

### 2.2 render.rs 属性级解析（G1-5）

- 现实现是子串匹配（render.rs:24-30 `svg.split(name)`），现有测试 render.rs:59-69 将被替换。
- **变红用例（针对旧实现）**：`<svg data-width-hint="1" width="120" height="80">`——旧实现 `split("width")` 命中 `data-width-hint` 取值 "1" 解析失败或错值；属性级解析取 `width="120"`。此用例在旧实现上红、新实现绿，即 AC 要求的「能变红」。
- **回落链**：width/height 缺失→viewBox；再缺失→**显式报错**（签名从 `(f32, f32)` 改为 `Result`，mod.rs:68 调用点同步）——测试断言 `<svg></svg>` 为 Err 而非现返回的 (400, 300)（render.rs:43）。
- **陷阱用例**：width 值带单位（"100%"）或非数值时不误读；viewBox 内前导字母（transform 残片）不污染数字提取——旧实现 render.rs:34-41 用 `filter_map(parse)` 会跳过脏 token，新实现需按定位提取，这条也应在旧实现上红。

### 2.3 尺寸换算纯函数（G2-1）

- **落点**：forge-ui diagrams 模块内新纯函数（输入：容器宽、固有宽/高、图内最小字号；输出：显示宽/高，或结构体含有效字号），零依赖 gpui 类型以外的纯值类型，便于白盒。
- **锁定用例**：
  - 不放大：固有宽 600 < 容器 1200 < MAX 900 不成立时取 min(固有, MAX)=600；
  - MAX 封顶：固有 2000、容器 1600 → 显示宽 900；
  - 等比缩：固有 2000、容器 600、最小字号 14 → 显示宽 = 2000×11/14 ≈ 1571 > 600 → 取 600；
  - 缩停下限：固有 2000、容器 400、最小字号 14 → 等效宽 1571 > 400 → 显示宽 400？**否**——契约是「再窄停止缩小出横滚」，即显示宽停在等效宽 1571，容器 400 装不下出横滚。此分支是契约最易打错补丁处，必须单独锁。
  - 高封顶：显示高 = 显示宽×高宽比 > viewport×0.8 时先缩宽——封顶耦合 viewport，viewport 作参数传入保持纯函数。
- **最小字号解析**（单元）：与 svg_size 并列的解析器，从 `<text font-size="…">` / style 内联取最小值；无显式字号或解析为 0 → 回落默认字号（theme font_size）。用例含多字号取最小、font-size="0" 回落、缺失回落。
- **常量 pin**：`MAX_DISPLAY_WIDTH = 900`、`MIN_EFFECTIVE_FONT_PX = 11` 各一条常量相等断言——调参动常量必红，提醒同步检查契约不受影响（AC 原文「调参只动常量不动本条」的可执行形态）。

### 2.4 缓存 lib_version 不命中（G1-4 后半）

- cache.rs:93 `miss_on_changed_source_or_version_or_theme` 已锁键语义，**不需要新缓存逻辑测试**。需要的是版本确实递增的守卫：单测断言 `DIAGRAMS_LIB_VERSION != "0.2.2+forge.2"`（render.rs:6 的旧值 pin）——补丁合入时此测试红，强制升版，防「改了渲染器忘升版导致旧 SVG 命中缓存」这一真实事故路径。

### 2.5 边路径采样与圆角矩形命中区（G3-4）

- **判定逻辑全部下沉单元**（纯几何，操作对象是测试侧解析出的 path d 采样点与节点 rect）：
  - 采样器：每段按段长均匀取 ≥8 点含两端点；
  - 命中区：节点 rect + rx 圆角（圆角外角豁免——点在圆角象限内且距圆心 > r 即不命中）；阴影区、标签文字区、边两端锚定节点与其自身标签排除；
  - **必红反例**：构造一条已知穿过节点rect 的折线——a) 用足够密度的采样器跑 → 红；b) 用「每段 2 点」的劣化采样器跑同一几何 → 绿。断言 a 红 b 绿即锁定「采样密度不足即红」这一判据本身（这是对判定器的元测试，不是对渲染器的）。
  - 段-矩形相交参考实现已在 vendor/mermaid-rs-renderer/tests/layout_suite.rs:17（`segment_intersects_rect`），测试侧可按同语义重写，不引 vendor 内部符号。
- **集成接入**：对基准图（run-tasks 调度流程图）真实渲染输出跑该判定器。

### 2.6 ProbePixel 网格采样器（G3-3）

- **占比分类器下沉单元**：`grid_sample(image_region, canvas_bg, n) → 非底色占比`，n≥5 强制；单元用合成图像锁定：
  - 均匀填充画布底色的合成图 → 占比 0 → **必红**（空白画布反例，AC 原文要求）；
  - 底色上画任意异色笔画的合成图 → 占比 > 2% → 绿；
  - n 参数传 4 → 断言拒绝（防静默降采样密度）。
- **走查接入**：现设施 `Step::ProbePixel { at, expected: Rgb }`（harness.rs:95-98）是单点单色探针，承载不了网格占比断言——需在 harness 增设一个网格步（如 ProbeGrid），在图 bounding box 内取图并调单元层分类器。这是走查设施改动，属实现任务，本方案只声明接缝位置。

### 2.7 夹具坐标级回归比对（G1-4 前半）

- **golden 快照方案**：补丁前基线提交上，对 `vendor/mermaid-rs-renderer/tests/fixtures/`（layout_suite.rs:300 同一夹具集）+ run-tasks 基准图渲染全部 SVG，把**坐标提取结果**（每图：viewBox、width/height、每条 text/path/rect 的位置数字与文本内容）存为 JSON golden 入库（tests 侧 fixture 目录，与红快照同批提交）。
- **补丁后集成测试**：重渲染全部夹具，与 golden 逐项 diff，diff 项经分类器判定：
  - 允许 ①：根级画布边界（viewBox 四元组、svg width/height）变化；
  - 允许 ②：`<text>` x/y 位移（文本内容不变），且可归因——全局平移量等于 viewBox 原点变化量（归一化平移），或该 text 相对画布原点的位移伴随其估宽修正（估宽改动只影响标签落位）；
  - 允许 ③：随标签位移联动的边标签底色 rect（edge_label_background）同步位移；
  - 其余任何坐标扰动（节点 rect、路径 d 形状变化）→ 红。
- 判定器本身单元锁定：构造含「节点位移」的伪 diff 必红、含「纯标签位移」的伪 diff 必绿。

## 3. 红转绿流程的可核验组织（G1-2/G1-3）

提交拓扑是核心证据，测试组织保证它可机械核验：

```mermaid
gitGraph
  commit id: "B0 渲染器基线（补丁前）"
  commit id: "A: 断言+估宽+红快照+golden（冻结）"
  commit id: "B: 渲染器补丁（只含 vendor）"
```

1. **冻结合入（提交 A）**：估宽函数、全部 SVG 文本层断言、越界文本快照（在 B0 上跑出的红输出：文件名/文本/坐标/期望边界）、夹具 golden、必红反例，一次提交入库；此后红绿之间这些文件不得改动。
2. **红留痕**：提交 A 上的红不靠口述——快照文件本身即红证据，且集成测试在 A 提交可重放复红（评审可 `git checkout A && cargo test -p forge-ui <过滤>` 复跑）。快照落在测试代码同目录（tests/fixtures/），**随测试代码入库**，满足 AC「随测试代码入库留痕」。
3. **修复提交（B）**：只允许触碰 `vendor/mermaid-rs-renderer/`（补丁 + FORGE-PATCHES.md）+ `DIAGRAMS_LIB_VERSION` 常量。核验方式（写入结算的核对命令口径）：`git diff A..B --stat` 仅含 vendor 路径与 render.rs 版本常量行；`git diff A..B -- crates/forge-ui/tests/ :!vendor` 为空。
4. **转绿**：B 上集成测试全绿；绿运行再生成的越界快照与入库快照逐文件比对一致（同一渲染器输出确定性前提，见待裁决 1）。
5. **逃逸路径记录**：AC 要求结算写明由红断言定位出的真实逃逸路径——这是结论文档不是断言；核对项归 impl checkpoint（retro）与 FORGE-PATCHES.md 条目双重落点，质量门核对清单（§6）检查两处均在场且互相一致（修法描述 vs 补丁 diff）。

## 4. 回归比对的归因判定（§2.7 补充）

「只允许画布边界扩张或估宽修正引起的标签位移」的操作化定义：

1. 逐夹具计算全局平移 Δ = 新 viewBox 原点 − 旧 viewBox 原点（归一化重平移）；
2. 每个 `<text>`：若 |位移 − Δ| ≤ 容差（同 §2.1 容差公式），归为「随画布整体平移」，放行；
3. 超 Δ 的剩余位移只允许出现在 `<text>` 及其联动 label 背景 rect 上，且方向/量级与该标签估宽变化自洽（新旧估宽差 × anchor 分支）——不自洽即红；
4. 节点 rect、连线 path 的 d、字号 font-size：**零容差**（估宽修正不改字号；画布扩张不改节点布局——AC 语义下节点几何应稳定；若补丁确需改节点几何，属「其它机制」，须先在待裁决提出扩白名单）。

## 5. 走查层方案（G2-2/3/4、G3-2/3）

现有设施对齐：`Step::Resize`（harness.rs:61-63）语义即窗口尺寸，已有先例 scenarios.rs:909-917（Resize 后 ExpectState 断 viewport）；元素 bounds 经 `window.find(id)` / test_support 取（scenarios.rs:187-197 现行 mermaid 弱断言所在，将被替换）。

走查场景设计（单场景复用，内部三档 Resize，非三场景——省冷启动成本，见预算）：

| 步骤 | 断言 | 归 AC |
|---|---|---|
| 打开 run-tasks 技能 Markdown 预览，图 settle 稳定（复用 settle_when/settle_stable 模式） | mermaid 块在场 | G3-1 |
| `Step::Resize 600` → 从元素树读正文滚动容器实际宽作容器宽 | 显示宽 ≤ min(容器宽, 固有宽, MAX)；显示字号 ≥ 11；图高 ≤ viewport×0.8 | G3-2 |
| 同上 `Step::Resize 1180` | 同上三上限 | G3-2 |
| 同上 `Step::Resize 1600` | 同上；且显示宽 = min(固有宽, 900)（不放大正例档） | G2-2、G3-2 |
| 最窄档（600）横滚断言 | 图 img bounds 宽 > 滚动容器 clip 宽，且 `diagram-scroll` 容器（mod.rs:70）横向可滚（元素树读出内容宽 > 容器宽，配合既有 Step::Scroll 做一次横向滚动验证内容位移） | G2-3 |
| `Step::ProbeGrid`（新步，§2.6）在图 bounding box 内 ≥5×5 采样 | 非画布底色占比 ≥ 2% | G3-3 |

- **替换弱断言**：scenarios.rs:193-194 的 `宽>100、高>50` 由 ProbeGrid 步替换，不留双保险（AC 明令替换）。
- **显示字号的可观察面**：字号不是元素树属性——走查侧用「有效字号 = 最小字号 × 显示宽 ÷ 固有宽」从 img bounds + svg_size 固有宽推导，固有宽与最小字号来自集成层已锁定的解析函数（同一函数跨层复用，不做第二实现）。推导式本身被 §2.3 单测锁住，走查只断言推导输入输出的契约结果。见待裁决 2。
- 走查档位纪律：`--profile walkthrough`，取证加 `--release`（quality-gate.md:6-8）；单点验证用 `FORGE_VISUAL_ONLY`。

## 6. 预算配比

执行成本随层指数增长，预算压向快层；慢层只收真实装配链。

| 层 | 用例数（估） | 内容 | 优先级 | 门禁位置 |
|---|---|---|---|---|
| 单元 | ≈32 | 系数表 3-4、anchor 3、容差 2、svg_size 解析 6（含变红 2）、最小字号解析 4、尺寸换算 6、常量 pin 2、采样器+命中区 5、占比分类器 3、diff 归因分类器 2 | P0（红转绿冻结件优先） | 提交门禁（快层） |
| 集成 | ≈8 组 ×夹具数 | 基准图文本层断言组 1、标签全集 1、色/foreignObject 2、边穿越 1、golden 回归 1 组 × 全部夹具（vendor tests/fixtures + run-tasks） | P0 | 提交门禁；golden 全量在补丁收口任务跑一次（全量仅属回归面） |
| 走查 | 1 场景 ≈12 步 | 三档 Resize 上限断言 ×3、横滚 2、ProbeGrid 1、图高封顶 3 | P1 | 收口/发布轮（慢层），取证 --release |
| chore/docs | 核对项 6 条 | 见下 | P2 | cargo gate |

chore/docs 质量门核对项：① `cargo gate` 全绿；② 不新增 crate、forge-ui 内部依赖仍只 forge-agents/forge-mcp（lints/架构检查覆盖）；③ vendor 补丁过 cargo deny；④ FORGE-PATCHES.md 新条目与补丁 diff 一致（§3.5）；⑤ G2-5 README 条款六点逐条在场（README.md 现缺显示契约章）；⑥ G4-2 时序：本 spec 图尺寸改动先于 studio-ui-kit-reuse G6 掩膜比对，或其掩膜清单已声明图区——管线核对，非测试。

## 7. 待裁决事项

1. **渲染输出的跨机确定性**：估宽（fontdb 系统字体实测，text_metrics.rs:12）与字形渲染依赖机器安装字体；红快照、golden 坐标比对、绿运行复红都假设「同一环境可复现」。裁决点：a) golden/快照是否注明「仅在取证机有效」，评审复跑限定同机；b) 是否让 vendor 测试加载捆绑测试字体（fontdb 注入）换取确定性——后者是 vendor 改动，超出本 spec 补丁范围，需单独裁决。
2. **显示字号无直接元素树观察面**：走查侧推导字号依赖「最小字号解析 + svg_size 固有宽」跨层复用。若裁决认为推导不可接受，备选是在显示侧实现里给 img 挂携带有效字号的 test-support 属性（正式路径零测试后门红线允许 test_support 通道，但需 code-master 确认接缝）。倾向推导方案（零侵入）。
3. **回归白名单边界**：§4 规定节点 rect/路径 d/字号零容差。若红断言定位出的真实逃逸路径需要动节点几何或连线重排（spec 已声明不预设机制），G1-4 的「不得有其它坐标扰动」将与修法冲突——届时按 AC G1-3 的「若采用边界扩边，必须在标签落位之后」口径在结算中扩白名单并留裁决记录，不在方案层预设。
4. **`DIAGRAMS_LIB_VERSION` 升版守卫**（§2.4）是对常量旧值的 pin，补丁合入后此测试永远绿、不再防回归——它是「变更强制器」不是守卫。可接受；若要长期守卫需 lint（如 vendor diff 与版本常量同提交检查），属 lints 层裁决。
5. **走查设施需新步**：`Step::ProbeGrid`（§2.6）与横向滚动位移验证对既有 harness 是增量改动——harness 属走查公共设施，改动面是否需要同步声明到 studio-ui-kit-reuse 的掩膜核对（G4-2），建议拆解时在任务卡 context 标注。
6. **容差口径的锚点**：容差 0.15×估宽+2px 按 AC 是「单边越界判定」容差。估宽函数与渲染器真实测宽（fontdb）之间的系统性偏差（CJK 系数 1.0em 可能高估/低估）若普遍超出该容差，会误红/误绿——红基线运行本身就是对此容差的实测；若红基线上大量文本以「容差内」放行而截图明显裁边，须回调系数表而非放宽断言。裁决点：红基线跑完后复核一次系数表实测偏差再冻结。
