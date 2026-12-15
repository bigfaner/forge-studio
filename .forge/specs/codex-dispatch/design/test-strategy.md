# 测试策略：codex-dispatch

> 依据：`specs/codex-dispatch/spec.md`（§2.1 `hooks.json` 管理、§2.2 四入口适配与 8,000 字符溢出落盘、§2.3 跨宿主动态 `ExpertProbe` 与 `run-tasks`、§3.3 测试缝与真机取证、§4 裁决 Q1–Q4、§6 四目标 40 条验收判据）、`specs/task-dispatch/design/test-strategy.md`、`.forge/spikes/codex-hook-dispatch/README.md`（2026-12-15，`codex-cli 0.177.4` 真机核销）、`.forge/docs/architecture.md`、`AGENTS.md`、`lints/README.md`。
> 只定「验证什么、在哪验证、拿什么替身、如何证明可红」，不撰写测试代码与测试脚本；文件落点为建议，最终与实现模块一一对应。

## 1. 分层选型与覆盖声明

判别锚恒为**装配位置**，先对齐交付档位再落位测试层，层间不降级、不越级。

```mermaid
flowchart LR
    subgraph L1["单元层（function · 23 条）"]
        u1["hooks.json 读写/特征匹配/卸载落态"]
        u2["install 前置校验零落盘编排"]
        u3["四入口 JSON 归一 + 结构化错误 + 信封渲染"]
        u4["动态 ExpertProbe 三宿主布局探测"]
        u5["run-tasks Codex 映射 + ERR_SESSION_CONTEXT_MISSING"]
    end
    subgraph L2["进程内集成层（internal-api · 10 条）"]
        i1["forge-dispatch + 真实临时 SQLite 文件库"]
        i2["worker-start 合并注入 & 8,000 字符原子溢出落盘"]
        i3["解绑回落 · 幂等去重 · cwd 对账 · triage/mismatch"]
        i4["worker-stop 首次拦停/单尝试回落/二次放行"]
        i5["stop 步进回执与防风暴放行"]
    end
    subgraph L3["CLI 进程契约 + 真机取证（public-api · 6 条）"]
        e1["真实子进程 forge hook --agent codex 非法 stdin 契约"]
        e2["本机 codex-cli 0.177.4 + 真实 ~/.codex 端到端闭环"]
    end
    subgraph L4["质量门（chore · 1 条）"]
        c1["cargo gate 十一项全绿"]
    end
    L1 --> L2 --> L3 --> L4
```

### 1.1 四层边界与放过声明

| 层 | 判别锚 | 验证什么 | 放过什么（及理由） | 对应档位 |
|---|---|---|---|---|
| 单元 | 白盒，测试进程内、可触内部契约 | `hooks.json` 落点/读写/命令特征幂等替换/卸载落态、`install` 前置校验零写入、四入口 JSON 归一与 typed 错误、信封渲染、动态 `ExpertProbe` 三宿主探测、`run-tasks` 渲染与错误文案 | 不验证 SQLite 事件流折叠与跨表事务（归集成层）；不验证 Codex 宿主真实触发与截断行为（归真机层） | `function` |
| 集成（进程内） | 灰盒：测试组合根装配真实 `forge-dispatch` + `forge-task` + `forge-spec` + 真实临时 SQLite 文件库 + `hook::Kernel` | `worker-start` 合并注入与 8,000 UTF-8 字符边界原子落盘、重复触发幂等、`run.driver_detached` 解绑回落、`cwd` `project_key` 对账、`triage-analyst` 注入与去重、非匹配子代理偏差、`worker-stop` 首次拦停/单尝试回落/二次放行、`stop` 步进与并发上限放行 | 不重复验证 `task-dispatch` 已覆盖的通用状态机、编排门与结算后处理五步（零回归由既有套件守住）；不验证真实 `codex` CLI 对信封的解析（归真机层） | `internal-api` |
| CLI 进程契约 | 黑盒子进程：`std::process::Command` 启动编译产物 `forge` | `forge hook <entry> --agent codex` 四入口面对非法 stdin 时的进程退出码（恒 0）、stderr 诊断、stdout 为空（零半截 JSON） | 不经子进程重复穷举业务分支（业务语义已在进程内集成层全覆盖，避免慢层膨胀） | `public-api` |
| 真机取证 | 黑盒进程外：本机 `codex-cli 0.177.4` + 真实 `~/.codex` + `.forge/tmp/` 一次性项目 | `/hooks` 人工信任后的真实触发链：`claim_task` 绑定、`spawn_agent` 拉起专家、≤8,000 内联与 >8,000 溢出落盘首/中/尾无截断、`submit_task` 自动身份注入结算、`SubagentStop` 首次拦停、`Stop` 自动步进/收尾、卸载后基线复原 | 不进自动化 CI 门禁（依赖本机登录态 Codex CLI 与人工 `/hooks` 信任确认，按 `AGENTS.md` 归交付前手工取证并落 `.forge/probes/codex-dispatch/`） | `public-api` |
| 质量门 | 仓库级机械检查 | `cargo gate` 十一项（含 `forge-lints`、`ast-grep`、注释密度、`clippy`、`cargo hack`、`cargo test`） | 不替代黑盒真机取证 | `chore` |

