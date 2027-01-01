# studio-commit-detail · 提交读面架构设计（Goal 2）

设计基准：`.forge/docs/architecture.md`（crate 边界）、`docs/conventions/coding.md`（typed 错误码、fail-closed）、`docs/conventions/windows.md`（参数数组、CREATE_NO_WINDOW）。读面为纯读、同步实现，不新增 crate。

## 1. 模块落位与对外类型（AC 2.1 internal-api / AC 2.4 lint 约束）

- 落位：`crates/forge-project/src/commit_detail.rs`（新模块）。forge-project 已持有 `git.rs`（哈希校验、worktree porcelain 解析）与台账 worktree 列的读写，读面与其同属「项目域」，无需新 crate（架构判据：无独立状态、单一消费者 forge-ui）。
- 对外类型（全部经 crate 根 re-export，forge-ui 不引用内部模块路径，满足 `forge-ui-no-kernel-internal-path`）：

```rust
// crates/forge-project/src/lib.rs 追加
pub use commit_detail::{read_commit, ChangedFile, CommitDetail, CommitReadError, FileStatus};

pub struct CommitDetail {
    pub hash: String,        // 归一化后的 40 位小写哈希
    pub title: String,       // subject 首行
    pub author: String,
    pub time: String,        // git %aI（ISO-8601），UI 自行格式化
    pub files: Vec<ChangedFile>,  // 按路径字节序升序（来自 numstat 清单）
    pub patch: String,       // 整提交 unified patch（截断上限见 §4），UI 交 DiffFile::parse
}

pub enum FileStatus { Added, Modified, Deleted, Renamed }

pub struct ChangedFile {
    pub status: FileStatus,
    pub old_path: Option<String>,  // 仅 Renamed 有值（旧路径）
    pub path: String,              // 新路径；D 为被删路径
    pub additions: u64,            // numstat 第一列；二进制为 0
    pub deletions: u64,
    pub binary: bool,              // numstat 计数为 "-" 时置 true
}

pub enum CommitReadError {
    HashInvalid(String),                        // 复用既有码 ERR_BUG_COMMIT_HASH_INVALID
    HashNotFound { hash: String },              // 三级都未命中
    NotGitDir { path: String },                 // cwd 非 git 仓库
    GitUnavailable { message: String },         // git 可执行文件不存在 / spawn 失败
    GitFailed { stderr: String },               // 非零退出，stderr 原文透出
    Timeout,                                    // 子进程超时
    AmbiguousRoot { candidates: Vec<String> },  // 多 worktree 同时命中
}

pub fn read_commit(
    runner: &dyn CommandRunner,
    project_root: &Path,
    ledger_worktree: Option<&str>,   // 台账 worktree 列原值，None/空 = 跳过第一级
    hash: &str,
) -> Result<CommitDetail, CommitReadError>;
```

forge-ui 依赖白名单已含 forge-project，无新增依赖边；`CommitReadError` 自带 `code() -> &'static str`，与 `ProjectError::code()` 同款约定（见 §3）。

## 2. 工作区根三级解析（AC 2 工作区根解析顺序）

判定提交在某根下存在的唯一 git 调用：`git cat-file -t <hash>`（cwd=该根），退出码 0 且 stdout 为 `commit` 即命中。

```mermaid
flowchart TD
    L1["L1 台账 worktree 列<br/>cat-file -t（cwd=worktree）"] -->|命中| R["返回该根"]
    L1 -->|未命中/非仓库| L2["L2 项目根 worktree list --porcelain<br/>筛 head == hash 的条目"]
    L2 -->|"恰 1 条"| R2["返回该条目 path"]
    L2 -->|"≥ 2 条"| Amb["CommitReadError::AmbiguousRoot"]
    L2 -->|0 条| L3["L3 项目根 fallback<br/>cat-file -t（cwd=项目根）"]
    L3 -->|命中| R3["返回项目根"]
    L3 -->|未命中| NF["CommitReadError::HashNotFound"]
```

