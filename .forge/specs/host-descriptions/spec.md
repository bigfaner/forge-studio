# Agent 应用定义单源：三个 agent 应用的差异收成一份声明式定义

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。承接 [agy-install](../agy-install/spec.md)、[codex-install](../codex-install/spec.md)、[task-dispatch](../task-dispatch/spec.md)、[codex-dispatch](../codex-dispatch/spec.md) 交付的三应用接入。独立 refactor，不挂路线图。用法示意见 [design/declarative-usage.md](design/declarative-usage.md)。

术语：**agent 应用**指承载 Forge 的外部应用（Claude Code、Antigravity、Codex），对应命令行 `--agent` 的取值。Forge 自己派出的专家与 worker 子代理另用专名，不叫 agent。

## 1. 用户旅程

```mermaid
flowchart LR
    dev(("开发者")) -->|"forge install --agent X"| inst["forge-cli install"]
    dev -->|"forge hook <入口> --agent X"| hook["forge-cli hook"]
    app["agent 应用进程"] -->|"MCP 调用"| mcp["forge-mcp"]
    inst --> D["forge-agents<br/>每个 agent 应用一份声明式定义"]
    hook --> D
    mcp --> D
    newx(("接第四个 agent 应用的人")) -->|"只加一份定义"| D
```

根本需求界定：Claude Code、Antigravity、Codex 的全部差异只在 `forge-agents` 的一份声明式定义里出现一次；forge-cli 的安装与 hook、forge-mcp 的专家探测只留应用无关的解释器。三者装出的文件、hook 输出、提示文案逐字节不变。

意图：`refactor`。三份接入 spec 各自交付后，差异以 `match` 分支散落在 forge-cli 与 forge-mcp 的 11 个文件、三份互不相认的枚举（`Agent`、`Host`、`ProbeHost`）里；会话前缀表与专家目录表在两个 crate 各写一遍，加一个应用要改多处，`if starts_with` 链与并列臂漏改不报错。

## 2. 方案

**应用定义**：`forge-agents` 模块里的 `Agent` 枚举（`ClaudeCode`、`Antigravity`、`Codex`）与每个应用一条 `const` 定义，`definition()` 返回 `&'static AgentDefinition`。定义是纯数据，按事物分组（身份、安装、hook），不做一个扁平大结构。落点按「每应用 × 每范围」各一条显式布局，字段必选性由类型收口，不做前缀模板插值。

**必须数据化的差异全集**（本文是唯一清单；AC 不逐项点名，由行为判据间接验证）：

| 组 | 内容 |
|---|---|
| 身份 | `--agent` 取值（`cli_name`）；会话前缀与事件台账应用标签不在定义里，由 forge-dispatch 的会话身份规则提供（`crates/forge-dispatch/src/session_identity.rs`） |
| 落点 | 用户级与项目级各一条：指令文件、技能目录、专家目录、权限文件、hooks 文件、MCP 配置文件；必选字段不用 `Option` |
| MCP 配置 | 配置格式；重复条目策略（跳过 ∣ 覆写） |
| 资产渲染 | 工具名前缀、提问工具名、派发工具名、专家工具名映射表、专家档案格式、专家文件形态 |
| hook 安装 | 条目表（应用事件名 × 匹配器 × 入口）；hooks 配置的顶层键与分组形状；卸载后空 `hooks` 键是否保留 |
| hook 运行 | 输入字段名表；worker 判定策略；按入口的必填字段表；工具调用形状（平铺 ∣ 嵌套，派发工具别名）；信封格式与各入口的填充值 |
| hook 行为 | worker-start 装配策略（合并注入 ∣ 普通注入）；会话参数并入策略（合并 ∣ 覆写） |
| MCP 调用识别 | 工具名前缀，或服务器名 / 工具名 / 参数三个字段名 |
| 提示 | 安装完成后的提示文案清单，按应用 × 范围给出 |

