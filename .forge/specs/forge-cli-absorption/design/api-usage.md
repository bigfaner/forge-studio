# `forge-cli worktree` + `completions` CLI 接入契约（api-usage）

> 使用方视角：只凭本文档即可完成终端使用与脚本接入。内核语义设计见 `design/design.md`；本文档不对内核实现做承诺，只对命令行行为做承诺。
> 适用于 `forge-cli worktree` 六个子命令与 `forge-cli completions`。全部子命令与选项使用完整单词，**不提供 `wt` / `ls` / `rm` / `co` 或单字母短选项**。

## 日常最简用法（0–1 个参数，Tab 补全）

```bash
forge-cli worktree create my-spec        # 建目录 .forge/worktrees/my-spec + 同名分支，Tab 补全 spec slug / 分支名
forge-cli worktree list                  # 列出全部 worktree
forge-cli worktree status                # 当前目录状态
forge-cli worktree push                  # 推送当前分支
forge-cli worktree remove my-spec        # 删除（Tab 补全 worktree 名）
forge-cli worktree checkout other-spec   # 在当前 worktree 切分支（Tab 补全分支名）
```

覆写能力全部是可选的高级用法：`--branch` / `--path` / `--from` / `--include` / `--force` / `--delete-branch` / `--create` / `--worktrees-root`，见各子命令详表。

## 总则

- 成功退出码 `0`；内核拒绝或执行失败退出码 `2`。
- 文本模式：结果写 stdout，诊断与错误原因写 stderr。
- `--json` 模式：stdout 恒为**单个 JSON 对象**——成功为结果对象，失败为错误对象；stderr 不承载契约信息。
- clap 参数解析失败（缺参数、未知选项等）按 clap 默认行为输出 usage 提示并以退出码 `2` 退出，不输出 JSON 错误对象；只有内核拒绝或执行失败才输出 JSON 错误对象。
- JSON 错误对象契约：

```json
{ "code": "ERR_<大写错误码>", "message": "<人读原因>" }
```

  脚本接入一律按 `code` 分支判断，禁止匹配 `message` 文案。
- **统一 `<target>` 定位**：`remove <target>`、`status [<target>]`、`push [<target>]`、`checkout --worktree <target>` 共用——`<target>` 先按**名称**匹配 worktree 根目录（见下）下的 `<target>` 对应已登记 worktree（名称允许多段形态如 `feature/x`），未命中再按**精确路径**匹配已登记条目（绝对路径直接匹配；相对路径型 `<target>` 由 CLI 层归一为绝对路径后精确匹配，含 `..` 路径段的一律按路径处理）；**缺省 `<target>` 时（status/push/checkout）按当前工作目录对其所属 worktree 做「最长前缀匹配」定位**（支持在 worktree 子目录内无参执行）。主检出锚恒取 `git worktree list --porcelain` 首条目，在已有 worktree 或仓内子目录执行不发生嵌套。
- **相对路径归一**：相对的 `--path`、`--worktrees-root` 由 CLI 层按进程当前工作目录统一归一为绝对路径后再传内核；`<target>` 由 CLI 层先按名称形态（非空、非绝对、无 `..` 段，允许 `feature/x` 多段）原样传内核做名称优先匹配，仅路径形态（绝对路径或含 `..` 段的相对路径）才归一为绝对路径精确匹配；内核入口显式接收 `cwd`，不读环境变量、不自行取进程 cwd。
- **worktree 根目录与优先级**：默认 `{project_root}/.forge/worktrees`（沿用 `.forge/worktrees` 相对布局，锚定**主检出根目录 `project_root`**，porcelain 首条目）；可用 `forge-cli worktree` 的**全局可选参数** `--worktrees-root <目录>` 显式覆写（仅命令行显式传入，**不读任何环境变量**）。目录优先级：`--path`（单棵覆写）> `--worktrees-root`（整棵根目录覆写）> 默认根目录。未来 Studio 界面不经命令行，由页面配置直接把 `worktrees_root: Option<&Path>` 传给内核。

## 错误码权威清单（23 个，全大写，全仓唯一正本）

