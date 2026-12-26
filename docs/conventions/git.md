# 提交、分支与版本

## 提交归属键

- **提交信息须带归属键**：首行形式 `<type>(<owner>)!: <subject>` 或 `<slug>/<local_id>: <subject>`；规范全文（type 枚举、六类 owner 判定、保留放行）见 `githooks/README.md`。
- 每个 clone 须配置一次 `git config core.hooksPath githooks` 启用本地 commit-msg 校验；`--no-verify` 可绕过，但绕过的提交须在提交说明正文或任务结算 notes 写明原因。

## 提交与分支

- 按逻辑单元分批提交，只 `git add` 指名路径，不夹带无关改动与超范围修改；禁止 `git add -f` 绕过 `.gitignore`。
- **工作区 HEAD 恒挂在分支上，禁止游离 HEAD 下提交**：对比历史用 `git show` / `git diff`，不直接 `git checkout <提交>`。
- **禁止 agent 擅自将分支合并到 `main`**：将功能分支或 worktree 分支合入 `main` 前，须列出 commit 清单、diffstat 与回归证据，经用户明示批准后才可执行合并。

<a id="scope-backfill"></a>
## 超清单回填 scope

- 任务实现因依赖或测试联动需要修改初始 `scope` 清单外的文件时，**禁止越界静默改码或顺手夹带提交**。
- 须按断点续跑约定以 `result=blocked` 上报（已过门禁的清单内改动先按任务键提交、写 `resume.md`、说明超清单文件与联动原因），由主会话扩大任务 `scope`（`update_task`）或派生修复卡后，再重新执行并提交。

<a id="protected"></a>
## 受保护文件

修改受保护 lint 文件须经用户显式批准：根 `Cargo.toml` 的 `[workspace.lints]`、`clippy.toml`、`rustfmt.toml`、`rust-toolchain.toml`、`deny.toml`、`sgconfig.yml`、`.cargo/config.toml` 及 `lints/` 下全部检查代码、规则与测试，以及 `githooks/` 与 forge-lints 的 `commit-msg` 子命令；不得为让红灯变绿擅自放宽或删改。

<a id="version"></a>
## 版本号

- **版本号遵循语义化版本 `MAJOR.MINOR.PATCH`**，全工作区统一取根 `Cargo.toml` 的 `[workspace.package] version`，各 crate 以 `version.workspace = true` 继承。
- 对外面读 `CARGO_PKG_VERSION`（`forge version`）；唯 rmcp 的 `tool_handler(version = …)` 只收字面量，在 `crates/forge-mcp/src/server.rs` 写死并随递增同步。
- 1.0 之前：`MINOR` 随每份已验收的 spec 交付或一次不兼容改动递增，`PATCH` 只用于修复与行为中性的事务；三段数字各可达三位数（100 及以上），不得为凑位数省略或拆分。
- 版本递增单独成一个提交，不与功能改动混提。
