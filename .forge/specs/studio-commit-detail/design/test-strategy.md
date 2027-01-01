# studio-commit-detail 测试策略（设计阶段）

依据：spec.md（Goal1 AC1-4 / Goal2 AC1-7 / Goal3 AC1-10，共 21 条编号 AC）、`docs/conventions/quality-gate.md`、`docs/conventions/coding.md#test-deps`、`crates/forge-ui/tests/AGENTS.md`、gpui-kit `component/src/diff/parser.rs`（`DiffFile::parse` + `DiffParseOptions::truncated_hunks`）。

## 0. 分层总览与替身位置

| 层 | 被测面 | 替身位置 |
|---|---|---|
| function（单元） | Goal2 AC7 参数拼装纯函数 | 无替身——纯函数无依赖 |
| internal-api（集成） | Goal2 AC1-6 提交读面 | git 为进程外依赖，走真实 git 子进程 + 临时仓库夹具；CommandRunner 以 trait/构造参数注入测试进程（沿 forge-infra worktree_support 的 TestGitRunner 模式）；测试配置只进测试组合根，正式装配零测试痕迹 |
| ui（走查 e2e，进程内黑盒） | Goal1 AC1-3、Goal3 AC1-10 | 真实 GPUI 窗口 + 真实装配链；git 侧用真实临时仓库造数（同 internal-api 夹具），无进程内替身；数据写入只经 service（coding.md#test-deps） |

编码纪律对齐：typed 错误码断言（不按 message 匹配）、外部输入 fail-closed、假绿防线（每场景至少一条可红断言）。

## 1. function 层：参数拼装与截断纯函数单测清单（Goal2 AC7）

签名以 [architect-read-face.md](architect-read-face.md) §4 为准：7 个独立纯函数，均返回 `Vec<String>`（`truncate_patch` 除外），断言方式为**逐字相等**。root 不进任何参数向量——执行层统一经 `RunSpec.cwd` 注入（`root_never_in_args` pin 覆盖全部用例）：

| 用例名 | 函数 / 输入 | 断言 |
|---|---|---|
| `cat_file_args_exact` | `cat_file_args(hash)` | 精确等于 `["cat-file", "-t", hash]` |
| `worktree_list_args_exact` | `worktree_list_args()` | 精确等于 `["worktree", "list", "--porcelain"]` |
| `commit_meta_args_exact` | `commit_meta_args(hash)` | 精确等于 `["show", "-s", "--format=%s%n%an%n%aI", hash]` |
| `parent_ids_args_exact` | `parent_ids_args(hash)` | 精确等于 `["rev-list", "--parents", "-n", "1", hash]` |
| `numstat_args_normal` | `numstat_args(hash, 1)` | 精确等于 `["diff", "--numstat", "--find-renames", "-z", "{hash}^", hash]` |
| `numstat_args_root_commit` | `numstat_args(hash, 0)` | 含 `--root`、base 为空：`["diff", "--numstat", "--find-renames", "-z", "--root", hash]` |
| `numstat_args_merge` | `numstat_args(hash, 2)` | 与普通形态一致（base=`{hash}^` 即第一父语义），**断言不含** `-m` / `--first-parent` |
| `patch_args_exact` | `patch_args(hash)` | 精确等于 `["show", "--patch", "--format=", "--find-renames", "--diff-merges=first-parent", "--root", hash]`——`--diff-merges=first-parent`（防 combined diff）与 `--root` 各自单独 pin（可红：删参即红） |
| `patch_args_no_binary_flag` | `patch_args` 全输入共享断言 | 参数不含 `--binary` / `--text`（防二进制内容外泄，可红） |
| `truncate_patch_within_limit` | ≤1 MiB 文本 | 原样返回，无标记 |
| `truncate_patch_cut_at_line_boundary` | 超限文本 | 长度 ≤ 上限；末尾为完整行 + 标记行 `…（patch 已截断）`；断言不切半行、不落 `--- `/`+++ ` 头对之间（悬空头样本） |
| `root_never_in_args` | 全部拼装用例共享断言 | 工作区根路径不出现在任何参数向量中（cwd 注入职责的 pin） |

纯函数不测 git 行为、不测错误分支——错误归集成层；解析类纯函数（`parse_commit_meta` / `parse_parent_count` / `parse_numstat_z`）随集成层行为用例一并覆盖，不单设本清单。

