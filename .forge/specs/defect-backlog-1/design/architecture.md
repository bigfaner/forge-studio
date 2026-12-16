# 缺陷清偿（一）架构设计

> 承接 `defect-backlog-1/spec.md`（13 条缺陷，4 Goals）。本文只写结论与必要上下文；对外 CLI 行为契约见同目录 `api-usage.md`。全程不改源码，以下签名与算法为实现蓝图。裁决事项见 §6 已裁决记录。

## 0. 影响面总览

```mermaid
flowchart LR
  subgraph G1[Goal #1 安装卸载]
    render[install/render.rs] --> expert[install/expert.rs]
    host[install/host.rs] --> expert
    manifest[install/manifest.rs 新增] --> block[install/block.rs]
    manifest --> skill[install/skill.rs]
    manifest --> mcpjson[install/mcpjson.rs]
    manifest --> perms[install/permissions.rs]
    mod[install/mod.rs] --> manifest
  end
  subgraph G2[Goal #2 worktree]
    paths[infra/worktree/paths.rs] --> cliwt[cli/worktree/mod.rs]
    decision[infra/worktree/decision.rs] --> co[checkout.rs] & cr[create.rs]
    completions[cli/completions.rs]
  end
  subgraph G3[Goal #3 子进程]
    ports[infra/ports.rs]
  end
  subgraph G4[Goal #4 开库清扫]
    fh[infra/forge_home] --> mcpdb[mcp/db.rs]
    fh --> specsvc[spec/service.rs]
    dbo[db/open.rs]
  end
```

- 依赖方向不变：cli → infra → db；`forge-db` 仍零路径逻辑（Goal #4 的路径派生全部落在 `forge-infra::forge_home`）。
- 全部改动不新增 crate、不新增外部依赖（Goal #3 的有界 join 用 `std::sync::mpsc` 实现）。

## 1. Goal #1：安装与卸载

### 1.1 frontmatter 闭合与块标量解析（`1bf68162`、`171d4cba`）

`render.rs` 内重写 `parse_expert_frontmatter`（签名不变，`render.rs:122`），拆成**两阶段**：先扫描定界，再解析字段。

**阶段一：定界扫描**（新私有函数 `scan_frontmatter_bounds(source) -> Result<(usize /*闭合行尾偏移*/, &str /*body*/), RenderError::MalformedFrontmatter>`）：

- 首行：`source` 以 `"---"` 开头，其后必须紧跟 `\n` 或 `\r\n`；其余形态（`---abc` 等）→ `MalformedFrontmatter`。
- 从第二行起逐行扫描，行 = 到下一个 `\n` 或 EOF，比较前剥尾部 `\r`（CRLF 兼容）。
- 两个状态：
  - `Idle`：普通行。
  - `InBlockScalar { pending: bool }`：进入条件为普通行匹配块标量指示——形如 `键名: |` / `键名: >`（允许尾缀 `-` / `+` chomping 指示与行尾空白，正则口径 `^[^:]+:\s*[|>][+-]?\s*$`）；`pending` 表示缩进尚未由首个非空行确定。
- 行分类（`Idle` 态）：
  - 行剥 `\r` 后**恰好等于 `---`** → 闭合定界符命中：`body` 取该行行尾之后的原始字节（含原样换行，正文中后续 `---` 分割线不再扫描、原样保留）；闭合行后无内容则 `body` 为空串。
  - 其余行按块标量指示判定或视为普通字段行（本阶段不报字段错）。
- 行分类（`InBlockScalar` 态）：
  - 空行 → 吸收；`pending` 保持。
  - 首个非空行确定块缩进 `indent` = 前导空格数（必须 > 0；顶格非空行视为退出块标量）。
  - 缩进 ≥ `indent` 的行 → 吸收为值内容（含块内缩进的 `  ---`、`----` 等）。
  - 缩进 < `indent` 的非空行 → 退出块标量，按 `Idle` 规则重新分类该行。
- 扫描到 EOF 未命中闭合 → `MalformedFrontmatter`。
- 覆盖矩阵（全部配单测）：顶格 `---` + LF / CRLF / EOF 闭合、缩进 `  ---`（不闭合，字段解析报 `MalformedFrontmatter`）、四横线 `----`（不闭合）、块标量内 `---`（吸收）、正文 `---` 分割线（原样保留）、无闭合（报错）、首行非顶格定界（报错）。

**阶段二：字段解析**（重写 `render.rs:134-153` 的逐行 `split_once(':')`，支持多行块标量值）：