### 1.2 40 条原子 AC → 测试分层逐条映射

总计 **4 个目标、40 条 AC**（`function` 23 条 + `internal-api` 10 条 + `public-api` 6 条 + `chore` 1 条）：

| 目标 | AC 编号 | 验收判据摘要 | 档位 | 落位层 | 建议承载位置 |
|---|---:|---|---|---|---|
| 目标 1 | AC-01 | 用户级安装将 4 条 Forge hook 写入 HOME 根 `.codex/hooks.json` 的 `hooks` 键 | `function` | 单元 | `crates/forge-cli/tests/install_codex_hooks.rs` |
| 目标 1 | AC-02 | 项目级安装将 4 条 Forge hook 写入项目 `.codex/hooks.json` 的 `hooks` 键 | `function` | 单元 | `crates/forge-cli/tests/install_codex_hooks.rs` |
| 目标 1 | AC-03 | `PreToolUse` 的 `matcher` 为 `mcp__forge__.*`，命令指向 `forge` 绝对路径的 `hook pre-tool-use --agent codex` | `function` | 单元 | `crates/forge-cli/src/install/hooks.rs` + `install_codex_hooks.rs` |
| 目标 1 | AC-04 | `SubagentStart`/`SubagentStop`/`Stop` 命令分别指向 `worker-start`/`worker-stop`/`stop --agent codex` 且无 `matcher` | `function` | 单元 | `crates/forge-cli/src/install/hooks.rs` + `install_codex_hooks.rs` |
| 目标 1 | AC-05 | 已有其他事件或同事件下非 Forge 条目时，安装后其余条目在 JSON 语义上不变 | `function` | 单元 | `crates/forge-cli/tests/install_codex_hooks.rs` |
| 目标 1 | AC-06 | 重复安装（含 `forge` 路径变更后）按命令特征幂等替换 4 条 hook，无重复 | `function` | 单元 | `crates/forge-cli/tests/install_codex_hooks.rs` |
| 目标 1 | AC-07 | `hooks.json` 为空文件或纯空白文件时按空对象处理 | `function` | 单元 | `crates/forge-cli/tests/install_codex_hooks.rs` |
| 目标 1 | AC-08 | `hooks.json` 非合法 JSON 时，整条 `install` 编排前置校验报错且零文件写入 | `function` | 单元 | `crates/forge-cli/tests/install_codex_hooks.rs` |
| 目标 1 | AC-09 | 卸载仅移除本应用 4 条，其余不变；无其余条目时保留 `{"hooks":{}}` | `function` | 单元 | `crates/forge-cli/tests/install_codex_hooks.rs` |
| 目标 1 | AC-10 | `hooks.json` 不存在时卸载返回 `Absent` 且不创建文件 | `function` | 单元 | `crates/forge-cli/tests/install_codex_hooks.rs` |
| 目标 1 | AC-11 | 安装输出提示用户在 Codex 中执行 `/hooks` 确认信任 | `function` | 单元 | `crates/forge-cli/tests/install_codex_hooks.rs` |
| 目标 2 | AC-12 | 主会话调 `mcp__forge__*` 时 `pre-tool-use` 输出 `permissionDecision="allow"` + `updatedInput` 注入 `codex:` 前缀 `session_id` 与 `cwd` | `function` | 单元 | `crates/forge-cli/src/hook/{normalize,render,mod}.rs` |
| 目标 2 | AC-13 | 子代理调 `mcp__forge__*` 时 `updatedInput` 额外注入 `agent_id` 与 `agent_type` | `function` | 单元 | `crates/forge-cli/src/hook/{normalize,mod}.rs` |
| 目标 2 | AC-14 | `updatedInput` 保留原 `tool_input` 其余字段，且覆盖模型自填的伪造 `session_id`/`cwd`/`agent_id`/`agent_type` | `function` | 单元 | `crates/forge-cli/src/hook/mod.rs` |
| 目标 2 | AC-15 | 收到 `collaborationspawn_agent` 或非 Forge 工具时原样放行（空输出）且不改写 `message` | `function` | 单元 | `crates/forge-cli/src/hook/{normalize,mod}.rs` |
| 目标 2 | AC-16 | `worker-start` 正确归一 `SubagentStart` 的 `session_id`/`agent_id`/`agent_type`/`cwd` | `function` | 单元 | `crates/forge-cli/src/hook/normalize.rs` |
| 目标 2 | AC-17 | `worker-start` 注入渲染为 `hookSpecificOutput.hookEventName="SubagentStart"` + `additionalContext` | `function` | 单元 | `crates/forge-cli/src/hook/render.rs` |
| 目标 2 | AC-18 | `worker-stop` 拦停渲染为 `decision="block"` + `reason` | `function` | 单元 | `crates/forge-cli/src/hook/render.rs` |
| 目标 2 | AC-19 | `stop` 拦停渲染为 `decision="block"` + `reason` | `function` | 单元 | `crates/forge-cli/src/hook/render.rs` |
| 目标 2 | AC-20 | 四入口放行时标准输出为空 | `function` | 单元 | `crates/forge-cli/src/hook/render.rs` |
| 目标 2 | AC-21 | 归一函数收到非法 JSON 或缺必填字段时返回结构化错误 | `function` | 单元 | `crates/forge-cli/src/hook/normalize.rs` |
| 目标 2 | AC-22 | `forge hook <entry> --agent codex` 子进程收到非法 stdin 时退出码 0、stderr 有诊断、stdout 为空 | `public-api` | CLI 进程契约 | `crates/forge-cli/tests/hook_codex.rs` |
| 目标 2 | AC-23 | `run-tasks` 按 Codex 渲染含 `spawn_agent` 派发映射；`ERR_SESSION_CONTEXT_MISSING` 提示含 `codex` | `function` | 单元 | `crates/forge-cli/tests/skills.rs` + `crates/forge-mcp` 单测 |
| 目标 3 | AC-24 | 编码在途尝试匹配专家或 `forge-worker` 且合并正文 ≤ 8,000 字符时，`worker-start` 内联纪律 + 完整简报并记 `attempt.worker_started` | `internal-api` | 进程内集成 | `crates/forge-dispatch/tests/` + `hook_codex.rs` |
| 目标 3 | AC-25 | 合并正文 > 8,000 字符时，内核将简报原子写入 `TASK_DIR/dispatch-brief.md`，`additionalContext` 仅注纪律 + 绝对路径指令 | `internal-api` | 进程内集成 | `crates/forge-dispatch/tests/` + `hook_codex.rs` |
| 目标 3 | AC-26 | 同 `agent_id` 重复触发不重复写 `attempt.worker_started`；`run.driver_detached` 后按 `(session_id, agent_id)` 回落 `attempt` 流 | `internal-api` | 进程内集成 | `crates/forge-dispatch/tests/` + `hook_codex.rs` |
| 目标 3 | AC-27 | `worker-start` 校验 `cwd` 解析的 `project_key` 与活跃绑定一致，不一致时不注入并输出 stderr 诊断 | `internal-api` | 进程内集成 | `crates/forge-dispatch/tests/` + `hook_codex.rs` |
| 目标 3 | AC-28 | 处置待提交且 `triage-analyst` 时注入完整处置提示词（无编码纪律、无 `agent_type_mismatch`，超 8,000 落盘 `TASK_DIR/triage-prompt.md`），`triage.analyst_dispatched` 幂等只记一次 | `internal-api` | 进程内集成 | `crates/forge-dispatch/tests/` + `hook_codex.rs` |
| 目标 3 | AC-29 | 非匹配子代理启动时不注入，恰 1 条在途尝试时记 `attempt.agent_type_mismatch`（多条不猜测写 stderr 诊断） | `internal-api` | 进程内集成 | `crates/forge-dispatch/tests/` + `hook_codex.rs` |
| 目标 3 | AC-30 | 未结算子代理首次 `worker-stop` 返回拦停并记 `attempt.submit_reminded`（含单尝试未绑定回落） | `internal-api` | 进程内集成 | `crates/forge-dispatch/tests/` + `hook_codex.rs` |
| 目标 3 | AC-31 | 未结算子代理二次 `worker-stop` 放行并记 `attempt.worker_stopped(settled=false, exited_without_submit=true)` | `internal-api` | 进程内集成 | `crates/forge-dispatch/tests/` + `hook_codex.rs` |
| 目标 3 | AC-32 | 主会话绑定活跃 task-loop 触发 `stop`，命中 `claimed`/`triage_required`/`no_claimable_tasks` 按预算返回 `decision="block"` + 原样回执 | `internal-api` | 进程内集成 | `crates/forge-cli/tests/hook_codex.rs` |
| 目标 3 | AC-33 | worker 在途（`concurrency_limit_reached`）或未绑定会话触发 `stop` 时直接放行 | `internal-api` | 进程内集成 | `crates/forge-cli/tests/hook_codex.rs` |
| 目标 3 | AC-34 | `ExpertProbe` 按宿主前缀（`claude-code:`/`agy:`/`codex:`）与 `project_root` 动态探测用户级与项目级 agents 目录（含 Codex `<name>.toml`） | `function` | 单元 | `crates/forge-mcp/src/tools/claim_tools.rs` 单测 |
| 目标 4 | AC-35 | 真机 `/hooks` 信任后 `claim_task` → `spawn_agent` 拉起专家，首/中/尾无截断（覆盖 ≤8,000 内联与 >8,000 落盘） | `public-api` | 真机取证 | `.forge/probes/codex-dispatch/`（见 §5） |
| 目标 4 | AC-36 | 真机专家调 `submit_task` 经 `PreToolUse` 自动注入身份并结算成功 | `public-api` | 真机取证 | `.forge/probes/codex-dispatch/`（见 §5） |
| 目标 4 | AC-37 | 真机未调 `submit_task` 欲结束的专家被 `SubagentStop` 拦停一次 | `public-api` | 真机取证 | `.forge/probes/codex-dispatch/`（见 §5） |
| 目标 4 | AC-38 | 真机主会话回合结束触发 `Stop` 自动步进领取下张任务或进入收尾 | `public-api` | 真机取证 | `.forge/probes/codex-dispatch/`（见 §5） |
| 目标 4 | AC-39 | 卸载后真实 `~/.codex/hooks.json` 无本应用残留且原有非 Forge 基线完好 | `public-api` | 真机取证 | `.forge/probes/codex-dispatch/`（见 §5） |
| 目标 4 | AC-40 | `cargo gate` 十一项全部通过 | `chore` | 质量门 | Workspace `cargo gate` |

