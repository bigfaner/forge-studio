# forge-cli 能力吸收：节点 11 worktree 管理语义包

> 关联总纲：[forge-studio/spec.md](../forge-studio/spec.md)（总纲第 52 行已放行 `worktree` 与 `completions` 命令出口，第 376 行节点 11 档位已对齐 `ui + public-api + internal-api + function`；本 Spec 实现内核与 CLI 供终端用户直接使用，并为后续节点 11 Studio 界面复用）。
> 原同批讨论的辅助子命令已拆分为独立 Spec [cli-aux-commands/spec.md](../cli-aux-commands/spec.md)（`version` / `claude`）；`upgrade` 延后至节点 12（Windows 打包）确定发布源后再立项。

## 用户旅程

本 Spec 定义 worktree 管理内核及其结合 Forge 规范的命令行出口：内核供 `forge-cli` 与后续 Studio 界面直接复用（不经命令行也不经 MCP）；命令行面向终端开发者，使用完整见名知义的单词子命令，默认遵循 Forge 目录与 slug 约定并支持动态 Tab 补全。当前没有供 agent 使用的场景，不提供 MCP 工具。

```mermaid
flowchart LR
    DEV(("终端开发者")) -->|"Tab 动态补全<br/>slug / worktree名 / 分支"| COMP["forge completions<br/>（clap_complete 动态协议）"]
    DEV -->|"forge worktree<br/>create / list / remove / checkout / status / push"| CLI["forge worktree 命令组<br/>完整单词 · 参数解析 · 文本 / JSON 渲染"]
    UI["Studio 界面<br/>（后续）"] -->|"直接调用同步内核"| WT["forge-infra::worktree 内核"]
    CLI --> WT
    COMP -.->|"读 .forge/specs/ · porcelain · refs"| WT
    WT -->|"create：默认 .forge/worktrees/&lt;name&gt;<br/>校验 · 三层解析 · 精确幂等 · 三态回滚 · includes"| GIT["项目 Git 仓库 / 主检出 FS"]
    WT -->|"list / remove / checkout / status / push"| GIT
    WT -->|"typed 结果 / typed 错误<br/>不启动非 git 子进程"| CLI
```

**根本需求界定**：把参照仓库 forge-cli（Go，只读参照）中经实践验证的 worktree 管理语义以**语义吸收**方式并入节点 11 规划，并结合 Forge 目录规范补齐 `list`、`remove`、`checkout`（复用已有 worktree 切换分支）与动态 Tab 补全，以 `forge worktree` 完整单词命令组对外提供，同时按「职责纯粹」原则彻底剥离启动会话行为——创建或切换 worktree 只负责目录与分支，绝不拉起 agent 会话。经 Q1–Q35 裁决，其余任务卡/质量门/事实表/取证管道等均出局，裁决台账见文末。

**意图推断**：**enhancement**——不新增产品域，在既有 `forge-infra` 与 `forge-cli` 上补齐 worktree 内核与命令行出口，与 dsh-forge 既有 `worktree-ops`（C33–C41）对齐。

## 方案

本 Spec 按以下**八项内核语义**、**错误契约**与**命令行/补全契约**实现与验收，全部保持单一职责（绝不耦合启动会话，不纳入 MCP 工具）：

**错误契约**：全部拒绝与失败路径必须以**可判别的 typed 错误变体 / 错误码**对外暴露（全大写 `ERR_*`，具体码表在设计阶段定稿；非失败的降级/忽略诊断则采用独立 typed 诊断枚举，诊断码为小写蛇形而非 `ERR_*`），调用方与测试一律按 typed 变体或常量断言，禁止按自由文案子串匹配。

### 内核语义（`crates/forge-infra/src/worktree/`，`#[cfg(feature = "paths")]`）

1. **Forge 默认目录派生、可指定根目录与目标定位（纯逻辑 + 主检出锚定）**：
   - 主检出根目录 `{project_root}` 恒取自 `git worktree list --porcelain` 首条目（复用 `project_key` 既有不变量），worktree 默认根目录沿用 `.forge/worktrees` 相对布局但**锚定在主检出 `{project_root}/.forge/worktrees`**（不直接复用锚定 `workspaceRoot` 的 `forge_dirs` 键 `project.worktrees_dir`，避免在已有 worktree 内运行时嵌套）；内核各入口显式接收 `cwd: &Path` 与 `worktrees_root: Option<&Path>`（绝不读进程全局目录、环境变量或数据库，供 CLI 与后续 Studio 页面配置直接传入）；相对路径（`--path`、`--worktrees-root`、路径型 `<target>`）由 CLI 入口统一按进程 `cwd` 归一为绝对路径后传入内核；
   - 默认路径派生为纯函数：将 `<name>`（允许相对多段如 `feature/x`）映射至 `{worktrees_root}/<name>`（`worktrees_root` 缺省为 `{project_root}/.forge/worktrees`），拒绝空串/纯空白、绝对路径与含 `..` 路径段的非法名称并返回 typed 错误；显式 `--path` 覆写优先于 `worktrees_root`，且传入 `--path` 时 `<name>` 仅作缺省分支名（走 `check-ref-format`，不再按目录名拒绝）；
   - 统一 `<target>` 定位规则（供 `remove`、`checkout --worktree`、`status`、`push` 共用）：显式传入名称时匹配 `{worktrees_root}/<target>` 对应的已登记 worktree，显式传入路径时按精确路径匹配已登记条目；`status`、`push`、`checkout` 缺省取 `cwd` 时按**最长前缀匹配**其所属 worktree（支持在 worktree 子目录内无参执行）。
