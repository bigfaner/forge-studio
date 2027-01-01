# 缺陷清偿批次 7：用户真机走查登记的界面缺陷

## 范围

- 来源：用户 2026-12-28 / 29 真机截图逐条登记的 17 条 open bug，全部为界面缺陷或界面相关的小型内核读面 / 写径缺口。
- 分批：按改动面归并为 12 个交付单元，一单元一张卡，依次执行；`forge-ui` 内按页面分卡，内核读面 / 写径随消费它的界面卡同卡交付。
- 不做：重构、非本批 bug 的顺手修改、受保护文件改动。

```mermaid
flowchart LR
  A[Agent 域<br/>Hooks / MCP / 技能列表] --> B[项目域<br/>里程碑 / Worktree / Bug 台账]
  B --> C[设置页<br/>面板 / 路径 / 快捷键]
  C --> D[壳层<br/>顶栏按钮 / 侧栏徽标 / Diff 对比度]
```

## 卡片与 bug 对应

| 卡 | bug | 改动面 |
|---|---|---|
| 1.1 | a2675da0 c6dcc9e5 9d987ef8 | hooks_page.rs / mcp_page.rs 文案与选择器位置 |
| 1.2 | addc91fb | mcp_page.rs 单正本卡 + 设计文档 |
| 1.3 | 2b1c4862 71a403e2 | milestone.rs 列头与内边距 |
| 1.4 | baf3c536 | capability_shell.rs 滚动条层级 |
| 1.5 | d392940d 327fd2b6 | settings.rs 面板宽度与键帽平台化 |
| 1.6 | 11109e92 d4abf359 | settings.rs PATH 手抄行与待生效提示 |
| 1.7 | dba72237 | settings.rs 路径输入文件浏览器 |
| 1.8 | 334e8a04 | overview.rs Worktree 表单 + forge-infra 分支读面 |
| 1.9 | dc015cad | shell.rs 顶栏按钮按下传播 |
| 1.10 | a1e40e21 | theme.rs 基色 + Diff 取色断言 |
| 1.11 | cb11359f | forge-project 登记采集 + MCP 入参 + bug_row chip |
| 1.12 | 67b6c3a4 | shell.rs 侧栏徽标 chip |

## 共同口径

- 真机专属行为（顶栏按钮点击、系统文件浏览器）由集成测试与走查覆盖可自动验证的部分，真机点击由用户在复核时确认。
- 每卡修好提交后 `resolve_bug(fixed, commit_hash)` 逐条回填对应 bug。