## 2. internal-api 层：集成测试夹具与用例（Goal2 AC1-6）

### 2.1 临时 git 仓库夹具（沿 `crates/forge-infra/tests/worktree_support/mod.rs` 模式）

`TempRepo`：`tempfile::tempdir()` + 空 gitconfig 隔离全局配置 + `-c init.defaultBranch=main -c core.autocrlf=false init` + 固定 user.name/email；`run_git` 断言 code==0。各仓库形态：

| 形态 | 构造步骤 |
|---|---|
| 普通提交 | 写 2-3 个文本文件 → 两次 `commit_all`，记录第二次哈希；另备一个大清单提交（多文件，供 G3-AC3 虚拟化滚动取材） |
| rename | commit A 加 `old.txt` → `git mv old.txt new.txt` → commit B（配置 `diff.renames=true` 或参数 -M，与实现一致） |
| merge | 开分支 b1、b2 各改一行 → 回主干 `git merge --no-ff b1 -m merge`，记录 merge 哈希 |
| 根提交 | `init` 后首次 `commit_all` 的哈希（读面按 --root 语义取 diff） |
| 二进制 | 写含 `\x00\xff` 的字节文件 → commit；另备一个空提交 `git commit --allow-empty`（供 Goal3 空态，同夹具） |
| 超限 patch | 单提交批量改写大量行（如生成 2 万行变更的文本文件一次 commit），使 patch 文本超过读面上限 → 触发截断路径；与二进制形态同仓共存（超限 patch 内含二进制文件头，供 G2-AC3 与 G3-AC7/AC6 取材） |
| 非 UTF-8 路径 | `git hash-object -w` 写入非 UTF-8 字节文件，`git update-index --add --cacheinfo 100644,<blob>,<escaped-非UTF8路径>` 入索引后 `git commit`；用 `git ls-files -z` 核验路径字节在场（Windows 下路径字节经转义形式落地，注意命令行编码） |
| 工作区根三级解析 | 主仓 + `git worktree add` 两个链接 worktree，目标提交只在其中一个链接 worktree 可达；再备「两个链接 worktree 都含该提交」的歧义形态 |

### 2.2 用例与断言（按 AC）

**AC1 工作区根解析顺序**：
- `resolve_prefers_ledger_worktree_column`：台账 worktree 列命中 → 用该根，不查 worktree list（可经记录的 runner 调用序列 pin）。
- `resolve_falls_back_to_worktree_list_hit`：台账列空 → 项目根 `git worktree list` 命中链接 worktree 中的提交 → 返回该根。
- `resolve_falls_back_to_project_root`：仅项目根含该提交 → 用项目根。
- `resolve_ambiguous_returns_typed_error`：双候选 → `AmbiguousCommit`（typed 码断言）。

**AC2 元数据与变更文件清单**：
- `commit_meta_returns_title_author_time`：标题/作者/时间与夹具配置一致。
- `file_list_items_carry_path_status_adds_deletes`：每项路径、状态、增删行数正确（含一次多文件提交）。
- `file_list_rename_is_old_new_pair`：rename 形态返回旧→新路径对。
- `file_list_merge_uses_first_parent`：merge 哈希清单 = 对第一父的 diff。
- `file_list_root_commit_root_semantics`：根提交清单非空且与已知文件集相等。
- `file_list_sorted_by_path_bytes`：清单顺序 = 路径字节序（含大小写/下划线字节序敏感样本，如 `B.txt` vs `a.txt`）。

**AC3 整提交 unified patch**：
- `patch_returns_unified_text_all_files`：多文件提交返回覆盖全部变更文件的 unified patch 文本，含各文件的 `diff --git` 头与期望 hunk 内容片段。
- `patch_binary_keeps_differ_line_only`：含二进制文件的提交 → 二进制文件只保留 `Binary files differ` 行，断言结果不含二进制原始字节；且整段 patch 可被 `DiffFile::parse`（gpui-kit `component/src/diff/parser.rs`）成功解析。
- `patch_truncates_with_marker_parseable`：超限 patch 夹具 → 返回文本以截断标记收尾，长度 ≤ 上限；截断文本经 `DiffFile::parse_with(DiffParseOptions::default().truncated_hunks(true))` 解析成功，`has_truncated_hunks()` 可识别（末尾不完整 hunk 不使 parse 失败）；同时 `DiffFile::parse`（严格模式）对同一文本应失败——双向断言 pin 截断语义，防止实现伪造空截断标记。