- 同一遍扫描维护的块标量状态在此复用：普通字段行 `key: value` → 单行值；块标量指示行 → 收集后续缩进行，**剥离公共块缩进**，按 chomping 指示处理尾部换行（默认 clip：保留单个尾换行；`-` strip：去尾换行；`+` keep：保留全部尾换行），拼成多行值。
- `ExpertFrontmatter` 字段类型调整：`description: String`（原 `&'a str` 只能装单行），`name` 仍单行 `&'a str`；`tools` 兼容单行逗号串与块数组两种形态（现状已支持）。
- `render_frontmatter_fields`（`render.rs:169`）同步改：`description` 含 `\n` 时渲染为合法 YAML 块标量——`description: |-\n` + 每行两空格缩进前缀（clip 语义用 `|`、无尾换行用 `|-\n`）；单行值维持 `description: {}\n` 现状。
- **支持范围声明**：仅支持 `|` / `>` 及 chomping 变体的**裸**块标量；**引号跨行标量（`"` / `'` 多行折叠）不在支持范围内**，出现即按普通行解析并落入现有错误路径（`MalformedFrontmatter` / `UnsupportedFrontmatterField`），不静默错读。

**`171d4cba`**：删除 `render.rs:2-8` 模块级 `#![cfg_attr(not(test), expect(dead_code, ...))]`。核查结论：`render.rs` 全部项在非测试构建下均被消费——`render_method_text`（`mod.rs:178,182`）、`render_expert`（`expert.rs:65`）、`RenderError` 各变体、三个名字函数（`render_method_text` 内部）——删除后 `cargo gate` 无 `dead_code` / 未命中 `expect` 告警，无需补任何接线。

### 1.2 轻量安装清单（`403683c6`）

**载体**：新增 `install/manifest.rs` 子模块（宿主落点与读写收敛于此，其余模块不触碰清单格式）。

**Schema**（manifest JSON，保持最小）：

```json
{ "version": 1, "files": ["skills/grilling/SKILL.md", "agents/architect.md"], "dirs": ["skills/grilling", "agents/architect"] }
```

- 落点已编码（宿主 × 范围），JSON 内不再冗余 `agent` / `scope` 字段。
- **路径存储规范（已裁决）**：`files` / `dirs` 一律存**相对 `scope_root`**（用户级 = `home_root`，项目级 = `project_root`）的路径，分隔符统一 `/`，无 `../` 段；比较与回拼走 `Path::components()`，绝不字符串比较——解决 Claude Project 的 `.mcp.json` 在 `.claude/` 之外、Antigravity User 的 `settings.json` 在 `.gemini/config/` 之外、清单却挂在子目录下的矛盾，保证 Windows/Unix 跨平台口径一致。

**管辖范围（已裁决）**：JSON 配置文件（`.mcp.json` / `mcp_config.json` / `settings.json`）一并纳入 manifest 新建管理——安装前不存在则登记，卸载按下方规则回收。

**落点表**（纳入 `host::Layout`，`host.rs` 新增字段 `manifest_file: PathBuf`）：

| 宿主 × 范围 | manifest 落点 |
|---|---|
| Claude × User | `~/.claude/.forge-studio-manifest.json` |
| Claude × Project | `<project>/.claude/.forge-studio-manifest.json` |
| Antigravity × User | `~/.gemini/config/.forge-studio-manifest.json` |
| Antigravity × Project | `<project>/.agents/.forge-studio-manifest.json` |

**创建/合并/幂等规则**：

- `ManifestRecorder { scope_root: PathBuf, file: PathBuf, manifest: Manifest }`，提供 `note_file(&Path)` / `note_dir(&Path)` / `flush()`。
- 安装流程对每个待写目标 `P`（MCP JSON、settings、agents_md、skills、专家文件、其目录链）**先探后写**：`P` 在写入前不存在 → 记入清单；已存在 → 不记（`DuplicatePolicy::Overwrite` 下预存文件天然被排除，卸载时保留）。
- **增量落盘**：每成功新建一个登记路径后立即合并写回（`write_atomic`）。重复 `install → install` 读出旧清单做并集，上次新建路径不会因本次「盘上已存在」被改判为预存；部分写入失败时，已成功新建的部分已在清单里，可被卸载正确回收。
- 目录链：新建文件时逐级检查父目录，不存在的每一级记入 `dirs`。

**JSON 配置文件的卸载判定（已裁决）**：

