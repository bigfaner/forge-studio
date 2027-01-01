# Studio 项目概览：Worktree 管理卡

## 背景

项目概览右栏默认态（`crates/forge-ui/src/pages/project/config.rs` `project_config_panel`）当前为「产物目录」+ 四张宿主卡。用户要在这个位置管理本项目的 worktree，避免遗留太多 worktree：Worktree 段置顶全量展示并带新建 / 删除，未提交、未推送、待清理等遗留特征直接标在行上；分支只是参照信息，默认折叠。

```mermaid
flowchart LR
    G[git 仓库] -->|worktree list --porcelain| L[forge-infra worktree::list 已有]
    G -->|for-each-ref refs/heads| B[worktree::branches 新增]
    L --> R[ProjectConfig 新增 git 字段]
    B --> R
    R --> V[config.rs 新卡「Worktree」<br/>Worktree 段置顶 · 分支段折叠]
    V -->|新建| C[worktree::create 已有]
    V -->|删除| D[worktree::remove 已有]
```

## 仓库根与 worktrees 根

```mermaid
flowchart LR
    PL[壳项目清单 ProjectRow.path<br/>登记项目 workdir] -->|cwd| W[worktree::branches / list / create / remove]
    W -->|worktrees_root = None| R[forge-infra 默认锚<br/>主检出根/.forge/worktrees]
```

- 仓库根取壳项目清单登记的 workdir，经既有 `PageSeed.project_root` 由 `OverviewPage` 传给右栏装配；不取 `decision_doc_root`（forge 根下的决策文档目录，非 git）。
- `worktrees_root` 传 `None`，与 CLI `forge worktree` 省略 `--worktrees-root` 同口径。
- 产物目录卡「Worktree」行按注册表 `project.worktrees_dir` 解析，与本卡写径的落点口径不同，属既有差异，本 spec 不改。

## 范围

- 读：worktree 列表（复用 `list`）+ 逐行状态位（复用 `status`：未提交数、未推送数）+ 本地分支列表（新增读面，默认折叠）。
- 写：新建 worktree（名称必填，分支默认同名，起点默认 HEAD）；删除 worktree（不带 force，可选同时删分支）。
- 不做：切换 / 删除分支、远端分支、prune、强制删除、行内改名、项目清单重读（清单只登记主工作区）。

## 交付档位

ui（卡片、弹窗、toast、走查）、internal-api（分支读面在真 git 夹具上的集成用例）、function（替身 runner 单测）。git 语义不新写，create / remove 复用 forge-infra 既有实现与既有集成测试。

走查层对写径只断言表单流、确认框、toast 码与行增减，不断言 git 语义正确性；git 语义归 `worktree_lifecycle`。

走查夹具复用既有登记先例：`seed_project_row`（`crates/forge-ui/tests/support/project_seed.rs`）+ `seed_project_workspace`（`crates/forge-ui/tests/visual/scenarios/project_switch.rs`），`ws_path` 指向真实临时 git 目录；非 git 与零提交场景各换一个夹具路径复用同一套种子。

## 约束

- 遵守 `crates/forge-ui/AGENTS.md`：读走后台 Task，读失败渲染兜底态；UI 线程不跑子进程。
- 新建 / 删除成功后只重读本卡。
- 不新增注释；自说明命名。页面互不 import，分支读面放 forge-infra，不进 UI 页面模块。
- 新增读面不回改 forge-cli `completions::branch_refs`。