## 2. 注入缝与替身位置清单

严格遵守铁律：**正式装配路径（`main`、`hook::assemble()`、`ServerCtx::new()`）零测试开关、零测试环境变量、零假实现**；替身全部落在测试进程内组合根或应用进程外。

| 外部依赖 / 交互面 | 注入缝（由 `code-master` 提供） | 单元/集成层替身（测试进程内组合根） | CLI 契约 / 真机层形态（进程外） | 位置铁律核查点 |
|---|---|---|---|---|
| `install` 文件系统与外部命令 | `install::run_with_reporter(args, home_root, project_root, runner, claude, emit)`；`hooks::install` 接受 `exe: &Path` 参数缝 | `tempfile::tempdir()` 临时 `home_root`/`project_root`；断言零调用的 `CommandRunner`（不唤起 `codex`/`claude`）；内存 `Vec` 收集 `emit` 行；可替换虚拟 `exe` 路径测试迁移重装 | 真机层用真实 `~/.codex` + 真实 `forge` 可执行文件 | 禁止触达真实 `$HOME`；`install` 内禁止分支判断 `cfg!(test)` |
| `hook::Kernel` 调度域装配 | 测试组合根直接构造 `hook::Kernel`，注入 `conn: SharedConn`、`clock: Arc<dyn Clock>`、`expert_probe: Arc<dyn ExpertProbe>` 及路径/环境依赖（`forge_home` 临时根、`Canonicalize`、`CommandRunner`） | 真实临时 SQLite 文件库（经 `open_forge_db` 跑完整迁移）；固定时钟 `FixedClock`；测试侧固定/可控 `ExpertProbe`；临时 `forge_home` 与 `project_root`（供 `TASK_DIR` 溢出落盘验证）；假 `CommandRunner`（提供确定性 `git rev-parse HEAD`） | 生产 `hook::assemble()` 固定装配 `SystemProbe`/`SystemClock`/`SystemRunner`/`FsCanonicalize`/真实动态 `ExpertProbe`；零开关、零测试 env | `ast-grep` 禁测试中出现 `SystemProbe`/`SystemRunner`/`FsCanonicalize`/`SystemClock` 与真实库路径 |
| `ExpertProbe` 宿主目录探测 | `HostAgentDirProbe` 构造参数接收 `home_root: Option<PathBuf>`（或 `EnvProbe` 缝）；调用侧传入 `session_id` 前缀与 `project_root: &Path` | `tempfile::tempdir()` 构造临时 `home_root` 与 `project_root`，按三宿主布局落盘临时文件验证动态切换 | 生产 `ServerCtx::new` 与 `hook::assemble` 经 `EnvProbe` 读取真实 HOME | 不读真实 `$HOME`/`USERPROFILE`；不把 Codex 路径写死在 `forge-dispatch` |
| `forge hook` CLI 进程入口 | 操作系统进程边界（stdin / stdout / stderr / exit code） | 不在进程内 mock CLI 主循环 | `std::process::Command` 起真实编译产物 `forge hook <entry> --agent codex`（Windows 设 `CREATE_NO_WINDOW`），隔离临时 `FORGE_HOME` 环境变量（进程外传入） | 仅验证黑盒进程契约，不向正式源码引入测试分支 |
| `codex-cli 0.177.4` 宿主运行时 | 真实 `~/.codex/hooks.json` + stdio MCP + 交互终端 | 无（不在单元/集成层模拟 Codex 运行时） | 本机 `/opt/homebrew/bin/codex` 真机运行 | fake/集成全绿不算交付，真机结果落 `.forge/probes/codex-dispatch/` |

