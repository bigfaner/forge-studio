# Worktree 管理卡：设计

```yaml
spec: studio-project-worktree-card
scope: 项目总览右栏默认态新增「Worktree」卡（展示、新建 / 删除、分支折叠）
status: 已成文，待用户审阅
产物: ui-usage.md（交互流程，按 oil-ux 六节方法）
```

交互流程、行标记优先级、确认框结构、失败恢复与界面用语见 [ui-usage.md](ui-usage.md)，本文不复述。

## 改动面

```mermaid
flowchart LR
    SH[shell.rs current_seed<br/>壳项目清单 ProjectRow.path 空串→None] -->|PageSeed.project_root 既有| PG[pages.rs PageSeed]
    PG --> OV[overview.rs OverviewPage]
    OV -->|后台 Task| CFG[config.rs 新卡装配]
    CFG -->|list / status| WI[forge-infra worktree 既有]
    CFG -->|branches| WN[forge-infra worktree::branches 新增]
    CFG -->|create / remove| WI
```

| 层 | 改动 | 对应 Goal |
|---|---|---|
| forge-infra | `worktree::branches` 读面（名 + 是否当前检出，按名排序；非 git 报错，零提交空列表） | #1 |
| forge-ui 壳 | 无改动：`PageSeed.project_root: Option<PathBuf>` 已由 `current_seed()` 注入并空串归一 | — |
| forge-ui 概览 | `OverviewPage` 读 `seed.project_root` 持仓库根；`reload_config` 在后台 Task 装配 list + 逐行 status + branches | #2 |
| forge-ui 右栏 | `project_config_panel` 在产物目录卡后插入 `ov-cfg-git` 卡：Worktree 段置顶、分支段折叠头、新建入口、删除按钮；新建弹窗与删除确认框 | #2 #3 #4 |
| 走查 | overview 右栏默认态六卡；复用 `seed_project_row` + `seed_project_workspace` 登记真实临时 git 目录 | 全部 |
| 文档 | `ui-design.md` §1.3 卡清单 | #2 |

## 接线口径

- 仓库根 = 壳项目清单登记的 workdir（`PageSeed.project_root`），不取 `decision_doc_root`；无 workdir 与非 git 同一空态。
- 写径 cwd 为登记 workdir，`worktrees_root` 传 `None`，与 CLI 同口径。
- 逐行 status 在后台 Task 取得；单行失败只省略该行状态位。
- 新建 / 删除成功后只重读本卡。

## 界面会说出口的结果

成功 toast 取自写径返回体：`CreateOutcome.path` → 「已创建 worktree「{名称}」」；`RemoveOutcome.branch_deleted` → 「已删除 worktree「{名称}」」，为 true 时追加「，已删除分支 {branch}」。失败 toast 携带 `WorktreeError::code()` 与信息。

## 测试策略（按 tiers）

- function：`branches` 替身 runner 单测；`OverviewPage` 无 project_root 装配空态单测。
- internal-api：`worktree_lifecycle.rs` 既有真 git 夹具上加分支读面用例；create / remove 语义沿用既有用例。
- ui：走查黑盒，真 git 夹具；场景顺序非 git 在前；读失败态以覆写 `.git/HEAD` 触发，落地前探针实证。

## 未决事项

- 读失败态 `ov-cfg-git-error` 是否带重试按钮（ui-usage 流程图画了「重试」，AC 只承诺文案；左栏树读失败有「+ 重试按钮」先例）。
- 删除确认框标题措辞归实现走查期定。
