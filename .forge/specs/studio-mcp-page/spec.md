# Studio MCP 页：forge 服务在各 Agent 的登记形态、条目预览与安装提示

```yaml
spec: studio-mcp-page
created: 2026-12
status: 待评审（设计评审通过，建议级已吸收）
前置: studio-shell-skills-experts（应用壳、页面注册表、组件、exe 定位）；install-kernel（改动面与其在途修订的 install/ 重叠，排在它之后）
后续: studio-mcp-manage（自定义 MCP 与按 Agent 登记移除——本 spec 只做查看）
参照: .forge/specs/forge-studio/design/prototype/studio-v2.html（renderMcpPage）、crates/forge-agents/src/{format.rs,layout.rs,definition.rs,install/}
```

## 用例图

```mermaid
flowchart LR
    U["开发者"] --> P["MCP 页：选 Agent · 看登记形态与状态 · 看条目与提示"]
    P --> Shell["应用壳（按页面注册表渲染）"]
    Shell -.建页.-> P
    P --> R1["install::mcp_registration"]
    P --> R2["install::mcp_registered"]
    R1 --> DEF["Agent 定义：McpFormat · 落点 · 重复策略 · 提示"]
    R1 --> TN["forge_mcp::tools::TOOL_NAMES<br/>（仅 eager 形态需要）"]
    R2 --> D["各 Agent 用户级配置文件"]
```

## 用户旅程

1. 开发者点侧栏「MCP」：左栏是各 Agent，每条显示显示名、用户级落点形态与登记状态徽标。
2. 选中一个 Agent：右栏显示登记描述——形态、文件路径或注册表说明、重复策略、状态；文件解析不了时标琥珀并显示原因。
3. 「条目预览」显示该 Agent 将写入的条目文本；注册表形态显示可复制的手工登记与移除命令。
4. 右栏列出该 Agent 的安装提示。

## 方案

- **按 Agent 建模**：正本只有一个内置服务 `forge`，没有「MCP 清单」；差异全在落地形态——`McpFormat { Registry, JsonEntry, JsonEntryWithEagerTools, Toml }`（Claude 用户级经 `claude mcp add`、Claude 项目级 `.mcp.json`、Antigravity 带 eager 清单的 `mcp_config.json`、Codex `config.toml`）。原型的多服务、新增、删除、启用开关没有正本支撑，不做。
- **读面由安装内核提供**（`forge_agents::install`，首参 `Agent`）：
  - `mcp_registration(agent, scope, root, exe, eager_tool_names)`：形态、文件路径或注册表说明、重复策略、将写入的条目文本，注册表形态附手工登记/移除命令；条目文本与安装写入走同一渲染与序列化函数（JSON 为 pretty 加换行，TOML 为 forge 表段），不复制。
    测试口径：文件里的 forge 条目与读面条目文本解析后相等。
  - `mcp_registered(agent, scope, root)`：读盘返回已登记 / 未登记 / 注册表形态（不读盘）/ 文件不可解析（带文件名前缀的原因）；不写盘。**已登记 = 服务键存在**（与 `uninstall` 的 `remove(SERVICE)` 同口径），不校验条目的 command 是否与当前 exe 一致。
    读面对注册表形态不发起外部命令：集成测试以拒绝执行的替身命令执行器证明，并断言手工命令文本与 `registry` 的输出生成函数一致。