## 3. 核心守卫断言清单与防假绿/边界用例矩阵

本清单同时作为评审波对测试产物做**可红性留痕抽样检查**的权威母体。所有集成夹具状态一律经公开写入路径产生（`add_tasks` → `claim_task` → `submit_task` → `transition_task`），禁止手工 SQL 插行绕过状态机；错误断言一律核对精确 typed 错误或结构化状态，禁止使用 `is_ok()`/`is_err()`/`!is_empty()` 等弱断言。

| # | 守卫主题 | 落位层 | 关键用例与边界断言 | 可红方式（撤掉/破坏哪处实现必红） |
|---|---|---|---|---|
| G1 | 非法 `hooks.json` 整条 `install` 零写入 | 单元（全编排） | 预置损坏 JSON（如 `{broken`）或顶层非对象（`[]`）或 `"hooks"` 非对象（`{"hooks":[]}`）于 `.codex/hooks.json`，调用完整 `install::run_with_reporter`；断言返回 `Err(InstallError::Io(...))` 且 **整条编排零写入**：`config.toml`、`AGENTS.md`、`skills/`、`agents/` 均未创建、原 `hooks.json` 字节未变 | 若仅在 `hooks::install` 末尾才校验，则前序 `config.toml`/`skills/`/`agents/` 已落盘，零写入断言必红 |
| G2 | `hooks.json` 路径变更幂等替换与卸载落态 | 单元 | ①先用 `/old/bin/forge` 安装，预置其他事件（如 `SessionStart`）与同事件 `PreToolUse` 下非 Forge matcher 条目；再换 `/new/bin/forge` 重装，断言 4 条 Forge hook 命令均更新为新路径、每事件仅 1 条 Forge 组、非 Forge 条目 JSON 语义完全保留。②空文件与纯空白文件（`"  \n\t "`）均按空对象成功写入。③仅含 Forge 条目时卸载后文件内容解析等于 `{"hooks":{}}`（文件存在、`"hooks"` 键保留）；含非 Forge 条目时卸载仅删 4 条 Forge 条目；文件不存在时卸载返回 `Outcome::Absent` 且不创建文件 | 按绝对路径精确匹配而非 `hook <entry> --agent codex` 特征匹配时，换路径重装会产生重复组或卸载漏删必红；若沿用 Claude 删除空 `"hooks"` 键逻辑，`{"hooks":{}}` 断言必红 |
| G3 | `PreToolUse` 保留原字段 + 覆盖伪造身份 + 放行 `collaborationspawn_agent` | 单元 | ①主会话调 `mcp__forge__claim_task`，`tool_input` 含 `slug="demo"` 及模型自填伪造 `session_id="fake"`、`cwd="/fake"`；断言 `permissionDecision="allow"`、`updatedInput.slug=="demo"`、`updatedInput.session_id=="codex:<real>"`、`updatedInput.cwd=="<real_cwd>"` 且不含 `agent_id`/`agent_type`。②子代理调 `mcp__forge__submit_task`，自填伪造 `agent_id`/`agent_type`，断言 4 个身份字段均被事件真值覆盖且其余 `tool_input` 字段完整保留。③收到 `tool_name="collaborationspawn_agent"`（带密文 `message: "gAAAAAB..."`）或非 Forge 工具（如 `shell_command`、`mcp__other__tool`）时，断言 `render` 返回 `None`（空输出），绝不产出 `updatedInput` | 若用覆盖式构造丢弃原字段、或合并顺序反了导致伪造字段存活、或误把 `collaborationspawn_agent` 当派发工具改写 `message`，对应断言必红 |
| G4 | `normalize` 结构化错误与 CLI 进程退出码 0 契约 | 单元 + CLI 进程契约 | ①单元层对四入口分别喂入非法 JSON、顶层数组、缺必填字段（如 `PreToolUse` 缺 `tool_name`、`SubagentStart` 缺 `session_id` 或 `agent_id`、`SubagentStop`/`Stop` 缺 `session_id`），断言返回精确 typed `NormalizeError` 变体。②CLI 进程契约层对四入口分别起真实 `forge hook <entry> --agent codex` 子进程喂入非法 JSON / 空串 / 缺字段 JSON，断言 `status.code() == Some(0)`、`stdout.is_empty()`、stderr 含诊断行 | 若缺字段被静默放行未报错，单元必红；若 `main`/`hook::run` 将错误转为非零退出码或在报错前向 stdout 写了半截 JSON，CLI 进程契约必红 |
| G5 | 8,000 UTF-8 字符边界：内联 vs 原子溢出落盘 | 进程内集成 | 构造多字节中文任务卡使合并正文（`WORKER_CORE` + 任务简报）精确落在两个边界点：①**恰好 8,000 个 UTF-8 字符**（字节数 > 12,000，刻意制造 `len() > 8000` 而 `chars().count() == 8000`）：断言 `additionalContext` 直接内联完整纪律 + 简报、`TASK_DIR/dispatch-brief.md` **不存在**、`attempt.worker_started` 落库 1 条。②**8,001 个 UTF-8 字符**：断言内核将任务简报原子写入运行时 `TASK_DIR/dispatch-brief.md`（位于临时 `forge_home` 卷宗目录，不在 `project_root` 仓库内；无残余 `.tmp` 临时文件），文件完整含首/中/尾关键段；`additionalContext` 仅含 `WORKER_CORE` + 指向 `TASK_DIR/dispatch-brief.md` 绝对路径的必读指令且长度 ≤ 8,000 字符、不含完整简报正文。③同样验证 `triage-analyst` 处置提示词 ≤8,000 内联 vs >8,000 原子落盘 `TASK_DIR/triage-prompt.md` | 若误按字节数 `str::len()` 判断阈值，8,000 中文字符用例必红；若落盘到项目仓库内或未原子重命名留临时文件或仍把完整简报内联进 `additionalContext`，对应断言必红 |
| G6 | 重复 `worker-start` 幂等与 `run.driver_detached` 解绑回落 | 进程内集成 | ①同一 `(codex:s1, agent-1)` 连续触发两次 `worker-start`：断言两次均正常返回注入内容，但 `dispatch_events` 中该尝试的 `attempt.worker_started` 计数 **恒为 1**。②主会话调 `stop_task_loop` 写入 `run.driver_detached` 解除活跃绑定后，已绑定的 `(codex:s1, agent-1)` 再次触发 `worker-start`：断言通过 `attempt` 流回落找到未结束尝试并仍返回正确注入内容（不因无活跃 `run` 绑定而静默放行） | 去掉 `has_worker_started` 去重检查则计数变 2 必红；去掉 `fallback_attempt_container` 回落则解绑后 `inject` 变 `None` 必红 |
| G7 | `cwd` `project_key` 一致性对账 | 进程内集成 | 会话 `codex:s1` 绑定项目 A 容器并有在途尝试；触发 `worker-start` 时传入指向另一独立项目 B 的 `cwd`：断言返回 `inject: None`、`diagnostics` 非空（入口层写 stderr）、不写 `attempt.worker_started`、不向项目 A 或 B 落盘 `dispatch-brief.md` | 若跳过 `cwd` → `project_key` 对账直接按 `session_id` 盲注，错误项目得到注入且无诊断必红 |
| G8 | `triage-analyst` 注入去重与非匹配子代理偏差 | 进程内集成 | ①容器存在 `blocked` 待处置任务，触发 `worker-start(agent_type="triage-analyst")`：断言 `additionalContext` 含完整处置提示词、**不含** `WORKER_CORE` 编码纪律、**不写** `attempt.agent_type_mismatch`、`triage.analyst_dispatched` 落库 1 条；同一次处置再触发一次 `worker-start(triage-analyst)`，断言 `triage.analyst_dispatched` 仍为 **1 条**。②容器恰有 1 条编码在途尝试，触发 `worker-start(agent_type="explorer")`：断言 `inject: None` 且写 1 条 `attempt.agent_type_mismatch`；对照：容器有 2 条在途尝试（经公开多并发配置或双卡夹具）且均不匹配时，断言不写 `attempt.agent_type_mismatch`、只输出 stderr 诊断 | 若 `triage` 支路混入 `WORKER_CORE`、未去重 `triage.analyst_dispatched` 或误记 `agent_type_mismatch` 必红；若非匹配子代理在多尝试下胡乱猜测归属必红 |
| G9 | `worker-stop` 首次拦停、单尝试回落与二次放行 | 进程内集成 | ①常规路径：已绑定 `(codex:s1, agent-1)` 未结算首次触发 `worker-stop` → 返回 `{"decision":"block","reason":...}`（含 `<slug>/<local_id>` 与 `submit_task` 指引）并记 `attempt.submit_reminded`；第二次触发 → 放行（stdout 为空）并记 `attempt.worker_stopped(settled=false, exited_without_submit=true)`。②**单尝试未绑定回落**：未触发 `worker-start`（无 `worker_agent_id` 记录）且容器恰有 1 条未结算在途尝试，触发 `worker-stop(codex:s1, agent-unknown)` → 命中单尝试回落并首次拦停记 `attempt.submit_reminded`；若容器有 ≥2 条未结算在途尝试则不猜测、放行并写 stderr 诊断。③已结算（`submit_task` 成功）后触发 `worker-stop` → 直接放行并记 `attempt.worker_stopped(settled=true, exited_without_submit=false)` | 缺少单尝试回落则②变放行必红；缺少二次放行或 `exited_without_submit` 字段缺失则①必红 |
| G10 | `stop` 自动步进回执与防风暴放行 + 动态 `ExpertProbe` | 进程内集成 + 单元 | ①集成：主会话 `codex:s1` 绑定容器，任务 1 结算后触发 `stop` → 命中 `claimed` 返回 `{"decision":"block","reason":...}` 且 `reason` 与 `render_claim_receipt` 逐字一致；同理覆盖 `triage_required` 与 `no_claimable_tasks`（写 `run.ended` 解绑后二次 `stop` 放行）。②集成：任务 1 在途（`concurrency_limit_reached`）或 `triage_in_progress` 或未绑定会话触发 `stop` → 均直接放行（空输出、零事件）。③单元：动态 `ExpertProbe` 仅在临时 `~/.codex/agents/rust-pro.toml` 存在时，`codex:s1` 返回 `true`，而 `claude-code:s1` 与 `agy:s1` 返回 `false`；仅在项目 `<project>/.codex/agents/rust-pro.toml` 存在而用户级不存在时，`codex:s1` 仍返回 `true`；`run-tasks` 按 Codex 渲染含 `spawn_agent(agent_type=<type>, message=...)` 与 `wait_agent`；`ERR_SESSION_CONTEXT_MISSING` 含 `codex` | 若 `stop` 在 worker 在途时误拦停引发风暴必红；若 `ExpertProbe` 仍硬编码读 `~/.claude/agents/*.md`，仅装 Codex 的隔离用例必红 |