- `mcpjson::uninstall` 返回形态变更：`Result<Outcome, ...>` 增加状态 `Emptied`——移除本条目后 `mcpServers` 为空**且**顶层无其它键；仍有其它用户数据（其它 `mcpServers` 条目或顶层键）→ 返回 `Removed`。`permissions::uninstall` 同理：移除后 `permissions.allow` 为空且 `permissions` 无其它键且顶层无其它键 → `Emptied`，否则 `Removed`。
- `mod.rs` 编排：`Emptied` **且**该 JSON 文件在清单登记为新建 → 删除该文件，并按清单逆序剪枝已空的新建父目录（如 `.gemini/antigravity-cli`）；`Emptied` 但文件预存 → **仅写回移除条目后的 JSON，永不删除文件**；`Removed` → 仅写回。

**卸载完整算法**（`mod.rs` 编排）：

```mermaid
flowchart TD
  A[读取 manifest] -->|"存在"| B[精确回收]
  A -->|"不存在"| C[保守分支]
  B --> B1[逐个删除 files 中登记的新建文件]
  B1 --> B1a["JSON 配置：Emptied 且登记新建 → 删文件；否则仅写回移除条目后的 JSON"]
  B1a --> B2[移除 manifest 文件自身]
  B2 --> B3["dirs 按深度逆序：仅当已空时 remove_dir"]
  B3 --> B4["清单父目录若登记为新建且变空 → 同步剪枝"]
  C --> C1[托管块摘除后剩余为空的指令文件保留空文件]
  C1 --> C2[带标记专家文件与已知 SKILL.md 正常删除；JSON 配置仅移除条目，文件保留]
  C2 --> C3[一切目录不剪枝：既有/未知空目录保留]
```

- **`block::uninstall` 两种口径**：历史无清单（保守）——摘除托管块后剩余为空返回 `BlockUninstall::BecameEmpty`，调用方**保留空文件**；有清单且该文件登记为新建——`BecameEmpty` 时调用方删除文件；有清单但文件预存——`BecameEmpty` 仍保留空文件。
- 专家文件按 `<!-- forge-studio:expert -->` 标记归属判定（带标记即删，与清单无关），其目录是否剪枝由清单判定。
- 最低测试矩阵按 spec §2.1 八项执行，另补「新建 JSON 卸空即删（含父目录 `.gemini/antigravity-cli` 剪枝）」与「预存 JSON 卸后保留（仅移除条目）」两条，路径断言一律 `Path` 分量比较。

### 1.3 `host::Layout` 收敛专家形态，`expert.rs` 去宿主分支（`9851c62b`）

`host.rs` 新增：

```rust
pub(crate) enum ExpertFileForm { Flat, Subdir }

impl Layout {
    /// 专家文件相对 agents_dir 的落点：Flat → `<name>.md`；Subdir → `<name>/agent.md`
    pub(crate) fn expert_relative_file(&self, name: &str) -> PathBuf;
    /// Subdir 形态返回 `Some(<name> 子目录)`，Flat 返回 None
    pub(crate) fn expert_subdir(&self, name: &str) -> Option<PathBuf>;
}
```

- Claude（Flat）：`agents/<name>.md`，无每专家子目录剪枝；Antigravity（Subdir）：`agents/<name>/agent.md`，卸载时按清单剪枝 `<name>` 子目录。
- `expert.rs` 删除 `expert_file`（`expert.rs:42-47`）与 `uninstall` 中的 `host == Host::Antigravity` 判断（`expert.rs:79`），改为从 `Layout` 取路径与剪枝策略；`render.rs:178` 的 `host == Antigravity` 是渲染差异，不属于本缺陷范围，保留。

**接口签名变更清单**：

| 位置 | 现签名 | 新签名 |
|---|---|---|
| `expert.rs:53` | `install(agents: &Path, host: Host)` | `install(layout: &Layout, recorder: &mut ManifestRecorder) -> Result<(), InstallError>` |
| `expert.rs:71` | `uninstall(agents: &Path, host: Host) -> io::Result<()>` | `uninstall(layout: &Layout, manifest: Option<&Manifest>) -> io::Result<()>` |
| `block.rs:53` | `uninstall(target: &Path) -> Result<(), BlockError>`（内部直接删空文件） | `uninstall(target: &Path) -> Result<BlockUninstall, BlockError>`，`enum BlockUninstall { Trimmed, BecameEmpty }`——删文件决策上移到 `mod.rs`（按清单，口径见 §1.2） |
| `skill.rs:11` | `uninstall(file: &Path) -> io::Result<()>`（无条件剪枝两级目录） | `uninstall(file: &Path, manifest: Option<&Manifest>) -> io::Result<()>`——目录剪枝仅对清单登记为新建的目录执行 |
| `mcpjson.rs` | `uninstall` 返回 `Outcome` | `Outcome` 增加 `Emptied` 变体（卸后无任何用户数据） |
| `permissions.rs` | `uninstall` 返回 `Outcome` | 同上，增加 `Emptied`（`permissions.allow` 空、`permissions` 无其它键、顶层无其它键） |
| `host.rs:20` | `Layout { ... }` | 增 `manifest_file: PathBuf`、`expert_form: ExpertFileForm` |
| `mod.rs:99` | `run(...)` | 编排清单 load/install 分支 note/flush、uninstall 分支按 §1.2 算法收尾（含 JSON 删文件决策） |

