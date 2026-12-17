# Markdown 预览的 Mermaid 图渲染：diagrams 模块与规范

```yaml
spec: studio-markdown-diagrams
parent: forge-studio
created: 2026-12
status: 草稿
前置: studio-shell-skills-experts（技能页/专家团页的 Markdown 预览）；capability-views（两页数据源改 View，收口后接入）
参照: .forge/specs/forge-studio/design/prototype/studio-v2.html（mermaid.js 渲染的流程图）、gpui-kit PR #3685（Merman 封装设计，不合入不等）、.forge/spikes/mermaid-rendering/
```

## 背景与裁决

- 原型用 mermaid.js 画图；GPUI 无浏览器，仓库正本里的 mermaid 块目前按代码块显示源文。
- 用户裁决：**不自研布局引擎**，用现成 Rust 渲染库产出 SVG、经 GPUI 的 SVG 渲染器显示；**不等 gpui-kit 合入 #3685**。
- 用户裁决：**库能渲染的图类型全部渲染，不人为降级**；只有库不支持或解析/渲染失败才退化为代码块（带一行错误提示，不静默）。
- 用户裁决：封装放**专门目录** `crates/forge-ui/src/diagrams/` 统一管理，附规范文档。
- 候选库：[Merman](https://github.com/Latias94/merman)（Zed 编辑器在用，对齐 Mermaid 12.4，有 CJK 文本测量回调）、[mermaid-rs-renderer](https://github.com/toeverything/mermaid-rs-renderer)（23 类图）。选型由 G1 Spike 定。
- **消费方不限于两页**（用户告知）：Forge Studio 后续会在应用内查看 spec.md 等文档。因此 Markdown 渲染（frontmatter 表格、mermaid 图、代码块）必须收成 `widgets` 的**单一共享入口**（输入 markdown 文本 + 主题 token，输出渲染结果，页面不感知块类型分支），diagrams 模块只对该入口负责；G3 的两页接入是首个消费者，文档查看页（另立 spec）直接复用，不再各写一份 `markdown_block`。

## 用例图

```mermaid
flowchart LR
    U["开发者"] --> P["技能页 / 专家团页 Markdown 预览"]
    P --> M["```mermaid 代码块"]
    M --> D["diagrams 模块（统一入口）"]
    D -->|库支持| SVG["渲染库 → SVG → GPUI"]
    D -->|不支持 / 失败| F["等宽代码块 + 错误行"]
```

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-ui/src/diagrams/`（新增） | 统一入口、渲染与缓存、回退；`README.md` 规范 |
| `crates/forge-ui/src/{skills_page,experts_page}.rs` / `widgets.rs` | Markdown 预览的 mermaid 块走 diagrams |
| 根 `Cargo.toml` | 加所选渲染库依赖 |
| `.forge/adr/` | 选型 ADR |
| `.forge/spikes/mermaid-rendering/` | Spike 产物（不入 git） |

## tiers 交付档位

- `docs`：选型 Spike 与 ADR，逐条判据。
- `function`：diagrams 模块，fixture 测试按结构比较 SVG。
- `ui`：两页接入，release 截图走查。

## Goals

1. G1 选型 Spike
   - AC: 在 Windows release 构建上对 Merman 与 mermaid-rs-renderer 各做一轮 Spike：flowchart（LR/TB、subgraph、带条件标签的边——仓库正本全部在用的类型）必验，其余按各库宣称的图类型清单逐类验证（sequence、state、class、er、gantt、pie、mindmap、timeline、gitGraph、quadrant、xychart 等，库支持多少验多少）；每类含一个中文节点/标签样例；产出 SVG 并经 GPUI 渲染到窗口截图；记录构建是否通过（MSRV、字体依赖）、每类图是否正确、中文是否被裁切/错位、单图渲染耗时；结论落 ADR（选哪个库、为什么、库本身不支持的类型清单）（docs）
   - AC: Spike 产物（样例 .mmd、SVG、截图、耗时表、各库类型支持矩阵）落 .forge/spikes/mermaid-rendering/README.md，不入 git（docs）
   - brief: 选定渲染库并证实它在 Windows + GPUI + 中文下可用。不等 gpui-kit #3685 合入。
2. G2 diagrams 模块
   - AC: forge-ui 新增 diagrams 模块（crates/forge-ui/src/diagrams/），对外只有一个入口：输入 mermaid 源文本与主题 token，返回可渲染元素；库能渲染的图类型全部渲染，只有库不支持或解析/渲染失败时才回退为等宽代码块并带一行错误提示，不静默、不人为降级（function）
   - AC: diagrams 模块附规范文档 diagrams/README.md：支持清单 = 来源库的类型支持矩阵（附库版本）、回退规则、主题 token 到 SVG 样式的映射（颜色走主题，不硬编码）、资源上限（源长度、渲染耗时、并发、缓存键）、缓存与失效规则（function）
   - AC: 每类支持的图有一个 fixture 测试（.mmd → SVG 快照按结构比较，不比像素）；中文标签 fixture 不裁切；非法源码与库不支持的类型回退代码块有测试（function）
   - brief: 专门目录、统一入口、规范文档、测试覆盖；支持范围随库，不降级。
3. G3 Markdown 预览接入
   - AC: 技能页与专家团页的 Markdown 预览中，```mermaid 代码块渲染为图（走 diagrams 模块），其它代码块保持现状；库不支持或解析失败的 mermaid 块显示代码块 + 错误行；release 截图各一张（含一张流程图与一张含中文节点的图）为证（ui）
   - brief: 接入 Markdown 预览。