## 4. 预算配比与执行策略

按三条执行策略判据评估配比——**预算向快层（单元 + 进程内集成）重度倾斜**，慢层只守真实进程与真机装配链：

| 测试层 | 预计用例量级 | 执行速度 | 精确执行面（改动面 = 执行面） | 全量回归面（收口/跨包/发布） | CI 门禁分层 |
|---|---:|---|---|---|---|
| 单元（`function`） | 26–32 条 | 毫秒级 | 改 `install/hooks`、`hook/{normalize,render}`、`claim_tools`、`skills` 时精确跑对应单测包 | 全量进 `cargo test --workspace` | **提交门禁**（`cargo gate`） |
| 进程内集成（`internal-api`） | 14–18 条 | 百毫秒~1 秒级 | 改 `forge-dispatch/src/hooks.rs` 或 `forge-cli/src/hook/mod.rs` 时精确跑 `hook_codex` + `forge-dispatch` 集成套件 | 全量进 `cargo test --workspace` | **提交门禁**（`cargo gate`） |
| CLI 进程契约（`public-api`） | 4–6 条 | 秒级（4 入口 × 非法 stdin） | 改 `forge-cli` CLI 入口或 `hook::run` 时跑 `hook_codex` 进程契约用例 | 全量进 `cargo test --workspace` | **提交门禁**（`cargo gate`） |
| 真机取证（`public-api`） | 1 套完整闭环（6 个核对节点） | 分钟级（含人工 `/hooks` 确认） | 仅在 `codex-dispatch` 收口验收或升级 `codex-cli` 主版本时执行 | 归收口/发布验收，不进常规单任务轮 | **收口/发布人工取证门**（不进自动化 CI） |