**AC4 非 UTF-8 不 panic**：
- `non_utf8_path_lossy_no_panic`：非 UTF-8 路径夹具 → Ok 返回，路径为 lossy 呈现（`from_utf8_lossy` 语义），断言不含 panic（测试自然失败即红）。

**AC5 六类错误码负例各一条**：

| 用例 | 造法 | 断言 |
|---|---|---|
| `err_hash_not_found` | 随机合法 40 位哈希 | typed 码 = 哈希不存在，非空清单不出现 |
| `err_not_git_dir` | 纯 tempdir（无 .git） | typed 码 = 非 git 目录 |
| `err_git_unavailable` | 注入 runner 以不存在的程序名调 git | typed 码 = git 不可用（走注入缝，不碰 PATH） |
| `err_nonzero_exit_carries_stderr` | 写坏 `.git/HEAD` 使 git 非零退出 | typed 码 = 非零退出，错误携带 stderr 原文片段 |
| `err_timeout` | 注入 runner 设极短超时（或超时注入参数） | typed 码 = 超时 |
| `err_ambiguous_candidates` | 双 worktree 歧义夹具 | typed 码 = 候选歧义 |

六条共享断言：不吞错、不返回空清单顶替错误。

**AC6 哈希归一化与 fail-closed**（口径以 architect §6 为准：入口先 `trim().to_ascii_lowercase()` 再 `validate_commit_hash`）：
- `invalid_hash_rejected_fail_closed`——短哈希、非 hex、空白后为空三组输入被 typed 拒（`HashInvalid`），零 git 调用（runner 调用记录为空可 pin）；大写不再属拒绝组（归一化接受）。
- `uppercase_hash_normalized_and_resolved`——大写 40 位哈希 → 归一化命中，`CommitDetail.hash` 回填小写 40 位；trim 带空白输入同口径命中。

### 2.3 git 缺失 skip 的可识别标记

夹具 setup 首步探针 `git --version`；启动失败时：

```rust
println!("SKIP-MARKER: git-not-found — commit-reader integration case skipped, not exercised");
return;
```

约定：标记常量 `SKIP-MARKER: git-not-found` 单独一行输出，结算 notes 必须引用该标记证明覆盖让位原因；不打印标记的 skip 视为静默通过，评审拒收。

## 3. ui 层：走查场景清单（Goal1 AC1-3、Goal3 AC1-10）

新场景文件 `crates/forge-ui/tests/visual/scenarios/commit_detail.rs`，入 `mod.rs` 清单。弹窗内容区为 gpui-kit `component::diff::Diff` 组件 Split 模式（多文件共享一个虚拟化列表），文件头、折叠按钮、统计、状态字、二进制提示、截断呈现全部走组件原生渲染（零覆写），断言锚优先取组件原生命名空间元素。元素 id 约定（以 [ui-usage.md](ui-usage.md) §7 为准）：自绘元素证据行 pill `sd-ev-commit-{row_key}`、bug 卡 pill `bug-commit-pill`、弹窗 `cd-dialog`（内容锚 `cd-hash` / `cd-title` / `cd-author` / `cd-time`、diff 区 `cd-diff`、空态 `cd-empty`、找不到 `cd-not-found`、读取失败 `cd-retry`、骨架屏 `cd-skeleton`）；组件原生元素折叠按钮 `collapse-file` 经 `("diff-file", index)` 命名空间定位（写法参考 gpui-kit `crates/kit/tests/integration/diff.rs`：`window.find(...).within(("diff-file", 1usize)).click("collapse-file")`）。

### 3.1 前置数据造法

- **工作区外的真实哈希**：场景 setup 内用 2.1 同款 git 夹具在系统临时目录建仓并提交，取真实 40 位哈希——该仓库不在当前工作区根下 → 解析必然失败 → 驱动 AC8 文案。git 缺失时场景输出 2.3 同款 SKIP-MARKER 并跳过（记入 index.md）。
- **无 commit_hash 的结算**：走查场景经 service 写入一条 `BugOutcome::Unresolved`（或 Closed）结算的 bug 卡——只经 service（coding.md#test-deps），不碰 db；其证据/元信息行无 pill。
- 带哈希结算：经 service 写入 `Fixed` 结算（commit_hash 取走查临时仓真实哈希）；临时仓同时含 rename/二进制/空提交/超限 patch 形态（同 2.1 夹具），供 Goal3 各场景取材。
- 读失败形态：临时仓建好后取哈希、再破坏 `.git/objects`（或删除仓库目录）→ 通用读取失败文案。

