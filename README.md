# Forge Studio

**以项目为单位管理产物、事件驱动调度的研发任务中心** —— 用 Rust 实现，不绑定单一 Agent 宿主。

```mermaid
flowchart LR
    human["人<br/>审批 · 裁决 · 验收"]
    subgraph hosts["多 Agent 宿主（同一套工作流）"]
        claude["Claude Code"]
        agy["Antigravity (agy)"]
        codex["Codex CLI (codex)"]
    end
    subgraph forge["Forge Studio"]
        cli["forge CLI<br/>install · hook · worktree · 启动器"]
        mcp["forge MCP<br/>规格 · 任务 · 调度 · 路线图"]
        core["领域内核<br/>状态机 · 事件驱动调度 · 质量门"]
        db[("forge.db<br/>SQLite WAL 共库")]
    end
    human -->|"审批 Spec / 终验"| mcp
    claude & agy & codex -->|"MCP + Hooks"| mcp
    cli --> mcp --> core --> db
```

---

## 核心价值

- **对话是一次性的，状态在应用里**
  - 规格（Spec / Goal / AC）、任务依赖图、尝试历史、阻塞处置记录与飞轮指标全部持久化在 `forge.db` 中。
  - 今天在 Claude Code 探索需求、明天在 Codex 或 Antigravity 拆解与执行，任意新会话都能恢复现场直接接手。
- **正确性靠程序与状态机，不靠提示词自觉**
  - 应用是唯一权威：仅限人类执行的终验与废弃操作、任务前置依赖、并发上限、结算校验门槛、`SubagentStop` 防漏结算拦停、`PreToolUse` 身份防伪覆盖均由 Rust 内核与数据库事务强制守住。
- **一次安装，三宿主无缝适配**
  - 通过 `forge install` 将同一套方法文本（6 项核心技能、18 份专家档案）、MCP 服务与调度 hooks 按宿主原生格式分发至 **Claude Code**、**Antigravity（命令中缩写为 `agy`，支持 CLI/TUI 与桌面 App）** 与 **Codex（`codex`，支持 CLI/TUI 与桌面 App）**，并保留用户原有配置与非受管文件。
- **事件驱动的全生命周期闭环**
  - 覆盖从 `grilling` 共识探索 → `to-spec` 成文注册 → 人工审批 → `to-design` 设计 → `to-tasks` 拆解 → `run-tasks` 自动调度推进与阻塞分流 → 三方交叉评审（`architect-reviewer` / `code-reviewer` / `ac-auditor`）+ 复盘 + `retro-done` → 人工验收的完整研发闭环。

---

## 使用方式

- **[Quick Start（快速上手）](./.forge/docs/quick-start.md)**
  - 从源码构建打包与安装 `forge` CLI、向 Claude Code / Antigravity / Codex 安装技能与配置、启动会话以及走通全生命周期 8 步的最短路径。
- **[功能详解与进阶指南](./.forge/docs/guide.md)**
  - `forge` CLI 全命令参考、三宿主落点矩阵与冲突备份、6 项技能与 18 位专家分工、事件驱动调度与阻塞处置内核、编排链与路线图、`forge worktree` 以及 `FORGE_HOME` 共库规范。

---

## 打包

三平台各一个脚本，缺 cargo-bundle 时自动安装；产物同在 `target/release/bundle/` 下，版本取根 `Cargo.toml`：

| 平台 | 一键脚本 | 实际执行 | 产物 |
|---|---|---|---|
| macOS | `scripts/bundle-macos.sh` | `cargo bundle --release` | `bundle/osx/Forge Studio.app`、`Forge Studio.dmg` |
| Linux | `scripts/bundle-linux.sh` | `cargo bundle --release --format deb` | `bundle/deb/forge-studio_<v>_amd64.deb` |
| Windows | `scripts/bundle-windows.ps1` / `.sh` | `cargo bundle --release --format exe` | `bundle/exe/forge-studio.exe` |

脚本只做两件事：切到 `crates/forge-ui`（cargo-bundle 按当前目录解析图标路径，在仓库根执行会得到无图标产物），调 cargo bundle。手动执行时等价于在 `crates/forge-ui` 下跑上表「实际执行」列。

- macOS 的 `.app` 为 ad-hoc 签名，换机器会触发 Gatekeeper；正式分发需 Developer ID 签名与公证。
- Windows 为单文件 exe（静态链接，无 DLL），不装快捷方式与卸载项；未签名会有 SmartScreen 提示。
- 不打 msi / AppImage，需要时再立。

---

## 项目文档

- [架构原则与模块边界](./.forge/docs/architecture.md)
- [开发路线图](./.forge/docs/roadmap.md)
- [Codex 宿主适配说明](./.forge/docs/codex.md)
- [Antigravity 宿主适配说明](./.forge/docs/agy.md)
