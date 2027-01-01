# studio-commit-detail 设计

```yaml
spec: .forge/specs/studio-commit-detail/spec.md
tiers: ui / internal-api / function
来源产物:
  读面: design/architect-read-face.md（architect）
  界面: design/ui-usage.md（ui-designer）
  测试: design/test-strategy.md（test-master）
用户裁决:
  - 提交哈希保留 pill，不加图标
  - Diff 视图尽量采用 gpui-kit 组件原生能力，Split 模式；仅定制弹窗宽度与容器高度
  - patch 超限整体截断 + 标记，不做按需逐文件加载
```

## 总览

```mermaid
flowchart LR
  P["提交 pill<br/>named_pill Gray · 前 8 位 · tooltip 全哈希"] -->|点击| D["提交详情弹窗<br/>1200 宽 · 四态"]
  D -->|cx.background_spawn| R["read_commit<br/>forge-project::commit_detail"]
  R -->|RunSpec cwd=root| G["git 子进程<br/>CommandRunner"]
  G --> C["CommitDetail<br/>meta + files + patch"]
  C -->|DiffFile::parse truncated_hunks| K["gpui-kit Diff<br/>Split · 文件头零覆写"]
```

## 用户旅程

1. 在 spec 详情 AC 证据行或 bug 卡浮层看到提交 pill（前 8 位，悬停显全哈希）
2. 点击 → 弹窗弹出，先显骨架屏，标题区随后显示完整哈希/标题/作者/时间
3. 内容区是多文件 diff 视图，文件头默认全部收起；点文件头的折叠按钮展开左右两栏
4. 找不到提交 / 读取失败 / 空提交 各有可区分文案，不以空白或空态冒充

## Goal 1 · 提交 pill 与证据行/台账接入

来源：ui-usage.md §1。

| AC | 设计 |
|---|---|
| AC1 证据行 pill 可点击、前 8 位、tooltip | `named_pill(Gray)` 等宽 11px 形态不变，外包 `Button::xsmall().ghost()`；tooltip 用 gpui-kit `Tooltip::new(full_hash)`（integration_page.rs:519 同款）；文本 `&commit[..8]` |
| AC2 bug 卡浮层同组件同行为 | `common/dialogs.rs::bug_meta_rows` 的「提交哈希」由 `DetailValue::Text` 改 `DetailValue::LinkPill`（dialogs.rs:619 既有变体），回调同发「打开提交详情」 |
| AC3 无 commit_hash 无 pill | 保留现状 `filter(|c| !c.is_empty())`，不渲染 |
| AC4 两条 lint | 共用函数 `commit_pill(id, cx, full_hash)` 落 `common/widgets/tag.rs`，回调参数注入、common/ 不接页面类型；读面类型只经 crate 根 `pub use` |

证据行元素 id 不变：`sd-ev-commit-{row_key}`（spec_detail/evidence.rs:266 换调）。

## Goal 2 · 提交读面

来源：architect-read-face.md §1-7。

### 落位与类型

新模块 `crates/forge-project/src/commit_detail.rs`，经 `lib.rs` re-export：

```rust
pub use commit_detail::{read_commit, ChangedFile, CommitDetail, CommitReadError, FileStatus};

pub struct CommitDetail { hash, title, author, time, files: Vec<ChangedFile>, patch: String }
pub enum   FileStatus   { Added, Modified, Deleted, Renamed }
pub struct ChangedFile  { status, old_path: Option<String>, path, additions, deletions, binary }
pub enum   CommitReadError { HashInvalid, HashNotFound, NotGitDir, GitUnavailable, GitFailed, Timeout, AmbiguousRoot }

pub fn read_commit(runner: &dyn CommandRunner, project_root: &Path, ledger_worktree: Option<&str>, hash: &str)
    -> Result<CommitDetail, CommitReadError>;
```

### 工作区根三级解析（AC1）

```mermaid
flowchart TD
  L1["L1 台账 worktree<br/>cat-file -t"] -->|命中| R[返回该根]
  L1 -->|未命中/非仓库| L2["L2 项目根 worktree list --porcelain<br/>筛 head == hash"]
  L2 -->|恰 1 条| R
  L2 -->|≥ 2 条| E[AmbiguousRoot]
  L2 -->|0 条| L3["L3 项目根<br/>cat-file -t"]
  L3 -->|命中| R
  L3 -->|未命中| NF[HashNotFound]
```

命中判定唯一调用 `git cat-file -t <hash>`，stdout 为 `commit` 即命中。L2 复用既有 `parse_worktree_porcelain`。每级的 git 不可用/超时直接上抛，不降级。

### typed 错误码（AC5）

| 变体 | 错误码 |
|---|---|
| HashInvalid | `ERR_BUG_COMMIT_HASH_INVALID`（复用既有） |
| HashNotFound | `ERR_COMMIT_HASH_NOT_FOUND` |
| NotGitDir | `ERR_COMMIT_NOT_GIT_DIR` |
| GitUnavailable | `ERR_COMMIT_GIT_UNAVAILABLE` |
| GitFailed | `ERR_COMMIT_GIT_FAILED`（stderr 原文透出） |
| Timeout | `ERR_COMMIT_TIMEOUT` |
| AmbiguousRoot | `ERR_COMMIT_ROOT_AMBIGUOUS` |

