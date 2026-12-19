# githooks：提交信息归属键校验

commit-msg 钩子在本地提交时校验首行归属键，规范正本在本文件；机械校验由 forge-lints 的 `commit-msg` 子命令承担（规则明细与正反用例见 `lints/README.md`）。

## 提交信息规范

- 形式：`<type>(<owner>)!: <subject>` 或任务卡简写 `<slug>/<local_id>: <subject>`；`!` 可省略（`<type>(<owner>): <subject>` 同样接受）。
- type 固定枚举：`feat | fix | refactor | test | docs | specs | chore | lint | build | spike`。
- owner 可枚举、可校验、允许逗号多联（每段独立走完整判定，**判定顺序固定**：保留字 → crate → spec → 任务卡形式 → spike 前缀）：
  - 文档域保留字：`adr | architecture | references | roadmap | agents | specs`；文档域与 spec owner 亦可用已存在的 spec slug（如 `docs(forge-studio): …`），按 spec 判定接受；
  - 工程事务保留字：`lints | hooks | lock | deps | release | workspace | scripts | gitignore`；
  - crate：`crates/<owner>/Cargo.toml` 存在；
  - spec：`.forge/specs/<slug>/spec.md` 存在；
  - 任务卡：`<slug>/<local_id>`，id 形如 `\d+\.\d+` / `fix-\d+` / `disc-\d+`，slug 须为存在的 spec；
  - Spike：owner 形如 `spike-<name>`，`.forge/spikes/<name>/` 存在。
- 保留放行首行前缀：`Revert "`、`Merge `、`fixup! `、`squash! `、`amend! `（git 自动生成的工作流信息）。
- 无 owner / owner 不在集合 / type 不在枚举 → 拒绝提交。
- 历史提交不改写。

## 防护边界（明示）

这是**本地提交纪律层**：拦「忘了写归属键」，不拦 `git push`、不防 `--no-verify`、不随 clone 传播（`core.hooksPath` 是 repo-local 配置）。直推 main 的硬拦截不在此范围——由远端分支保护或人专边（AGENTS.md「禁止 agent 擅自合并 main」）承担。

## 配置

钩子不随 clone 传播，每个 clone 须执行一次：

```text
git config core.hooksPath githooks
```

首次在本机需要可用的 cargo；建议先预热构建，避免首次提交时全量编译卡住：

```text
cargo build --release -p forge-lints
```

钩子优先直连预构建校验器（依次探测 `target/release/forge-lints`、`target/debug/forge-lints`，任一存在即直接调用），两者都不存在时回退 `cargo run -q -p forge-lints -- commit-msg "$1"`；校验器不可用（sh 缺失或 cargo 失败）时**拒绝提交并提示**（fail-closed），不静默放行。

## 绕过留痕

`--no-verify` 可绕过本钩子；绕过的提交须在提交说明正文或任务结算 notes 写明原因（AGENTS.md 明文条款）。`githooks/` 与 forge-lints 的 `commit-msg` 子命令列入 AGENTS.md 受保护清单，改弱校验须经用户显式批准。
