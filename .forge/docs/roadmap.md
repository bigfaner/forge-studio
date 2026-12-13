# 开发路线与进展

> 只写当前事实。路线与节点以管线工具的查询结果为准（`query_roadmap`、`list_specs`），本文是给人读的概览。
> 总纲：[../specs/forge-studio/spec.md](../specs/forge-studio/spec.md)。

## 两条路线图

| 路线图 | 定位 | 状态 |
|---|---|---|
| `dsh-forge-lite` 复刻 dsh-forge 轻量级路线 | 以最小范围复刻 dsh-forge 的内核能力并前移到 Forge Studio，先行推进 | 进行中 |
| `forge-studio` Forge Studio 交付路线图 | 完整产品，14 个节点 | 进行中，节点 1 基座在途 |

两条路线图共用基座与规格内核。轻量级路线交付的规格内核、任务卡内核与调度，就是完整路线图里节点 2、3、5、8 的内容；看板、能力管理、知识库、worktree、打包、无人值守仍只在完整路线图里。

## 轻量级路线的节点

| 序号 | 节点 | 挂的 spec | spec 状态 |
|---|---|---|---|
| 1 | 规格访谈与命令行辅助 | `spec-interview-mcp`、`cli-aux-commands`、`forge-cli-absorption` | 待验收、待验收、草稿 |
| 2 | 任务卡内核与拆解 | `task-kernel` | 草稿 |
| 3 | 任务调度 | `task-dispatch` | 待评审 |

- 节点 2、3 共用一份全流程总览，写在 [task-kernel 第 1 章](../specs/task-kernel/spec.md)；调度 spec 依赖内核 spec 给出的三个接口。
- 各 spec 的进展以 `query_spec` 为准。

## 已完成的 Spike

| 事项 | 结论 | 位置 |
|---|---|---|
| 界面栈可行性 | 中文渲染、十万行表格、停靠布局三项可行，只认 release 构建 | `../spikes/gpui-windows/README.md` |
| Claude Code hook 里 `mcp_tool` 型的可用性 | 四个事件全部可用，子代理启动时注入生效 | `../spikes/claude-hook-mcp-tool/README.md` |