分类：`RunError` spawn 失败 → GitUnavailable；`timed_out` → Timeout；非零退出且 stderr 含 `not a git repository` → NotGitDir（唯一外部字符串分类点，写入模块文档注释）；其余非零 → GitFailed。

### git 命令与纯函数（AC2 / AC3 / AC7）

```rust
const GIT_TIMEOUT: Duration = Duration::from_secs(10);
const PATCH_MAX_BYTES: usize = 1024 * 1024;

fn cat_file_args(hash) -> ["cat-file", "-t", hash]
fn worktree_list_args() -> ["worktree", "list", "--porcelain"]
fn commit_meta_args(hash) -> ["show", "-s", "--format=%s%n%an%n%aI", hash]
fn parent_ids_args(hash) -> ["rev-list", "--parents", "-n", "1", hash]
fn numstat_args(hash, parent_count) // diff --numstat --find-renames -z <base> <hash>；根提交加 --root
fn patch_args(hash) // show --patch --format= --find-renames --diff-merges=first-parent --root <hash>
fn truncate_patch(patch: String) -> String
```

- numstat 的 base：根提交 `--root`；单父与 merge 均 `{hash}^`（`diff <merge>^ <merge>` 天然是第一父语义）。`-z` 解析：`ins\tdel\tnew\0`，rename 多一 `old\0`；计数 `-` 即 binary。清单解析后按 `path.as_bytes()` 稳定排序。
- patch 的 `--diff-merges=first-parent` **不可省**：省略则 merge 输出 combined diff（`@@@`），gpui-kit parser 直接报错（parser.rs:185-193）。**禁传 `--binary` / `--text`**，二进制走默认 `Binary files a/x and b/x differ` 行。
- `truncate_patch`：上限 1 MiB，截断点回退到最后完整行、不留悬空 `--- /+++` 头对；末尾追加单行 `…（patch 已截断）`。截短 hunk + 标记行正是 `DiffParseOptions::truncated_hunks(true)` 接受的形态（parser.rs:440-455），无需额外协议。

### CommandRunner 复用与超时（AC7）

- 全部调用走 `runner.run_spec(&RunSpec { program: "git", args, cwd: Some(root), timeout: Some(GIT_TIMEOUT), .. })`；`SystemRunner` 已实现超时分支与 `CREATE_NO_WINDOW`，不扩 trait。
- 唯一最小扩展：`forge-infra/src/ports.rs` 的 `RunError` 加 `pub timed_out: bool`（仅 `spawn_and_collect` 超时分支置 true），读面据此映射 Timeout。

### lossy 与归一化（AC4 / AC6）

- 非 UTF-8：`RunOutput` 已 `from_utf8_lossy`，读面零二次处理；`truncate_patch` 行边界截断不切多字节序列。
- 哈希：入口 `trim().to_ascii_lowercase()` 后调既有 `validate_commit_hash`，非法 → HashInvalid（零 git 调用）。

### 后台 Task 边界（实现约束）

读面是同步阻塞 API，不引入 async；forge-ui 用 `cx.background_spawn(async move { read_commit(...) })` 接入，`Arc<dyn CommandRunner>` 由装配层注入。在途复用/不回填归 UI 状态机，读面不缓存。

## Goal 3 · 提交详情弹窗

来源：ui-usage.md §2-6、§8。

```mermaid
stateDiagram-v2
  [*] --> Loading : 点击 pill
  Loading --> Loaded : 读面返回（generation 匹配）<br/>set_all_files_collapsed
  Loading --> CommitNotFound : HashNotFound
  Loading --> ReadFailed : 其余 typed 错误
  Loaded --> Loaded : collapse-file 展开/收起
  ReadFailed --> Loading : 点「请重试」
```

| AC | 设计 |
|---|---|
| AC1 标题区 | 主标题 = 提交标题（截断 + tooltip）；meta kv 行：`cd-hash`（等宽 + 复制按钮）· `cd-author` · `cd-time` |
| AC2 多文件 diff 视图 | 内容区 = `Diff::new(&Entity<DiffState>)`，`DiffState::new(files).with_mode(Split)`；文件头**零覆写**用组件默认 `file_header_bar`（mod.rs:1517）：折叠按钮 → 路径（R 显 `旧 → 新`）→ `+N −N` → 组件 i18n 状态字（增/删/重命名/复制显，修改不显）；文件序由 git 输出天然按路径 |
| AC3 虚拟化滚动 | 组件自有虚拟化列表，无应用侧「展开更多」 |
| AC4 空态 | `cd-empty`「该提交没有变更文件」，不渲染 Diff |
| AC5 折叠 | 组件原生 `collapse-file`，经 `within(("diff-file", ix))` 定位；Loaded 后一次 `set_all_files_collapsed(true)`；行号/语法高亮/红绿高亮/`@@` 头/`split_ratio 0.5` 全遵组件默认 |
| AC6 二进制 | 展开后组件默认 notice（`Diff.BinaryChanges`），无 diff 行 |
| AC7 截断标记 | 组件默认截断呈现，零定制 |
| AC8 找不到 | `cd-not-found`「当前工作区找不到该提交 {前8位}」 |
| AC9 读取失败 | `cd-retry`「读取失败，请重试」，「请重试」可点重发 |
| AC10 加载与去重 | `cd-skeleton` 骨架屏 ×5；状态机持 `current_hash` + `generation`：同哈希 Loading 中忽略，异哈希 generation+1，回流结果 generation 不等即丢弃 |