| code | 触发场景 |
|---|---|
| `ERR_WORKTREE_NAME_INVALID` | worktree 名称非法：空串/纯空白、绝对路径、含 `..` 路径段 |
| `ERR_BRANCH_NAME_INVALID` | 分支名未通过 `git check-ref-format --branch` 校验 |
| `ERR_BRANCH_CHECKED_OUT` | 目标分支已被其他 worktree 检出（create / checkout 共用） |
| `ERR_SOURCE_BRANCH_MISSING` | `--from` 指定的来源分支不存在 |
| `ERR_UNBORN_REPOSITORY` | 未指定来源分支且仓库无任何提交（unborn）；`push` 在空仓执行时同样拒绝 |
| `ERR_WORKTREE_ALREADY_EXISTS` | 目标目录精确匹配已登记 worktree，但检出分支与目标分支不一致或处于 detached |
| `ERR_DIRECTORY_NOT_EMPTY` | 目标目录非空且不属于任何已登记 worktree |
| `ERR_TARGET_NOT_REGISTERED` | `<target>`（名称或路径）未在 `git worktree list --porcelain` 中登记 |
| `ERR_MAIN_CHECKOUT_PROTECTED` | `remove` 的目标是主检出，禁止删除 |
| `ERR_WORKTREE_DIRTY` | 目标工作区存在未提交变更或未跟踪文件（`git status --porcelain` 非空）：remove 未加 `--force`、checkout 一律拒绝 |
| `ERR_BRANCH_NOT_FOUND` | checkout 目标分支本地与 origin 均不存在且未指定 `--create` / `--from` |
| `ERR_BRANCH_NOT_MERGED` | `remove --delete-branch` 安全删除（`git branch -d`）被 git 拒绝（分支未合入）且未加 `--force` |
| `ERR_INCLUDE_PATH_ABSOLUTE` | `--include` 传入绝对路径（Unix 根、Windows 盘符、UNC） |
| `ERR_INCLUDE_PATH_TRAVERSAL` | `--include` 在 `/` 与 `\` 分隔符无关切分下含 `..` 路径段 |
| `ERR_INCLUDE_SOURCE_MISSING` | include 指名路径在主检出中不存在 |
| `ERR_INCLUDE_SOURCE_DIRECTORY` | include 指名路径在主检出中是目录 |
| `ERR_INCLUDE_ESCAPE_ROOT` | include 路径经 canonicalize 后越出主检出根（符号链接/目录联接） |
| `ERR_INCLUDE_COPY_FAILED` | include 文件拷贝发生 I/O 错误 |
| `ERR_NOT_A_GIT_REPOSITORY` | `create` 的当前工作目录、或各子命令的定位目标不在任何 git 仓库内 |
| `ERR_PUSH_PROTECTED_BRANCH` | 当前检出分支为 `main` 或 `master`（大小写敏感），拒绝推送 |
| `ERR_PUSH_DETACHED` | 当前处于 detached HEAD，拒绝推送 |
| `ERR_GIT_COMMAND_FAILED` | git 子进程执行失败（消息带具体命令与 stderr 摘要）；含 locked worktree 等导致 `git worktree remove` / `worktree remove --force` 删除失败的落点 |
| `ERR_CREATE_ROLLBACK_FAILED` | 创建失败后的自动回滚自身也失败（消息同时带原始失败与回滚失败原因） |

## 诊断映射（内核 typed `WorktreeDiagnostic` → 命令行）

内核以 typed 诊断变体返回（测试按变体断言，不匹配文案）；CLI 层固定映射。诊断恒为数组（无诊断为 `[]`，恒存在不为 null）：

| 变体 | `code()` | 出现于 | 文本模式 stderr 行 | `--json` `diagnostics` 元素 |
|---|---|---|---|---|
| `FetchPruneFailed { reason }` | `fetch_prune_failed` | create / checkout | `warning: [fetch_prune_failed] {reason}` | `"fetch_prune_failed: {reason}"` |
| `IdempotentIncludesIgnored { count }` | `idempotent_includes_ignored` | create | `warning: [idempotent_includes_ignored] {count}` | `"idempotent_includes_ignored: count={count}"` |
| `RemoveDetachedBranchSkipped { branch }` | `remove_detached_branch_skipped` | remove | `warning: [remove_detached_branch_skipped] {branch}` | `"remove_detached_branch_skipped: branch={branch}"` |
| `BranchStillCheckedOut { branch }` | `branch_still_checked_out` | remove | `warning: [branch_still_checked_out] {branch}` | `"branch_still_checked_out: branch={branch}"` |

`branch` 为空串时该段渲染为 `-`。

## `worktree create`

```text
forge-cli worktree create <name> [--branch <分支>] [--path <目录>] [--from <来源分支>] [--include <相对路径>]... [--json]
```

| 选项 | 必填 | 缺省行为 | 说明 |
|---|---|---|---|
| `<name>` | 是 | — | 简化名称，允许相对多段（如 `feature/x`）：**缺省同时作为分支名与目录名**（落到 `{worktrees_root}/feature/x`，默认 `{project_root}/.forge/worktrees/feature/x`；不强制 `.forge/specs/<name>` 存在） |
| `--branch <分支>` | 否 | `<name>` | 覆写分支名 |
| `--path <目录>` | 否 | `{worktrees_root}/<name>`（缺省 `{project_root}/.forge/worktrees/<name>`） | 覆写目标目录；必须不存在或为空目录；**传 `--path` 时 `<name>` 仅作缺省分支名走 `check-ref-format`，不再受目录名拒绝约束** |
| `--from <来源分支>` | 否 | 取当前 `HEAD` | 显式来源分支；存在性校验失败即拒绝 |
| `--include <相对路径>` | 否（可重复） | 不拷贝 | 主检出中的普通文件相对路径，创建成功后逐字节拷入新 worktree |
| `--worktrees-root <目录>` | 否（`worktree` 组全局参数） | `{project_root}/.forge/worktrees` | 覆写 worktree 根目录；默认路径派生与名称定位均以它为准；`--path` 优先于它 |
| `--json` | 否 | 文本模式 | 输出单个 JSON 对象 |

前置条件：**必须在仓库内运行**（当前工作目录位于主检出或任一 worktree），否则 `ERR_NOT_A_GIT_REPOSITORY`。未传 `--path` 时 `<name>` 非法（空串/绝对路径/含 `..`）→ `ERR_WORKTREE_NAME_INVALID`；分支名（`<name>` 或 `--branch`）未通过 `git check-ref-format --branch` → `ERR_BRANCH_NAME_INVALID`。

### 分支三层解析（自动）

1. 本地同名分支存在且未被其他 worktree 检出 → 直接使用；
2. 本地不存在、`origin` 存在同名分支 → 先执行 `git fetch --prune origin`（默认 60 秒超时）再建本地跟踪分支；**fetch 失败/超时（如离线）不算失败**，降级按第 3 层继续，诊断可见；
3. 均不存在 → 从 `--from` 来源分支或当前 `HEAD`（含 detached）建新分支；unborn 空仓拒绝。

### 文本模式输出

- 成功：**stdout 只有 worktree 目录路径一行**（便于 `$(...)` 取值）；诊断写 stderr 警告行。
- 拒绝/失败：stdout 为空，原因写 stderr，退出码 2。

### `--json` 成功对象

```json
{ "path": "Z:\\repo\\.forge\\worktrees\\wt1", "created": true, "diagnostics": [] }
```

| 字段 | 类型 | 语义 |
|---|---|---|
| `path` | string | worktree 目录路径 |
| `created` | bool | 新建 `true`；精确幂等命中 `false` |
| `diagnostics` | array&lt;string&gt; | 见「诊断映射」；无诊断时为 `[]` |

### 幂等与拒绝行为

- 目标目录已存在、精确匹配 porcelain 条目、且检出分支与目标分支一致 → **幂等返回**：退出码 0、`created: false`、不重建、除 `git` 外零子进程；此时 **`--include` 不执行校验也不拷贝**（已裁决口径），传了 `--include` 则附加 `idempotent_includes_ignored` 诊断。
- 精确匹配但分支不一致或该条目 detached → `ERR_WORKTREE_ALREADY_EXISTS`。
- 目标目录非空且不是已登记 worktree → `ERR_DIRECTORY_NOT_EMPTY`。
- 创建中途失败（加 worktree 或 includes 预拷贝）→ 自动按分支归属回滚：本次新建的目录与分支被清理，既有分支与远程跟踪分支永不删除；回滚自身失败为 `ERR_CREATE_ROLLBACK_FAILED`。

```bash
dir=$(forge-cli worktree create my-spec) && cd "$dir"            # 默认落到 .forge/worktrees/my-spec
forge-cli worktree create wt1 --branch hotfix/a --json           # 名称与分支解耦
forge-cli worktree create wt1 --path D:/elsewhere/wt1 --json     # 路径覆写
forge-cli worktree create feature/x --include .env --json
forge-cli worktree create feature/x --json | jq -r '.diagnostics[]'   # 离线降级诊断，退出码仍 0
```

## `worktree list`

```text
forge-cli worktree list [--json]
```

- 仅执行单次 `git worktree list --porcelain`，零每树额外 git 调用；单树脏/未推送详情归 `status`。`name` 的相对名判定以生效的 worktree 根目录（`--worktrees-root` 覆写或默认）为准。
- 文本模式：每条一行 `<name> <branch> <path>`，主检出与外部目录无名称时该列为 `-`，detached 分支列为 `-`；首列主检出恒为 `-`。
- `--json` 成功对象：`{ "worktrees": [ ... ] }`，数组元素字段：

```json
{
  "name": "wt1",          // 位于生效 worktree 根目录（默认 {project_root}/.forge/worktrees）下时为相对名；主检出与外部目录为 null
  "path": "Z:\\repo\\.forge\\worktrees\\wt1",
  "branch": "feature/x",  // 短名；detached 为 null
  "head": "abc123...",    // string | null：bare 主检出无 HEAD 行时为 null（文本模式该列为 -）
  "is_main": false,       // porcelain 首条目为 true
  "detached": false,
  "bare": false,
  "prunable": false       // porcelain "prunable" 行
}
```

```bash
forge-cli worktree list --json | jq -r '.worktrees[] | select(.is_main == false) | .name'
```

## `worktree remove`

```text
forge-cli worktree remove <target> [--force] [--delete-branch] [--json]
```

| 选项 | 缺省行为 | 说明 |
|---|---|---|
| `--force` | 非 force | 默认 `git worktree remove <path>`：目标树脏（未提交变更或未跟踪文件）→ `ERR_WORKTREE_DIRTY` 拒绝；`--force` 强删 |
| `--delete-branch` | 保留本地分支 | **先删 worktree，成功后再删其原检出分支**：默认安全删 `git branch -d`；分支未合入被拒报 `ERR_BRANCH_NOT_MERGED` 时，worktree 已移除、未合入分支仍保留（提交完好无损）；与 `--force` 同用时 `git branch -D` 强删；原 worktree 为 detached 时跳过删分支并产 `remove_detached_branch_skipped` 诊断；分支仍被主检出或其他 worktree 占用而删不掉时**不算失败**：退出码 0、`branch_deleted: false`，并产 `branch_still_checked_out` 诊断 |
| `--json` | 文本模式 | 输出单个 JSON 对象 |

- 拒绝：`<target>` 未登记 → `ERR_TARGET_NOT_REGISTERED`；目标是主检出 → `ERR_MAIN_CHECKOUT_PROTECTED`；目标非 git 仓库内 → `ERR_NOT_A_GIT_REPOSITORY`。
- **prunable 兼容**：目标条目 `prunable` 为 `true`（目录已从磁盘删除）时跳过脏检（无法读其工作区），直接执行 `git worktree remove`；git 因残留状态拒绝时按提示引导加 `--force`（失败归 `ERR_GIT_COMMAND_FAILED`）。
- 文本模式成功输出：**stdout 一行已删除的 worktree 目录路径**；诊断写 stderr。
- `--json` 成功对象：

```json
{ "path": "Z:\\repo\\.forge\\worktrees\\wt1", "branch_deleted": true, "diagnostics": [] }
```

| 字段 | 类型 | 语义 |
|---|---|---|
| `path` | string | 已删除的 worktree 目录路径 |
| `branch_deleted` | bool | 本次是否实际删除了本地分支（未指定 `--delete-branch` 或 detached 跳过时为 `false`） |
| `diagnostics` | array&lt;string&gt; | 无诊断时为 `[]` |

```bash
forge-cli worktree remove wt1                          # 安全删，脏树拒绝
forge-cli worktree remove wt1 --force --delete-branch --json
forge-cli worktree remove D:/elsewhere/wt2 --json      # 按路径定位
```

## `worktree checkout`

```text
forge-cli worktree checkout <branch> [--worktree <target>] [--from <来源分支>] [--create] [--json]
```

| 选项 | 缺省行为 | 说明 |
|---|---|---|
| `--worktree <target>` | 当前工作目录 | 指定要切分支的 worktree（名称或路径） |
| `--create` | 否 | 允许新建分支 |
| `--from <来源分支>` | 取当前 `HEAD`（允许 detached，拒绝 unborn） | 新建分支的来源；指定 `--from` 即隐含允许新建 |
| `--json` | 文本模式 | 输出单个 JSON 对象 |

- 前置保护（按序）：目标不在 git 仓库 → `ERR_NOT_A_GIT_REPOSITORY`；目标树脏（`git status --porcelain` 非空）→ `ERR_WORKTREE_DIRTY`；分支名 `check-ref-format` 不过 → `ERR_BRANCH_NAME_INVALID`；目标分支已被**其他** worktree 检出 → `ERR_BRANCH_CHECKED_OUT`。
- **幂等与目标范围**：目标 worktree 自身已检出同名分支 → 幂等成功返回（忽略 `--create` / `--from`，`created_branch: false`）；**主检出允许作为切换目标**（仅 `remove` 禁主检出）。
- 切换解析（复用三层语义）：① 本地已存在 → 直接切换（`git switch <branch>`）；② 本地不存在但 `origin` 存在（先 `fetch --prune origin`，失败产诊断降级）→ `git switch --create <branch> --track origin/<branch>`；③ 均不存在 → 仅当指定 `--create` 或 `--from` 才从来源建新分支并切换（`git switch --create <branch> <来源>`），否则 `ERR_BRANCH_NOT_FOUND` 拒绝（防拼写错误静默建分支）。
- 切换失败回滚：`git switch --create` 失败且本层新建了分支 → 清理该新建分支（本地 `git branch -D`；`TrackOrigin` 层清理新建的本地跟踪分支，**不动 `refs/remotes/origin/*`**），不产生半态。
- 文本模式成功输出：**stdout 一行目标 worktree 目录路径**（与 create 同款便于取值）；分支与是否新建信息写 stderr 信息行。
- `--json` 成功对象：

```json
{ "path": "Z:\\repo\\.forge\\worktrees\\wt1", "branch": "feature/x", "created_branch": false, "diagnostics": [] }
```

| 字段 | 类型 | 语义 |
|---|---|---|
| `path` | string | 切换后 worktree 目录路径 |
| `branch` | string | 切换后的分支短名 |
| `created_branch` | bool | 本次是否新建了本地分支 |
| `diagnostics` | array&lt;string&gt; | 无诊断时为 `[]` |

```bash
forge-cli worktree checkout feature/y --worktree wt1 --json
forge-cli worktree checkout feature/y --create          # 在当前 worktree 新建并切换
forge-cli worktree checkout hotfix/z --from main --json
```

## `worktree status`

```text
forge-cli worktree status [<target>] [--json]
```

- `<target>` 缺省时按当前工作目录最长前缀匹配所属 worktree（支持子目录内无参执行），可传名称或路径；**纯只读**：四项状态共五条只读 git 命令（`branch --show-current`、`rev-parse HEAD`、`status --porcelain`、`rev-parse @{upstream}`、`rev-list --count @{upstream}..HEAD`），不产生任何仓库写操作。
- 定位失败 → `ERR_TARGET_NOT_REGISTERED`（非 git 仓库 → `ERR_NOT_A_GIT_REPOSITORY`）。
- 文本模式精确映射：`branch: <名字>`（detached 时 `branch: (detached)`）；`head: <sha>`（unborn 时 `head: (no commits)`）；`uncommitted` 逐条原样输出（干净时无行）；`upstream: <名字>` / `upstream: (none)`；`unpushed: <n>` / `unpushed: (none)`。
- `--json` 成功对象（五字段恒齐全）：

```json
{
  "branch": "feature/x",
  "head": "abc123...",
  "uncommitted": [" M src/a.rs", "?? tmp.txt"],
  "upstream": "origin/feature/x",
  "unpushed": 3
}
```

| 字段 | 类型 | 语义 |
|---|---|---|
| `branch` | string \| null | 当前分支名；detached HEAD 时为 `null`（unborn 空仓仍有分支名） |
| `head` | string \| null | 最新提交 SHA；unborn 无提交时为 `null` |
| `uncommitted` | array&lt;string&gt; | `git status --porcelain` 口径逐行（含未跟踪）；干净时为 `[]` |
| `upstream` | string \| null | 上游跟踪分支短名；无上游时为 `null` |
| `unpushed` | number \| null | 领先上游的提交数；无上游时为 `null` |

```bash
forge-cli worktree status wt1 --json | jq -e '.unpushed == null'
```

## `worktree push`

```text
forge-cli worktree push [<target>] [--json]
```

- `<target>` 缺省时按当前工作目录最长前缀匹配所属 worktree（支持子目录内无参执行），可传名称或路径。
- **前置拒绝**：不在 git 仓库 → `ERR_NOT_A_GIT_REPOSITORY`；unborn 空仓 → `ERR_UNBORN_REPOSITORY`；未登记目标 → `ERR_TARGET_NOT_REGISTERED`。
- **守卫**：当前检出分支精确匹配 `main` 或 `master`（大小写敏感），或 detached HEAD → 拒绝（`ERR_PUSH_PROTECTED_BRANCH` / `ERR_PUSH_DETACHED`），不执行任何远程推送。
- 放行时显式构造推送参数，不依赖宿主机 `push.default`：有上游 → `git push <上游remote> <当前分支>:<上游分支>`；无上游 → `git push origin <当前分支>`（不带 `-u`，不写 config）。
- 文本模式成功输出：**stdout 一行** `pushed <remote> <refspec>`（如 `pushed origin feature/x`）。
- `--json` 成功对象：`{ "pushed": true }`。

```bash
forge-cli worktree push wt1 --json
# 守卫拒绝 → {"code":"ERR_PUSH_PROTECTED_BRANCH","message":"..."}，退出码 2
```

## `completions <shell>` 与动态 Tab 补全

```text
forge-cli completions <shell>    # shell ∈ powershell | bash | zsh | fish
```

- 输出对应 shell 的动态补全注册脚本到 stdout，退出码 0；未知 shell 由 clap 拒绝（退出码 2，非 JSON）。
- 一次注册，实时生效（动态协议：注册脚本在每次 Tab 时调用 `forge-cli` 自身采集候选）：

```powershell
# PowerShell：加入 $PROFILE
forge-cli completions powershell | Out-String | Invoke-Expression
```

```bash
# Bash：加入 ~/.bashrc
source <(forge-cli completions bash)
# Zsh：加入 ~/.zshrc
source <(forge-cli completions zsh)
# Fish：写入补全目录
forge-cli completions fish > ~/.config/fish/completions/forge-cli.fish
```

### 实时候选规则（纯函数归整：去重、排序、按命令角色过滤）

| 补全点 | 候选 |
|---|---|
| `worktree create <name>` | 主检出 `.forge/specs/` 子目录名（spec slug）∪ 本地分支 ∪ `origin` 分支 |
| `worktree remove <target>` | 已登记 worktree 名称（**排除主检出**） |
| `worktree status/push <target>`、`checkout --worktree <target>` | 已登记 worktree 名称 |
| `worktree checkout <branch>`、`--branch`、`--from` | 本地分支 ∪ `origin` 分支 |

非 git 仓库或目录不可读时静默返回空候选，不崩溃、不污染终端；零数据库依赖。去重口径（已裁决）：`origin/` 远程分支剥去 `origin/` 前缀后，与本地分支、主检出 `.forge/specs/` 一层子目录名（spec slug）统一按短名去重排序。**worktree 名候选固定按默认 `{project_root}/.forge/worktrees` 采集，不受 `--worktrees-root` 影响（已裁决 Q34）**。

## 退出码速查

| 场景 | 退出码 | stdout |
|---|---|---|
| 成功（含幂等命中、fetch 降级、detached 跳过删分支诊断、分支仍被占用未删诊断） | 0 | 文本：路径/状态/脚本行；`--json`：结果对象 |
| 内核拒绝 / 执行失败 | 2 | 文本：空；`--json`：`{"code":..., "message":...}` |
| clap 参数解析失败（含未知 shell） | 2 | usage 提示（非 JSON） |
