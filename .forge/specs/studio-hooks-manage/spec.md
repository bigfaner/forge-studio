# Studio Hook 管理：启用、自定义 hook 与按单项安装卸载

```yaml
spec: studio-hooks-manage
created: 2026-12
status: 草稿（占位，做到时成文）
前置: studio-hooks-page（查看）、studio-shell-skills-experts（安装内核入口）
```

Hook 的查看由 `studio-hooks-page` 交付；本 spec 承载写路径：启用、自定义 hook 的新建/编辑/删除、按单项安装与卸载。做到时先定启用态与自定义 hook 正本的存储位置，再成文。

## Goals

1. G1 Hook 管理
   - AC: Hook 的启用、自定义 hook 的新建/编辑/删除与按单项安装/卸载在界面上可完成，落盘结果与 forge 的 hook 写入口径一致（ui）

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`（旅程 A ①的自定义 Hook 管理：同一壳、同一动作区、同一确认规则；正本存储位置仍由本 spec 定）；页面布局以 `.forge/specs/forge-studio/design/ui-design.md` 为正本。