## 2. Goal #2：worktree 子命令与补全脚本

### 2.1 名称形态谓词单源（`fe2b3952`，含 `.` 段与 `C:foo` 裁决）

- `forge-infra/src/worktree/paths.rs`：将 `is_name_absolute`（:20）与 `has_parent_segment`（:24）的合取提升为公开谓词：

```rust
/// 名称形态：非空（去首尾空白）、非绝对路径（Unix 根 / Windows 盘符 / UNC / 反斜杠根）、
/// 无 `..` 段、也无 `.` 段；`C:foo` 这类盘符相对路径一律不是名称形态。
pub fn is_name_form(target: &str) -> bool
```

  判定细则（已裁决）：
  - 段拆分按 `/` 与 `\` 双口径；任一段等于 `.` **或** `..` → 返回 `false`（`./sub/dir`、`sub/./dir` 直接落入 `cwd` 归一路径分支，与流程图严格一致，不依赖第三层 canonicalize 兜底）。
  - `is_windows_drive_absolute` 扩展为盘符判定：`C:` 后跟 `/`、`\` 或任意内容——`C:foo`（盘符冒号后非分隔符的**盘符相对路径**）同样判非名称形态，绝不进入 `cwd.join`。
  - `forge-infra/src/worktree/mod.rs:22` 增加 `pub use paths::is_name_form`；`derive_default_worktree_path`（:36）与 `resolve_target`（:47）改为调用该谓词，删除 `resolve_target` 内联的 `name_form_valid` 表达式。
- `forge-cli/src/worktree/mod.rs:49-60`：删除本地复制的 `is_name_form` / `is_windows_drive_absolute`，改用 `forge_infra::worktree::is_name_form`。

### 2.2 target 消歧：注册表优先，cwd 归一兜底（`fe2b3952`）

消歧逻辑**下沉到 `forge-infra`**，CLI 不再做形态预转换：

```rust
// paths.rs，签名变更
pub fn resolve_target<'a>(
    entries: &'a [WorktreeEntry],
    worktrees_root: &Path,
    target: &str,
    cwd: &Path,                       // 新增：相对多段路径归一基准
) -> Result<&'a WorktreeEntry, WorktreeError>
```

算法（与 spec 流程图一致）：

1. `is_name_form(target)` → 先按 `join_relative_segments(worktrees_root, target)` 精确匹配注册表；命中即返回。
2. 未命中或非名称形态 → 绝对路径原样、相对路径 `cwd.join(target)` 归一后精确匹配；命中即返回。
3. 仍未命中 → `WorktreeError::TargetNotRegistered`（`ERR_TARGET_NOT_REGISTERED`）。
4. **盘符相对路径（`C:foo`，盘符冒号后非 `/` 非 `\`）显式拒绝（已裁决）**：定位路径返回 `WorktreeError::TargetNotRegistered`（`ERR_TARGET_NOT_REGISTERED`），绝不进入 `cwd.join`（避免 `C:foo` 被拼成 `cwd/C:foo` 这类无意义路径）；`create` 侧经 `derive_default_worktree_path` 返回 `WorktreeError::WorktreeNameInvalid`（`ERR_WORKTREE_NAME_INVALID`）。两处各配单测。

**受影响调用面**：

| 位置 | 变更 |
|---|---|
| `cli/worktree/mod.rs:40-47` | 删除 `normalize_target`（`absolute` 保留给 `--path` / `--worktrees-root` 归一） |
| `cli/worktree/{remove,status,push,checkout}.rs` | 删除 `normalize_target(...)` 调用，原始 target 串直接进内核 request（各 request 本就携带 `cwd`） |
| `infra/worktree/shared.rs:68` | `resolve_target_entry` 增加 `cwd: &Path` 透传；其 `canonicalize_existing_ancestor` 兜底腿保留（符号链接/不存在祖先解析），排在 `resolve_target` 之后 |
| `infra/worktree/{remove,checkout,push,status}.rs` | `resolve_target_entry` 调用点补 `cwd` 实参（request.cwd 已在手） |

### 2.3 `decide_after_fetch` 签名简化（`00f666a9`）

```rust
// decision.rs：删 OriginOutcome（:32-36），签名改为
pub fn decide_after_fetch(origin_ref_exists: bool, fallback: BranchDecision) -> BranchDecision
```

- `decision.rs:52-65` 实现体收敛为 `if origin_ref_exists { BranchDecision::TrackOrigin } else { fallback }`；三处测试（:160,:173,:188）去 `Ok(...)` 包裹。
- `infra/worktree/mod.rs:17-19` 再导出去掉 `OriginOutcome`。
- `checkout.rs:90-91`：`decide_after_fetch(exists, layer3_fallback(...))` 直接返回，删 `map_err(|reject| map_decision_reject(&reject))`；`create.rs:149-150` 同。`map_decision_reject` 仍被 `decide_branch` 拒绝路径使用，保留。

### 2.4 补全脚本可注入写入缝（`4f082a1d`）

```rust
// completions.rs 新增内部入口（零测试后门：正式路径传真身）
pub(crate) fn write_registration(
    completer: &dyn EnvCompleter,
    out: &mut dyn std::io::Write,
) -> std::io::Result<()>
```

- 实现体承担 `command.build()`、`set_bin_name("forge")`、`completer.write_registration("COMPLETE", "forge", "forge", "forge", out)`。
- `run(args, command)` 改为：先写进 `Vec<u8>` 缓冲（保证失败时 stdout 恒为空）→ 成功则把缓冲 `write_all` 到 `std::io::stdout().lock()`（`#[expect(clippy::print_stdout, reason = "...")]` 包一层本地 fn，仿 `mod.rs:113` 的现役写法）；失败则经本地 fn（`#[expect(clippy::print_stderr, ...)]`）输出单行 `forge completions: 注册脚本生成/写入失败：{e}`，stdout 为空，`ExitCode::from(2)`。
- 非法 shell 参数由 clap 拒绝（退出码 2、非 JSON），维持现有契约；单测注入失败 `EnvCompleter` 替身断言「退出码 2 + stderr 含原因 + stdout 空」，黑盒端到端覆盖成功与非法参数两条路径。

