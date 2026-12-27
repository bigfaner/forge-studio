# 桌面键鼠优先：6 组核心快捷键与命令面板

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) -->|"Cmd/Ctrl+K"| P["gpui-kit Command 命令面板: 秒跳项目 / 路线图 / 规格 / Agent 分段 / 设置"]
  U -->|"Cmd+[ / Cmd+] 或 Alt+Left/Right"| H["浏览历史后退与前进 (含脏检查拦截)"]
  U -->|"Cmd+B / Cmd+Shift+B"| T["一键切换左右抽屉零竖条折叠"]
  U -->|"方向键 + Enter"| L["左树与技能/专家列表无鼠标浏览打开"]
  U -->|"Esc"| E["全局分层退出: 弹窗返回栈 -> 弹层 -> 输入框/脏编辑 -> 筛选 -> 右抽屉"]
  U -->|"Cmd+S / Cmd+F"| W["编辑器保存 · 聚焦当前页搜索框"]
```

**根本需求界定**：作为 `studio-v5-ui-overhaul` **Wave 5（全页面就位后的桌面键鼠收官）**，基于 `gpui-kit` 原生 `command::{Command, CommandState, CommandGroup, CommandItem}` 与 `kbd::Kbd` 落地 `⌘K` 快速跳转面板、独立浏览历史前进/后退栈与 6 组核心桌面快捷键及全局分层 `Esc` 焦点仲裁。

**意图**：`enhancement`。

**前置与架构守卫**：

- 复用 Wave 2 的 `Studio` 左右栏零竖条折叠状态、Wave 3 的 `dialog_stack::try_pop()` 与「设置」页、Wave 4 的 Agent 五分段与脏检查确认钩子。
- `crates/forge-ui/src/shell/{nav_history,shortcuts,command_palette}.rs` 同步纳入 `lints/rules/forge-ui-page-no-direct-*.yml` 与 `forge-ui-no-startup-precompute.yml` 守卫面；`nav_history` 脏检查经页面向壳发射轻状态/回调协作，不 downcast 具体页面类型。
- 跨平台按键绑定与 `TestAppContext` 测试统一采用 GPUI `secondary` 修饰符（macOS `cmd` / Win·Linux `ctrl`），后退/前进双平台映射表（macOS `⌘[`/`⌘]` vs Win·Linux `Alt+←`/`Alt+→`）抽成纯数据表由单测双侧钉住。

## 方案

### 1. 6 组核心快捷键与平台修饰键

| 快捷键（macOS / Win·Linux） | 作用范围 | 行为 |
|---|---|---|
| `⌘K` / `Ctrl+K`（`secondary-k`） | 全局（配顶栏轻量按钮 + `Kbd`） | 打开基于 `gpui-kit` `Command` 的快速跳转面板（索引当前项目路线图/里程碑/规格、概览/Bug 台账/Agent 五分段/设置页、以及已登记项目切换；回车直达） |
| `⌘[` · `⌘]` / `Alt+←` · `Alt+→` | 全局（配顶栏后退/前进图标钮） | 沿 `nav_history` 浏览历史后退/前进（区别于面包屑归属链，遇未保存编辑态先走脏检查确认） |
| `⌘B` / `Ctrl+B` 与 `⌘⇧B` / `Ctrl+Shift+B` | 全局 | 复用顶栏 `PanelLeft` / `PanelRight` 同一折叠状态位，收起后 `0px` 零竖条 |
| `↑` · `↓` + `Enter` | 左树、技能/专家列表、命令面板 | 键盘上下移动焦点并自动滚入视口，回车打开目标 |
| `Esc` | 全局分层仲裁（单次只退一层） | 严格按序：`dialog_stack` 退回来源弹窗或关闭顶层弹窗 → 关闭打开的 `Popover`/`Select` → 输入框失焦或编辑态退出（脏则弹确认）→ 清除当前页活跃筛选/Pin 高亮 → 收起右侧信息栏 |
| `⌘S` / `Ctrl+S` 与 `⌘F` / `Ctrl+F` | 页面上下文 | `⌘S` 触发当前技能/专家编辑器保存；`⌘F` 聚焦当前页搜索框（左树/集成/技能/专家/Bug 台账） |

### 2. 焦点仲裁纪律

- 焦点在 `Input` / `Textarea` 内时：`↑` / `↓` / `Enter` 归输入框自身不被列表劫持；`secondary-k/s/f` 与 `Esc` 正常响应。
- 活跃模态 `Dialog` 打开时：除 `Esc` 与弹窗自身键位（如文档弹窗 `←`/`→`）外，快捷键不穿透触发底层页面跳转。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/shell/{nav_history,shortcuts,command_palette}.rs`（新）、`shell.rs` | 新建/改 | 浏览器式历史栈、平台键位表与 `bind_keys`、分层 `Esc` 仲裁、基于 `gpui-kit` `Command` + `Kbd` 的命令面板与顶栏后退/前进/`⌘K` 按钮 |
| `crates/forge-ui/src/common/wire.rs`、`common/widgets/capability_shell.rs`、`{skills_page,experts_page,integration_page}.rs`、`pages/project/{overview,roadmap_xray,milestone,spec_detail,ledger}.rs` | 改 | 列表 `↑`/`↓`/`Enter` 键盘焦点与滚动跟随、`⌘S` 保存、`⌘F` 搜索聚焦、筛选/Pin/右栏 `Esc` 退层接口 |
| `lints/rules/`、`crates/forge-ui/tests/keyboard_ergonomics.rs`（新）、`tests/visual/scenarios/`、`.forge/specs/forge-studio/design/ui-design.md` | 新建/改 | `shell/**/*.rs` 纳入组件预设 lint 守卫面；`TestAppContext` 6 组快捷键与焦点仲裁集成测试 + 历史栈/平台键位纯函数单测 + 命令面板走查截图；`ui-design.md` §3.3 与 §8 同步 |