2. **分支校验与三层解析（纯决策与 git 执行分层）**：
   - 创建与切换前均经 `git check-ref-format --branch` 校验分支名，非法分支名返回 typed 错误拒绝；
   - 将三层分支来源解析拆分为无 git 副作用的**纯决策函数**（输入：本地同名分支在场性、`origin` 远程同名分支在场性、显式来源分支 `Option<&str>`、当前 `HEAD` 状态，输出可独立断言的 typed 决策结果，直接映射为一条确定的 `git worktree add` 命令，取消独立建分支步骤）与真实 git 执行层；
   - 三层顺序与边界裁决：
     1. **本地同名分支**：本地已存在同名分支且未被其他 worktree 检出时直接使用（`git worktree add <路径> <分支>`）；若该分支已被其他 worktree 检出，则以 typed 错误拒绝且不修改或删除该既有分支；
     2. **远程同名分支（仅限 `origin`）**：无 `origin` 时跳过本层；存在 `origin` 时先执行 `git fetch --prune origin`（默认 60 秒超时）——若 `fetch` 失败或超时（如离线），输出结构化诊断并降级跳过本层按第三层继续，不阻断本地创建；`fetch` 成功则以 `fetch` 后状态为准，若 `refs/remotes/origin/<分支>` 存在则显式执行 `git worktree add --track -b <分支> <路径> origin/<分支>` 一次建立本地跟踪分支与 worktree（不依赖多 remote 下会失效的裸名 DWIM）；
     3. **来源分支 / 当前 HEAD**：显式指定来源分支优先，来源分支不存在时以 typed 错误拒绝；未指定来源分支时取当前 `HEAD`——允许 `detached HEAD` 按当前提交经 `git worktree add -b <分支> <路径> <来源>` 建新分支与 worktree，但无任何提交的 `unborn` 空仓以 typed 错误拒绝。
3. **原子创建、精确幂等与分支归属三态回滚**：
   - **精确幂等返回**：目标目录已存在且在 `git worktree list --porcelain` 中**精确路径匹配**某已登记条目（非子树前缀匹配）、且该条目检出分支与本次目标分支一致 → 幂等返回该目录路径（`created: false`），不报错、不重建、不启动除 `git` 外的任何子进程；幂等命中时不校验也不拷贝 `includes`，若传入了 `includes` 则附加一条 typed 忽略诊断；
   - **已登记冲突拒绝**：目标目录精确匹配到已登记 worktree，但检出分支与目标分支不一致或处于 `detached` 状态 → 以 typed 错误拒绝，不幂等返回；
   - **非空目录保护**：目标目录非空且不属于上述已登记 worktree → 以 typed 错误拒绝（防半态残留误判幂等）；
   - **分支归属三态回滚**：创建流程任一阶段（加 worktree 或 `includes` 预拷贝）失败时，按分支归属记录自动回滚清理本次新产生的目录与分支，确保无半态残留（`git worktree add -b` / `--track -b` 中段失败时会遗留已建分支，故加 worktree 失败同样按三态清理）：
     - 复用既有本地分支：永不回滚删除；
     - 本流程新建本地分支：回滚删除该本地分支；
     - 本流程新建本地跟踪分支：回滚删除本次新建的本地跟踪分支，保留 `refs/remotes/origin/*` 远程跟踪分支。
