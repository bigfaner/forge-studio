# 设计总览：forge-cli 能力吸收（节点 11 worktree 管理语义包）

> 对应 Spec：[forge-cli-absorption/spec.md](../spec.md)（已批准，2 Goals / 47 AC，档位 `internal-api` + `function` + `public-api`）。
> 本文由主会话按专家产出汇总成文，不含主会话自编设计；`design/` 目录按用户确认仅保留必出两份文档：
> - 命令行与补全使用契约（`public-api`）：[api-usage.md](api-usage.md)（`architect`）
> - 模块架构与内核机制：汇总自 `architect` 产出（下文第 1–5 节）
> - 测试分层与替身策略：汇总自 `test-master` 产出（下文第 6–7 节）

---

## 1. 架构边界与模块落点（`architect`）

```mermaid
flowchart TB
    subgraph cli["crates/forge-cli（clap / clap_complete 仅此层）"]
        main["main.rs<br/>CompleteEnv::with_factory 补全入口<br/>Cli::Worktree / Cli::Completions 分支"]
        subgraph wtc["src/worktree/"]
            cargs["create / list / remove / checkout / status / push<br/>完整单词参数（无短别名）· 进程 cwd 相对路径归一"]
            render["render.rs<br/>文本 / --json 渲染 · 退出码 · 错误对象"]
        end
        comp["src/completions.rs<br/>ArgValueCompleter 动态补全器"]
    end
    subgraph infra["crates/forge-infra（#[cfg(feature = 'paths')]，零 clap/rmcp/serde_json）"]
        subgraph wtk["src/worktree/"]
            paths["paths.rs<br/>主检出锚定默认目录派生 + target/cwd 定位纯函数"]
            dec["decision.rs<br/>三层分支纯决策"]
            inc["include_paths.rs<br/>includes 路径安全纯校验"]
            cmpl["completion.rs<br/>补全候选归整纯函数"]
            create["create.rs<br/>幂等 · git 执行 · includes · 三态回滚"]
            listing["listing.rs / remove.rs / checkout.rs"]
            qps["status.rs / push.rs"]
            err["mod.rs<br/>WorktreeError · WorktreeDiagnostic · ERR_* 码表"]
        end
        pk["project_key/mod.rs<br/>porcelain 单源（head/detached/bare/prunable/locked）"]
        ports["ports.rs<br/>CommandRunner::run_spec"]
    end
    ui["Studio 界面（后续）"]
    mcp["forge-mcp（零改动）"]
    GIT["git 子进程"]

    main --> cargs --> render
    main --> comp
    comp --> cmpl
    render -->|"同步 Rust API（显式传 cwd）"| err
    ui -.->|"直接复用同步内核"| err
    create --> err
    create --> paths
    create --> dec
    create --> inc
    listing --> err
    listing --> paths
    qps --> err
    qps --> paths
    create --> pk
    listing --> pk
    paths --> pk
    create --> ports
    listing --> ports
    qps --> ports
    ports --> GIT
    mcp -.->|"零改动，不注册 worktree 工具"| ports
```

- **单向依赖与 feature 门控**：`forge-cli` → `forge-infra` → `git`。`forge-infra` 的 `worktree` 模块挂在 `#[cfg(feature = "paths")]` 下（与 `project_key` / `forge_dirs` 同门），`cargo hack --feature-powerset` 全组合可编译；`forge-infra` 零新增外部依赖，不依赖 `clap`、`serde_json`、`rmcp`；`forge-mcp` 零改动。
- **补全依赖**：工作区与 `forge-cli` 引入 `clap_complete = { version = "4", features = ["unstable-dynamic"] }`（配套当前锁定 `clap 4.6.10`）；`lints/src/lib.rs` 已将 `clap` 前缀归属 `forge-cli`，无需改动任何受保护 lint 文件。

| 位置 | 内容 | 档位 |
|---|---|---|
| `crates/forge-infra/src/lib.rs` | `#[cfg(feature = "paths")] pub mod worktree;` | `internal-api` |
| `crates/forge-infra/src/worktree/mod.rs` | `WorktreeDeps`、`WorktreeError`（23 变体）+ `code()`、`WorktreeDiagnostic`、请求/结果结构体、入口 re-export | `internal-api` |
| `crates/forge-infra/src/worktree/paths.rs` | Forge 默认目录派生（`derive_default_worktree_path`）与统一 `<target>` 定位（`resolve_target`） | `function` |
| `crates/forge-infra/src/worktree/decision.rs` | 三层分支纯决策（零 git、零 fs） | `function` |
| `crates/forge-infra/src/worktree/include_paths.rs` | `includes` 跨平台路径安全纯校验 | `function` |
| `crates/forge-infra/src/worktree/completion.rs` | 动态补全候选归整纯函数（`collect_candidates`） | `function` |
| `crates/forge-infra/src/worktree/{create,listing,remove,checkout,status,push}.rs` | 六项内核操作（真实 git 执行） | `internal-api` |
| `crates/forge-cli/src/main.rs` | `Cli::parse()` 之前调 `clap_complete::env::CompleteEnv::with_factory(\|\| Cli::command()).complete()`；注册 `Worktree` / `Completions` 分支 | `public-api` |
| `crates/forge-cli/src/worktree/{mod,create,list,remove,checkout,status,push,render}.rs` | 完整单词 clap 参数（零短别名）、文本与 `--json` 渲染、退出码 `0`/`2`、JSON 错误对象 | `public-api` |
| `crates/forge-cli/src/completions.rs` | `completions <shell>` 注册脚本生成与 `clap_complete` 动态补全器 | `public-api` |
| `crates/forge-infra/tests/worktree_{lifecycle,rollback,status_readonly,list_remove_checkout}.rs` | 内核集成测试与 `worktree_support/mod.rs` | `internal-api` |
| `crates/forge-cli/tests/worktree_{cli,cli_completions}.rs` | 黑盒契约与动态补全测试，配 `worktree_cli_support/mod.rs` | `public-api` |

---

## 2. 公共基座扩展（`architect`）

### 2.1 `crates/forge-infra/src/project_key/mod.rs`

- 扩展 `WorktreeEntry`（保留既有 `path` 与 `branch: Option<String>` 完整 ref 口径不变）：

```rust
pub struct WorktreeEntry {
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub detached: bool,
    pub bare: bool,
    pub prunable: bool,
    pub locked: bool,
}
```

- `parse_worktree_porcelain` 增加 `HEAD ` / `detached` / `bare` / `prunable`（兼容 `prunable <reason>` 后缀）/ `locked`（兼容 `locked <reason>` 后缀）行解析；空行分条与 `worktree ` 换条逻辑不变。
- **保留既有语义不变**：`normalize_fs_path`（`150–153` 行）与 `is_in_worktree_tree`（`142–148` 行）原样保留，不改变既有 `project_key` 全平台行为。
- 新增独立精确匹配与短名提取 helper（内部使用独立的 `exact_path_key`：`#[cfg(windows)]` 折叠小写，`#[cfg(unix)]` 仅归一分隔符与尾斜杠、保持大小写敏感）：

