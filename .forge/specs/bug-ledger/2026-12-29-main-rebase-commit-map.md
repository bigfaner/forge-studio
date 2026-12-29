# Bug 台账 commit 对应关系（2026-12-29 main 变基）

bug-paydown 批次的本地 commit 在合入 `origin/main` 时整体变基，台账 fixed 记录回填的是变基前 hash，终态行不可改，对应关系以本文为准。

| 台账记录的 commit（变基前） | main 上的 commit（变基后） | 内容 |
|---|---|---|
| `8b5e36ad` | `82d85623` | record_bug 记录分支与 commit hash，台账展示 chip |
| `99270075` | `7b3b153f` | MCP 正本单卡、Hooks/MCP 选择器前置、matcher `*`、「命令」、顶栏按钮命中 |
| `05f3a354` | `da1b76e0` | 里程碑连线网格内边距、删冗余列头 |
| `664687eb` | `1899a550` | 滚动条叠绘最前、Worktree 表单 combobox/select |
| `9895daa7` | `3a345c84` | 设置页 PATH 命令、待生效提示、平台键帽、浏览按钮、去 720 上限 |
| `4b1ab95d` | `fdd2d216` | Diff 语义色、侧栏徽标 chip |
| `1ebf657b` | `564ddfa4` | 处置候选前置依赖把 rejected 视为终结 |
| `1b811813` | `fa12c12d` | resolve_bug 证据缺席时保留登记分支 |
| `8f7dd3a8` | `cf2d1a12` | 提交 pill 可访问性名称、Bug 弹窗分支 chip、走查修正 |