### 3.2 场景清单

| # | 场景名 | 前置 | Act → 断言锚点 | 截图 |
|---|---|---|---|---|
| 1 | `evidence_pill_clickable` | 带哈希结算证据行 | ExpectState：pill（`sd-ev-commit-{row_key}`）在场、文本 = 完整哈希前 8 位；tooltip 形态在场；`click` pill → `cd-dialog` 在场，`cd-hash`（完整哈希）/ `cd-title` / `cd-author` / `cd-time` 在场 | 2（弹窗开前/后） |
| 2 | `bug_card_pill_same_behavior` | bug 卡浮层元信息行 | `bug-commit-pill` 在场，点击行为同场景 1（`cd-dialog` 开启） | 1 |
| 3 | `no_commit_hash_no_pill` | 无 commit_hash 结算 | ExpectState：`try_find(id("sd-ev-commit-{row_key}")).is_none()` 且相邻证据元素在场（防假绿锚） | 1 |
| 4 | `dialog_split_file_headers` | rename/多状态提交哈希 | 内容区为 Diff 组件 Split 模式多文件视图；文件头为组件默认渲染：路径（rename 显示 旧 → 新）+ 增删统计 + 组件状态字（新增/删除/重命名文件显状态字、修改文件不显——两行对照断言）；文件头顺序 = 路径字节序（构造大小写敏感样本对） | 1 |
| 5 | `dialog_virtualized_scroll_bottom` | 大清单提交哈希 | 滚动到底部 → `settle_when` 后末尾文件头在场可见（虚拟化不吞尾文件头） | 1 |
| 6 | `dialog_empty_file_list` | `--allow-empty` 提交 | 空态文案「该提交没有变更文件」（`cd-empty`）在场 | 1 |
| 7 | `file_header_native_collapse_expand` | 文本文件提交哈希 | 初始收起（展开区 `try_find` 无命中）；经 `("diff-file", index)` 命名空间 `click("collapse-file")` → Split 左右双栏展开、带行号（旧/新行号列在场）与语法高亮染色；再点 `collapse-file` 收起 → 展开区再次无命中 | 3（收起/展开/收起） |
| 8 | `binary_native_prompt` | 含二进制文件的提交 | 点该文件头 `collapse-file` 展开 → 组件默认二进制提示在场，且展开区内无 diff 行（`try_find` 行号列无命中） | 1 |
| 9 | `patch_native_truncation_marker` | 超限 patch 提交哈希 | 组件默认截断呈现锚在场可见（以组件实际渲染元素为准，实现落地时 pin 其命名空间/id）；文本断言与场景 6 空态文案可区分 | 1 |
| 10 | `hash_not_in_workspace_copy` | 工作区外真实哈希（3.1） | 文案「当前工作区找不到该提交 <短哈希>」（`cd-not-found`）在场，短哈希 = 前 8 位 | 1 |
| 11 | `read_failure_generic_copy` | 破坏 objects 的仓 | 文案「读取失败，请重试」（`cd-retry`）在场，且与场景 6/10 的文案可区分（断言三段文案互不为对方子串） | 1 |
| 12 | `loading_skeleton_and_dedupe` | 带哈希结算 | 连点同哈希：骨架屏（`cd-skeleton`）在场后收敛为结果，断言只一次弹窗内容源（在途复用经页面状态断言）；切哈希后断言旧标题未回填（settle_when 读真实状态） | 1 |

截图合计约 15 张（场景 7 含收起/展开/收起 3 张）；每场景 ≥1 条可红断言（AGENTS.md 防假绿表）。组件原生元素（collapse-file、状态字、二进制提示、截断标记）为 gpui-kit `component::diff::Diff` 默认渲染，断言锚零覆写、直接查组件命名空间。

### 3.3 否定判据 try_find 写法

- Goal1 AC3：`ExpectState` 步内 `assert!(page.try_find(id("sd-ev-commit-{row_key}")).is_none(), "无 commit_hash 结算不得渲染 pill")` + 相邻证据元素 `try_find` 必须命中。
- Goal3 AC5 默认收起：初始态 `assert!(try_find(展开双栏容器).is_none())`，点 `collapse-file` 后转命中，再点复归无命中——否定+肯定成对出现，防按钮无绑定假绿。
- Goal3 AC6 二进制无 diff 行：展开后 `assert!(try_find(行号列).is_none())`（否定锚为行号列，不再断言 caret 无命中——折叠按钮是组件原生渲染，一律在场）。

