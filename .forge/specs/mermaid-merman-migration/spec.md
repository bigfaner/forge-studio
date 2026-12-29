# Mermaid 渲染引擎迁移至 merman 0.14.0（全图族 + Shoal 布局 + 主题遮线）

## 用户旅程

```mermaid
flowchart LR
    U(("开发者")) --> M["在 Studio 打开含 Mermaid 的 Markdown 预览"]
    M --> C{"缓存命中?"}
    C -->|"命中"| SHOW["直接展示缓存 SVG"]
    C -->|"未命中"| BG["后台线程调用 merman 0.14.0<br/>all-diagrams + layout-shoal + 系统字体"]
    BG -->|"成功"| CACHE["写入 LRU 缓存并刷新视图<br/>应用主题色 + 不透明边标签底色"]
    BG -->|"不支持 / 超长 / 解析失败"| FB["回退等宽代码块 + 错误提示 Pill"]
    CACHE --> SHOW
```

- **根本需求界定**：现网 `vendor/mermaid-rs-renderer 0.2.2 + forge.5` 虽已叠加 5 个本地布线补丁，但面对带中文长标签、多分支汇聚与回边成环的流程图仍频繁出现连线穿节点、文字被遮挡、边标签引号未剥离与箭头打结。参考 Zed IDE（PR `#57644` / `#67920`）演进路径，将底层渲染引擎整体迁移为纯 Rust 无头引擎 `merman 0.14.0`，并保留完整 35 种图族支持。
- **意图推断**：`enhancement` + `refactor`。保持 `crates/forge-ui/src/diagrams/` 对外调用契约（异步后台渲染、64 条 LRU 缓存、32 KiB 上限、回退规则、尺寸适配）不变，仅替换底层渲染引擎与主题适配层，消除 `vendor/` 维护负担。

## 方案

- **引擎与布局**：引入 `merman = "0.14.0"`，启用 `all-diagrams`、`svg`、`parity-svg`、`layout-shoal`、`system-fonts`（不启用 `layout-elk`，避免引入 EPL-2.0 协议）。请求使用 `with_auto_output_profile()`（兼容带 `<br/>` HTML 折行标签的流程图）+ `with_prefer_shoal_layout(true)`。
- **字体与预热**：进程内复用单例 `merman::Renderer` 与 `NativeFontContext`（`NativeFontOptions::default().with_system_fonts(true)`），由启动阶段 `diagrams::warm_up` 在后台线程完成一次性系统字体加载与最小流程图预热，不阻塞 UI 线程。
- **全图族分类**：`parse.rs` 支持列表对齐 `merman` `all-diagrams` 全部 35 种图族（原 `radar-beta` 从不支持改为支持），其余未识别关键字保持 `Verdict::Unsupported("无法识别图类型")`。
- **主题映射与边标签遮线**：`theme.rs` 通过 `merman::theme`（`ThemeSelection` / `ThemeDocument` + `with_background`）将 `cx.theme()` token 映射至 `merman` 主题，并将边标签底色设为不透明画布底色 `theme.background`，解决默认半透明底色导致的线穿文字问题。
- **缓存失效**：更新 `DIAGRAMS_LIB_VERSION` 为 `"merman-0.14.0"`，确保所有进程内缓存自然失效重算。
- **清理 vendor**：删除 `vendor/mermaid-rs-renderer/` 与根 `Cargo.toml` 中 `[patch.crates-io]` 对应条目。

## 改动范围

- **改动文件清单**：
  - `Cargo.toml`（删除 `[patch.crates-io]` 中 `mermaid-rs-renderer` 条目；受保护文件，实现阶段需审批）
  - `Cargo.lock`（随依赖切换更新）
  - `vendor/mermaid-rs-renderer/`（整体删除）
  - `crates/forge-ui/Cargo.toml`（替换 `mermaid-rs-renderer` 为 `merman 0.14.0` 与 `merman-export 0.14.0`）
  - `crates/forge-ui/src/diagrams/render.rs`（切换渲染调用、单例 `Renderer` / `NativeFontContext`、更新 `DIAGRAMS_LIB_VERSION`）
  - `crates/forge-ui/src/diagrams/theme.rs`（`DiagramTheme` 映射至 `merman` 主题与不透明边标签背景）
  - `crates/forge-ui/src/diagrams/parse.rs`（更新为 `merman` 全 35 图族关键字清单）
  - `crates/forge-ui/src/diagrams/mod.rs`（适配 `warm_up` 预热流程）
  - `crates/forge-ui/src/diagrams/README.md`（更新引擎版本、35 图族支持矩阵与主题映射表）
  - `crates/forge-ui/tests/diagrams_fixtures.rs`（更新既有断言，新增 `to-tasks`、`studio-schedule-manage`、`radar-beta` 用例）
  - `crates/forge-ui/tests/visual/scenarios/diagrams.rs`（补充/更新走查截图验证）