- **L1（台账 worktree）**：`ledger_worktree` 非 None 且非空白时启用；对该路径跑 `cat-file -t`。命中 → 该根。判为非 git 目录（stderr 含 `not a git repository`，见 §3 说明）或哈希不存在 → 视为该级未命中，继续 L2，不报错——台账列可能过期。
- **L2（项目根 worktree list）**：在 `project_root` 下跑 `git worktree list --porcelain`，复用既有 `forge_project::git::parse_worktree_porcelain`；候选 = `entry.head.eq_ignore_ascii_case(hash)` 的条目 path。恰 1 条 → 该根；≥ 2 条 → `AmbiguousRoot { candidates }`；0 条 → L3。本级只比对各 worktree 的 HEAD，不做历史可达性判断——判定语义与既有 `resolve_fix_evidence` 一致。
- **L3（项目根 fallback）**：对 `project_root` 跑 `cat-file -t`；命中 → 项目根；否则 `HashNotFound`。
- 每级的 git 可用性 / 超时错误直接上抛，不降级继续（不吞错）。

## 3. typed 错误码挂接（AC 2 错误按 typed 错误码分支）

`CommitReadError` 实现与 `ProjectError` 相同的 `pub fn code(&self) -> &'static str`：

| 变体 | 错误码 |
|---|---|
| `HashInvalid` | `ERR_BUG_COMMIT_HASH_INVALID`（复用既有 `ProjectError::CommitHashInvalid` 的码，不新增） |
| `HashNotFound` | `ERR_COMMIT_HASH_NOT_FOUND` |
| `NotGitDir` | `ERR_COMMIT_NOT_GIT_DIR` |
| `GitUnavailable` | `ERR_COMMIT_GIT_UNAVAILABLE` |
| `GitFailed` | `ERR_COMMIT_GIT_FAILED`（`stderr` 字段透出原文，UI 通用兜底展示） |
| `Timeout` | `ERR_COMMIT_TIMEOUT` |
| `AmbiguousRoot` | `ERR_COMMIT_ROOT_AMBIGUOUS` |

分类规则（读面内部唯一一处按外部输出字符串分类的点，属外部协议约定）：

- `RunError`（spawn 失败，含进程不存在）→ `GitUnavailable`；`timed_out == true`（见 §5 扩展）→ `Timeout`。
- 退出码非 0 且 stderr 含 `not a git repository` → `NotGitDir`；其余非零退出 → `GitFailed { stderr }`（stderr trim 后透出）。
- 全部分支判定走枚举 `match`，不按 message 子串做业务判断；`not a git repository` 匹配仅用于把 git 自身的错误归类，此例外写入模块文档注释。
- 任何失败不返回空清单、不静默吞错；L1 未命中继续 L2 是「降级到下一级」，不是吞错（结果仍可追溯）。

## 4. git 命令与纯函数签名（AC 2 元信息/清单/diff、AC 7 参数拼装）

所有拼装函数为模块内纯函数，返回 `Vec<String>`，单测直接断言输出（AC 7「function：单测断言拼装」）；执行层统一 `runner.run_spec(&RunSpec { program: "git", args: &as_str_slice(...), cwd: Some(root), timeout: Some(GIT_TIMEOUT), env_overrides: &[] })`。

```rust
const GIT_TIMEOUT: Duration = Duration::from_secs(10);
const PATCH_MAX_BYTES: usize = 1024 * 1024;   // 1 MiB，整提交 patch 上限

fn cat_file_args(hash: &str) -> Vec<String>;            // ["cat-file", "-t", hash]
fn worktree_list_args() -> Vec<String>;                 // ["worktree", "list", "--porcelain"]
fn commit_meta_args(hash: &str) -> Vec<String>;         // ["show", "-s", "--format=%s%n%an%n%aI", hash]
fn parent_ids_args(hash: &str) -> Vec<String>;          // ["rev-list", "--parents", "-n", "1", hash]
fn numstat_args(hash: &str, parent_count: usize) -> Vec<String>;
fn patch_args(hash: &str) -> Vec<String>;

fn parse_commit_meta(stdout: &str) -> (String, String, String);   // title/author/time
fn parse_parent_count(stdout: &str) -> usize;                    // rev-list 首行字段数 - 1
fn parse_numstat_z(stdout: &str) -> Vec<ChangedFile>;             // -z 解析
fn truncate_patch(patch: String) -> String;                       // 上限 + 截断标记
```

