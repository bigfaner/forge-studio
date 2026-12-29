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
  - 覆盖从 `grilling` 共识探索 → `to-spec` 成文注册 → 人工审批 → `to-design` 设计 → `to-tasks` 拆解 → `run-tasks` 自动调度推进与阻塞分流 → 三方交叉评审（`architect` / `design-reviewer` / `ac-auditor`）+ 复盘 + `retro-done` → 人工验收的完整研发闭环。

---

## 使用方式

- **[Quick Start（快速上手）](./.forge/docs/quick-start.md)**
  - 从源码构建打包与安装 `forge` CLI、向 Claude Code / Antigravity / Codex 安装技能与配置、启动会话以及走通全生命周期 8 步的最短路径。
- **[功能详解与进阶指南](./.forge/docs/guide.md)**
  - `forge` CLI 全命令参考、三宿主落点矩阵与冲突备份、6 项技能与 18 位专家分工、事件驱动调度与阻塞处置内核、编排链与路线图、`forge worktree` 以及 `FORGE_HOME` 共库规范。

---

## 打包

三平台各一个脚本，缺 cargo-bundle 时自动安装；都先编译 `forge-cli`，再把 `forge` 注入 Studio 产物（Windows 同目录、macOS `Contents/MacOS/`、Linux deb 的 `/usr/bin/`），Studio 启动时把同目录的 `forge` 落位到 `<forge_home>/bin/`。产物同在 `target/release/bundle/` 下，版本取根 `Cargo.toml`：

| 平台 | 一键脚本 | 实际执行 | 产物 |
|---|---|---|---|
| macOS | `scripts/bundle-macos.sh` | `cargo bundle --release` + 注入 `forge` | `bundle/osx/Forge Studio.app`、`bundle/dmg/Forge Studio.dmg` |
| Linux | `scripts/bundle-linux.sh` | `cargo bundle --release --format deb` + 注入 `/usr/bin/forge` | `bundle/deb/forge-studio_<v>_<arch>.deb` |
| Windows | `scripts/bundle-windows.ps1` / `.sh` | `cargo bundle --release --format exe` + 拷入 `forge.exe` | `bundle/exe/forge-studio.exe`、`forge.exe` |

脚本都先切到 `crates/forge-ui`（cargo-bundle 按当前目录解析图标路径，在仓库根执行会得到无图标产物）再调 cargo bundle。手动执行时等价于在 `crates/forge-ui` 下跑上表「实际执行」列。

- macOS 的 `.app` 为 ad-hoc 签名，换机器会触发 Gatekeeper；正式分发需 Developer ID 签名与公证，注入 `forge` 后须重签（脚本检测到签名会告警）。
- Windows 为同一目录下的两个 exe（静态链接，无 DLL）：`forge-studio.exe` 与 `forge.exe`。不装快捷方式与卸载项；未签名会有 SmartScreen 提示。
- 不打 msi / AppImage，需要时再立。
- **GitHub Actions 自动发布**：推送与根 `Cargo.toml` 版本一致的 `v<版本>` tag 触发 `.github/workflows/release-studio.yml`，六个目标（windows / macos / linux 各 amd64 与 arm64）在 GitHub 对应系统的 runner 上各跑上表脚本再上传；Studio 依赖各平台原生 GUI 后端，不能在一台机器上交叉编译。Release 资产为 `forge-studio-<v>-<os>-<arch>.{zip,dmg,deb}`、独立 CLI `forge-<v>-<os>-<arch>[.exe]` 与 `checksums.txt`。手动 `Run workflow` 只产出 artifact、不发 Release，`target` 下拉可只跑一个平台（默认 `all`）；tag 推送固定六平台全跑。
  - 打 tag 用 `scripts/release-tag.ps1` / `.sh`：读根 `Cargo.toml` 版本，核对在 `main`、无未提交改动、HEAD 已在远端后 `git tag -f` 并强推；同版本重发即把 tag 迁到新 HEAD，Release 与同名资产随之覆盖。`-DryRun` / `--dry-run` 只打印计划。
---

## 项目文档

- [架构原则与模块边界](./.forge/docs/architecture.md)
- [开发路线图](./.forge/docs/roadmap.md)
- [Codex 宿主适配说明](./.forge/docs/codex.md)
- [Antigravity 宿主适配说明](./.forge/docs/agy.md)
