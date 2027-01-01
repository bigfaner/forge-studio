# 任务循环执行效率优化二：约定按场景注入（hook）

## 背景

一期（`loop-efficiency-1`）把 AGENTS.md 瘦身为骨架 + 分册，并用任务简报携带约定片段覆盖 worker 会话。剩余缺口：主会话自己动手干活时没有简报，规则只在会话开头装载，到了具体场景（要跑走查、要改迁移文件）多半不会回查分册。

## 目标

场景出现时把对应规则片段自动送到 agent 眼前：宿主 PreToolUse hook 看到工具调用（shell 命令 / 文件写入），命中触发器就注入该片段。

## 边界（用户裁决 2026-12-20）

- 触发器表与片段内容是**本仓自用**，放 `.forge/conventions.toml` 与 `docs/conventions/`，不进 `assets/`
- **不随便把本仓专有命令（如 cargo test 走查）做成产品能力的 hook**；产品化只在多 agent 支持且机制确属通用时进行（G2 条件门）
- lint 已守住的规则不注入

## 依赖

- 一期 G6（六分册按可独立摘出的小节组织）
- Spike：三个 agent（Claude Code / Antigravity / Codex）的 PreToolUse 能否注入上下文——Claude 有 `additionalContext`，Antigravity 仅有 `decision` / `overwrite`，Codex 待核