## 3. Goal #3：子进程收尾（`942565cc`）

### 3.1 `RunError` 形态（已裁决）

```rust
pub struct RunError {
    pub message: String,
    pub stdout_summary: Option<String>,   // 异常路径携带已收 stdout 摘要
    pub stderr_summary: Option<String>,   // 异常路径携带已收 stderr 摘要
}
impl RunError { pub fn new(message: impl Into<String>) -> Self }  // 摘要为 None
```

- `Display` 不变（`命令执行失败：{message}`）；异常路径的 `message` 内嵌三段可区分诊断：原因 → `stdout 摘要：…` → `stderr 摘要：…`，读线程超限单独注明（如 `读线程未在 2s 内退出：stdout`）。字段供程序化区分，message 供人读。
- **现有构造点适配清单**（`RunError { message: … }` → `RunError::new(…)`）：`ports.rs:45,58,66,89,98`（重写）、`infra/src/project_key/mod.rs:319`、`cli/src/main.rs:51`、`cli/src/install/permissions.rs:318`、`cli/src/install/mcpjson.rs:385`、`forge-mcp/src/tools/context.rs:163`、测试：`forge-mcp/tests/task_tools.rs:93`、`forge-mcp/tests/support/mod.rs:61`、`forge-infra/tests/worktree_support/mod.rs:155,161`、`forge-infra/tests/project_key.rs:74`、`forge-cli/tests/install_project.rs:76,130`。

### 3.2 统一异常收尾函数（含裁决 4 技术修正）

```rust
/// 超时与 try_wait 出错共用的收尾：终止并等待直接子进程，再有界 join 两个读线程。
fn abort_and_join(
    child: &mut Child,
    stdout_reader: thread::JoinHandle<()>,
    stderr_reader: thread::JoinHandle<()>,
    stdout_buf: Arc<Mutex<Vec<u8>>>,
    stderr_buf: Arc<Mutex<Vec<u8>>>,
    reader_signal: mpsc::Receiver<()>,
    cause: &str,
) -> RunError
```