- **元信息**：`git show -s --format=%s%n%an%n%aI <hash>`；title 不含换行，三行切分安全；`%aI` 严格 ISO-8601。
- **父数**：`git rev-list --parents -n 1 <hash>`，首行 `hash parent1 [parent2…]`，字段数 − 1 即父数。父数仍需单独取：numstat 清单与 patch 各自独立成命令，参数拼装保持纯函数可断言。
- **numstat 清单**：`git diff --numstat --find-renames -z <base> <hash>`，其中 base：
  - `parent_count == 0`（根提交）：追加 `--root`，base 为空（`--root` 使 diff 对空树）；
  - `parent_count == 1`：base = `{hash}^`；
  - `parent_count >= 2`（merge）：同样 base = `{hash}^`，即对第一父 diff——`diff <merge>^ <merge>` 本就是对第一父的语义，无需 `-m`/`--first-parent`。
  - `-z` 解析：普通条目 `ins\tdel\tnew\0`；rename 条目 `ins\tdel\tnew\0old\0`；`ins`/`del` 为 `-` 时 `binary = true` 且计数置 0。`FileStatus` 由条目形状推出：有 old → Renamed，ins=0 且 del>0 → Deleted，del=0 且 ins>0 → Added，否则 Modified。
- **排序**：解析后按 `path.as_bytes()` 升序稳定排序（AC「按路径字节序排序」与 UI「按新路径排序」同口径；rename 展示旧→新，排序键为新路径）。patch 文本本身不重排——git 输出天然按路径排序（rename 按新路径），与清单口径一致。
- **整提交 patch（AC 3）**：`git show --patch --format= --find-renames --diff-merges=first-parent --root <hash>`：
  - `--format=` 去掉提交元信息，只留 patch；
  - 根提交：`git show` 对根提交默认按 `--root`（对空树）出 diff，显式加 `--root` 固化语义，与 numstat 清单的 base 口径一致；
  - merge：`--diff-merges=first-parent` 强制对第一父出普通双父 diff——**不加会默认输出 combined diff**（`diff --cc`/`@@@`），gpui-kit parser 对 combined diff 直接报错（`parser.rs:185-193`），此参数不可省；
  - 二进制：默认 `--patch` 即输出 `Binary files a/x and b/x differ` 行，**禁传 `--binary` / `--text`**（前者内嵌 base64 内容，后者把二进制当文本吐出）——parser 按 `Binary files ` 前缀置 `binary = true` 并跳过后续行（`parser.rs:272-274`），正合 AC「二进制只保留 Binary files differ 行」；
  - rename：`--find-renames` 使输出含 `rename from/to` 扩展头，parser 据此定 Renamed 状态与旧→新路径（`parser.rs:276-289`）。
- **上限与截断**（`truncate_patch` 纯函数）：
  - 上限 `PATCH_MAX_BYTES = 1 MiB`。理由：64 KiB 是单文件口径；整提交 patch 常规大提交即可达数百 KiB，1 MiB 对本地 git（毫秒级产出）与 UI 内存（源串 + 解析索引同量级）都是宽松余量，又足以挡住 pathological 大提交撑爆虚拟化列表。
  - 截断点回退到最后一个完整行（不切半行、不切多字节序列中间）；若截断点落在 `--- `/`+++ ` 头对之间，回退到该 `--- ` 行之前（不留下悬空头）。
  - 截断后在末尾追加单行标记 `…（patch 已截断）`（不以 `+`/`-`/空格/`@@`/`diff`/`---` 开头）：gpui-kit parser 消费 hunk 时遇到非 `+/−/空格` 行即终止 hunk（`parser.rs:384-392`），标记行随后被当作最后一个文件的扩展头收纳（`parser.rs:296-298`），不报错、不进正文；而截断导致的「hunk 实际行数少于声明数」正是 `DiffParseOptions::truncated_hunks(true)` 所接受的形态，该 hunk 被置 `truncated = true`（`parser.rs:440-455`），UI 据此显示截断标记——读面只需产出这种「切短 hunk + 标记行」的 patch，无需构造额外协议。UI 解析必须带 `truncated_hunks: true`，否则截断 patch 报错。

## 5. CommandRunner 复用与超时（AC 7 复用、AC 2 超时）