**格式枚举**：三个按文件格式命名的枚举，以格式为臂，不以应用为臂，臂可携带该格式的常量参数：

- 专家档案格式（Markdown frontmatter ∣ TOML）
- MCP 配置格式（注册表 ∣ JSON 条目 ∣ JSON 条目带 eager 工具清单 ∣ TOML）；MCP 条目形状由格式决定
- hook 信封格式（`hookSpecificOutput` 形 ∣ `decision` 形）；信封模板挂在格式上，应用定义只引用格式并给出各入口的填充值

**解释器**：forge-cli 的 `install/*` 与 `hook/*`、forge-mcp 的专家探测改读定义，按定义里的格式与行为枚举分派，不按应用分派。forge-cli 保留 clap 派生的命令行枚举，改名 `AgentArg`，加一处穷尽 `From<AgentArg> for Agent`，对 `AgentArg` 的 `match` 只出现在 `From` 与 `as_str`。forge-mcp 不保留 `ProbeHost`：专家探测经 `ExpertProbe` trait 由装配层注入（`crates/forge-mcp/src/server.rs`，生产实现在 `crates/forge-cli/src/expert_probe.rs`），会话前缀反查读 forge-dispatch 的 `session_identity::executor_of`。

**内部组织**：forge-agents 分三层，对外只有一套 API。统一 API 以 `Agent` 或 `&AgentDefinition` 为入参，调用方不按应用名分支；通用解释器只按格式与行为枚举分臂，不含应用名；每个应用的特有信息只在 `src/agents/<应用>.rs` 一个文件里，纯数据、不含函数。除 `src/agents/` 下的应用文件与 `Agent::definition()` 的查表外，crate 内不出现应用变体名。对外统一 API 的公开函数首参为 `Agent` 或 `&AgentDefinition`（`RelPath::resolve` 除外）。
**机械守卫**：新增 ast-grep 规则，应用定义模块之外的非测试源码不得定义以应用名为变体的枚举、不得出现应用配置目录与会话前缀字面量、不得以 `Agent::` 限定路径的变体作匹配臂或等值比较。forge-cli 的 `AgentArg` 枚举及其 `From`、`as_str` 实现豁免；内联 `mod tests` 与 `crates/*/tests/` 豁免。

**逐字节不变的证据**：

- 三应用 × 两范围各一份安装产物目录树金样进 git；金样由改动前实现的真实 `forge install` 产出，夹具附来源提交；比对方式为整目录 walk，文件集合相等且每文件字节相等。
- hook 信封按（信封格式 × 入口 × 输出形状）每格一条全 JSON 断言，基线取自改动前实现的渲染输出。
- 卸载用「混合第三方条目」夹具，卸载后第三方条目逐字节保留。

不在范围：forge-dispatch 的 `DispatchTool::{Claude, Agy}`（表达派发入参形状，内核按臂取用，保持不动）；dsh；任何行为变更。

**演进成本**：以第 2 节差异全集数据化为前提，同格式的第四个应用只加一条定义、`Agent` 一个变体、`AgentArg` 一个变体与守卫的字面量清单；引入新格式的应用要在对应格式枚举加臂并补解释器。

## 3. 改动范围

