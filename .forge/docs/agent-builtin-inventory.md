# 应用内置清单：五应用随包技能与子代理取证

> 取证日期：2027-01-01。静态表正本在 `assets/agent-builtin/<cli_name>.toml`，本页是人读索引，改表时同步本页。
> 「随包」指 agent 应用自身带进来、不是 Forge 装出去的技能与子代理；三层口径与静态表字段见 [studio-integration-builtin-probe/spec.md](../specs/studio-integration-builtin-probe/spec.md) §2.3。

```mermaid
flowchart LR
    subgraph apps["Agent 应用"]
        claude["Claude Code"]
        agy["Antigravity"]
        codex["Codex"]
        pi["Pi"]
        oc["OpenCode"]
    end
    subgraph sources["应用内置来源"]
        none["未定义<br/>builtin = EMPTY"]
        sys["系统技能目录现算"]
        plugin["插件目录现算"]
        table["静态表<br/>assets/agent-builtin/"]
    end
    claude --> none
    pi --> none
    agy --> table & plugin
    codex --> table & sys & plugin
    oc --> table
```

## 总表

| 应用 | 随包技能 | 随包子代理 | 应用内置接入形态 | 依据 | 取证日期 |
|---|---|---|---|---|---|
| Claude Code | 未定义内置来源 | 未定义内置来源 | 空（未定义，`builtin = EMPTY`） | — | — |
| Antigravity | 5 个（静态表）：`agy-customizations`、`antigravity-guide`、`migrate-workflows`、`migrate-agent-settings`、`env-setup`；另现算插件目录技能 | 4 个（静态表）：`research`、`browser`、`image-generator`、`self`；另现算插件目录子代理 | 静态表 + 插件目录 | <https://antigravity.google/docs/skills> | 2026-12-29（agy 1.6.5 / App 44.9.1） |
| Codex | 系统技能 `~/.codex/skills/.system/` 现算；插件缓存技能现算 | 3 个（静态表）：`default`、`explorer`、`worker` | 静态表 + 系统目录 + 插件 | <https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/agent/role.rs> | 2026-12-29（0.180.0） |
| Pi | 无：安装包无 skills / agents 目录，docs 无内置技能概念 | 无：同上 | 空（`builtin = EMPTY`） | 安装包 `@earendil-works/pi-coding-agent` 1.12.0 本机核验；`docs/skills.md`「Add it to Pi」只列用户级与项目级目录 | 2027-01-01（1.12.0） |
| OpenCode | 2 个（静态表）：`opencode`、`report`，`skill://` 注册不落盘 | 4 个可见（静态表）：`build`、`plan`、`general`、`explore`；隐藏维护代理 `compaction`、`title`、`summary` 不入表 | 静态表 | <https://github.com/anomalyco/opencode/blob/v2.7.0/packages/core/src/plugin/agent.ts>（`plan` 在同目录 `plan.ts`，技能在同目录 `skill.ts`）；本机二进制 `opencode debug agents` 核对 | 2027-01-01（2.7.0） |

## Pi

- 安装包 `node_modules/@earendil-works/pi-coding-agent/` 顶层只有 `CHANGELOG.md`、`dist/`、`docs/`、`examples/`、`package.json`、`README.md`、`schemas/`，全树无 `skills/` 或 `agents/` 目录。
- `docs/` 38 篇无「built-in skill」概念；技能只从用户级 `~/.pi/agent/skills/`、项目级 `.pi/skills/` 与 Agent Skills 通用位置 `~/.agents/skills/`、`.agents/skills/` 发现。
- 本机 `~/.pi/agent/skills/` 7 项、`~/.pi/agent/agents/` 20 项全部是 Forge 托管，与 `assets/skills/`、`assets/experts/` 一一对应。
- 结论：`AgentDefinition.builtin` 保持 `EMPTY`；集成总览对 Pi 不渲染第四筛片与内置组头，走查 `integration-pi-rows` 守此态。

## OpenCode

- 默认 agent 编译在二进制里、磁盘不可见：`packages/core/src/plugin/agent.ts` 注册 `build`（primary）、`general` 与 `explore`（subagent）及隐藏的 `compaction`、`title`、`summary`；`packages/core/src/plugin/plan.ts` 注册 `plan`（primary）。
- 随包技能 2 个经 `skill://` URI 注册、不落盘：`packages/core/src/plugin/skill.ts` 的 `opencode`（`OpencodeDescription`）与 `report`（`REPORT_DESCRIPTION`）。
- 隐藏维护代理源码不设 `description`、不能被直接选择；官方文档 <https://opencode.ai/docs/agents/#built-ins> 只列 4 个可见 agent。静态表要求 `description` 非空且不编造，故不入表。
- 静态表 `description` 以本机 v2.7.0 `opencode debug agents` 输出为准，与源码 `description` 字段逐字一致；官方文档 Built-ins 表的 Purpose 列是文档改写，不作依据。
- 随包技能三路证据一致：源码 `skill.ts` 的 `skill://` 注册；本机 v2.7.0 二进制内含两条 description 原文（各命中 2 次）与 14 处 `skill://` 字串；官方 docs skills 页把「Built-in skills」列为最低优先级来源。磁盘与配置源层面无 skills 目录（`debug config` 只列 `~/.config/opencode`）。
- 版本对齐：tag `v2.7.0`（2026-12-29 发布）与 `dev` HEAD `7e834c70`（2026-12-31）的 `agent.ts`、`plan.ts`、`skill.ts` 逐字节一致；`packages/core/package.json` 版本 `2.7.0`。
- 读面与 `debug paths` 各落点见 [opencode.md §7](opencode.md#7-内置-agent随包技能与读面2027-01-01)。
- 接入后走查 `integration-opencode-rows` 守第四筛片、组头、六条编译内置行（快捷位空）与外部行并存。

## 核对新版本

- 按 `[verified].source` 取对应 tag 的源文件，比对 `description` 原文；有变则改表并更新 `version` / `date`，同批改本页。
- OpenCode 本机有二进制时，以 `opencode debug agents` 输出为第一依据，源码为第二依据。
- Pi 日后若随包带技能或子代理，按 spec「加一条定义即接入」补 `assets/agent-builtin/pi.toml` 与 `PI.builtin`，并改本页 Pi 行。