- **读线程结构（修正后）**：读线程不再以 `JoinHandle<String>` 返回值承载字节——超限放弃 join 时已收字节会物理不可取回。改为**共享缓冲边读边写**：
  - 每个 pipe 一个共享缓冲 `Arc<Mutex<Vec<u8>>>`，读线程循环 `pipe.read(&mut chunk)` 并立刻 `buf.lock().push_extend(chunk)`；
  - 全部读线程共用**单一 `Instant` deadline**（`Instant::now() + READER_JOIN_LIMIT`），完成信号经一个 `mpsc::Sender<()>` channel 汇聚（每线程完成后 `send(())`），主线程 `recv_timeout(deadline - now)`——两线程并行等待，**总延迟 ≤ `READER_JOIN_LIMIT`**，不串联翻倍；
  - 超限放弃 join：不阻塞，直接 `lock()` 摘取两个共享缓冲的已收字节生成 stdout/stderr 摘要，读线程留作后台（孙进程持句柄不再阻塞本进程）。
- 步骤：`child.kill()` → `child.wait()` → 上述有界等待 → 摘取共享缓冲 → 组装 `RunError`（摘要按 `STDERR_SUMMARY_LIMIT` 口径截断，读线程超限者在 message 注明「未在时限内退出：<stdout/stderr>」）。
- 常量：`READER_JOIN_LIMIT: Duration = Duration::from_secs(2)`（总上限；不追求精确）。
- `spawn_and_collect` **仅**超时（`ports.rs:94-101`）与 `try_wait` 出错（`:84-92`）两条异常路径改走 `abort_and_join`，严守 spec 范围不动成功路径（成功路径 `join_reader` 语义不变）；删除现状下「丢弃 stdout、无界 `join()`」的行为。
- 测试：单测三分支（超时、模拟 `try_wait` 错误、有界 join 超限——用不关闭管道的长睡子进程触发）；集成测试用真实子进程「写 stdout 标记后长睡」验证错误携带标记且不悬挂。

## 4. Goal #4：开库与连接清扫

### 4.1 库文件路径单源（`80faf861`）

`forge-infra/src/forge_home/mod.rs` 在既有私有 `DB_SUBDIR`（:22）/`DB_FILE`（:23）之上导出派生函数：

```rust
/// forge 根下的库文件路径：`<forge_root>/db/forge/forge.db`。
#[must_use]
pub fn db_file_path(forge_root: &Path) -> PathBuf
```

（`Path` 入参，内部复用 `DB_SUBDIR`/`DB_FILE`；常量维持私有，`discover_forge_home` 内两处拼接（:36-42、:79-82）同步改调它。）

**全仓替换清单**：

| 位置 | 现状 | 改为 |
|---|---|---|
| `forge-mcp/src/db.rs:62` | `forge_root.join("db").join("forge").join("forge.db")` | `forge_infra::forge_home::db_file_path(forge_root)` |
| `forge-spec/src/service.rs:62` | 同上 | 同上（`forge-spec` 已依赖 `forge-infra`，白名单无需变更） |
| `forge-mcp/src/tools/context.rs:228` | 测试前置写库文件拼路径 | `db_file_path(home_root)` |
| `forge-mcp/tests/unified_open.rs:35`、`forge-mcp/tests/task_tools.rs:204` | 测试硬编码 | `db_file_path(...)` |

- **保持** `crates/forge-infra/tests/forge_home.rs:32` 的独立期望拼装（`root.join("db").join("forge").join("forge.db")`）——测试期望独立于被测实现，防循环自证，不替换。
- `forge-db` 不引入该函数，保持「不含任何路径」边界；`forge-db/tests/open_migration.rs:46` 的 `forge.db` 是测试自建文件名，不在替换面。

### 4.2 单域开库入口收口（`038aeaa9`，已裁决：直接删除）

- `forge-mcp/tests` 5 处 `SpecService::open` 全部迁至 `open_forge_db`：`mcp_contract.rs:420,422`、`task_tools.rs:117`、`support/mod.rs:90,193`。迁移方式：`open_forge_db(&forge_home, &clock)` 得 `SharedConn` 后 `SpecService::from_shared(conn)`（`service.rs:70`），语义等价（同一文件、同迁移集、同 backup_date 口径）。
- 迁移后全仓**零** `SpecService::open` 调用点（含 `forge-spec` 内部，已核查）→ **直接删除 `SpecService::open`**（`service.rs:61-68`），单域入口彻底消失。
- **删除后的 import 清理**（`service.rs` 顶部）：`forge_db::OpenError`、`forge_infra::ports::Clock`、`std::path::Path` 的部分用途、`crate::migrations::{SPEC_DOMAIN, spec_migrations}`（仅 `open` 使用；`Path` 仍被 `restore_context` 等签名使用，按编译器提示逐项清理，最终以 `cargo gate` 零告警为准）。
- `service.rs` 彻底零路径逻辑；静态守卫检查 `db.rs` 与 `service.rs` 均不含 `"forge.db"` / `.join("db")` / `.join("forge")`，并额外守卫 `service.rs` 不再定义 `pub fn open(`（见 §5）。