**容器口径（唯二定制）**：弹窗宽 1200（与 doc_sequence_dialog 同宽，`max_w 94vw`）；Diff 容器高 `min(640px, viewport.h × 0.8 − 190).max(120px)`。

**UI 解析约束**：`DiffFile::parse_with(DiffParseOptions::default().truncated_hunks(true))`，否则截断 patch 报错。

## 实现约束汇总（不入 AC）

1. 读取在后台 Task 执行，UI 线程不起 git 子进程
2. UI 解析 patch 必须带 `truncated_hunks: true`
3. patch 命令 `--diff-merges=first-parent` 不可省；禁 `--binary` / `--text`
4. `RunError.timed_out` 是本 spec 唯一跨 crate 改动
5. Diff 视图零覆写：不自绘文件头、不改 notice、不调 split_ratio/高亮开关

## 改动范围（文件级触点）

| 文件 | 动作 | 来源 |
|---|---|---|
| `crates/forge-project/src/commit_detail.rs` | 新建 | architect §1 |
| `crates/forge-project/src/lib.rs` | 加 re-export | architect §1 |
| `crates/forge-project/tests/commit_reader.rs` | 新建集成测试 | test-strategy §2 |
| `crates/forge-infra/src/ports.rs` | `RunError.timed_out` | architect §5 |
| `crates/forge-ui/src/common/widgets/tag.rs` | 加 `commit_pill` | ui-usage §1 |
| `crates/forge-ui/src/pages/spec_detail/evidence.rs` | :266 换调 `commit_pill` | ui-usage §1 |
| `crates/forge-ui/src/common/dialogs.rs` | bug_meta_rows:1641 改 LinkPill；新弹窗装配 | ui-usage §1-2 |
| `crates/forge-ui/tests/visual/scenarios/commit_detail.rs` + `mod.rs` | 新建走查场景 | test-strategy §3 |

复用核销：`validate_commit_hash`、`parse_worktree_porcelain`、`CommandRunner::run_spec`、`named_pill`、`DetailValue::LinkPill`、gpui-kit `Diff`/`DiffState`/`Tooltip`/`Skeleton` 均复用，无新依赖边。

## 走查元素 id（以 ui-usage.md §7 为准）

| id / 锚 | AC |
|---|---|
| `sd-ev-commit-{row_key}` · `sd-ev-lbl-task-{row_key}` | G1-AC1 / AC3 |
| `bug-commit-pill` | G1-AC2 |
| `cd-dialog` · `cd-hash` · `cd-title` · `cd-author` · `cd-time` | G3-AC1 |
| `cd-diff` + `within(("diff-file", ix))` 路径/统计/状态字 | G3-AC2 |
| `cd-diff` 滚到底末尾文件头 | G3-AC3 |
| `cd-empty` | G3-AC4 |
| `("diff-file", ix)` → `collapse-file`；展开后 `("old", 0)` / `("new", 0)` 的 `source` | G3-AC5 |
| 二进制行展开后 notice 在场、`source` 无命中 | G3-AC6 |
| patch 尾标记行文本 | G3-AC7 |
| `cd-not-found` | G3-AC8 |
| `cd-retry` | G3-AC9 |
| `cd-skeleton` | G3-AC10 |

## 测试策略

来源：test-strategy.md。

| 层 | 覆盖 AC | 形态 |
|---|---|---|
| function | G2-AC7 | 7 个拼装纯函数逐字 `Vec<String>` 断言 + `root_never_in_args` pin |
| internal-api | G2-AC1-6 | 临时 git 仓库夹具 8 种形态（普通/rename/merge/根提交/二进制/超限 patch/非 UTF-8/三级 worktree+歧义）；git 缺失输出 `SKIP-MARKER: git-not-found` 单行，无标记的 skip 评审拒收 |
| ui | G1-AC1-3、G3-AC1-10 | 12 场景约 15 张截图，落 `visual/scenarios/commit_detail.rs`；否定判据一律 try_find + 相邻在场 |

关键断言：截断 patch 为双向断言——`parse_with(truncated_hunks(true))` 成功且 `has_truncated_hunks()` 可识别，严格 `parse` 必须失败。质量门 `cargo gate --changed` 看 `GATE RESULT: PASSED`；走查 `--profile walkthrough -- --run`。

## 未决项

无。