## 4. 结算门证据形态

| 卡类型 | 提交证据 |
|---|---|
| function 单测卡 | 用例清单 + `cargo test -p <crate> commit_git_args` 全绿输出末段（crate 以实现落位为准） |
| internal-api 集成卡 | 用例清单 + `cargo test -p <reader-crate> --test commit_reader -- --nocapture` 输出；若含 skip，notes 引用 `SKIP-MARKER: git-not-found` 原文行 |
| ui 走查卡 | `FORGE_VISUAL_OUT`（绝对路径）下各场景目录 PNG + `index.md` 全场景列表 + 每条 AC 对应断言点对照 |

质量门 run-once 命令（不改码，收尾一次）：

```text
cargo gate --changed          # 只看末行 GATE RESULT: PASSED
cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run
# 单点验证用 FORGE_VISUAL_ONLY=<场景名>；最终取证加 --release
```

run-once、禁 `--watch`；红时按 quality-gate.md「只复跑汇总列出的失败项」执行。

## 5. 覆盖矩阵（AC × 层）

| AC | 层 / 用例 |
|---|---|
| G1-AC1 证据行 pill 前 8 位 + tooltip | ui：场景 1 |
| G1-AC2 bug 卡 pill 同行为 | ui：场景 2 |
| G1-AC3 无 commit_hash 无 pill | ui：场景 3（try_find 否定 + 相邻在场） |
| G1-AC4 pill 落位两条 lint 门 | 质量门：`cargo gate --changed`（forge-ui-page-no-cross-import / forge-ui-no-kernel-internal-path） |
| G2-AC1 工作区根解析三级 + 歧义 | 集成：2.2 AC1 四条 |
| G2-AC2 元数据 + 变更清单六断言 | 集成：2.2 AC2 六条 |
| G2-AC3 整提交 unified patch / 二进制 differ 行 / 截断标记 | 集成：2.2 AC3 三条（截断文本须过 `DiffFile::parse_with(truncated_hunks)` 可识别、严格 `parse` 失败的双向断言） |
| G2-AC4 非 UTF-8 lossy 不 panic | 集成：`non_utf8_path_lossy_no_panic` |
| G2-AC5 六类错误码 | 集成：2.2 AC5 六条负例 |
| G2-AC6 哈希归一化 + fail-closed | 集成：`invalid_hash_rejected_fail_closed` + `uppercase_hash_normalized_and_resolved`（归一化口径以 architect §6 为准） |
| G2-AC7 CommandRunner 复用 + 参数纯函数 | function：第 1 节十二条（7 个拼装/截断纯函数，含 `root_never_in_args` pin cwd 注入）；CommandRunner 装配事实由集成层 runner 调用记录佐证 |
| G3-AC1 弹窗完整哈希/标题/作者/时间 | ui：场景 1 |
| G3-AC2 Split 多文件 diff 视图 + 组件默认文件头（路径/统计/状态字，修改不显）+ 字节序 | ui：场景 4 |
| G3-AC3 虚拟化滚动到底末尾文件头可见 | ui：场景 5 |
| G3-AC4 空态文案 | ui：场景 6 |
| G3-AC5 原生 collapse-file 展开/收起（("diff-file", index) 命名空间，默认收起，双栏行号+高亮） | ui：场景 7 |
| G3-AC6 二进制展开后组件默认提示、无 diff 行 | ui：场景 8 |
| G3-AC7 组件默认截断标记可见 | ui：场景 9（截断语义的根由集成层 AC3 用例 pin） |
| G3-AC8 找不到提交文案（工作区外真实哈希） | ui：场景 10 |
| G3-AC9 读取失败通用文案可区分 | ui：场景 11 |
| G3-AC10 骨架屏 + 在途复用 + 不回填 | ui：场景 12 |

无覆盖 AC：无。两条实现约束（后台 Task、UI 线程不起 git 子进程）不入 AC，由 code review / 集成层 runner 调用记录间接佐证，不单设测试层。原「展开更多」窗口化口径已随 spec 变更移除，其覆盖位由 G3-AC3 虚拟化滚动替代。