**实现与验证顺序建议**：
1. **底层契约先行**：`ExpertProbe` 动态化 + `ERR_SESSION_CONTEXT_MISSING` + `run-tasks` 技能补齐 → 跑单元套件。
2. **安装面收口**：`install/{host,hooks,mod}.rs` 前置校验 + 特征匹配 + `{"hooks":{}}` 落态 + `/hooks` 提示 → 跑 `install_codex_hooks.rs`。
3. **调度内核与入口集成**：`forge-dispatch` Codex `SubagentStart` 合并注入 + 8,000 字符原子溢出落盘 + `worker-stop` 单尝试回落 → `hook/{normalize,render,mod}.rs` + `Kernel` 注入缝 → 跑进程内集成与 CLI 进程契约。
4. **门禁与真机收口**：跑 `cargo gate` 全绿 → 执行 §5 真机取证并归档至 `.forge/probes/codex-dispatch/`。

## 5. 本机 `codex-cli 0.177.4` 真机调度取证步骤

> **前提**：本机 `/opt/homebrew/bin/codex`（`codex-cli 0.177.4+`）、已编译当前分支 `forge` 二进制、真实 `~/.codex` 目录、独立一次性测试 Git 项目 `.forge/tmp/codex-dispatch-e2e/`（确保 `project_key` 与主仓库隔离）。全程证据（命令输出、基线对比、Codex 会话摘录、只读查库结果）归档至 `.forge/probes/codex-dispatch/README.md`（不入 git）。

