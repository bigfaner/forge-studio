# Studio MCP 管理：自定义 MCP 服务与按 Agent 登记移除

```yaml
spec: studio-mcp-manage
created: 2026-12
status: 草稿（占位，做到时成文）
前置: studio-mcp-page（查看）、studio-shell-skills-experts（安装内核入口）
```

MCP 的查看由 `studio-mcp-page` 交付；本 spec 承载写路径：自定义 MCP 服务的新增/编辑/删除/启用、按 Agent 的登记与移除。做到时先定自定义 MCP 正本的存储位置，再成文。

## Goals

1. G1 MCP 管理
   - AC: 自定义 MCP 服务的新增、编辑、删除、启用与按 Agent 的登记/移除在界面上可完成，落盘与 forge 的 MCP 写入口径一致（ui）

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`（旅程 A ①的自定义 MCP 管理：同一壳、同一动作区、同一确认规则；正本存储位置仍由本 spec 定）；页面布局以 `.forge/specs/forge-studio/design/ui-design.md` 为正本。
