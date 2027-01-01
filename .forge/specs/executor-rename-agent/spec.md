# 执行器枚举统一命名为 Agent

```yaml
spec: executor-rename-agent
created: 2026-12
status: 草稿
来源: bug 台账 d5589591；用户裁决（2026-12-19）：统一叫 Agent，不改依赖方向
关联: session-identity-boundary（本枚举的出处，待验收）
```

## 用例图

```mermaid
flowchart LR
    D["开发者"] --> O["读代码只见到一个词：Agent"]
    D["开发者"] --> E["新增一个 Agent 变体时，漏配 CLI 名测试必红"]
```

## 用户旅程

1. 开发者在 forge-dispatch、forge-cli 之间跳读会话身份代码，类型名与 forge-agents 的 `Agent` 一致，不再出现 `Executor`。
2. 开发者给枚举加第四个变体：`cli_name` 的穷尽测试先红，提示补 CLI 名。

## 根本需求界定

意图类型：**refactor（改名）**。只做一件事：把 `forge-dispatch` 会话身份枚举 `Executor` 改名为 `Agent`，让「哪个 agent 应用在跑」在全仓只有一个词。**不改依赖方向**——forge-dispatch 不新增对 forge-agents 的依赖，forge-agents 的 `enum Agent` 不动；两者是分属调度域与应用定义域的同名类型，由分层隔开（见 `.forge/docs/architecture.md` 的 forge-dispatch 一节与 `session-identity-boundary` 的裁决）。

为什么不只是改个标识符：lint 子规则 a（`forge-agent-single-source-enum-redefine`）禁止在两个定义点之外声明名为 agent/host 且变体含应用名的枚举，当初取名 `Executor` 正是为绕开它；改名必须同步给定义文件加按路径豁免。

## 方案

- **改名**：`crates/forge-dispatch/src/session_identity.rs` 的 `enum Executor` → `enum Agent`，变体名（`ClaudeCode` / `Agy` / `Codex`）与前缀表不变；函数 `executor_of`、`executor_label`、`qualify` 的名字与行为不变。调用方 `crates/forge-cli/src/hook/mod.rs`、`crates/forge-cli/src/expert_probe.rs` 同步改引用。
- **CLI 名单一来源**：`Agent` 增 `cli_name(self) -> &'static str`，与既有 `name()`、`prefix()` 并列；`expert_probe.rs` 的 `EXECUTOR_CLI_NAMES` 表删除，改用 `cli_name()` 查 `AGENTS` 定义。穷尽测试钉住每个变体都有 CLI 名且能在 `AGENTS` 中找到对应定义。
- **lint**：`lints/rules/forge-agent-single-source.yml` 的按路径豁免清单加入 `crates/forge-dispatch/src/session_identity.rs`（子规则 a 的枚举重定义、子规则 d/e 的变体匹配）；`lints/rule-tests/forge-agent-single-source-test.yml` 补正反用例：该文件内合法、其它文件重定义仍报错。`lints/README.md` 的定义点登记同步。
- **文档**：`session-identity-boundary/spec.md` 中「执行器枚举命名为 `Executor`」的表述改为 `Agent` 并注明改名裁决；`.forge/docs/architecture.md` 的 `Executor` 表述同步。
- **bug 台账**：d5589591 随本 spec 关闭（两张表收敛为枚举方法一处）。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-dispatch/src/session_identity.rs` | 改名；增 `cli_name()` 与穷尽测试 |
| `crates/forge-cli/src/hook/mod.rs`、`crates/forge-cli/src/expert_probe.rs` | 改引用；删 `EXECUTOR_CLI_NAMES` |
| `lints/rules/forge-agent-single-source.yml`、`lints/rule-tests/forge-agent-single-source-test.yml`、`lints/README.md` | 按路径豁免与登记（受保护文件，已获用户批准） |
| `.forge/specs/session-identity-boundary/spec.md`、`.forge/docs/architecture.md` | 名称表述同步 |

## tiers 交付档位

- `function`：改名与 `cli_name` 由白盒单测验证
- `chore`：lint 规则豁免与质量门
- `docs`：两处名称表述同步