### 4.3 `BlockingDb` 去外层锁（`67f1e228`，含裁决 5 TOCTOU 闭合）

```rust
pub struct BlockingDb {
    service: Arc<SpecService>,       // 去 Mutex
    shared: forge_db::SharedConn,
}
```

- `call` 入口先无锁校验：`if self.shared.is_poisoned() { return Err(ForgeMcpError::poisoned_lock(...).into()); }` 再 `spawn_blocking(move || f(&service))`。
- **TOCTOU 二次判别（已裁决）**：`spawn_blocking` 闭包返回 `Err` 后，若此时 `self.shared.is_poisoned()` 为真，统一收敛为 `ForgeMcpError::poisoned_lock(...)`（`ERR_MCP_LOCK_POISONED`）——检查期与执行期之间的 panic 落进闭包窗口也能 fail-closed，且零改动 `forge-spec` 错误面。
- `is_poisoned` 无需新增 API（已裁决）：`SharedConn = Arc<Mutex<Connection>>`（`forge-db/src/open.rs:18`），`Mutex::is_poisoned` 经 `Arc` 的 Deref 直达。
- `mcp_contract.rs` 锁中毒用例改为直接中毒底层 `SharedConn`（拿 `shared_conn()` 后 `lock()` 内 panic 制造 poisoned 态），断言 `ERR_MCP_LOCK_POISONED`。
- **`BlockingDb::call` 全仓审计表**（结论：所有闭包均单次服务调用收口，无跨调用外层锁原子性依赖；并发下的原子性由 `SpecService` 内部连接锁保证，每条语句原子、闭包整体无需跨 call 原子）：

| file:line | 闭包内容 | 结论 |
|---|---|---|
| `tools/spec_tools.rs:184` | `create_spec` 单调用 | 安全 |
| `tools/spec_tools.rs:215` | `update_spec` 单调用 | 安全 |
| `tools/spec_tools.rs:239` | `replace_goals` 单调用 | 安全 |
| `tools/spec_tools.rs:262` | `gate::transition_spec`（内部单次 `transition_spec`） | 安全 |
| `tools/spec_tools.rs:291` | `get_spec` + 缺失映射 | 安全 |
| `tools/spec_tools.rs:339` | `list_specs` 单调用 | 安全 |
| `tools/roadmap_tools.rs:89,113,134,175,229` | 各单次 roadmap/milestone 服务调用 | 安全 |
| `tools/milestone_tools.rs:112,145,182,219,264,324` | 各单次 milestone 服务调用 | 安全 |
| `tools/task_cards_tools.rs:209` | `find_spec` 单调用 + 缺失映射 | 安全 |
| `tools/restore.rs:59` | `restore_context` 单调用 | 安全 |
| `tests/mcp_contract.rs:430` | `Ok(())` 空闭包 | 安全 |

- 新增并发集成测试：真实临时文件库 + 多任务并发 `call` 写事务，断言全部成功且终态一致。

### 4.4 首迁移前备份原子落位（`eb3a9a81`，已裁决：严守 fail-closed）

`open.rs:196-199` 的「先 `exists()` 再 `rename`」替换为：

1. `VACUUM INTO '{tmp_file}'` 产出快照（不变）。
2. 同目录原子落位：`std::fs::hard_link(&tmp_file, &backup_file)`——**fail-closed，仅两态按成功**：`Ok(())` 与 `Err(e) if e.kind() == ErrorKind::AlreadyExists`（先落位者赢，既有备份绝不被覆写）；**其余 I/O 错误一律清理 tmp 并映射 `OpenError::Backup(e.to_string())`，不降级 `rename` 兜底**。
3. 无论成败，最后 `remove_file(&tmp_file)` 清理临时文件（含 `AlreadyExists` 成功路径）。
4. 外层兜底清理（`open.rs:203-205`）保留。

**临时文件名防并发碰撞**：现名 `{backup}.bak-{date}-pre-v{n}.{pid}.{seq}.tmp`（`open.rs:186-192`）已满足——`pid` 区分进程、进程内 `AtomicU64` 序号区分线程，同目录内全局唯一；`hard_link` 落位与 `backup_file` 名（无 pid/seq）天然去重。文件系统不支持硬链时映射为 `OpenError::Backup` 明确失败（spec 接受该口径，测试跑在 NTFS/ext4）。