- **cwd 注入**：每次调用经 `RunSpec.cwd` 注入当前判定根（L1=台账 worktree、L2=project_root、L3=project_root、diff 各级=已解析根）；参数一律数组（`RunSpec.args`），Windows 下 `SystemRunner::execute` 已设 `CREATE_NO_WINDOW`，无需读面处理。
- **超时现状**：`CommandRunner::run` 不支持超时，但 `run_spec` 支持且生产实现 `SystemRunner` 已实现 `run_spec` 的 timeout 分支（`ports.rs:167`，内部走 `spawn_and_collect` 的 kill+回收路径）。读面一律走 `run_spec`，**不需要为超时扩 trait**。
- **需要的最小扩展（1 处）**：超时目前只体现在 `RunError.message`（`"子进程超时被终止…"`），typed 分类无法不依赖 message 文案。扩展 `ports.rs`：

```rust
pub struct RunError {
    pub message: String,
    pub timed_out: bool,   // 仅 spawn_and_collect 超时分支置 true，其余构造点 false
}
```

`spawn_and_collect` 超时分支置 `true`；读面据此映射 `CommitReadError::Timeout`。既有调用点只需构造处补 `timed_out: false`，无行为变化。
- **10s 对大 patch 足够**：patch 上限 1 MiB（§4）且 git 为本地调用（无网络、无 pager——`show --patch` 输出直接进管道），产出远快于上限读取；统一 10s 常量，不按命令分级。

## 6. 非 UTF-8 lossy 与哈希归一化（AC 2 非 UTF-8 / validate_commit_hash）

- **lossy**：`RunOutput` 的 stdout/stderr 已由 `from_utf8_lossy` 产出（`ports.rs::read_pipe_to_string` / `collect_output`），git 输出中的非 UTF-8 路径与 patch 内容进入 `CommitDetail` / patch 文本时天然是 lossy 字符串——读面不做二次处理、不 panic，lossy 约定由 CommandRunner 一处承载。`truncate_patch` 在行边界截断，不切半个多字节序列（截断后仍过 lossy 语义，无需再转）。
- **哈希归一化**：`read_commit` 入口第一步调既有 `forge_project::git::validate_commit_hash`，非法输入返回 `CommitReadError::HashInvalid`（fail-closed，零 git 调用）；调用方传入的大写/带空白哈希在读面前先 `trim().to_ascii_lowercase()`（与 `resolve_fix_evidence` 同口径），归一化结果回填 `CommitDetail.hash`。

## 7. 后台 Task 边界（实现约束：后台 Task 执行，UI 线程不起 git）

- **读面是同步阻塞 API**：`read_commit` 直接走 `CommandRunner`（阻塞子进程），不引入 async/`smol`/`tokio`——forge-infra 的测试缝是同步 trait，包一层 async 只会增加无意义的执行器依赖。
- **接缝**：forge-ui 用 `cx.background_spawn` 把同步闭包丢进后台线程池，闭包内调用 `read_commit`，返回值经 GPUI 消息回到主线程更新弹窗状态：

```rust
// forge-ui 侧（示意）
let runner = runner.clone();          // Arc<dyn CommandRunner>，由装配层注入
let root = project_root.clone();
let hash = hash.clone();
cx.background_spawn(async move {
    commit_detail::read_commit(runner.as_ref(), &root, ledger_worktree.as_deref(), &hash)
});
```

- 读面不持有 UI 类型、不感知 Task；`Arc<dyn CommandRunner>` 由 forge-ui 装配层提供（与 ledger 读面取 `BugService` 同模式）。同一哈希连点复用在途请求、切换哈希丢弃旧结果是 UI 状态机职责（Goal 3 AC），读面不缓存、每次调用独立执行。

## AC 对齐一览

| Goal 2 AC | 覆盖章节 |
|---|---|
| 工作区根三级解析 + 歧义 typed 错误 | §2、§3 |
| 元信息/变更清单（rename、merge 第一父、--root、字节序） | §4 |
| 整提交 patch 上限 + 截断标记（配 truncated_hunks）、二进制 Binary files differ 行 | §4 |
| 非 UTF-8 lossy | §6 |
| 六类 typed 错误码 | §3 |
| validate_commit_hash 归一化 fail-closed | §6 |
| CommandRunner 复用、纯函数拼装、CREATE_NO_WINDOW | §5、§4 |
