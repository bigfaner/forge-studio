# 开发路线与进展

> 只写当前事实。路线与节点以管线工具的查询结果为准（`query_roadmap`、`list_specs`），本文是给人读的概览。
> 总纲：[../specs/forge-studio/spec.md](../specs/forge-studio/spec.md)。

## 两条路线图

当前以轻量级路线为主：先把主 agent 加原生 subagent 形态下的闭环跑通。完整路线只做轻量级路线不覆盖的部分。

| 路线图 | 职责 | 状态 |
|---|---|---|
| `dsh-forge-lite` 复刻 dsh-forge 轻量级路线 | 规格访谈与规格内核、任务卡内核与拆解、任务调度 | 进行中，节点 1 在途 |
| `forge-studio` Forge Studio 交付路线图 | bug 台账、看板、能力管理余项、知识库、项目与 worktree、打包、无人值守 | 进行中 |
| `studio-ui` Studio 界面路线图 | 以原型 studio-v4 为准：骨架 + 技能 + 专家团 + Agent 集成最小闭环，再依次补能力页、项目管理各页与设置；安装内核归位（install-kernel）为前置节点 | 进行中；M1 与 M3-1 壳与公共层、M3-2 读面补齐已实现待验收，M3-3 项目管理页四 spec 已批准可并行 |

## 轻量级路线的节点

| 序号 | 节点 | 挂的 spec | spec 状态 |
|---|---|---|---|
| 1 | 规格访谈与命令行辅助 | `spec-interview-mcp`、`cli-aux-commands`、`forge-cli-absorption` | 待验收、待验收、已批准 |
| 2 | 任务卡内核与拆解 | `task-kernel` | 已批准，设计已成文 |
| 3 | 任务调度 | `task-dispatch` | 已批准，设计已成文 |

- 节点 1 交付基座与规格内核的规格部分、`mcp` 与 `install` 子命令、技能短桩。
- `forge-cli-absorption` 只实现 worktree 管理内核语义与命令行，不接到 Studio 界面；界面接入归完整路线图的「项目与 worktree」。
- 节点 2、3 共用一份全流程总览，写在 [task-kernel 第 1 章](../specs/task-kernel/spec.md)；调度 spec 依赖内核 spec 给出的三个接口。
- 各 spec 的进展以 `query_spec` 为准。

## 完整路线图的节点

| 原节点 | 交付 | 状态 |
|---|---|---|
| 4 bug 台账内核 | 登记、修订、三种终态、复发链、筛选 | 进行中 |
| 6 MCP 工具面余项 | 带任务与评审的完整恢复现场、bug 工具 | 待开始 |
| 7 界面 | 四项导航与各页 | 待开始 |
| 9 能力管理与分发余项 | 能力包、技能短桩、专家定义、托管块、适配表、核对与对账 | 待开始 |
| 10 知识库 | 索引、检索、写入闸、归并 | 待开始 |
| 11 项目与 worktree | 项目增改查、每任务一个工作目录、worktree 界面接入 | 待开始 |
| 12 Windows 打包 | 可直接运行的程序包；打包带 forge、安装器写用户 PATH；macOS/Linux 打包同口径 | 待开始 |
| 13 无人值守（后置） | 来源接入；并入原节点 5 的效果队列与定时趟、原节点 8 的无头执行器 | 待开始 |

原节点 1、2、2b、3、5、8 已由轻量级路线交付或并入节点 13，在路线图里改名占位移到末尾。

## 已完成的 Spike

| 事项 | 结论 | 位置 |
|---|---|---|
| 界面栈可行性 | 中文渲染、十万行表格、停靠布局三项可行，只认 release 构建 | `../spikes/gpui-windows/README.md` |
| Claude Code hook 里 `mcp_tool` 型的可用性 | 四个事件全部可用，子代理启动时注入生效 | `../spikes/claude-hook-mcp-tool/README.md` |
| Claude Code command 型 `PreToolUse` 能否改写 MCP 工具参数 | 生效、覆盖自填值、子代理也触发；hook 超时后自填值原样到达 | `../spikes/claude-hook-updated-input/README.md` |