## tiers 交付档位

- `ui`：`gpui-kit` `Command` 命令面板、顶栏后退/前进与 `⌘K` 按钮、列表键盘焦点高亮与走查截图。
- `internal-api`：`TestAppContext` 组装真实窗口与焦点树验证 6 组快捷键、输入框防劫持、模态防穿透与分层 `Esc` 退层顺序。
- `function`：`nav_history` 前后跳与截断状态机、双平台键位映射表、命令条目模糊匹配排序纯函数单测。
- `docs`：`ui-design.md` 快捷键章节同步。

## Goals 与 AC

### Goal 1 命令面板、导航历史与左右栏快捷键

- `⌘K`（`secondary-k`）在任意页面打开基于 `gpui-kit` `Command` 的快速跳转面板并聚焦输入，支持模糊检索并回车直达项目切换、当前项目路线图/里程碑/规格、项目页、Agent 五分段与设置页。〔ui〕
- `⌘[` / `⌘]`（Win/Linux `Alt+←` / `Alt+→`）与顶栏后退/前进按钮沿真实浏览历史回退与前进（无历史时禁用，遇脏编辑态先触发离开确认）。〔ui〕
- `⌘B`（`secondary-b`）与 `⌘⇧B`（`secondary-shift-b`）复用顶栏 `PanelLeft` / `PanelRight` 状态一键切换左右栏零竖条收起/展开。〔ui〕

### Goal 2 列表键盘导航与编辑/搜索快捷键

- 项目导航左树与技能/专家列表支持 `↑` / `↓` 移动焦点、`Enter` 打开目标并自动滚动保持焦点项在视口内。〔ui〕
- 技能与专家编辑器内按 `⌘S`（`secondary-s`）触发保存（非编辑态无副作用）；含搜索框的页面按 `⌘F`（`secondary-f`）聚焦当前页搜索框。〔ui〕

### Goal 3 焦点仲裁、分层 `Esc` 与双层测试守卫

- `Esc` 严格按「弹窗返回栈/关闭弹窗 → Popover/Select → 输入框失焦/脏编辑确认 → 清除筛选或 Pin 高亮 → 收起右侧信息栏」逐级退出，单次按键只退一层；`shell/**/*.rs` 同步纳入组件预设 lint 守卫面。〔internal-api〕
- `TestAppContext` 集成测试覆盖全部 6 组快捷键（使用 `secondary` 修饰符）、焦点在 `Input`/`Textarea` 内时 `↑`/`↓`/`Enter` 不被劫持、以及模态 `Dialog` 打开时快捷键不穿透。〔internal-api〕
- `nav_history` 历史栈状态机、macOS/Win·Linux 后退前进双平台键位映射表与命令模糊匹配排序由纯函数单元测试钉住。〔function〕

### Goal 4 设计文档同步

- `ui-design.md` §3.3 与 §8 同步 6 组核心快捷键与命令面板口径。〔docs〕

### Goal 5 整链 UI 一比一核查

**整条编排链收口后的最终 UI 对照终版原型与设计文档逐页核查，差异呈用户裁决。**

- 对照 .forge/specs/forge-studio/design/prototype/studio-v5.html 与 ui-design.md，逐页核查整条编排链落地后的最终 UI：每页产出同尺寸应用截图与原型对应视图的并排证据及逐项核对清单（布局分区、组件形态、文案、状态词汇），除 ui-design.md §6 与 §8 已裁决的取舍外无未登记差异；差异项逐条列出并呈用户裁决，不就地修改。〔ui〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`；终版原型见 `.forge/specs/forge-studio/design/prototype/studio-v5.html`。Goal 5 以该原型为逐页核查基准，已裁决的取舍以 `ui-design.md §6` 与 `§8` 为准。