4. **includes 安全预拷贝（fail-closed）**：
   - 路径校验为纯函数，拒绝绝对路径（含 Unix 根路径、Windows 盘符 `C:\...`/`C:/...` 与 UNC `\\server\share` 形式，按跨平台口径显式判定）及在 `/` 与 `\` 分隔符无关切分下含 `..` 路径段（含 `..\x`、`a/../b` 等嵌套形式）的相对路径，均返回 typed 错误；
   - 仅限普通文件：由调用参数传入相对路径清单，自动创建目标缺失父目录并将主检出文件逐字节拷入新 worktree，目标已存在同名文件时覆盖；
   - fail-closed 与软链越界防护：清单中指名路径在主检出中不存在、指向目录、或经 `canonicalize` 后位于主检出根目录之外（符号链接/目录联接越界）时，返回 typed 错误并触发创建回滚。
5. **轻量 worktree 列表（`list`）**：
   - 仅执行单次 `git worktree list --porcelain`（零 N+1 每树 git 子进程开销），返回当前项目全部 worktree 条目：`name`（位于 `{worktrees_root}/<name>` 下时为相对名，主检出与外部目录为 `None`）、`path`、`branch`（短名，`detached` 为 `None`）、`head`、`is_main`（首条目为 `true`）、`detached`、`bare`、`prunable`。
6. **安全删除 worktree（`remove`）**：
   - 按 `<target>`（名称或路径）在 porcelain 清单中定位，未登记目标或主检出均返回 typed 错误拒绝；
   - 默认以非 force 执行 `git worktree remove <path>`（存在未提交变更或未跟踪文件时返回 typed 错误拒绝；若条目已为 `prunable` 即磁盘目录缺失，跳过脏检直接执行 `git worktree remove`）；指定 `force` 时强制删除；
   - 默认保留本地分支；指定 `delete_branch` 时在成功删除 worktree 后删除其原检出分支（默认安全删除 `git branch -d`，与 `force` 同用时 `git branch -D`；原 worktree 为 `detached` 时跳过删分支并输出 typed 诊断）。
7. **复用 worktree 切换分支（`checkout`）**：
   - 在目标 worktree（缺省当前工作目录所属 worktree，或 `--worktree <target>` 指定；主检出允许作为切换目标）上切换分支，复用既有 worktree 目录与构建缓存；
   - 前置保护：① 目标不在任何 git 仓库内 → 返回 typed 错误拒绝；② 目标工作区存在未提交变更或未跟踪文件（`git status --porcelain` 非空）→ 返回 typed 错误拒绝；③ 经 `git check-ref-format --branch` 校验目标分支名；④ 目标分支已被其他 worktree 检出 → 返回 typed 错误拒绝（目标 worktree 自身已检出该分支时视为幂等成功、`created_branch: false`，忽略 `--create`/`--from`）；
   - 切换分支解析：① 本地已存在目标分支 → 直接切换；② 本地不存在但 `origin` 存在同名分支（先执行 `git fetch --prune origin`，失败输出 typed 诊断并降级）→ 建立本地跟踪分支并切换；③ 均不存在时，仅当显式指定 `create` 或来源分支 `from` 才从来源（缺省当前 `HEAD`，允许 detached，拒绝 unborn）建新分支并切换；否则返回 typed 错误拒绝（防止拼写错误静默新建分支）；若本层新建了本地分支或本地跟踪分支后切换失败，自动清理该新建本地分支（不触碰 `origin/*`）。
8. **push 保护守卫与只读 status 查询**：
   - **push**：非 git 仓库或 unborn 空仓返回 typed 错误；当前检出分支短名精确匹配 `main` 或 `master`（大小写敏感）或处于 `detached HEAD` 时拒绝推送并返回 typed 错误，不执行远程推送；允许推送时显式构造推送参数（有上游 `git push <remote> <branch>:<upstream-branch>`，无上游 `git push origin <branch>`，不带 `-u`、不依赖 `push.default`）；
   - **status**：纯只读返回四项结构化状态——当前分支（`git branch --show-current` 口径，detached 以 typed 状态标明）、最新提交（unborn 空仓以 typed 无提交态标明）、未提交变更（`git status --porcelain` 含未跟踪文件）、未推送提交计数（无上游时正常返回并以 typed 状态值标为无上游），不产生任何仓库写操作。

### 命令行与动态 Tab 补全契约（`crates/forge-cli`）

- **完整单词与极简高频原则**：对外二进制名为 `forge`（crate 名保持 `forge-cli`），全部子命令与选项使用完整、见名知义的单词，**不注册 `wt` / `ls` / `rm` / `co` 等短别名**；遵循 Forge 规范使日常高频操作仅需 0–1 个位置参数、不强迫输入多余选项（`--worktrees-root` 等覆写选项仅按需显式传入，不读环境变量，未来对接 Studio 时由页面配置直传内核）；命令行只做参数解析、结果渲染与补全接入，业务规则全部下沉内核：

```text
# 日常高频最简用法（0–1 个参数 + Tab 补全）
forge worktree create <name>
forge worktree list
forge worktree checkout <branch>
forge worktree status [<target>]
forge worktree push [<target>]
forge worktree remove <target>

# 完整签名（全部覆写开关均为可选，--worktrees-root 为 worktree 命令组全局可选参数）
forge worktree [--worktrees-root <目录>] create <name> [--branch <分支>] [--path <目录>] [--from <来源分支>] [--include <相对路径>]... [--json]
forge worktree [--worktrees-root <目录>] list [--json]
forge worktree [--worktrees-root <目录>] remove <target> [--force] [--delete-branch] [--json]
forge worktree [--worktrees-root <目录>] checkout <branch> [--worktree <target>] [--from <来源分支>] [--create] [--json]
forge worktree [--worktrees-root <目录>] status [<target>] [--json]
forge worktree [--worktrees-root <目录>] push [<target>] [--json]
forge completions <shell>
```

- **默认简化体验与目录优先级**：`forge worktree create <name>` 只需给一个名称（默认同时作为分支名与 `{worktrees_root}/<name>` 目录名，不强制 `.forge/specs/<name>` 必须存在）；目录优先级为单棵 `--path` > `--worktrees-root`（仅命令行显式传入，不读环境变量）> `{project_root}/.forge/worktrees`；`--branch` 为可选分支名覆写。
- **动态 Tab 补全（`clap_complete`）**：
  - `forge completions <shell>` 输出对应 shell（`powershell`、`bash`、`zsh`、`fish`）的动态补全注册脚本；
  - 候选采集基于纯函数 + 轻量只读探针（零数据库依赖，固定按默认 `{project_root}/.forge/worktrees` 采集 worktree 名候选，非 git 仓或目录不可读时静默返回空候选，不崩溃、不污染终端）：
    - `worktree create <Tab>`：补全 `{project_root}/.forge/specs/` 一层子目录名（spec slug）与本地/`origin` 分支名（剥去 `origin/` 前缀按短名去重排序）；
    - `worktree remove <Tab>`、`status <Tab>`、`push <Tab>`、`checkout --worktree <Tab>`：补全当前项目已登记 worktree 名称（`remove` 排除主检出）；
    - `worktree checkout <Tab>`、`--branch <Tab>`、`--from <Tab>`：补全本地与 `origin` 分支名（剥去 `origin/` 前缀按短名去重排序）。
- **双输出与退出码**：
  - 文本模式：`create` 的 stdout 仅输出 worktree 目录路径一行（便于 `$(...)` 取值）；诊断与警告写 stderr；
  - `--json` 模式：stdout 恒为**单个 JSON 对象**——`create` 含 `path`、`created`、`diagnostics`；`list` 含 `worktrees` 数组；`remove` 含 `path`、`branch_deleted`、`diagnostics`；`checkout` 含 `path`、`branch`、`created_branch`、`diagnostics`；`status` 含 `branch`、`head`、`uncommitted`、`upstream`、`unpushed`（无上游时 `upstream`/`unpushed` 为 `null`）；`push` 含 `pushed`；
  - 退出码：成功 `0`（含幂等命中与 `fetch --prune` 降级）；内核拒绝或执行失败 `2`——文本模式 stdout 空、原因写 stderr，`--json` 模式 stdout 输出含 `code`（内核 typed 错误码）与 `message` 的单个 JSON 错误对象。

**与参照实现的显式差异**：
- 相对 Go `forge-cli`：① 剥离启动会话逻辑（由上层按需交由 `forge claude` 或 `task-dispatch` 原生 subagent，节点 8 无头执行器本期不交付）；② 来源分支去掉 `.forge/config.yaml` 层（Q13）；③ `includes` 缺文件/目录/软链越界改为 fail-closed 报错并回滚；④ 新增结合 Forge 目录规范的默认路径派生、`list`、`remove`、`checkout` 复用与动态 Tab 补全。
- 相对 `dsh-forge`（[project.md:61–69](../../spikes/dsh-forge-function-map/project.md#L61-L69) C33–C41）：对齐 `listWorktrees`（C33）、`createWorktree`（C34：非空目录拒绝、`check-ref-format`、`fetch --prune` 失败降级）、`deleteWorktree`（C35：默认非 force）与只读状态查询能力（本 Spec 四项为当前分支/最新提交/未提交变更含未跟踪文件/未推送提交，非 C36 四命令）；归属解析与 worktree 管理共用 `project_key` 单源 porcelain 解析器，不再复制 dsh-forge 中 C22 / C24 / C39 三条分散路径。

## 改动范围

**触点**：
- `crates/forge-infra/src/lib.rs`：在 `#[cfg(feature = "paths")]` 下挂载 `pub mod worktree;`
- `crates/forge-infra/src/worktree/`（新增）：worktree 管理内核模块（纯逻辑校验/决策/路径派生/补全候选归整与真实 git 执行分层，供 `forge-cli` 与后续 Studio 界面共用）
- `crates/forge-infra/src/project_key/mod.rs`：复用既有 `parse_worktree_porcelain`（`110–139` 行，`WorktreeEntry` 位于 `103–107` 行）；扩展 `WorktreeEntry` 补齐 `head` / `detached` / `bare` / `prunable` 字段，保留既有 `normalize_fs_path`（`150–153` 行）与 `is_in_worktree_tree`（`142–148` 行）全平台行为不受破坏，另新增按 `#[cfg(windows)]` / `#[cfg(unix)]` 显式隔离大小写的精确路径匹配 helper（`find_exact_worktree_entry`）与分支短名提取 helper，作为全仓唯一 porcelain 单源
- `crates/forge-infra/src/ports.rs`：复用 `CommandRunner`（`30–32` 行，`SystemRunner` 在 `61–84` 行带 Windows `CREATE_NO_WINDOW`）；新增 `run_spec` 补齐命令超时（`fetch --prune` 默认 60s）与子进程环境覆写（默认实现对空超时与空覆写委托 `run`，对非空超时或覆写 fail-fast 返回 `RunError`），不破坏既有调用方
- `Cargo.toml` 与 `crates/forge-cli/Cargo.toml`：在工作区与 `forge-cli` 引入 `clap_complete`（`clap` 前缀归属 `forge-cli`，不改 `lints/src/lib.rs` 白名单）
- `crates/forge-cli/src/main.rs`：在解析前接入 `clap_complete` 动态补全钩子，注册 `Worktree` 与 `Completions` 子命令分支
- `crates/forge-cli/src/worktree/`（新增）与 `crates/forge-cli/src/completions.rs`（新增）：完整单词子命令参数定义、动态补全器、文本与 `--json` 渲染、退出码映射；不写业务规则
- `crates/forge-infra/tests/` 与 `crates/forge-cli/tests/`（新增）：内核集成测试与命令行黑盒契约测试
- 不改 `forge-mcp`：不注册任何 worktree 工具

**复用核销**：
- `spec.dir` 相对布局沿用 `crates/forge-infra/src/forge_dirs/mod.rs:133–146`（`.forge/specs/{slug}`）；worktree 默认根目录沿用同文件 `:124–132` 的 `.forge/worktrees` 相对布局，但以主检出 `project_root`（而非 `workspaceRoot`）为锚点防嵌套；
- `git worktree list --porcelain` 解析复用 `crates/forge-infra/src/project_key/mod.rs:110–139` 并扩展字段与精确匹配，不重造第二份解析器；
- 全部 git 子进程调用统一走 `crates/forge-infra/src/ports.rs` 的 `CommandRunner` 单一缝；
- 任务卡内核语义仍以 dsh-forge 为正本（`.forge/spikes/dsh-forge-function-map/task-loop.md`），不从 forge-cli 折入；
- Go 参照实现行号溯源（按裁决当时本地快照记录，当前评审环境不可复核）：三层分支解析 `internal/cmd/worktree/cmd_start.go:160-255`（原会话拉起 `:245-254`）、push 守卫 `internal/cmd/worktree/cmd_push.go:57-61`、includes 校验与拷贝 `internal/cmd/worktree/helpers.go:122-174`。

**测试隔离与替身声明**：
- 全部验证在独立 `tempfile::tempdir()` 内完成，不触碰真实仓库、宿主机全局 git 配置与生产库，不需 `tests/real_*.rs`；正式路径零测试开关或后门，替身仅经测试组合根注入。
- **`function` 档单测**：默认目录派生与名称校验、`includes` 路径安全校验、三层分支纯决策函数、动态补全候选归整纯函数，纯内存白盒执行，零 git 与零环境依赖。
- **`internal-api` 档集成测试跨平台隔离清单**：
  1. **配置隔离**：测试侧自建隔离 `CommandRunner`（不引用 `SystemRunner`/`FsCanonicalize`，守住 `lints/rules/test-no-real-environment.yml`），设置 `GIT_CONFIG_GLOBAL` 指向空临时文件 + `GIT_CONFIG_NOSYSTEM=1`；
  2. **默认分支与行尾固定**：临时仓 `git init` 显式传 `-c init.defaultBranch=main` 与 `-c core.autocrlf=false`；
  3. **本地裸远程**：涉及远程的用例在独立 `tempdir` 初始化 local bare repo 作为 `origin`，零外部网络依赖；
  4. **身份与清理**：提交经仓库局部 config 注入身份；Windows 下确保 git 子进程退出释放句柄后再清理 `tempdir`。
- **`public-api` 档黑盒测试**：直接运行 `env!("CARGO_BIN_EXE_forge")` 产物（沿用 `crates/forge-cli/tests/cli_aux_support/mod.rs` 的 `env_clear()` 起法 + 最小 `git` 目录 PATH），覆盖 6 个 worktree 子命令、`completions <shell>` 脚本输出与 `clap_complete` 动态补全环境变量协议；兼作 git 子进程装配面的真机取证。
- **关键可观测锚点与故障注入约定**：
  - **`--prune` 断言锚**：双锚——隔离 `CommandRunner` 记录参数含 `["fetch", "--prune", "origin"]` 及超时，且行为反例验证 bare 删分支后主仓 stale remote-tracking ref 消失；
  - **两阶段回滚与终态三观察面**：加 worktree 失败与 `includes` 预拷贝失败分别覆盖（含分支已被他树检出原生失败、目标路径为既有文件触发 `worktree add -b` 中段失败遗留分支原生清理、`includes` 缺文件/目录/越界软链真实故障输入）；回滚仅断言终态三项观察面（目标目录不存在或既有文件原样、`git branch --list` 按三态符合、porcelain 无残留登记），不锁内部清理命令序列；Windows 无特权软链越界用例在 `worktree_rollback.rs` 静态 `#[ignore]` 留豁免台账，Unix 常跑真软链；
  - **只读与零会话锚**：`status` 查询前后比对 `refs`/`packed-refs`/`index`/`config`/工作区文件 SHA-256 快照（仅在实测 git opportunistic index refresh 抖动时对 `index` 单项降级语义比对并留豁免），叠加只读命令白名单；`list` 断言仅执行单次 `worktree list --porcelain`；「不启动会话」断言全程仅调用 `git` 零其他子进程；
  - **错误断言口径**：所有拒绝/失败用例一律断言 typed 错误变体或正本错误码常量，禁止匹配文案子串。
- **交付前人工真机抽验点**：在真实仓库上依次验证 `create` → `list` → `checkout` → `status` → `push` → `remove` 文本与 `--json` 双输出，以及 PowerShell 实时 Tab 补全。

## 交付档位

- `function`：默认目录派生与名称校验、三层分支来源纯决策、`includes` 跨平台路径安全校验、动态补全候选归整，白盒单元测试覆盖。
- `internal-api`：涉及真实 git 与文件系统的 `create` / `list` / `remove` / `checkout` / `status` / `push` 内核行为、精准幂等与两阶段三态回滚、`includes` 预拷贝落地、保护守卫与只读快照，临时目录真实 git 集成测试覆盖。
- `public-api`：`forge worktree` 六个完整单词子命令、`forge completions <shell>` 与动态 Tab 补全协议的参数、文本/`--json` 输出、退出码与错误对象契约，黑盒驱动真实 `forge` 二进制验证。

## Goals 与 AC 全集

### 目标 1：worktree 管理内核（create / list / remove / checkout / status / push）

面向 `forge-cli` 与后续 Studio 界面的同步 worktree 管理内核：遵循 Forge 目录规范，只管 git worktree 生命周期与读面，绝不耦合启动 agent 会话，不提供 MCP 工具。

- worktree 默认目录派生函数将合法名称映射到 `{worktrees_root}/<name>`（`worktrees_root` 缺省为 `{project_root}/.forge/worktrees`），拒绝空串、绝对路径与含 .. 路径段的非法名称并返回 typed 错误。〔function〕
- 在已有 worktree 或仓内子目录创建 worktree 且未显式指定路径时，默认目录仍落到主检出 `{project_root}/.forge/worktrees/<name>`（指定 `worktrees_root` 时落到 `{worktrees_root}/<name>`），不发生嵌套。〔internal-api〕
- 分支名在创建前经 git check-ref-format --branch 校验，非法分支名被拒绝并返回 typed 错误。〔internal-api〕
- 三层分支解析纯决策函数按「本地同名分支 > 远程 origin 同名分支 > 来源分支（显式指定优先，缺省取当前 HEAD）」顺序输出可断言的 typed 决策结果。〔function〕
- 创建 worktree 时本地已存在同名分支且未被其他 worktree 检出，则直接使用该分支。〔internal-api〕
- 目标分支已被其他 worktree 检出时，拒绝创建并返回 typed 错误，且不修改或删除该既有分支。〔internal-api〕
- 本地不存在而 origin 存在同名分支时，先执行 git fetch --prune origin，以 fetch 后状态为准为远程同名分支建本地跟踪分支用于新 worktree。〔internal-api〕
- 执行 git fetch --prune origin 失败（如离线）时输出结构化诊断并降级按第三层解析，仓库无 origin 时静默跳过第二层，均不阻断本地创建流程。〔internal-api〕
- 本地与 origin 均不存在同名分支且显式指定来源分支时，从该来源分支创建新分支并建立 worktree。〔internal-api〕
- 本地与 origin 均不存在同名分支且未指定来源分支时，从当前 HEAD（含 detached HEAD 对应提交）创建新分支并建立 worktree。〔internal-api〕
- 显式指定的来源分支不存在时，拒绝创建并返回 typed 错误。〔internal-api〕
- 未指定来源分支且当前仓库为无提交的 unborn 空仓时，拒绝创建并返回 typed 错误。〔internal-api〕
- 目标目录已存在且在 porcelain 清单中精确匹配已登记 worktree、且检出分支与目标分支一致时，幂等返回该目录路径，不报错、不重建、不启动除 git 外的任何子进程。〔internal-api〕
- 目标目录精确匹配到已登记 worktree，但检出分支与目标分支不一致或处于 detached 状态时，拒绝创建并返回 typed 错误。〔internal-api〕
- 目标目录非空且不属于已登记 worktree 时，拒绝创建并返回 typed 错误。〔internal-api〕
- 创建流程任一阶段（加 worktree 或 includes 预拷贝）失败时，按分支归属三态自动回滚：仅清理本流程新建的目录、新建本地分支或新建本地跟踪分支（保留既有本地分支与远程跟踪分支），且 git worktree list 无残留登记。〔internal-api〕
- includes 路径校验拒绝绝对路径（含 Unix 根路径、Windows 盘符与 UNC 路径）并返回 typed 错误。〔function〕
- includes 路径校验在 `/` 与 `\` 分隔符无关切分下拒绝含 .. 路径段（含 `..\x`、`a/../b` 等嵌套形式）的相对路径并返回 typed 错误。〔function〕
- 创建 worktree 时可按调用参数传入的 includes 普通文件相对路径清单，自动创建缺失父目录并将主检出文件逐字节拷入新 worktree（覆盖目标同名文件）。〔internal-api〕
- includes 清单中的指名路径在主检出中不存在、指向目录、或经 canonicalize 后指向主检出根目录之外（符号链接/联接越界）时，fail-closed 返回 typed 错误并触发创建回滚。〔internal-api〕
- worktree 列表查询仅通过单次 git worktree list --porcelain 返回项目全部 worktree（含名称、路径、分支/detached、HEAD、is_main、bare、prunable），零额外每树 git 调用。〔internal-api〕
- worktree 删除支持按名称或路径定位，禁止删除主检出或未登记目标并返回 typed 错误。〔internal-api〕
- worktree 删除默认以非 force 执行，目标存在未提交变更或未跟踪文件时拒绝删除并返回 typed 错误；指定 force 时强制删除。〔internal-api〕
- worktree 删除默认保留本地分支；指定删除分支时在成功删除 worktree 后删除其原检出分支（默认安全删除，与 force 同用时强制删除；detached 跳过并输出诊断）。〔internal-api〕
- worktree checkout 切换前检查目标工作区，存在未提交变更或未跟踪文件时拒绝切换并返回 typed 错误。〔internal-api〕
- worktree checkout 校验目标分支名，目标分支已被其他 worktree 检出时拒绝切换并返回 typed 错误。〔internal-api〕
- worktree checkout 按「本地分支 > origin 远程分支（先 fetch --prune origin，失败降级记录诊断）> 仅在指定 create 或来源分支时建新分支」切换分支；分支不存在且未指定 create 或来源分支时返回 typed 错误。〔internal-api〕
- 当 worktree 当前检出分支短名精确匹配 main 或 master（大小写敏感），或处于 detached HEAD 时，推送操作被拒绝并返回 typed 错误（含明确原因），不执行远程推送。〔internal-api〕
- worktree 状态查询返回四项结构化状态：当前分支、最新提交（unborn 空仓返回 typed 无提交态）、未提交变更（按 git status --porcelain 含未跟踪文件）、未推送提交计数。〔internal-api〕
- worktree 状态查询为纯只读操作，查询前后仓库 refs、index、config 与工作区文件快照完全一致。〔internal-api〕
- worktree 当前分支无上游跟踪分支时，状态查询仍正常返回，并以 typed 状态值（非自由文案）将未推送提交项标为无上游。〔internal-api〕

### 目标 2：Forge 规范命令行入口与动态 Tab 补全

面向终端开发者的完整单词命令行契约与动态补全：简化高频操作、支持文本与 `--json` 双输出、不注册短别名。

- forge worktree 全部子命令与选项使用完整单词（不注册 wt/ls/rm/co 等短别名），且提供 forge completions <shell> 输出对应 shell（powershell/bash/zsh/fish）的动态补全注册脚本。〔public-api〕
- 动态补全候选归整函数将主检出 .forge/specs/ 子目录、porcelain 列表与分支集合去重排序并按命令角色过滤（remove 排除主检出），非仓或不可读时返回空集合不报错。〔function〕
- 通过 clap_complete 动态补全协议触发补全时，worktree create 补全当前项目 .forge/specs/ 下的 spec slug 与分支名，remove/status/push/checkout 补全已登记 worktree 名称与分支名。〔public-api〕
- forge worktree create <name> 缺省以 <name> 为分支名并将目录落到 `{project_root}/.forge/worktrees/<name>`，支持 --branch、--path 与 --worktrees-root 覆盖（优先级 `--path` > `--worktrees-root` > 默认根目录），成功退出码 0 且 stdout 仅含目录路径一行。〔public-api〕
- forge worktree 的 --worktrees-root 全局选项仅经命令行显式传入（不读环境变量），并统一作用于 create、list、remove、checkout、status、push 的目录派生与按名称定位。〔public-api〕
- worktree create 带 --json 时向 stdout 输出含 path、created、diagnostics 三个字段的单个 JSON 对象。〔public-api〕
- worktree create 幂等命中与新建均以退出码 0 退出，--json 的 created 字段在幂等命中时为 false、新建时为 true。〔public-api〕
- worktree create 支持 --from 指定来源分支，--include 可重复指定相对路径并交给内核校验与拷贝。〔public-api〕
- fetch --prune 失败降级时 worktree create 仍以退出码 0 退出，且诊断在 --json 的 diagnostics 字段与文本模式的 stderr 中均可见。〔public-api〕
- forge worktree list 输出当前项目全部 worktree；带 --json 时向 stdout 输出含 worktrees 数组的单个 JSON 对象且退出码为 0。〔public-api〕
- forge worktree remove <target> 支持 --force、--delete-branch 与 --json，成功退出码 0，拒绝或失败退出码 2。〔public-api〕
- forge worktree checkout <branch> 支持 --worktree <target>（缺省当前目录）、--from、--create 与 --json，在已有 worktree 上切换分支实现复用。〔public-api〕
- worktree status 与 worktree push 支持按 worktree 名称或路径定位，未给目标时以当前工作目录为目标。〔public-api〕
- worktree status 带 --json 时输出含 branch、head、uncommitted、upstream、unpushed 五个字段的单个 JSON 对象，无上游时 upstream 与 unpushed 为 null。〔public-api〕
- worktree push 被守卫放行时执行推送并以退出码 0 退出，被拒绝时以退出码 2 退出。〔public-api〕
- 带 --json 的 worktree 子命令被内核拒绝或执行失败时，stdout 输出含 code 与 message 的单个 JSON 错误对象并以退出码 2 退出。〔public-api〕

## 裁决台账（Q1–Q35 全录，重评估时以本表为凭据）

| # | 裁决点 | 结论 |
|---|---|---|
| Q1 | 吸收方式 | 语义吸收进既有规划，成吸收 Spec |
| Q2 | 任务卡四项（通配符依赖 / 提交硬校验 / 修复拆分 / 终态重开） | 不从 forge-cli 折入；任务卡内核以 dsh-forge 为正本 |
| Q3 | 提示词模板自检 / 阶段记忆传递 / worktree 语义包 | 前两项不采用（不合成初始提示词，直接派专家执行任务）；worktree 语义包吸收 |
| Q4 | 任务类型系统（21 类型即路由键） | 不纳入 |
| Q5 | 质量门禁链（全终态→项目测试→修复卡闭环） | 不吸收 |
| Q6 | 事实表（三源×三置信） | 不吸收 |
| Q7 | 工人会话取证管道 | 不吸收 |
| Q8 | proposal / index 文件锁 / AIError 契约 / 宿主 hooks / 升级器 | 全部不吸收（升级器先被 Q11/Q13 纳入，后经 Q17 延后至节点 12） |
| Q9 | surface 执行面发现 | 不吸收 |
| Q10 | 测试命令探测 + 脚手架/侧车二进制 | 都不吸收 |
| Q11 | worktree 语义包边界 | 全部五项；另点名 upgrade、claude |
| Q12 | 成文形态 | 轻量 Spec + 全量裁决台账，worktree 挂节点 11 |
| Q13 | 辅助包边界 | upgrade + claude + version（init / config 不入） |
| Q14 | 首次终局确认 | 辅助包确认包含 version 子命令 |
| Q15 | worktree 与启动会话职责分离（复核修订） | 彻底分离：创建 worktree 只管目录与分支并返回路径，绝不拉起会话；启动会话归 `forge claude` 或 `task-dispatch` 原生 subagent |
| Q16 | Spec 拆分与总纲口径修订（复核修订） | 拆成两份独立 Spec：本 Spec 收敛为节点 11 worktree 语义包；`version` / `claude` 独立为 `cli-aux-commands`（不挂节点 11），同步修订总纲第 52 行与第 376 行节点 11 档位 |
| Q17 | `upgrade` 时机与依赖路线（复核修订） | `upgrade` 推迟到节点 12（Windows 打包）确定发布源后再立项，本批不提前引入 HTTP/TLS 依赖 |
| Q18 | worktree 边界与 dsh-forge 严格对齐（复核修订） | 非空非 worktree 目录拒绝、`check-ref-format`、`fetch --prune`、`includes` 缺文件 fail-closed 报错、`push` 按当前分支判定、新增 `function` 档位 |
| Q19 | `fetch --prune` 离线/失败策略（评审修订） | 对齐 dsh-forge C34：失败时输出结构化诊断并降级按第三层继续解析，不阻断离线建 worktree |
| Q20 | 第二层远程分支 remote 范围（评审修订） | 仅查 `origin`，无 `origin` 时直接跳过第二层（对齐 dsh-forge C40，消除多 remote 歧义） |
| Q21 | 第三层 HEAD 边界与回滚三态（评审修订） | 允许 `detached HEAD` 按其提交建分支，拒绝 `unborn` 空仓；幂等要求精确路径匹配且分支一致（detached 拒绝）；回滚区分复用既有/新建本地/新建本地跟踪三态，既有分支永不删除 |
| Q22 | `includes` 形态与覆盖语义（评审修订） | 仅限普通文件（指名目录拒绝）、符号链接/联接 canonicalize 越界 fail-closed 并回滚、自动递归建父目录并覆盖目标同名文件 |
| Q23 | 里程碑挂载（评审修订） | 维持挂在 `dsh-forge-lite` 里程碑 #1「规格访谈与命令行辅助」不变 |
| Q24 | 建分支与加 worktree 合一（探针收口） | 取消独立建分支步骤，纯决策直接映射三条 `git worktree add` 命令（远程层显式用 `--track -b <分支> <路径> origin/<分支>`，不依赖多 remote 下会失效的裸名 DWIM）；实测 `worktree add -b` 中段失败仍会遗留新分支，故保留两阶段（加 worktree / 预拷贝）的三态回滚 |
| Q25 | 对外暴露形态（范围修订） | 内核提供给本次 CLI 与后续 Studio 界面直接复用；当前无 agent 使用场景，不纳入 MCP 工具，`forge-mcp` 不改 |
| Q26 | 命令行输出格式（范围修订） | 文本与 `--json` 双输出：文本模式 `create` 的 stdout 只有路径一行；`--json` 模式 stdout 恒为单个 JSON 对象，失败时输出含 `code` 与 `message` 的错误对象；成功退出码 0、拒绝与失败 2 |
| Q27 | 命令命名原则（体验简化；由 Q35 修订） | 原定保留 `forge-cli` 二进制，现由 Q35 改为对外二进制名 `forge`（crate 名保持 `forge-cli`）；全部子命令与选项使用完整单词、见名知义，不使用 `wt`/`ls`/`rm`/`co` 等短别名 |
| Q28 | `create` Forge 默认约定（体验简化） | `create <name>` 默认目录 `{project_root}/.forge/worktrees/<name>`、默认分支 `<name>`，`--branch`/`--path` 可覆写，不强制 `.forge/specs/<name>` 必须存在 |
| Q29 | Tab 动态补全（体验简化） | 引入 `clap_complete` 动态补全（PowerShell/Bash/Zsh/Fish），提供 `forge completions <shell>`；实时补全 `.forge/specs/` 下 spec slug、已登记 worktree 名与分支名 |
| Q30 | `worktree remove` 策略（体验简化） | 按名称或路径定位、禁删主检出、默认非 force（脏树拒绝）、默认保留分支；提供 `--force` 与 `--delete-branch` 可选开关 |
| Q31 | `worktree checkout` 复用策略（体验简化） | `worktree checkout <branch> [--worktree <target>] [--from <来源>] [--create]`：脏树拒绝、分支他树占用拒绝、复用三层解析（分支不存在且未给 `--create`/`--from` 则拒绝） |
| Q32 | `worktree list` 粒度（体验简化） | 轻量单次 `git worktree list --porcelain` 列表（零 N+1 git 调用），单树脏/未推送详情归 `status` |
| Q33 | worktree 根目录可指定方式（体验简化） | 保留 `--branch` 与 `--path` 可选覆写，默认 worktree 与分支同名、根目录默认 `{project_root}/.forge/worktrees`；CLI 侧仅经 `--worktrees-root <目录>` 显式传入（不引入环境变量，优先级 `--path` > `--worktrees-root` > 默认根目录），内核接收 `worktrees_root: Option<&Path>` 供后续 Studio 页面配置直接传入 |
| Q34 | 相对路径归一与补全根目录边界（文档复核收口） | CLI 入口统一按进程 `cwd` 将相对 `--path` / `--worktrees-root` / 路径型 `<target>` 归一为绝对路径并向内核显式传入 `cwd: &Path`（内核零全局目录读取，`WorktreeDeps` 保持极简）；动态补全固定按默认 `{project_root}/.forge/worktrees` 采集候选 |
| Q35 | 对外二进制更名（用户裁决，修订 Q27） | 对外可执行文件名、clap 命令名与动态补全注册名由 `forge-cli` 改为 `forge`；Rust crate 名仍保持 `forge-cli` |

已核实的遗留线索（不在本 Spec 范围）：运行时被管理项目目录的 `.gitignore` 无机械拦截（全 `crates/` 零 gitignore 处理，指运行时被管理项目目录，非本仓 `.gitignore`；`probes/spikes/tmp/worktrees` 等不入 git 目录无运行期代码守护）——`init` 子命令虽出局，此缺口另行立项。
