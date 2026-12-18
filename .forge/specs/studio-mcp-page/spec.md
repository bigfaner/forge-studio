# Studio MCP 页：forge 服务在各 Agent 的登记形态、条目预览与安装提示

```yaml
spec: studio-mcp-page
created: 2026-12
status: 已批准；读面已并入 capability-views（用户裁决），本 spec 只做页面
前置: studio-shell-skills-experts（应用壳、页面注册表、组件、exe 定位）；capability-views（mcp_view）
后续: studio-mcp-manage（自定义 MCP 与按 Agent 登记移除——本 spec 只做查看）
参照: .forge/specs/forge-studio/design/prototype/studio-v2.html（renderMcpPage）、.forge/specs/capability-views/design/architecture.md（McpView 字段表）
```

## 用例图

```mermaid
flowchart LR
    U["开发者"] --> P["MCP 页：选 Agent · 看登记形态与状态 · 看条目与提示"]
    P --> Shell["应用壳（按页面注册表渲染）"]
    Shell -.建页.-> P
    P --> V["mcp_view → McpView<br/>（capability-views 交付）"]
    V --> DEF["Agent 定义：McpFormat · 落点 · 重复策略 · 提示"]
    V --> D["各 Agent 用户级配置文件"]
```

## 用户旅程

1. 开发者点侧栏「MCP」：左栏是各 Agent，每条显示显示名、用户级落点形态与登记状态徽标。
2. 选中一个 Agent：右栏显示登记描述——形态、文件路径或注册表说明、重复策略、状态；文件解析不了时标琥珀并显示原因。
3. 「条目预览」显示该 Agent 将写入的条目文本；注册表形态显示可复制的手工登记与移除命令。
4. 右栏列出该 Agent 的安装提示。

## 方案

- **按 Agent 建模**：正本只有一个内置服务 `forge`，没有「MCP 清单」；差异全在落地形态——`McpFormat { Registry, JsonEntry, JsonEntryWithEagerTools, Toml }`。原型的多服务、新增、删除、启用开关没有正本支撑，不做。
- **数据只来自 McpView**：形态、落点或注册表说明、重复策略、条目文本、手工命令、提示与登记状态全部取自 `mcp_view` 的 `McpView`（capability-views G1/G2 交付）。本页不调用 `install::mcp_*`；eager 工具清单由 `catalog` 注入 `mcp_view`，页面不接触 `forge_mcp`。
- **注册表形态的状态**：视图如实标「注册表登记，需在 Claude Code 内查看」，本页不跑外部命令，只展示手工命令。
- **安装提示**：视图已按作用域过滤——本页只看用户级，`ProjectOnly` 的提示不在 McpView 里。
- **架构约束**：沿用应用壳 spec 的组件化、模块化、layout 分层；只在 `pages.rs` 加一条登记，复用 `widgets` 的页头、徽标行、等宽文本块。
- **不做**（留给 `studio-mcp-manage`）：自定义 MCP 的新增/编辑/删除/启用、按 Agent 的登记与移除（登记与移除随 Agent 集成页按 Agent 整体执行）。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-ui/src/mcp_page.rs`（新增） | 页面模块：业务状态 + 迁移函数 + 页 layout；数据经 `forge_agents::views::mcp_view` |
| `crates/forge-ui/src/pages.rs` | 加一条登记 |
| `crates/forge-ui/src/icons.rs`、`assets/icons/mcp.svg` | 导航图标：与现有 skills.svg 同族的线条 SVG |
| `crates/forge-ui/src/catalog.rs` | 复用 exe 定位；调用 `mcp_view` |
| `lints/rules/` 与 `lints/rule-tests/` | ast-grep 源码扫描规则：forge-ui 内出现 `install::mcp_` 即红（改受保护文件，用户已批准） |

## tiers 交付档位

- `function`：页面注册与业务状态的纯逻辑，单元测试。
- `ui`：页面交互与呈现，release 构建截图走查。
- `chore`：依赖边界不变，质量门。

## Goals

1. G1 MCP 页
   - AC: MCP 页经页面注册表登记，应用壳代码零改动；页面业务状态为纯数据结构，状态迁移有单元测试（function）
   - AC: 左栏列出 AGENTS 清单中的每个 Agent，每条显示显示名、用户级落点形态与登记状态徽标（ui）
   - AC: 右栏显示所选 Agent 的登记描述：落点形态、文件路径或注册表说明、重复策略、登记状态；状态为不可用时标琥珀并显示原因（ui）
   - AC: 「条目预览」显示所选 Agent 将写入的条目文本，内容来自 McpView；注册表形态显示手工登记与移除命令并可复制（ui）
   - AC: 右栏列出该 Agent 的安装提示，按作用域过滤（仅项目级的提示不在用户级视图显示）（ui）
2. G2 质量门
   - AC: cargo gate 全绿；forge-ui 的内部依赖仍只有 forge-agents 与 forge-mcp，且本 spec 不新增依赖（chore）
   - AC: lints 源码扫描新增一条规则：crates/forge-ui/src 下任何文件出现 install::mcp_ 即红——MCP 页数据只经 forge_agents::views 取得；规则有正反两例测试（chore）
   - AC: 界面走查使用 release 构建截图取证一张（ui）