- **eager 工具清单**：Antigravity 形态预览需要 `TOOL_NAMES`，取 `forge_mcp::tools::TOOL_NAMES`，与 `install::run` 的注入同源（用户裁决 A：forge-ui 对 forge-mcp 的依赖仅限于此）。
- **注册表形态的状态**：经外部 `claude` CLI 登记，本页不跑外部命令，如实标「注册表登记，需在 Claude Code 内查看」，并给手工命令。
- **安装提示**：读 `definition.install.hints`，按 `HintScope` 过滤——本页只看用户级，`ProjectOnly` 的提示不显示。
- **架构约束**：沿用应用壳 spec 的组件化、模块化、layout 分层；只在 `pages.rs` 加一条登记，复用 `widgets` 的页头、徽标行、等宽文本块。
- **不做**（留给 `studio-mcp-manage`）：自定义 MCP 的新增/编辑/删除/启用、按 Agent 的登记与移除（登记与移除随 Agent 集成页按 Agent 整体执行）。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-agents/src/install/{mod.rs,mcpjson.rs,mcptoml.rs,registry.rs}` | 新增公开读面 `mcp_registration`、`mcp_registered`；复用既有条目渲染与读写函数 |
| `crates/forge-agents/tests/mcp_read.rs`（新增） | 读面集成测试：四种形态写入后读回一致；卸载后未登记；非法文件 |
| `crates/forge-ui/src/mcp_page.rs`（新增） | 页面模块：业务状态 + 迁移函数 + 页 layout |
| `crates/forge-ui/src/pages.rs` | 加一条登记 |
| `crates/forge-ui/src/catalog.rs` | 复用 exe 定位；加 MCP 登记状态的读盘封装 |

## tiers 交付档位

- `internal-api`：forge-agents 的两个读面，临时目录集成测试（注册表形态用替身命令执行器）。
- `function`：页面注册与业务状态的纯逻辑，单元测试。
- `ui`：页面交互与呈现，release 构建截图走查。
- `chore`：依赖边界不变，质量门。

## Goals

1. G1 MCP 读面
   - AC: forge_agents::install 新增公开读面 mcp_registration(agent, scope, root, exe, eager_tool_names)：返回 forge 服务的登记描述——落点形态（注册表 / JSON 条目 / 带 eager 清单的 JSON 条目 / TOML 表）、文件路径或注册表说明、重复策略、将写入的条目文本，注册表形态附可复制的手工登记与移除命令；条目文本与安装写入走同一渲染与序列化函数（JSON 为 pretty 加换行，TOML 为 forge 表段），不复制（internal-api）
   - AC: forge_agents::install 新增公开读面 mcp_registered(agent, scope, root)：读盘返回登记状态——已登记、未登记、注册表形态（不读盘）、文件不可解析（带文件名前缀的原因）；不写盘。已登记 = 服务键存在，不校验条目的 command 是否与当前 exe 一致（internal-api）
   - AC: 两个读面有集成测试：临时目录经 install 写入后，文件里的 forge 条目与读面条目文本解析后相等、状态为已登记，三种文件形态都覆盖；注册表形态断言手工登记与移除命令文本与 registry 的输出生成函数一致、状态为注册表形态，并以拒绝执行的替身命令执行器证明读面不发起外部命令；卸载后为未登记；非法文件返回明确错误且不写盘（internal-api）
2. G2 MCP 页
   - AC: MCP 页经页面注册表登记，应用壳代码零改动；页面业务状态为纯数据结构，状态迁移有单元测试（function）
   - AC: 左栏列出 AGENTS 清单中的每个 Agent，每条显示显示名、用户级落点形态与登记状态徽标（ui）
   - AC: 右栏显示所选 Agent 的登记描述：落点形态、文件路径或注册表说明、重复策略、登记状态；文件不可解析时标琥珀并显示原因（ui）
   - AC: 「条目预览」显示所选 Agent 将写入的条目文本，内容来自 forge_agents 的公开读面；注册表形态显示手工登记与移除命令并可复制（ui）
   - AC: 右栏列出该 Agent 的安装提示，按作用域过滤（仅项目级的提示不在用户级视图显示）（ui）
3. G3 质量门
   - AC: cargo gate 全绿；forge-ui 的内部依赖仍只有 forge-agents 与 forge-mcp，且本 spec 不新增依赖（chore）
   - AC: 界面走查使用 release 构建截图取证一张（ui）