```rust
#[must_use]
pub fn find_exact_worktree_entry(entries: &[WorktreeEntry], dir: &str) -> Option<&WorktreeEntry>;
#[must_use]
pub fn find_enclosing_worktree_entry(entries: &[WorktreeEntry], dir: &str) -> Option<&WorktreeEntry>; // 最长前缀匹配，供缺省 cwd 子目录定位
#[must_use]
pub fn branch_short_name(entry: &WorktreeEntry) -> Option<&str>; // 单源剥 refs/heads/ 前缀
```

### 2.2 `crates/forge-infra/src/ports.rs`

```rust
#[derive(Debug)]
pub struct RunSpec<'a> {
    pub program: &'a str,
    pub args: &'a [&'a str],
    pub cwd: Option<&'a Path>,
    pub timeout: Option<Duration>,
    pub env_overrides: &'a [(&'a str, Option<&'a str>)],
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError>;
    fn run_spec(&self, spec: &RunSpec<'_>) -> Result<RunOutput, RunError> {
        if spec.timeout.is_some() || !spec.env_overrides.is_empty() {
            return Err(RunError { message: "run_spec 不支持超时或环境覆写".to_owned() });
        }
        Self::run(self, spec.program, spec.args, spec.cwd)
    }
}
```

- 既有 `run` 签名与全部调用方/替身零改动；默认 `run_spec` 对非空 `timeout`/`env_overrides` **fail-fast 返回 `RunError`**（绝不静默丢弃）；`SystemRunner::run_spec` 覆盖实现子进程 `env_overrides`（不改父进程环境）、Windows `CREATE_NO_WINDOW` 与超时 kill。

---

## 3. 核心数据结构、诊断与 23 码权威错误表（`architect`）

### 3.1 纯函数接口（`paths.rs`、`decision.rs`、`completion.rs`）

```rust
// paths.rs —— 沿用 .forge/worktrees 相对布局但锚定主检出 project_root（不调用锚定 workspaceRoot 的 forge_dirs::project.worktrees_dir）
pub fn effective_worktrees_root(project_root: &Path, worktrees_root: Option<&Path>) -> PathBuf;
pub fn derive_default_worktree_path(worktrees_root: &Path, name: &str) -> Result<PathBuf, WorktreeError>;
pub fn resolve_target<'a>(entries: &'a [WorktreeEntry], worktrees_root: &Path, target: &str) -> Result<&'a WorktreeEntry, WorktreeError>;

// decision.rs —— 三层分支纯决策
pub enum RepoHead { OnBranch(String), Detached { sha: String }, Unborn }
pub struct BranchFacts<'a> {
    pub branch: &'a str,
    pub local_exists: bool,
    pub local_checked_out_elsewhere: bool,
    pub explicit_from: Option<&'a str>,
    pub head: RepoHead,
}
pub enum BranchDecision { UseLocal, ProbeOrigin, NewFrom { source: String } }
pub enum DecisionReject { BranchCheckedOut, SourceMissing, Unborn }
pub enum OriginOutcome { TrackOrigin, FallToLayer3 }
pub fn decide_branch(facts: BranchFacts<'_>) -> Result<BranchDecision, DecisionReject>;
pub fn decide_after_fetch(origin_ref_exists: bool, fallback: BranchDecision) -> Result<BranchDecision, DecisionReject>;

// completion.rs —— 补全候选归整（origin/ 剥前缀按短名去重排序；RemoveTarget 排除 is_main）
pub struct CompletionInputs {
    pub spec_slugs: Vec<String>,
    pub worktrees: Vec<WorktreeItem>,
    pub local_branches: Vec<String>,
    pub origin_branches: Vec<String>,
}
pub enum CompletionRole { CreateName, WorktreeTarget, RemoveTarget, BranchRef }
pub fn collect_candidates(inputs: &CompletionInputs, role: CompletionRole) -> Vec<String>;
```

三条 `git worktree add` 命令映射（`create`；`checkout` 的 `git switch` 复用同一决策表）：

| 决策结果 | 前置动作 | `git worktree add` 命令 | 分支归属 |
|---|---|---|---|
| `UseLocal` | 无 | `worktree add <path> <branch>` | `ReuseExisting`（永不回滚删除） |
| `ProbeOrigin` → `TrackOrigin` | `git fetch --prune origin`（60s）成功且 ref 在场 | `worktree add --track -b <branch> <path> origin/<branch>` | `NewTracking`（回滚仅删本地跟踪分支） |
| `ProbeOrigin` 降级 → `NewFrom` | fetch 失败产 `FetchPruneFailed`；无 `origin` 跳过 | `worktree add -b <branch> <path> <source>` | `NewLocal` |
| `NewFrom { source }` | 来源分支存在性校验 | `worktree add -b <branch> <path> <source>` | `NewLocal` |

### 3.2 内核同步 API 与统一 typed 诊断（`mod.rs`）

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeDiagnostic {
    FetchPruneFailed { reason: String },
    IdempotentIncludesIgnored { count: usize },
    RemoveDetachedBranchSkipped { branch: String },
}
impl WorktreeDiagnostic { pub fn code(&self) -> &'static str; }

pub struct WorktreeDeps<'a> { pub runner: &'a dyn CommandRunner, pub canonicalize: &'a dyn Canonicalize }

// 全部请求统一 borrowed 形态并显式传入 cwd（内核绝不调用 std::env::current_dir()；相对路径由 CLI 按进程 cwd 单点归一后传入）
pub struct CreateRequest<'a> { pub cwd: &'a Path, pub name: &'a str, pub branch: Option<&'a str>, pub path: Option<&'a Path>, pub worktrees_root: Option<&'a Path>, pub from: Option<&'a str>, pub includes: &'a [String] }
pub struct CreateOutcome { pub path: PathBuf, pub created: bool, pub diagnostics: Vec<WorktreeDiagnostic> }

pub struct WorktreeItem { pub name: Option<String>, pub path: String, pub branch: Option<String>, pub head: Option<String>, pub is_main: bool, pub detached: bool, pub bare: bool, pub prunable: bool }
pub struct ListOutcome { pub worktrees: Vec<WorktreeItem> } // list(deps, cwd: &Path, worktrees_root: Option<&Path>)

pub struct RemoveRequest<'a> { pub cwd: &'a Path, pub target: &'a str, pub worktrees_root: Option<&'a Path>, pub force: bool, pub delete_branch: bool }
pub struct RemoveOutcome { pub path: PathBuf, pub branch_deleted: bool, pub diagnostics: Vec<WorktreeDiagnostic> }

pub struct CheckoutRequest<'a> { pub cwd: &'a Path, pub branch: &'a str, pub target: Option<&'a str>, pub worktrees_root: Option<&'a Path>, pub from: Option<&'a str>, pub create: bool }
pub struct CheckoutOutcome { pub path: PathBuf, pub branch: String, pub created_branch: bool, pub diagnostics: Vec<WorktreeDiagnostic> }