### 步骤 1：基线快照与用户级安装核对（覆盖 AC-39 前置）
1. 检查 `~/.codex/hooks.json`；若无非 Forge 基线条目，先手工写入一条无害非 Forge 基线 hook（如独立事件或自定义 `PreToolUse` matcher），留存完整基线副本 `.forge/probes/codex-dispatch/hooks.baseline.json` 并记录 SHA-256。
2. 执行 `forge install --agent codex --scope user`，核对：
   - 标准输出明确打印「在 Codex 中执行 `/hooks` 确认信任」提示；
   - `~/.codex/hooks.json` 的 `"hooks"` 下写入 4 条 Forge hook（`PreToolUse` matcher `mcp__forge__.*`、`SubagentStart`、`SubagentStop`、`Stop`），命令均指向当前 `forge` 绝对路径；
   - 原有非 Forge 基线条目在 JSON 语义上完好无损。

### 步骤 2：人工 `/hooks` 信任确认（遵循 Q4，禁用 `--dangerously-bypass-hook-trust`）
1. 在 `.forge/tmp/codex-dispatch-e2e/` 初始化一次性 Git 仓库，并经 MCP 或 CLI 创建 3 张待调度测试任务卡（所属同一容器，例如 `e2e-codex`）：
   - **任务 1.1（短简报，内联路径）**：合并后 `WORKER_CORE` + 简报 ≤ 8,000 UTF-8 字符，在简报首、中、尾埋入 3 枚可核对哨兵词（如 `INLINE_HEAD_01`、`INLINE_MID_02`、`INLINE_TAIL_03`），指定已安装专家。
   - **任务 1.2（超长简报，溢出落盘路径）**：填充中文/上下文使合并正文 > 10,000 UTF-8 字符（远超 8,000 阈值），在简报首、中、尾埋入 3 枚哨兵词（`OVERFLOW_HEAD_01`、`OVERFLOW_MID_02`、`OVERFLOW_TAIL_03`）。
   - **任务 1.3（拦停验证任务）**：极简短卡，用于触发未结算退出拦停与收尾。