## 5. 静态结构守卫落点

统一策略：`include_str!` 源码断言（不触碰 `lints/` 与根配置），放集成测试文件，断言失败即红。

| # | 守卫 | 落点 | 断言 |
|---|---|---|---|
| 1 | `expert.rs` 去宿主分支 | `crates/forge-cli/tests/install_structure.rs` | `include_str!("../src/install/expert.rs")` 不含 `Host::ClaudeCode` / `Host::Antigravity` / `match host` |
| 2 | `worktree/mod.rs` 谓词单源 | `crates/forge-cli/tests/worktree_structure.rs` | `include_str!("../src/worktree/mod.rs")` 不含 `fn is_name_form` 与 `is_windows_drive_absolute`；配套在 `forge-infra/src/worktree/paths.rs` 单测断言导出谓词对名称拒绝全集（复用 `derive_rejects_invalid_name_universe` 用例口径，含 `.` 段与 `C:foo` 新增负例）行为一致 |
| 3 | 库路径单源 + `open` 消失 | `crates/forge-infra/tests/forge_home_structure.rs`（新增），另在 `forge-mcp`/`forge-spec` 各自测试文件内补一条 | `include_str!` 检查 `forge-mcp/src/db.rs` 与 `forge-spec/src/service.rs` 均不含 `"forge.db"` / `.join("db")` / `.join("forge")`；`service.rs` 不含 `pub fn open(`；`forge_home.rs` 行为单测断言 `db_file_path` 输出 `root/db/forge/forge.db`（期望拼装维持 `forge_home.rs:32` 现状，独立于实现） |
| 4 | `BlockingDb` 去外层锁 | `crates/forge-mcp/tests/db_structure.rs` | `include_str!("../src/db.rs")` 不含 `Mutex<SpecService>` |

## 6. 已裁决记录

| # | 事项 | 定案 |
|---|---|---|
| 1 | `SpecService::open` 收口 | 直接删除 `service.rs:61-68`；5 处 forge-mcp/tests 迁 `open_forge_db` + `from_shared`；同步清理 `OpenError`/`Clock`/`SPEC_DOMAIN`/`spec_migrations` 等失效 import；守卫扩展为「`service.rs` 无 `pub fn open(` 且零路径逻辑」 |
| 2 | manifest 管辖范围与基准 | JSON 配置文件（`.mcp.json`/`mcp_config.json`/`settings.json`）纳入新建管理；路径统一相对 `scope_root` 存储；新建 JSON 卸空即删（含新建父目录剪枝），预存 JSON 永不删仅写回移除条目后的内容；`mcpjson`/`permissions` 的 `Outcome` 增 `Emptied` 变体供 `mod.rs` 决策 |
| 3 | worktree 谓词 `.` 段与 `C:foo` | `is_name_form` 同步否定 `.` 与 `..` 段；盘符相对路径 `C:foo` 显式拒绝——定位 `ERR_TARGET_NOT_REGISTERED`、create `ERR_WORKTREE_NAME_INVALID`，绝不进入 `cwd.join` |
| 4 | `RunError` 形态与收尾范围 | 新增 `stdout_summary`/`stderr_summary` 字段 + `RunError::new`（12 处构造点适配）；仅超时与 `try_wait` 出错两条异常路径走统一收尾；读线程改共享缓冲（`Arc<Mutex<Vec<u8>>>`）+ 单一共享 deadline + 完成信号 channel，超限从共享缓冲摘字节，总延迟 ≤ `READER_JOIN_LIMIT` |
| 5 | 并发锁 TOCTOU 与 `hard_link` 语义 | `call` 闭包返回 `Err` 后二次判别 `is_poisoned()`，命中即收敛 `ERR_MCP_LOCK_POISONED`，闭合 TOCTOU 窗口；`hard_link` 严守 fail-closed（仅 `Ok`/`AlreadyExists` 成功，其余清理 tmp 映射 `OpenError::Backup`，不降级 `rename`） |
| 6 | `SharedConn` 中毒检测 API | `SharedConn` 为 `Arc<Mutex<Connection>>` 别名，`Mutex::is_poisoned` 经 Deref 直达，**零新增 API**，不改 newtype |
| 7 | manifest schema | 保持最小 `{version, files[], dirs[]}`；落点已编码宿主 × 范围，不加 `agent`/`scope` 冗余字段 |