pub enum BranchState { On(String), Detached }
pub enum HeadCommit { Commit(String), Unborn }
pub struct StatusReport { pub branch: BranchState, pub head: HeadCommit, pub uncommitted: Vec<String>, pub upstream: Option<String>, pub unpushed: Option<u64> } // status / push: (deps, cwd: &Path, worktrees_root: Option<&Path>, target: Option<&str>)
pub struct PushOutcome { pub pushed: bool, pub remote: String, pub refspec: String }
```

### 3.3 `WorktreeError` 权威错误码表（23 个变体，全大写 `ERR_*`）

| # | `code()` | 变体 | 触发场景 |
|---|---|---|---|
| 1 | `ERR_WORKTREE_NAME_INVALID` | `WorktreeNameInvalid` | `<name>` 为空/空白、绝对路径或含 `..` 路径段 |
| 2 | `ERR_BRANCH_NAME_INVALID` | `BranchNameInvalid` | `git check-ref-format --branch` 拒绝 |
| 3 | `ERR_BRANCH_CHECKED_OUT` | `BranchCheckedOut` | 目标分支已被其他 worktree 检出（`create` / `checkout` 共用） |
| 4 | `ERR_SOURCE_BRANCH_MISSING` | `SourceBranchMissing` | `--from` 指定来源分支不存在 |
| 5 | `ERR_UNBORN_REPOSITORY` | `UnbornRepository` | 无提交空仓（缺来源的 `create`/`checkout`，或 `push`） |
| 6 | `ERR_WORKTREE_ALREADY_EXISTS` | `WorktreePathConflict` | 精确命中已登记 worktree 但分支不符或 `detached` |
| 7 | `ERR_DIRECTORY_NOT_EMPTY` | `DirectoryNotEmpty` | 目标目录非空且未登记 |
| 8 | `ERR_TARGET_NOT_REGISTERED` | `TargetNotRegistered` | `<target>`（名称或路径）未在 porcelain 清单中登记 |
| 9 | `ERR_MAIN_CHECKOUT_PROTECTED` | `MainCheckoutProtected` | `remove` 目标是主检出 |
| 10 | `ERR_WORKTREE_DIRTY` | `WorktreeDirty` | 目标工作区 `git status --porcelain` 非空（`remove` 非 force / `checkout` 一律拒绝） |
| 11 | `ERR_BRANCH_NOT_FOUND` | `BranchNotFound` | `checkout` 分支本地与 `origin` 均不存在且未指定 `--create` / `--from` |
| 12 | `ERR_BRANCH_NOT_MERGED` | `BranchNotMerged` | `remove --delete-branch`（非 force）执行 `git branch -d` 被拒 |
| 13 | `ERR_INCLUDE_PATH_ABSOLUTE` | `IncludePathAbsolute` | Unix 根 / Windows 盘符 / UNC 绝对路径 |
| 14 | `ERR_INCLUDE_PATH_TRAVERSAL` | `IncludePathTraversal` | `/` 与 `\` 无关切分下含 `..` 段 |
| 15 | `ERR_INCLUDE_SOURCE_MISSING` | `IncludeSourceMissing` | 主检出中缺指名文件 |
| 16 | `ERR_INCLUDE_SOURCE_DIRECTORY` | `IncludeSourceDirectory` | 指名路径为目录 |
| 17 | `ERR_INCLUDE_ESCAPE_ROOT` | `IncludeEscapeRoot` | `canonicalize` 后越出主检出根（软链/联接） |
| 18 | `ERR_INCLUDE_COPY_FAILED` | `IncludeCopyFailed` | 文件拷贝 I/O 错误 |
| 19 | `ERR_NOT_A_GIT_REPOSITORY` | `NotAGitRepository` | `create` 的 cwd 或各子命令目标不在 git 仓库内 |
| 20 | `ERR_PUSH_PROTECTED_BRANCH` | `PushProtectedBranch` | 当前检出分支为 `main` 或 `master`（大小写敏感） |
| 21 | `ERR_PUSH_DETACHED` | `PushDetached` | 当前处于 detached HEAD |
| 22 | `ERR_GIT_COMMAND_FAILED` | `GitCommandFailed` | git 子进程执行失败（含 locked worktree 导致 remove 失败落点） |
| 23 | `ERR_CREATE_ROLLBACK_FAILED` | `CreateRollbackFailed` | 创建失败后的自动回滚自身失败（带双原因） |

---

## 4. 六项操作与动态补全核心机制（`architect`）

- **`create`**：由 CLI 层按进程 `cwd` 单点将相对 `--path` / `--worktrees-root` 归一为绝对路径并显式传入 `cwd: &Path`；内核以 porcelain 首条目为主检出锚 `project_root`（不直接调用 `forge_dirs::project.worktrees_dir`），经 `effective_worktrees_root(project_root, worktrees_root)` 得生效根目录（优先级 `--path` > `--worktrees-root` > `{project_root}/.forge/worktrees`，在已有 worktree 或仓内子目录执行均不嵌套）；`<name>` 允许相对多段（如 `feature/x`），传入 `--path` 时 `<name>` 仅作缺省分支名走 `check-ref-format` 不再按目录名拒绝；`--branch` 未给时取 `<name>`。精确命中已登记同分支即幂等返回 `created: false`（不校验不拷贝 `--include`，传了 `--include` 附 `IdempotentIncludesIgnored`）；异分支/detached 报 `ERR_WORKTREE_ALREADY_EXISTS`；非空未登记报 `ERR_DIRECTORY_NOT_EMPTY`；`check-ref-format --branch` → `decide_branch` → 执行三条 `git worktree add`（`fetch --prune origin` 60s 超时降级产 `FetchPruneFailed`，无 `origin` 静默跳过）→ `includes` 全量预检（`Canonicalize` 判越界）与逐字节拷贝。两阶段三态回滚：阶段 A（`worktree add` 失败）执行 `worktree prune` + 目录清理/保留预置空目录 + 按三态删/保分支（既有分支永不删）；阶段 B（`includes` 失败）执行 `worktree remove --force` + 还原空目录 + 三态删/保分支；清理失败报 `ERR_CREATE_ROLLBACK_FAILED`。
- **`list`**：单次 `git worktree list --porcelain` 组装 `WorktreeItem` 列表（`name` 仅对生效 `{worktrees_root}/<name>` 下条目返回相对名，`branch` 经 `branch_short_name` 剥 `refs/heads/`，`head` 在 bare 主检出无 `HEAD` 行时为 `None`，`is_main` 取首条目），零每树额外 git 调用。
- **`remove`**：`resolve_target` 定位（未登记 `ERR_TARGET_NOT_REGISTERED`，主检出 `ERR_MAIN_CHECKOUT_PROTECTED`）；若 `entry.prunable == true`（目录已从磁盘删掉）则跳过脏检直接 `git worktree remove`；否则非 force 时 `git status --porcelain` 非空报 `ERR_WORKTREE_DIRTY`，再 `git worktree remove <path>`（`--force` 传 `--force`，locked 等 git 拒绝归 `ERR_GIT_COMMAND_FAILED`）；成功删 worktree 后若 `--delete-branch`：detached 产 `RemoveDetachedBranchSkipped` 且 `branch_deleted: false`，否则默认 `git branch -d`（未合入报 `ERR_BRANCH_NOT_MERGED`，此时 worktree 已移除、未合入分支安全保留），与 `--force` 同用时 `git branch -D`。
- **`checkout`**：缺省目标对 `cwd` 用 `find_enclosing_worktree_entry` 做最长前缀匹配（支持子目录内无参执行），指定 `--worktree` 走 `resolve_target`；主检出允许作为切换目标；非仓 `ERR_NOT_A_GIT_REPOSITORY` → `git status --porcelain` 非空报 `ERR_WORKTREE_DIRTY` → `check-ref-format` → 他树占用报 `ERR_BRANCH_CHECKED_OUT`（目标树自身已检出同名分支视为幂等成功、`created_branch: false`，忽略 `--create`/`--from`）；三层解析：`UseLocal` → `git switch <branch>`，`TrackOrigin` → `git switch --create <branch> --track origin/<branch>`，`NewFrom` → 仅带 `--create` 或 `--from` 执行 `git switch --create <branch> <来源>`，否则报 `ERR_BRANCH_NOT_FOUND`；本层新建本地分支或本地跟踪分支后切换失败均清理该新建分支（不动 `origin/*`）。
- **`push`**：缺省目标对 `cwd` 做最长前缀匹配、显式目标走 `resolve_target` → 非仓 `ERR_NOT_A_GIT_REPOSITORY` → unborn `ERR_UNBORN_REPOSITORY` → `main`/`master`（大小写敏感）`ERR_PUSH_PROTECTED_BRANCH`、detached `ERR_PUSH_DETACHED` → 显式参数推送（有上游 `git push <remote> <branch>:<upstream-branch>`，无上游 `git push origin <branch>`，不带 `-u`）。
- **`status`**：缺省目标对 `cwd` 做最长前缀匹配、显式目标走 `resolve_target`；四项状态共五条只读命令（`branch --show-current` / `rev-parse HEAD` / `status --porcelain` / `rev-parse @{upstream}` / `rev-list --count @{upstream}..HEAD`），零仓库写操作。
- **动态 Tab 补全**：`main.rs` 在 `Cli::parse()` 前调 `clap_complete::env::CompleteEnv::with_factory(|| Cli::command()).complete()`（补全路径不进入 `Cli::parse()`）；参数级动态候选经 `clap_complete::engine::ArgValueCompleter` 挂载（实现前编译核销锁定版本 4.x `unstable-dynamic` 导出路径）；`completions <shell>` 输出 `powershell`/`bash`/`zsh`/`fish` 注册脚本；运行时只读探测主检出 `.forge/specs/` 一层子目录、单次 porcelain 与分支列表交由 `collect_candidates` 归整（对 `origin/` 剥前缀按短名去重排序、`RemoveTarget` 排主检出、**固定按默认 `{project_root}/.forge/worktrees` 采集 worktree 名候选**、非仓/不可读静默返回空集，零数据库依赖）。
- **CLI 契约与渲染**：`WorktreeArgs` 定义 `worktree` 组全局可选参数 `#[arg(long, global = true)] worktrees_root: Option<PathBuf>`（仅命令行显式传入，不读环境变量；入口统一按进程 `cwd` 归一相对 `--path`/`--worktrees-root`/路径型 `<target>` 后透传至各内核请求）；全部命令、日常 0–1 参最简用法、选项、文本/`--json` schema、诊断行格式与 Shell 启用示例见 [api-usage.md](api-usage.md)。

---

## 5. 已确认的设计取舍

| 取舍项 | 裁决结论 | 对应落点 |
|---|---|---|
| 幂等命中时 `--include` | 不校验也不拷贝；传了 `--include` 时附 `WorktreeDiagnostic::IdempotentIncludesIgnored { count }` | [api-usage.md](api-usage.md) `worktree create`、§4 |
| `fetch --prune` 默认超时 | 60 秒（经 `CommandRunner::run_spec` 传递，超时降级为 `FetchPruneFailed` 诊断） | §2.2、§3.1 |
| Windows 无特权软链越界测试 | 无特权时在 `worktree_rollback.rs` 标静态 `#[ignore]` 留豁免台账，不改用目录联接替代；Unix 常跑真软链 | §6.3 |
| 回滚与只读测试断言口径 | 回滚只断言终态三项残留观察面（不锁清理命令序列）；`status` 只读快照字节级 SHA-256 优先，仅在实测 git opportunistic index refresh 抖动时对 `index` 单项降级语义比对并留豁免 | §6.2 |
| 动态补全远程分支去重 | 对 `origin/` 远程分支剥去 `origin/` 前缀后，与本地分支、`.forge/specs/` 一层子目录 slug 统一按短名去重排序 | [api-usage.md](api-usage.md) `completions`、§3.1 |
| `remove --delete-branch` 未合入行为 | 先删 worktree，再执行 `git branch -d`；未合入报 `ERR_BRANCH_NOT_MERGED`（worktree 已移除、未合入分支仍保留，提交完好） | [api-usage.md](api-usage.md) `worktree remove`、§4 |
| worktree 根目录覆写方式 | 保留 `--branch` / `--path` 可选覆写，默认同名与 `{project_root}/.forge/worktrees`；CLI 侧仅经 `worktree` 组全局参数 `--worktrees-root <目录>` 显式传入（不读环境变量，优先级 `--path` > `--worktrees-root` > 默认根目录），内核接收 `worktrees_root: Option<&Path>` 供未来 Studio 页面配置直传 | [api-usage.md](api-usage.md) 总则、§3.1、§4 |
| 相对路径归一与补全根边界 | CLI 按进程 `cwd` 单点归一相对 `--path`/`--worktrees-root`/路径型 `<target>` 并向内核显式传 `cwd: &Path`（`WorktreeDeps` 不引入 `EnvProbe`）；动态 Tab 补全固定按默认 `{project_root}/.forge/worktrees` 采集 worktree 名候选 | [api-usage.md](api-usage.md) 总则、`completions`、§3.2、§4 |

---

## 6. 测试分层、替身规格与防假绿门禁（`test-master`）

### 6.1 分层与预算

| 层 | 落点 | 预估规模 | 职责 |
|---|---|---|---|
| `function` 单元 | `forge-infra/src/worktree/{paths,decision,include_paths,completion}.rs` 内 `#[cfg(test)]` | ~40 例表驱动 | 默认目录派生、三层纯决策、`includes` 路径校验、补全候选归整（零 git、零 IO、零 env） |
| `internal-api` 集成 | `forge-infra/tests/worktree_{lifecycle,rollback,status_readonly,list_remove_checkout}.rs` + `worktree_support/mod.rs` | ~55 例 | 六项内核真实 git 行为、三态回滚、单次 porcelain 防 N+1、只读快照与 typed 诊断 |
| `public-api` 黑盒 | `forge-cli/tests/worktree_{cli,cli_completions}.rs` + `worktree_cli_support/mod.rs` | ~28 例 | 真实二进制六子命令、`completions <shell>`、短别名拒绝与 `clap_complete` 动态补全协议，兼作 git 装配面真机取证 |
| 人工真机抽验 | `.forge/probes/forge-cli-absorption/manual-smoke.md`（不入 git） | 1 条完整旅程 | 真实仓库验证 `create` → `list` → `checkout` → `status` → `push` → `remove` 双格式输出与 PowerShell 实时 Tab 补全 |

### 6.2 替身规格、lint 合规与防假绿锚点

- **`internal-api` 替身（`crates/forge-infra/tests/worktree_support/mod.rs`）**：
  - `TestGitRunner` 实现 `CommandRunner`（含 `run` 与 `run_spec`）：自写 `std::process::Command` + `#[cfg(windows)] CREATE_NO_WINDOW`，注入 `GIT_CONFIG_GLOBAL=<tempdir>/empty.gitconfig`、`GIT_CONFIG_NOSYSTEM=1` 与 `spec.env_overrides`，记录每次调用 `(program, args, cwd, timeout, env 摘要)`，并支持按命令注入 `FailSpawn` / `FailExit` / 超时错误（断言传给 `fetch` 的 `timeout == Some(60s)`，不真挂起）。
  - `TestCanonicalize` 实现 `Canonicalize`：自写 `std::fs::canonicalize` 并剥 Windows `\\?\` 前缀。
  - **lint 合规核销**：测试文件零引用 `SystemRunner` / `FsCanonicalize` / `SystemProbe` / `SystemClock`，零读取 `FORGE_HOME` / `DSH_HOME` / `APPDATA` / `HOME` / `USERPROFILE`（100% 满足 `lints/rules/test-no-real-environment.yml`）；全部错误断言引用正本错误码常量精确 `assert_eq!`，严守 `no-weak-test-assertions` 与 `uppercase-error-code`。
- **`public-api` 黑盒支撑（`crates/forge-cli/tests/worktree_cli_support/mod.rs`）**：
  - 沿用 `cli_aux_support` 的 `Command::new(env!("CARGO_BIN_EXE_forge-cli"))` + `env_clear()`；Windows 注入最小系统变量（`SystemRoot` / `SystemDrive` / `COMSPEC`）；在 `env_clear` 前以 `git --exec-path` 探测 git 目录作唯一 `PATH`；临时仓固化局部 config（`init.defaultBranch=main`、`core.autocrlf=false`、`user.name`、`user.email`）并显式传 `GIT_CONFIG_GLOBAL` + `GIT_CONFIG_NOSYSTEM=1`。
- **核心防假绿锚点**：
  - **`fetch --prune` 双锚 + 离线触发**：calls 断言 `["fetch", "--prune", "origin"]` + `timeout == Some(60s)`，并验证 bare 删分支后主仓 stale ref 消失；离线用指向不存在路径的 `origin` 确定性触发 `WorktreeDiagnostic::FetchPruneFailed`。
  - **两阶段四场景回滚 + 终态三观察面**（`assert_no_residue`）：① 目标目录不存在（既有文件字节原样）；② `git branch --list <分支>` 按三态精确比对；③ porcelain 不含目标路径。覆盖注入 `worktree add` 失败（仅断终态）、分支被他树检出原生失败、既有文件触发 `worktree add -b` 中段失败遗留分支原生清理、`includes` 真实故障输入（缺文件/目录/越界软链/只读 IO 错），另加 `ERR_CREATE_ROLLBACK_FAILED` 注入专例。
  - **`list` 防 N+1 退化**：集成例精确断言 `calls.len() == 1` 且唯一命令为 `["worktree", "list", "--porcelain"]`。
  - **`checkout` 复用证明**：目标树预置 `target/marker` 构建文件，切换分支后断言文件字节原样存续且 porcelain 路径不变（证明非删除重建）。
  - **`status` 只读快照**：`.git/refs`（递归）、`packed-refs`、`index`、`config` 与工作区文件逐文件 SHA-256 前后 `assert_eq!`（叠加只读命令白名单）；仅实测 git opportunistic index refresh 抖动时对 `index` 单项降级语义比对并记豁免。
  - **基座与边界补全锚点**：`CommandRunner::run_spec` 默认实现单测断言非空 `timeout`/`env_overrides` fail-fast 返回 `RunError`；`list` 覆盖 bare 条目 `head == None`（JSON `"head": null`）；`remove` 覆盖 `prunable` 条目（手工删目录后跳过脏检不崩溃并清理登记）；`status`/`push`/`checkout` 缺省 `cwd` 覆盖在 worktree 子目录内无参执行最长前缀匹配所属 worktree（非仓空目录报 `ERR_NOT_A_GIT_REPOSITORY`）；`internal-api` 全量经显式 `cwd: &Path` 注入，CLI 黑盒覆盖在子目录传相对 `--path`/`--worktrees-root` 经进程 cwd 归一。
  - **短别名回归防护、零环境变量与动态补全协议**：黑盒断言 `forge-cli wt`、`worktree ls`/`rm`/`co` 均 exit 2 且 stdout 为空（clap 参数层错误，不承诺 JSON 错误对象）；`--worktrees-root` 验证在 `worktree` 组内前置/后置均可解析、贯穿六子命令、`--path` 优先于 `--worktrees-root`，并以基线与注入 `FORGE_WORKTREES_DIR`/`WORKTREES_ROOT` 环境变量双跑逐字节比对证明不读环境变量；`completions` 校验 shell 特征 token；动态补全按当前 `clap_complete` 环境变量协议真实驱动二进制，固定按默认 `{project_root}/.forge/worktrees` 采集候选，并验证非仓空目录静默退出 0。

### 6.3 跨平台与豁免留痕、交付前人工抽验

- **Windows 软链越界用例**：`worktree_rollback.rs` 拆 `#[cfg(unix)]` 常跑真软链例与 `#[cfg(windows)]` 静态 `#[ignore = "需要符号链接特权，见豁免台账"]` 例（已核实与 `real-env-test-must-be-ignored.yml` 等规则零冲突）；豁免台账落 `.forge/probes/forge-cli-absorption/`。
- **交付前人工真机抽验**（落 `.forge/probes/forge-cli-absorption/manual-smoke.md`，不入 git）：在真实仓检出上依次跑 `--worktrees-root .forge/tmp/probe-wt-root` 自定义根目录全链路抽验，以及默认根下的 `create probe-wt` → `list`（含 `--json`）→ `checkout <既有分支> --worktree probe-wt`（核验 `target/` 留存）→ `status`（含 `--json`）→ `push`（feature 放行与 `main` 拒绝）→ `remove probe-wt --delete-branch` → PowerShell 实时 Tab 补全（`cre<Tab>`、`create <Tab>`、`remove <Tab>`、`checkout <Tab>`），留存完整输出与版本信息。

---

## 7. 逐条 AC 对齐矩阵（2 Goals / 47 条 AC）

### 目标 1：worktree 管理内核（31 条）

| # | 验收判据（逐字） | 档位 | 设计落点（`architect`） | 验证策略与断言锚（`test-master`） |
|---|---|---|---|---|
| 1.1 | worktree 默认目录派生函数将合法名称映射到 `{worktrees_root}/<name>`（`worktrees_root` 缺省为 `{project_root}/.forge/worktrees`），拒绝空串、绝对路径与含 .. 路径段的非法名称并返回 typed 错误。 | `function` | `paths.rs::effective_worktrees_root` + `derive_default_worktree_path` → `ERR_WORKTREE_NAME_INVALID` | `paths.rs` 单测双分支表驱动：`None` 落 `{root}/.forge/worktrees/<name>`、`Some(custom)` 落 `{custom}/<name>`（不二次套规范中段）；两分支非法名均断言 `ERR_WORKTREE_NAME_INVALID` |
| 1.2 | 在已有 worktree 或仓内子目录创建 worktree 且未显式指定路径时，默认目录仍落到主检出 `{project_root}/.forge/worktrees/<name>`（指定 `worktrees_root` 时落到 `{worktrees_root}/<name>`），不发生嵌套。 | `internal-api` | 主检出锚取 porcelain 首条目 + `effective_worktrees_root` | `worktree_lifecycle.rs` 三例：worktree 内与子目录默认落 `{main_root}/.forge/worktrees/<name>`；传 `Some(custom)` 落 `{custom}/<name>` 不落主检出 |
| 1.3 | 分支名在创建前经 git check-ref-format --branch 校验，非法分支名被拒绝并返回 typed 错误。 | `internal-api` | `create.rs` 首步调用 `check-ref-format --branch` → `ERR_BRANCH_NAME_INVALID` | `worktree_lifecycle.rs`：非法名表驱动，断言 `ERR_BRANCH_NAME_INVALID` 且 calls 含 `check-ref-format --branch` |
| 1.4 | 三层分支解析纯决策函数按「本地同名分支 > 远程 origin 同名分支 > 来源分支（显式指定优先，缺省取当前 HEAD）」顺序输出可断言的 typed 决策结果。 | `function` | `decision.rs::decide_branch` / `decide_after_fetch` | `decision.rs` 单测：~10 组表驱动断言精确 `BranchDecision`/`DecisionReject` 变体与 argv 映射 |
| 1.5 | 创建 worktree 时本地已存在同名分支且未被其他 worktree 检出，则直接使用该分支。 | `internal-api` | `UseLocal` → `git worktree add <path> <branch>` | `worktree_lifecycle.rs`：calls 含 `worktree add <path> <branch>`（无 `-b`），分支与目录在场 |
| 1.6 | 目标分支已被其他 worktree 检出时，拒绝创建并返回 typed 错误，且不修改或删除该既有分支。 | `internal-api` | `DecisionReject::BranchCheckedOut` → `ERR_BRANCH_CHECKED_OUT` | `worktree_lifecycle.rs` / `rollback.rs`：断言 `ERR_BRANCH_CHECKED_OUT`，既有分支与他树完好 |
| 1.7 | 本地不存在而 origin 存在同名分支时，先执行 git fetch --prune origin，以 fetch 后状态为准为远程同名分支建本地跟踪分支用于新 worktree。 | `internal-api` | `ProbeOrigin` → `fetch --prune origin`（60s）→ `worktree add --track -b <分支> <路径> origin/<分支>` | `worktree_lifecycle.rs`：calls 含 `--prune` 与 60s 超时 + bare 删分支留 stale ref 消失反例，上游为 `origin/<分支>` |
| 1.8 | 执行 git fetch --prune origin 失败（如离线）时输出结构化诊断并降级按第三层解析，仓库无 origin 时静默跳过第二层，均不阻断本地创建流程。 | `internal-api` | fetch 失败产 `WorktreeDiagnostic::FetchPruneFailed` 降级；无 `origin` 静默跳过 | `worktree_lifecycle.rs`：不存在路径 `origin` 断言 `diagnostics == [FetchPruneFailed{..}]` 且创建成功；无 `origin` 断言 `diagnostics` 空且零 `fetch` 调用 |
| 1.9 | 本地与 origin 均不存在同名分支且显式指定来源分支时，从该来源分支创建新分支并建立 worktree。 | `internal-api` | `NewFrom { source }` → `worktree add -b <分支> <路径> <来源>` | `worktree_lifecycle.rs`：新 worktree HEAD SHA 精确等于来源分支 SHA |
| 1.10 | 本地与 origin 均不存在同名分支且未指定来源分支时，从当前 HEAD（含 detached HEAD 对应提交）创建新分支并建立 worktree。 | `internal-api` | `RepoHead::OnBranch` / `Detached` → `worktree add -b <分支> <路径> <HEAD/sha>` | `worktree_lifecycle.rs`：正常分支与 `checkout --detach` 两例断言新分支指向对应 SHA |
| 1.11 | 显式指定的来源分支不存在时，拒绝创建并返回 typed 错误。 | `internal-api` | `ERR_SOURCE_BRANCH_MISSING` | `worktree_lifecycle.rs`：断言 `ERR_SOURCE_BRANCH_MISSING` 且三项残留面为空 |
| 1.12 | 未指定来源分支且当前仓库为无提交的 unborn 空仓时，拒绝创建并返回 typed 错误。 | `internal-api` | `RepoHead::Unborn` → `ERR_UNBORN_REPOSITORY` | `worktree_lifecycle.rs`：零提交 `git init` 仓断言 `ERR_UNBORN_REPOSITORY` 且无残留 |
| 1.13 | 目标目录已存在且在 porcelain 清单中精确匹配已登记 worktree、且检出分支与目标分支一致时，幂等返回该目录路径，不报错、不重建、不启动除 git 外的任何子进程。 | `internal-api` | `find_exact_worktree_entry` 精确匹配 + 同分支 → `CreateOutcome { created: false }`（附 `IdempotentIncludesIgnored` 若传 includes） | `worktree_lifecycle.rs`：二次同参断言 `created == false`、零非 git 子进程、零写调用；传非法 `--include` 仍成功不覆盖原文件并产出 `IdempotentIncludesIgnored` |
| 1.14 | 目标目录精确匹配到已登记 worktree，但检出分支与目标分支不一致或处于 detached 状态时，拒绝创建并返回 typed 错误。 | `internal-api` | `WorktreeEntry.detached` / 分支不等 → `ERR_WORKTREE_ALREADY_EXISTS` | `worktree_lifecycle.rs`：同路径异分支与 detached 各一例，断言 `ERR_WORKTREE_ALREADY_EXISTS` |
| 1.15 | 目标目录非空且不属于已登记 worktree 时，拒绝创建并返回 typed 错误。 | `internal-api` | 非空目录保护 → `ERR_DIRECTORY_NOT_EMPTY` | `worktree_lifecycle.rs`：目标置普通文件，断言 `ERR_DIRECTORY_NOT_EMPTY` 且原文件完好 |
| 1.16 | 创建流程任一阶段（加 worktree 或 includes 预拷贝）失败时，按分支归属三态自动回滚：仅清理本流程新建的目录、新建本地分支或新建本地跟踪分支（保留既有本地分支与远程跟踪分支），且 git worktree list 无残留登记。 | `internal-api` | `create.rs` 两阶段三态回滚（含 `ERR_CREATE_ROLLBACK_FAILED`） | `worktree_rollback.rs`：四场景仅断终态三观察面 + 清理失败专例断言 `ERR_CREATE_ROLLBACK_FAILED` |
| 1.17 | includes 路径校验拒绝绝对路径（含 Unix 根路径、Windows 盘符与 UNC 路径）并返回 typed 错误。 | `function` | `include_paths.rs` → `ERR_INCLUDE_PATH_ABSOLUTE` | `include_paths.rs` 单测表驱动拒绝 `/etc/a`、`C:\a`、`C:/a`、`\\srv\sh\a`、`//srv/sh/a`，相对路径通过 |
| 1.18 | includes 路径校验在 `/` 与 `\` 分隔符无关切分下拒绝含 .. 路径段（含 `..\x`、`a/../b` 等嵌套形式）的相对路径并返回 typed 错误。 | `function` | `include_paths.rs` → `ERR_INCLUDE_PATH_TRAVERSAL` | `include_paths.rs` 单测表驱动拒绝 `..\x`、`a/../b`、`a\..\b`，`a..b`/`..hidden/a` 不误拒 |
| 1.19 | 创建 worktree 时可按调用参数传入的 includes 普通文件相对路径清单，自动创建缺失父目录并将主检出文件逐字节拷入新 worktree（覆盖目标同名文件）。 | `internal-api` | `create.rs` 预拷贝（`create_dir_all` + 逐字节 copy + 覆盖） | `worktree_lifecycle.rs`：嵌套路径与同名覆盖两例，`fs::read` 逐字节 `assert_eq!` |
| 1.20 | includes 清单中的指名路径在主检出中不存在、指向目录、或经 canonicalize 后指向主检出根目录之外（符号链接/联接越界）时，fail-closed 返回 typed 错误并触发创建回滚。 | `internal-api` | `ERR_INCLUDE_SOURCE_MISSING` / `DIRECTORY` / `ESCAPE_ROOT` + 阶段 B 回滚 | `worktree_rollback.rs`：缺文件、目录、越界软链（Unix 常跑 / Windows 无特权 `#[ignore]` 留痕）+ `ERR_INCLUDE_COPY_FAILED`，断言码与三项残留面 |
| 1.21 | worktree 列表查询仅通过单次 git worktree list --porcelain 返回项目全部 worktree（含名称、路径、分支/detached、HEAD、is_main、bare、prunable），零额外每树 git 调用。 | `internal-api` | `listing.rs` 单次 porcelain 解析组装 `ListOutcome` | `worktree_list_remove_checkout.rs`：主检出 + 多树 + detached/bare/prunable 场景，精确断言 `calls.len() == 1` 与全部字段 |
| 1.22 | worktree 删除支持按名称或路径定位，禁止删除主检出或未登记目标并返回 typed 错误。 | `internal-api` | `remove.rs` + `resolve_target` → `ERR_MAIN_CHECKOUT_PROTECTED` / `ERR_TARGET_NOT_REGISTERED` | `worktree_list_remove_checkout.rs`：名称删、路径删、主检出拒、未登记与子树前缀路径拒 |
| 1.23 | worktree 删除默认以非 force 执行，目标存在未提交变更或未跟踪文件时拒绝删除并返回 typed 错误；指定 force 时强制删除。 | `internal-api` | `remove.rs` 脏检 → `ERR_WORKTREE_DIRTY`；`force` 传 `--force` | `worktree_list_remove_checkout.rs`：改文件/未跟踪/暂存删三脏态均拒；`force=true` 强删并验证三残留面 |
| 1.24 | worktree 删除默认保留本地分支；指定删除分支时在成功删除 worktree 后删除其原检出分支（默认安全删除，与 force 同用时强制删除；detached 跳过并输出诊断）。 | `internal-api` | `remove.rs` 先删 worktree 再 `branch -d`/`-D` → `ERR_BRANCH_NOT_MERGED` / `RemoveDetachedBranchSkipped` | `worktree_list_remove_checkout.rs`：默认留分支；已合入删成功；未合入报 `ERR_BRANCH_NOT_MERGED` 且 worktree 已删分支仍在；`force+delete` 强删；detached 跳过出诊断 |
| 1.25 | worktree checkout 切换前检查目标工作区，存在未提交变更或未跟踪文件时拒绝切换并返回 typed 错误。 | `internal-api` | `checkout.rs` `status --porcelain` 非空 → `ERR_WORKTREE_DIRTY` | `worktree_list_remove_checkout.rs`：已改与未跟踪两脏态报 `ERR_WORKTREE_DIRTY` 且工作区与 HEAD 未动 |
| 1.26 | worktree checkout 校验目标分支名，目标分支已被其他 worktree 检出时拒绝切换并返回 typed 错误。 | `internal-api` | `checkout.rs` `check-ref-format` → `ERR_BRANCH_NAME_INVALID`；他树占用 → `ERR_BRANCH_CHECKED_OUT` | `worktree_list_remove_checkout.rs`：非法名与他树占用均拒且两树未动；自检同名幂等成功 |
| 1.27 | worktree checkout 按「本地分支 > origin 远程分支（先 fetch --prune origin，失败降级记录诊断）> 仅在指定 create 或来源分支时建新分支」切换分支；分支不存在且未指定 create 或来源分支时返回 typed 错误。 | `internal-api` | `checkout.rs` 复用 `BranchDecision` + `git switch` → `ERR_BRANCH_NOT_FOUND` | `worktree_list_remove_checkout.rs`：本地切、`origin` 跟踪切（含 `--prune` 与降级诊断）、`--create`/`--from` 建切、缺开关报 `ERR_BRANCH_NOT_FOUND`；另验证预置 `target/marker` 存续证明真复用 |
| 1.28 | 当 worktree 当前检出分支短名精确匹配 main 或 master（大小写敏感），或处于 detached HEAD 时，推送操作被拒绝并返回 typed 错误（含明确原因），不执行远程推送。 | `internal-api` | `push.rs` → `ERR_PUSH_PROTECTED_BRANCH` / `ERR_PUSH_DETACHED`（unborn 报 `ERR_UNBORN_REPOSITORY`） | `worktree_lifecycle.rs`：`main`/`master`/detached 三例断言精确码且 bare `refs/heads` 不变；`feature` 放行远程更新 |
| 1.29 | worktree 状态查询返回四项结构化状态：当前分支、最新提交（unborn 空仓返回 typed 无提交态）、未提交变更（按 git status --porcelain 含未跟踪文件）、未推送提交计数。 | `internal-api` | `status.rs::StatusReport` | `worktree_status_readonly.rs`：正常仓（含未跟踪与领先提交）、unborn、detached 三例全字段断言 |
| 1.30 | worktree 状态查询为纯只读操作，查询前后仓库 refs、index、config 与工作区文件快照完全一致。 | `internal-api` | `status.rs` 只调只读 git 子命令 | `worktree_status_readonly.rs`：查询前后 SHA-256 快照相等 + 只读命令白名单 calls 断言 |
| 1.31 | worktree 当前分支无上游跟踪分支时，状态查询仍正常返回，并以 typed 状态值（非自由文案）将未推送提交项标为无上游。 | `internal-api` | `upstream: None`、`unpushed: None` | `worktree_status_readonly.rs`：无 `-u` 本地分支断言 `upstream == None && unpushed == None` |

### 目标 2：Forge 规范命令行入口与动态 Tab 补全（16 条）

| # | 验收判据（逐字） | 档位 | 设计落点（`architect`） | 验证策略与断言锚（`test-master`） |
|---|---|---|---|---|
| 2.1 | forge-cli worktree 全部子命令与选项使用完整单词（不注册 wt/ls/rm/co 等短别名），且提供 forge-cli completions <shell> 输出对应 shell（powershell/bash/zsh/fish）的动态补全注册脚本。 | `public-api` | `worktree/mod.rs`（零 `alias`/`short`）+ `completions.rs` | `worktree_cli_completions.rs`：`wt`/`worktree ls`/`rm`/`co` 均 exit 2 且 stdout 空；四 shell `completions` exit 0 且含特征注册 token |
| 2.2 | 动态补全候选归整函数将主检出 .forge/specs/ 子目录、porcelain 列表与分支集合去重排序并按命令角色过滤（remove 排除主检出），非仓或不可读时返回空集合不报错。 | `function` | `completion.rs::collect_candidates`（`origin/` 剥前缀按短名去重排序） | `completion.rs` 单测表驱动：精确有序向量 `assert_eq!`、`RemoveTarget` 排主检出、空输入返回 `Vec::new()` |
| 2.3 | 通过 clap_complete 动态补全协议触发补全时，worktree create 补全当前项目 .forge/specs/ 下的 spec slug 与分支名，remove/status/push/checkout 补全已登记 worktree 名称与分支名。 | `public-api` | `main.rs` `CompleteEnv` 钩子 + `completions.rs` 动态补全器 | `worktree_cli_completions.rs`：`COMPLETE` 协议驱动真实二进制，断言四类命令返回精确期望候选集合，空目录非仓 exit 0 空候选 |
| 2.4 | forge-cli worktree create <name> 缺省以 <name> 为分支名并将目录落到 `{project_root}/.forge/worktrees/<name>`，支持 --branch、--path 与 --worktrees-root 覆盖（优先级 `--path` > `--worktrees-root` > 默认根目录），成功退出码 0 且 stdout 仅含目录路径一行。 | `public-api` | `worktree/create.rs` + `render.rs` 文本模式 | `worktree_cli.rs`：缺省单参落默认根且 stdout 仅路径一行；`--branch`/`--path`/`--worktrees-root` 及 `--path` 压过 `--worktrees-root` 精确断言 |
| 2.5 | forge-cli worktree 的 --worktrees-root 全局选项仅经命令行显式传入（不读环境变量），并统一作用于 create、list、remove、checkout、status、push 的目录派生与按名称定位。 | `public-api` | `WorktreeArgs` `#[arg(long, global = true)] worktrees_root` 透传全子命令 | `worktree_cli.rs`：`worktree` 组前置/后置均生效、贯穿六子命令（含 `list` `name` 与各命令按名定位）、注入 `FORGE_WORKTREES_DIR`/`WORKTREES_ROOT` 与基线逐字节一致证明零环境变量读取 |
| 2.6 | worktree create 带 --json 时向 stdout 输出含 path、created、diagnostics 三个字段的单个 JSON 对象。 | `public-api` | `render.rs` JSON 渲染（[api-usage.md](api-usage.md)） | `worktree_cli.rs`：严格反序列化单 JSON 对象，三字段齐全、`created == true`、`diagnostics == []`（含 `--worktrees-root` 例） |
| 2.7 | worktree create 幂等命中与新建均以退出码 0 退出，--json 的 created 字段在幂等命中时为 false、新建时为 true。 | `public-api` | `render.rs` 透传 `CreateOutcome.created` | `worktree_cli.rs`：二次同参调用（含带 `--include` 忽略诊断例）exit 0、`created == false` |
| 2.8 | worktree create 支持 --from 指定来源分支，--include 可重复指定相对路径并交给内核校验与拷贝。 | `public-api` | `CreateArgs`（`--from`、可重复 `--include`） | `worktree_cli.rs`：多 `--include` + `--from` 校验新树文件逐字节一致与基线提交正确 |
| 2.9 | fetch --prune 失败降级时 worktree create 仍以退出码 0 退出，且诊断在 --json 的 diagnostics 字段与文本模式的 stderr 中均可见。 | `public-api` | `WorktreeDiagnostic::FetchPruneFailed` 双格式渲染 | `worktree_cli.rs`：不存在路径 `origin`，JSON 例 exit 0 且 `diagnostics` 含 `fetch_prune_failed:`；文本例 exit 0、stdout 仅路径、stderr 含警告 |
| 2.10 | forge-cli worktree list 输出当前项目全部 worktree；带 --json 时向 stdout 输出含 worktrees 数组的单个 JSON 对象且退出码为 0。 | `public-api` | `worktree/list.rs` + `render.rs` | `worktree_cli.rs`：exit 0，JSON 严格反序列化 `worktrees` 数组，元素 8 字段齐全且首条 `is_main == true` |
| 2.11 | forge-cli worktree remove <target> 支持 --force、--delete-branch 与 --json，成功退出码 0，拒绝或失败退出码 2。 | `public-api` | `worktree/remove.rs` + `render.rs` | `worktree_cli.rs`：干净删 exit 0、脏树无 force exit 2（`ERR_WORKTREE_DIRTY`）、`--force --delete-branch` exit 0 且 JSON `branch_deleted == true` |
| 2.12 | forge-cli worktree checkout <branch> 支持 --worktree <target>（缺省当前目录）、--from、--create 与 --json，在已有 worktree 上切换分支实现复用。 | `public-api` | `worktree/checkout.rs` + `render.rs` | `worktree_cli.rs`：本地切 exit 0、`--worktree <name>` 远端定位、`--create` 建切 `created_branch == true`、无开关不存在 exit 2（`ERR_BRANCH_NOT_FOUND`） |
| 2.13 | worktree status 与 worktree push 支持按 worktree 名称或路径定位，未给目标时以当前工作目录为目标。 | `public-api` | `status`/`push` 统一 `<target>` 解析与缺省 `current_dir()` | `worktree_cli.rs`：同一 worktree 按名称、按路径、无参（`current_dir`）三形态输出逐字段相等 |
| 2.14 | worktree status 带 --json 时输出含 branch、head、uncommitted、upstream、unpushed 五个字段的单个 JSON 对象，无上游时 upstream 与 unpushed 为 null。 | `public-api` | `render.rs` 五字段 JSON 映射 | `worktree_cli.rs`：有上游与无上游双例，无上游断言 JSON `null` 字面量 |
| 2.15 | worktree push 被守卫放行时执行推送并以退出码 0 退出，被拒绝时以退出码 2 退出。 | `public-api` | `worktree/push.rs` + `render.rs` 退出码 `0`/`2` | `worktree_cli.rs`：`feature` 推 bare origin 退出 0 且远程新增引用；`main` 推退出 2 |
| 2.16 | 带 --json 的 worktree 子命令被内核拒绝或执行失败时，stdout 输出含 code 与 message 的单个 JSON 错误对象并以退出码 2 退出。 | `public-api` | `render.rs` 错误对象 `{"code","message"}` + 退出码 `2` | `worktree_cli.rs`：非法分支名与非 git 目录例 exit 2、stdout 单 JSON 对象 `code` 精确等于正本错误码；文本对照例 stdout 空、stderr 非空 |

---

## 8. 产物清单与核对

- [design.md](design.md)（必出，主会话按专家产出汇总成文）
- [api-usage.md](api-usage.md)（必出，`public-api` 档位 CLI 与补全接入契约，`architect`）