| 文件 | 动作 |
|---|---|
| `crates/forge-agents/Cargo.toml`、`crates/forge-agents/src/lib.rs` | 新增：agent 应用域内核 crate，只依赖 forge-infra；承载 `Agent`、`AgentDefinition`、三个格式枚举、每应用一条 `const` 与读定义的解释器 |
| `crates/forge-cli/src/{install,hook}/*.rs` | 改：退为 clap 解析、子命令装配与文件写入调用，解释器移入 forge-agents |
| `lints/src/lib.rs`、`lints/tests/self_test.rs` | 改：依赖白名单登记 forge-agents（允许依赖 forge-infra；forge-cli、forge-mcp 允许依赖它） |
| `crates/forge-cli/src/install/args.rs` | 改：clap 枚举改名 `AgentArg`，加 `From<AgentArg> for Agent` |
| `crates/forge-cli/src/install/{host,hooks,render,mod,expert,skill,mcpjson}.rs` | 改：落点、条目、渲染、MCP 条目与重复策略、提示改读定义；`render::Host` 并入 `Agent` |
| `crates/forge-cli/src/hook/{agent,normalize,render,mod}.rs` | 改：前缀、字段名、worker 判定、工具调用形状、必填校验、信封、两处行为策略改读定义 |
| `crates/forge-mcp/src/tools/claim_tools.rs` | 改：专家探测改经 `ExpertProbe` trait 注入，会话前缀反查改读 forge-dispatch 的会话身份规则 |
| `crates/forge-cli/tests/fixture/` | 新增：三应用 × 两范围的安装产物目录树金样 |
| `crates/forge-cli/tests/` | 改：金样比对、混合第三方条目卸载、`--agent` 非法值退出码 2 与帮助文案的锚定用例 |
| `lints/rules/forge-agent-single-source.yml`、`lints/rule-tests/` | 新增：守卫规则与正反用例，反向用例含 `AgentArg::Claude =>`、`AgentArg` 的定义点 |
| `lints/README.md` | 改：登记规则 |
| `.forge/docs/architecture.md` | 改：模块清单与依赖图补 `forge-agents`；补「独立成包的判据」：有自己的状态或持久化，或有两个以上跨层消费者，才独立成 crate，否则先作消费者内部模块 |
| `crates/**/src/**/*.rs` 的源码注释 | 改：「宿主」改称「agent 应用」；已完成 spec 的文档不动 |

复用核销：`forge-agents` 依赖 `forge-infra`，不依赖 forge-spec、forge-task、forge-dispatch；`clap` 专属 forge-cli 的守卫不动；`serde_json` 不受 `external_exclusive` 约束。

守卫规则的祖先约束（排除内联 `mod tests`）沿用 `lints/rules/prod-no-test-backdoor.yml` 的 `not` + `inside` 写法；字面量类规则的豁免链若不稳，可退为在 `lints/README.md` 登记测试侧白名单，不因此扫测试。

## 4. tiers 交付档位

`function`、`chore`。CLI 对外契约不变，由既有黑盒测试原样通过证明，不立 `public-api` 判据。

## 5. 裁决

| # | 裁决 |
|---|---|
| 1 | 问题界定为应用适配静态散落，不含运行时串调排查 |
| 2 | 全量数据化；格式枚举三个：专家档案、MCP 配置、hook 信封 |
| 3 | 行为差异作定义里的行为枚举字段 |
| 4 | 词表放独立 crate `forge-agents`，作 agent 应用域内核；安装编排迁入留后续 spec |
| 5 | 范围含安装、hook、专家探测 |
| 6 | 新增 ast-grep 守卫，扫非测试源码，`AgentArg` 与 `ProbeHost` 豁免 |
| 7 | 逐字节不变、不顺带小改；补全树金样与信封矩阵作证据 |
| 8 | 保留 clap 枚举并改名 `AgentArg`，加穷尽转换 |
| 9 | `DispatchTool` 不动 |
| 10 | 独立 spec，不挂路线图 |
| 11 | 「定义给出 X」类不单立 AC，由行为判据间接验证；清单以本文第 2 节为准 |
| 12 | 模块名 `forge-agents`、枚举 `Agent`；「宿主」改称「agent 应用」 |
| 13 | 独立 crate `forge-agents` 作 agent 应用域内核，GUI、CLI、MCP 三方共用；本 spec 迁入定义与解释器，安装编排留后续 spec |
| 14 | 独立成包的判据写进 architecture.md |
| 15 | forge-agents 对外统一 API；通用解释器不含应用名；每应用特有信息单文件、纯数据；守卫覆盖 crate 自身 |
