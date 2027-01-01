# Studio 走查修复一：启动形态、窗口图标与三处布局偏差

```yaml
spec: studio-walkthrough-fixes-1
created: 2026-12
status: 草案
前置: studio-shell-skills-experts（应用壳、组件）；capability-views（技能页/专家团页/集成页）
后续: studio-mcp-page（进行中，互不阻塞）
来源: 用户试用 forge-studio 走查反馈（2026-12-18）
```

## 用例图

```mermaid
flowchart LR
    U["开发者"] --> L["双击启动 → 无 cmd 窗口、任务栏有品牌图标"]
    U --> S["技能页 / 专家团页：Agent 选项下拉选"]
    U --> I["集成页：chip 贴合内容、表格无空白列"]
    U --> N["落盘差异说明：一字段一行"]
```

## 用户旅程

1. 开发者双击 `forge-studio.exe`：只出现应用窗口，任务栏与标题栏左上角显示铁砧图标。
2. 开发者在技能页切到「Agent 渲染」视图：Agent 选择是下拉框，展开后列出全部可接入 Agent。
3. 开发者进「Agent 集成」页：左栏每张 Agent 卡片的「未装 N 项」chip 贴合文字宽度；表格「磁盘落点」列吸收剩余宽度，最后一列是「操作」列。
4. 开发者点开「落盘差异说明」浮层：每个字段独占一行，字段值完整可见。

## 方案

- **启动形态**：`crates/forge-ui/src/main.rs` 顶部加 `#![cfg_attr(windows, windows_subsystem = "windows")]`（inner 属性不能用 `#[cfg(windows)]` 门控）。副作用：release 构建不再有 stdout；当前启动路径无控制台日志依赖，仅在此留痕，不设判据。
- **窗口图标**：GPUI 0.3 在 Windows 不暴露窗口图标 API（`WindowParams.icon` 仅 x11），窗口/任务栏图标来自 exe 嵌入资源。新增 `crates/forge-ui/build.rs` 用 `winresource`（winres 的维护中 fork）把 `crates/forge-ui/assets/studio-icon.ico` 编入；`[build-dependencies]` 精确钉版，不进产品依赖树。
- **图标产物**：`assets/studio-icon.ico` 由 `assets/studio-icon.svg` 经固定工具生成（16–256 七档），生成命令随资产入库；`.ico` 与 `.svg` 均入 git，`build.rs` 只消费 `.ico`、不调生成工具。
- **应用身份**：`cx.set_app_identity("dev.forge.studio", "Forge Studio")`（gpui 0.3 `App::set_app_identity`，Windows 下设置 AppUserModelID，使任务栏分组稳定）；契约要求在打开任何窗口之前调用，须放在 `run_app` 内 `gpui_kit::open_window` 之前。
- **Agent 选项下拉**：技能页与专家团页「Agent 渲染」视图的 `segmented` 换为 gpui-kit `Select`（`SelectState<D>` delegate 制，参照 hooks_page 既有用法），选项来自 `catalog::agent_display_names()`；数量不固定，segmented 平铺会随 Agent 增多挤爆工具栏。Select 回调给 `&str` 而非 index，需经 `position()` 映射后派发 `SetPreviewAgent(usize)`。
- **集成页 chip**：`render_agent_cards` 里 pill 的父容器是 `div()` 竖向排列，子元素被横向拉伸；pill 包 `h_flex()` 即贴合内容（同仓 mcp_page 已有同型写法）。
- **集成页空白列**：gpui-kit `Column.width` 只有 `Pixels` 定值，无弹性宽度机制；当前落点列宽由视口计算，表格尾部另有一列 12px 占位列。修复为删除尾部占位列，落点列继续按视口计算吸收剩余宽度；「操作」列保持 `fixed_right`。
- **落盘差异说明**：`floating_note_panel` 的字段网格 `chunks(2)` → 每字段一行；面板宽度由内容驱动（取标题行与最长字段行的最大宽度加横向内边距），替代当前 `w(px(520.))` 定值。
- **`InstallRequest.claude` 命名**：`forge-agents` 内该字段实为「Claude Code 用户级安装请求」的通用形态，命名以具体 Agent 名误导；按其真实语义改名（名称由实现时按调用面定）。该结构体无 serde 派生、无磁盘格式与 MCP 工具 schema 面，改名不破坏对外契约；调用方跨 crate（forge-cli、forge-ui），以工作区编译通过证明迁移完整。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-ui/src/main.rs` | `cfg_attr(windows, windows_subsystem)` |
| `crates/forge-ui/build.rs`（新增）、`crates/forge-ui/Cargo.toml` | winresource 嵌 ico；`[build-dependencies] winresource` 精确钉版 |
| `crates/forge-ui/assets/studio-icon.{svg,ico}`（新增） | 品牌图标与生成产物 |
| `crates/forge-ui/src/lib.rs` | `set_app_identity`，先于 `open_window` |
| `crates/forge-ui/src/skills_page.rs`、`experts_page.rs` | segmented → Select；`&str` → index 映射 |
| `crates/forge-ui/src/integration_page.rs` | pill 包 h_flex；删尾部占位列 |
| `crates/forge-ui/src/widgets.rs` | 字段网格单列；面板宽度内容驱动 |
| `crates/forge-agents/src/**`、`crates/forge-cli`、`crates/forge-ui` 调用方 | `InstallRequest.claude` 改名 |
| `crates/forge-ui/tests/visual/*` | segmented 锚点改 Select（skills 三处 `skills-agent-seg`）；experts 页补 Agent 下拉切换场景；落点列复用窄/宽双档截图 |
| 启动形态取证（release 真机，不入 tests/visual） | 双击启动截图/录屏；exe 资源提取 |

## tiers 交付档位

- `ui`：启动无控制台窗口、窗口图标、下拉、chip、空白列、字段单列，release 真机截图走查
- `function`：`InstallRequest` 改名，工作区编译与单元测试
- `chore`：build.rs 与依赖边界，质量门与 `cargo tree` 判据

## Goals

1. G1 启动形态与窗口图标
   - AC: `cargo build --release -p forge-ui` 产出的 exe 双击启动只出现应用窗口，不出现控制台窗口（ui）
   - AC: 任务栏与窗口左上角显示铁砧火花图标，而非系统默认图标（ui）
   - AC: exe 资源含 16–256 七档图标条目（资源提取机械核验）（chore）
2. G2 页面布局修复
   - AC: 技能页与专家团页「Agent 渲染」视图的 Agent 选择为下拉控件，选项来自 `catalog::agent_display_names()`，选中后预览切换（ui）
   - AC: 集成页左栏 Agent 卡片的状态 chip 贴合文字宽度，不撑满卡宽（ui）
   - AC: 集成页表格「磁盘落点」列吸收剩余宽度，最后可见列为「操作」列，无空白列（ui）
   - AC: 「落盘差异说明」浮层每个字段独占一行，任意字段值不出现省略号截断（ui）
3. G3 命名与质量门
   - AC: `forge-agents` 内 `InstallRequest` 及其构造面无 `claude` 字段或参数名，全部调用方迁移，`cargo test --workspace` 全绿（function）
   - AC: `cargo gate` 全绿；`cargo tree -p forge-ui --edges normal` 无 winresource（仅在 build-dependencies）（chore）