2. 经 `forge codex --dir .forge/tmp/codex-dispatch-e2e` 启动交互会话（确认不带 `--dangerously-bypass-hook-trust`）。
3. 在 Codex 交互界面执行 `/hooks`，**人工审查并确认信任**当前 `~/.codex/hooks.json`。

### 步骤 3：≤8,000 内联路径 + `submit_task` 自动身份注入结算（覆盖 AC-35 内联、AC-36）
1. 在主会话发起「调度 `e2e-codex`」。
2. 核对主会话调用 `mcp__forge__claim_task` 时由 `PreToolUse` 自动注入 `session_id="codex:<id>"` 与 `cwd`，成功绑定并领取任务 1.1。
3. 主会话经 `spawn_agent` 拉起对应专家；要求子代理在汇报中逐字回显收到的 3 枚哨兵词及恒定纪律关键词，然后调用 `mcp__forge__submit_task` 结算任务 1.1。
4. **取证核对**：
   - 子代理回显中 `INLINE_HEAD_01`、`INLINE_MID_02`、`INLINE_TAIL_03` 与纪律关键词 **三段俱全、零截断**；
   - 该任务运行时 `TASK_DIR/dispatch-brief.md` **不存在**；
   - 子代理未手填身份参数而 `submit_task` 结算成功；只读查询 `forge.db` 确认 `attempt.worker_started` 与结算事件落入 `codex:<id>`。

### 步骤 4：`Stop` 自动步进 + >8,000 溢出落盘首/中/尾无截断（覆盖 AC-35 落盘、AC-38）
1. 主会话汇报任务 1.1 摘要后直接结束本轮响应。
2. 核对 `Stop` hook 自动触发并拦停主会话，原样送回任务 1.2 的 `claimed` 回执（无需手动再调 `claim_task`）。
3. 主会话经 `spawn_agent` 拉起专家执行任务 1.2；核对：
   - 运行时卷宗目录 `TASK_DIR/dispatch-brief.md` 已被原子创建（且 `.forge/tmp/codex-dispatch-e2e/` 仓库工作区干净无该文件）；
   - 子代理按 `additionalContext` 绝对路径读取 `TASK_DIR/dispatch-brief.md`，回显 `OVERFLOW_HEAD_01`、`OVERFLOW_MID_02`、`OVERFLOW_TAIL_03` **三段俱全、无中段丢失**；
   - 子代理调 `submit_task` 成功结算任务 1.2。

### 步骤 5：`SubagentStop` 首次拦停与最终收尾（覆盖 AC-37、AC-38）
1. 主会话回合结束由 `Stop` 自动领出任务 1.3 并派发专家。
2. 指示任务 1.3 子代理首次尝试在不调用 `submit_task` 的情况下直接结束回复。
3. **取证核对**：
   - `SubagentStop` 触发拦停一次（返回包含 `e2e-codex/1.3` 与 `submit_task` 提示的 `block` reason），只读查询 `forge.db` 确认写入 `attempt.submit_reminded`；
   - 子代理被拦回后补调 `submit_task` 完成结算（或二次未结算结束验证放行与 `attempt.worker_stopped`）；
   - 任务 1.3 结算后主会话结束回合，`Stop` 自动步进送回 `no_claimable_tasks` 内联收尾指引并解绑，再次结束回合不再拦停。

### 步骤 6：卸载与基线复原核对清单（覆盖 AC-39）
1. 退出 Codex 会话，执行 `forge uninstall --agent codex --scope user`。
2. 逐项核对并记录证据：
   - [ ] `~/.codex/hooks.json` 中 4 条含 `hook <entry> --agent codex` 特征的 Forge 条目已全部清除；
   - [ ] `~/.codex/hooks.json` 与 `hooks.baseline.json` 做 JSON 语义比对完全一致，原有非 Forge 基线 hook 完好无损；
   - [ ] 清理临时测试目录 `.forge/tmp/codex-dispatch-e2e/`；
   - [ ] 将完整取证记录落盘 `.forge/probes/codex-dispatch/README.md`（确认 `git status` 无未跟踪临时产物污染）。
