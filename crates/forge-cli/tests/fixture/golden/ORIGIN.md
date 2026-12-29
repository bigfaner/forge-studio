# 金样来源

- 产出提交：`12f8940a9d2046c4c8a2f74f25f669b9a60b6c79`（main，host-descriptions 改动前的基线提交）
- 构建：`cargo build -p forge-cli --release`
- 采集命令：对六个格（claude/agy/codex × user/project）各执行一次：

  1. 准备空 tempdir 作沙箱，`USERPROFILE` 与 `HOME` 均指向它，cwd 为它；
  2. `PATH` 前置一个 stub `claude.cmd`（吞掉全部参数、退出 0，避免金样依赖真实 claude），stub 目录在沙箱外，不入金样；
  3. 运行真实 `forge install --agent <X> --scope <Y>`；
  4. 沙箱整树归档至 `<agent>-<scope>/`（forge 的全部落点均在家目录/项目根内，`claude mcp` 登记走进程外通道，不在目录树内）。

- `run-tasks/SKILL.md` 六格刷新：来源提交 `c0216ed`（run-tasks 技能文本改版）之上用同一采集命令重产出该文件，其余文件仍为 `12f8940` 产物；rebase 整合时随 origin 改动更新。
- 平台：Windows x86_64（金样为平台产物；hooks 命令与 MCP 配置中的 exe 绝对路径由比对侧
  `install_golden.rs` 统一替换为 `<EXE>` 后逐字节比对）。
- codex 两格的 `.codex/hooks.json`：Windows 上 Codex 以 PowerShell 执行 hook，命令改为调用运算符形式 `& "<EXE>" hook …`（bug 45c36229）；其余文件仍为上述基线产物。
