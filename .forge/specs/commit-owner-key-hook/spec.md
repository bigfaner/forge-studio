# 提交归属键：commit-msg 钩子强制 type(owner) 并落文档

```yaml
spec: commit-owner-key-hook
parent: forge-studio
created: 2026-12
status: 待评审（设计/架构评审两轮修订）
参照: AGENTS.md「提交与质量门纪律」、lints/AGENTS.md（零 shell 层原则、受保护文件）、.forge/roundtables/studio-shell-skills-experts/retro-round3.md §4
```

## 背景

历史 416 条提交三种写法混用：`type(scope)`（scope 有 crate 名、spec slug、空、逗号多联）、`slug/id:` 任务键、约 50 条无归属裸标题。2026-12-18 另一会话以 `build: 引入 mermaid-rs-renderer 本地补丁副本` 直推 main，污染共享 gate（machete 红），且无法从提交信息反查归属。用户裁决：全面梳理 scope 体系、机械拦截、留下文档。

## 防护边界（明示）

本 spec 交付的是**本地提交纪律层**：拦「忘了写归属键」，不拦 `git push`、不防 `--no-verify`、不随 clone 传播（`core.hooksPath` 是 repo-local 配置）。直推 main 的硬拦截不在此范围——留给远端分支保护或人专边（AGENTS.md「禁止 agent 擅自合并 main」）。文档必须写清这条边界，不得给出虚假安全感。

## 规范

- 形式：`<type>(<owner>)!: <subject>` 或任务卡简写 `<slug>/<local_id>: <subject>`。
- type 固定枚举：`feat | fix | refactor | test | docs | specs | chore | lint | build | spike`。
- owner 可枚举、可校验、允许逗号多联（每段独立走完整判定，**判定顺序固定**：保留字 → crate → spec → 任务卡形式 → spike 前缀）：
  - 文档域保留字：`adr | architecture | references | roadmap | agents`；
  - 工程事务保留字：`lints | hooks | lock | deps | release | workspace | scripts | gitignore`；
  - crate：`crates/<owner>/Cargo.toml` 存在；
  - spec：`.forge/specs/<slug>/spec.md` 存在；
  - 任务卡：`<slug>/<local_id>`，id 形如 `\d+\.\d+` / `fix-\d+` / `disc-\d+`，slug 须为存在的 spec；
  - Spike：owner 形如 `spike-<name>`，`.forge/spikes/<name>/` 存在。
- 保留放行首行前缀：`Revert "`、`Merge `、`fixup! `、`squash! `、`amend! `（git 自动生成的工作流信息）。无 owner / owner 不在集合 / type 不在枚举 → 拒绝。
- 绕过：`--no-verify` 可绕过，绕过的提交须在提交说明正文或任务结算 notes 写明原因（AGENTS.md 明文）。
- 历史提交不改写。

## 实现

- **校验核心是纯 Rust**：forge-lints（`lints/`）新增子命令 `commit-msg <msgfile>`，正则 + 文件存在性校验，fail-closed；正反用例进 `lints/tests/`，随 `cargo gate` 跑（不依赖 sh）。
- **钩子只是薄壳**：`githooks/commit-msg` 三行，调用 `cargo run -q -p forge-lints -- commit-msg "$1"`；sh 缺失或 cargo 不可用时**拒绝提交并提示**（fail-closed），不静默放行。
- **行尾守卫**：`.gitattributes` 加 `githooks/** text eol=lf`，防止 CRLF 静默废掉钩子。
- `githooks/` 与 forge-lints 的 commit-msg 子命令列入 AGENTS.md 受保护清单（改弱校验须用户批准）。

## 改动范围

| 触点 | 动作 |
|---|---|
| `lints/src/`（forge-lints） | 新增 `commit-msg` 子命令与校验逻辑 |
| `lints/tests/` | 正反用例（合法 ≥ 10、非法 ≥ 10） |
| `githooks/commit-msg`、`githooks/README.md`（新增） | 薄壳钩子；规范全文、边界声明、配置与绕过说明 |
| `.gitattributes` | `githooks/** text eol=lf` |
| `AGENTS.md` | 提交纪律段：形式规范、`git config core.hooksPath githooks` 步骤、绕过留痕、受保护清单补 `githooks/` |
| `lints/README.md` | 登记新检查项 |
| `.forge/specs/commit-owner-key-hook/audit.md`（新增） | 历史 416 条提交按新规范分类统计（不回溯改写的依据） |

注：`lints/` 是受保护目录，本 spec 的改动经用户批准（用户裁决「采纳，建 spec 落实」）。

## tiers 交付档位

- `chore`：校验子命令、钩子、自测，质量门与逐条判据。
- `docs`：规范文档与历史审计。

## Goals

1. G1 校验与钩子
   - AC: forge-lints 新增 `commit-msg` 子命令：对首行按规范校验（type 枚举、六类 owner 固定判定顺序、逗号多联逐段判定、Revert/Merge/fixup!/squash!/amend! 放行），无 owner / owner 不在集合 / type 不在枚举拒绝；正反用例各 ≥ 10 条作为 `lints/tests/` 自动化测试随 cargo gate 全绿；测试不依赖 sh（chore）
   - AC: `githooks/commit-msg` 为薄壳（≤ 5 行）调用子命令；`.gitattributes` 含 `githooks/** text eol=lf`；sh 或 cargo 不可用时钩子拒绝提交并提示（fail-closed）；在临时 worktree 配置 `core.hooksPath` 后实测一条合法信息提交成功、一条非法信息被拒绝，附命令与输出，不留测试提交（chore）
2. G2 文档
   - AC: `githooks/README.md` 写明规范全文（type 枚举、六类 owner 及校验依据与判定顺序、保留放行、防护边界「本地纪律层、不拦 push、可绕过」、配置步骤、绕过留痕要求）；`AGENTS.md` 提交纪律段引用该规范、含钩子配置步骤与绕过留痕条款，受保护清单补 `githooks/`；`lints/README.md` 登记新检查项（docs）
   - AC: 对历史 416 条提交按新规范分类统计（合规 / 需补 owner / 半残形式，附各类计数与示例）落 `.forge/specs/commit-owner-key-hook/audit.md`，作为不回溯改写的依据（docs）