- **复用核销**：复用现有 `diagrams/cache.rs`、`diagrams/fallback.rs`、`diagrams/markdown.rs`、`diagrams/sizing.rs` 与 `mod.rs` 异步调度框架，不新增独立渲染管线。
- **官方核销与 Spike 取证**：已在 `.forge/spikes/mermaid-merman/` 实测 `merman 0.14.0`（`MIT OR Apache-2.0`，MSRV `1.95` <= 本仓 `1.100`）：`to-tasks` 与 `studio-schedule-manage` 经 `parity-svg` + `layout-shoal` + `NativeFontContext` 热渲染中位数 121–125 ms，布线与中文排版全面优于现网。

## 交付档位

`ui`、`internal-api`、`function`、`chore`、`docs`

## Goals 与验收判据

### Goal 1：切换底层 Mermaid 渲染引擎至 merman 0.14.0（全图族 + Shoal 布局）

- **AC-1.1**：根 `Cargo.toml` 移除 `[patch.crates-io]` 中的 `mermaid-rs-renderer` 条目且 `vendor/mermaid-rs-renderer/` 目录已删除。`[chore]`
- **AC-1.2**：`crates/forge-ui/Cargo.toml` 引入 `merman` `0.14.0`（启用 `all-diagrams`、`svg`、`parity-svg`、`layout-shoal`、`system-fonts`，不启用 `layout-elk`）并移除 `mermaid-rs-renderer` 依赖。`[chore]`
- **AC-1.3**：`crates/forge-ui/src/diagrams/render.rs` 改用进程级复用的 `merman::Renderer`、`NativeFontContext` 与 `with_auto_output_profile()` + `with_prefer_shoal_layout(true)` 渲染 SVG，并将 `DIAGRAMS_LIB_VERSION` 更新为 `"merman-0.14.0"`。`[internal-api]`
- **AC-1.4**：`crates/forge-ui/src/diagrams/parse.rs` 覆盖 `merman` `all-diagrams` 全部 35 种图族关键字（含 `radar-beta`），未识别关键字仍返回 `Verdict::Unsupported("无法识别图类型")`。`[function]`
- **AC-1.5**：`crates/forge-ui/src/diagrams/mod.rs` 的 `warm_up` 在后台线程预热 `NativeFontContext` 与最小流程图，不阻塞 UI 主线程。`[internal-api]`

### Goal 2：主题映射与边标签遮线

- **AC-2.1**：`crates/forge-ui/src/diagrams/theme.rs` 将 `DiagramTheme` 的应用主题色（明暗模式背景、前景、主色、次色、边框、静音前景）映射为 `merman` 主题配置，无硬编码色值。`[function]`
- **AC-2.2**：渲染输出 SVG 的边标签背景使用不透明画布底色（`theme.background`），连线不透过边标签文字显示。`[internal-api]`

### Goal 3：复杂流程图质量、文档更新与真机走查验收

- **AC-3.1**：`crates/forge-ui/tests/diagrams_fixtures.rs` 集成测试更新并通过，覆盖 `to-tasks`、`studio-schedule-manage`、含 `<br/>` 中文折行标签、带引号边标签与 `radar-beta`。`[internal-api]`
- **AC-3.2**：`crates/forge-ui/src/diagrams/README.md` 更新为 `merman 0.14.0` 架构、35 图族支持矩阵与主题映射说明，清除 `mermaid-rs-renderer` 与 vendor 补丁残留。`[docs]`
- **AC-3.3**：在真实应用走查（`--profile walkthrough`）中，Markdown 预览渲染 `to-tasks` 与 `studio-schedule-manage` 流程图在明/暗主题下连线无穿节点、文字无重叠遮挡、边标签引号已剥离且底色遮线清晰。`[ui]`
