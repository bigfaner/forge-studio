# architecture：forge-agents 导入模块结构与边界

```yaml
spec: studio-capability-import
tier: internal-api
基准: AGENTS.md 三条架构原则、.forge/docs/architecture.md（领域内核公开 API 自洽）、
  docs/conventions/coding.md（typed 错误码、非必要不注释、deps 先跑 cargo lint）、
  docs/conventions/windows.md（平台专有逻辑 cfg 隔离、外部命令传参数数组）
代码事实: crates/forge-agents/src/capabilities/{mod.rs,naming.rs,manifest.rs}、
  crates/forge-agents/src/install/{mod.rs,skill.rs}（write_atomic / write_tree_atomically 均为替换式 swap）、
  crates/forge-infra/src/ports.rs（CommandRunner L41）、forge_dirs registry（capabilities.home 基座键已登记 L77）、
  根 Cargo.toml（reqwest / zip / tar / ureq / flate2 均不在依赖树中）、lints/src/lib.rs（internal_allowed、external_exclusive）
界面侧: design/ui-usage.md（组件零自造，全部复用 gpui-kit 与 forge-ui 薄包装）
```

---

## 0. 总图：模块与数据流

```mermaid
flowchart LR
  subgraph forge-ui
    IP[common/widgets/import_dialog.rs<br/>共享导入对话框] --> SP[skills_page.rs]
    IP --> EP[experts_page.rs]
  end
  subgraph forge-agents capabilities
    P[import.rs<br/>单一管道] --> M[manifest.rs<br/>+ sources]
    P --> N[naming.rs<br/>+ 单路径分量检查]
    P --> CAP[mod.rs<br/>读/存/删/启停 + 落盘复用面]
  end
  SP & EP -->|ImportRequest| P
  P -->|git clone| R[CommandRunner 端口]
  P -->|HTTP 字节| B[ByteSource trait]
  P -->|临时根| T[TempRoot trait]
  P -->|创建独占 rename| FS[(capabilities/skills|experts)]
  CAP --> FS
  M -->|manifest.json| FS
```

- 三个注入缝（CommandRunner / ByteSource / TempRoot）全部是 **forge-agents 自有 trait 或 crate 根 re-export 类型**，签名不出现 `forge_infra::` 路径（领域内核公开 API 自洽，知识条目 api）。
- forge-ui 只消费 crate 根 re-export 的导入公开面，不触 `forge_agents::install` 的 MCP 面（lint `forge-ui-no-install-mcp` 不涉及）。

---

## 1. import.rs 模块划分与公开面

新文件 `crates/forge-agents/src/capabilities/import.rs`；`mod.rs` 加 `pub mod import;`，crate 根 `lib.rs` re-export。模块内私有函数按管道段拆分，公开面只有入口、请求类型、来源与预览。

```rust
// ── 公开面（lib.rs re-export）──────────────────────────────

pub enum ImportSource {
    /// URL：git 仓库（可带子目录）、zip/tar/tar.gz/tgz 链接、直指单个 .md
    Url(String),
    /// 本地压缩包或本地 .md（按扩展名分流）
    LocalFile(PathBuf),
    /// 本地文件夹（仅技能页；专家页不构造该变体）
    LocalDir(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceShape {
    GitRepo,
    GitSubdir,
    ArchiveLink,
    LocalArchive,
    LocalMarkdown,
    LocalDir,
}

pub struct ImportPreview {
    pub name: String,
    pub shape: SourceShape,
}

/// 纯同步解析：URL 只解析字符串形态（不联网），本地只看路径末段与扩展名。
/// 返回 Err 仅当地址/路径明显不合法（UI 预览区的错误行）。
pub fn preview_source(source: &ImportSource) -> Result<ImportPreview, ImportError>;

pub struct ImportRequest<'a> {
    pub kind: CapabilityKind,
    pub source: ImportSource,
    pub runner: &'a dyn CommandRunner, // crate 根 re-export 类型
    pub bytes: &'a dyn ByteSource,
    pub temp_root: &'a dyn TempRoot,
}

impl ImportRequest<'_> {
    /// 生产装配：SystemRunner + HttpFetcher + SystemTempRoot。
    #[must_use]
    pub fn system(kind: CapabilityKind, source: ImportSource) -> ImportRequest<'static>;
}

/// 单一管道入口：取字节 → 解压/复制 → 过滤隐藏 → 校验 → 创建独占落盘 → 记 digests/sources。
/// 全程同步；任何失败零落盘（临时目录由 Drop guard 清）。
pub fn import(req: &ImportRequest<'_>) -> Result<ImportOutcome, ImportError>;

pub struct ImportOutcome {
    pub name: String,
    pub origin: String, // URL 原文或 local:<末段名>
}

// ── 注入缝（trait 定义在 import.rs，实现同文件）─────────────

/// 字节来源：HTTP 下载（生产 HttpFetcher，ureq）| 本地文件读取（LocalFileFetcher）。
pub trait ByteSource: Send + Sync {
    fn fetch(&self, url: &str) -> Result<Box<dyn std::io::Read>, ImportError>;
}

/// 临时目录根提供方：生产 SystemTempRoot（std::env::temp_dir），测试传受控临时根。
pub trait TempRoot: Send + Sync {
    fn temp_root(&self) -> std::path::PathBuf;
}
```

### 管道私有函数（签名，均在 import.rs 内）

```rust
// 来源解析：三分流（git | 压缩包字节 | markdown 字节 | 目录复制）
enum Plan<'a> {
    Git { repo: String, subdir: Option<String> },
    Archive { format: ArchiveFormat, input: Box<dyn Read + 'a> },
    Markdown(Vec<u8>),
    CopyDir(PathBuf),
}
enum ArchiveFormat { Zip, Tar, TarGz }

fn resolve<'a>(req: &'a ImportRequest<'_>) -> Result<Plan<'a>, ImportError>;

fn materialize(plan: Plan<'_>, staging: &Path) -> Result<(), ImportError>;  // 解压/复制进 staging
fn extract_zip(input: impl Read, staging: &Path) -> Result<(), ImportError>;
fn extract_tar(input: impl Read, staging: &Path) -> Result<(), ImportError>;
fn copy_dir_filtered(src: &Path, staging: &Path) -> Result<(), ImportError>;

fn is_hidden(name: &str) -> bool;                 // 名字以 '.' 开头，三来源统一
fn is_windows_hidden(meta: &fs::Metadata) -> bool; // #[cfg(windows)]：FILE_ATTRIBUTE_HIDDEN 位

fn validate_staged(kind: CapabilityKind, staging: &Path) -> Result<(), ImportError>;
    // 技能：恰一个顶层目录且含 SKILL.md；专家：恰一个 .md（位置不限）
    // 顶层多于一个目录/文件 → MultipleEntries
fn derive_name(kind: CapabilityKind, staging: &Path) -> Result<String, ImportError>;

fn commit(kind: CapabilityKind, name: &str, staging: &Path, cap_root: &Path)
    -> Result<ImportOutcome, ImportError>;        // 创建独占 rename + digests + manifest sources
```

解压安全（对齐 spec 安全边界，逐条目流式）：

- 每条目先 `naming::validate_rel_path(rel)`（覆盖 `..`、盘符、UNC、ADS 冒号、反斜杠），再对每个 Normal 段跑 `naming::check_component`（含保留设备名、结尾 `.`/空格）。
- tar 按 mode 位、zip 按外部属性判符号链接 / 硬链接 / 非常规类型，即拒（`UnsafeArchive`）。
- `ArchiveLimits { max_source_bytes, max_extracted_bytes, max_files }` 边解边累计，越限即中止；初值 = 压缩体积 10 MiB / 解压后体积 10 MiB / 文件数 512（用户裁决：skill 通常几个文件、KB 级，另两项为同量级默认）。本地文件夹来源的「压缩体积」取目录总体积。
- 嵌套压缩包不递归；tar 不保留权限位、不用 `Archive::unpack`。
- 本地文件夹逐条目复制前重取 `symlink_metadata`：`#[cfg(windows)]` 带 `FILE_ATTRIBUTE_REPARSE_POINT` 即拒，符号链接与非常规文件即拒。

### 错误：独立 `ImportError`，不扩 CapabilityError

裁决：**独立枚举**。理由：

- 失败类是导入特有（地址、可达性、结构、上限），既有 `CapabilityError` 服务于读/存/删/启停面，塞进十个导入变体会污染该面的分支逻辑；
- 先例一致：install 域也是独立 `InstallError`，经 `From` 桥接进 `CapabilityError`；
- typed 约定靠 `code()` 稳定码分支满足，不要求同一枚举。

```rust
#[derive(Debug, Error)]
pub enum ImportError {
    #[error("地址不合法")]
    BadAddress,
    #[error("来源不可达：{host}")]
    Unreachable { host: String },
    #[error("该地址不是 Git 仓库")]
    NotGitRepo,
    #[error("仓库内不存在子目录 {path}")]
    SubdirMissing { path: String },
    #[error("子目录 {path} 内 .md 不唯一")]
    SubdirMdAmbiguous { path: String },
    #[error("本地路径不存在或不可读：{display}")]
    LocalUnreadable { display: String },
    #[error("来源不是有效的{kind}结构")]
    BadShape { kind: &'static str },
    #[error("来源包含多个条目")]
    MultipleEntries,
    #[error("条目重名")]
    DuplicateName,
    #[error("超出大小或文件数上限")]
    LimitExceeded,
    #[error("压缩包不安全")]
    UnsafeArchive,
    #[error("{0}")]
    Name(#[from] CapabilityError),   // InvalidName（拦截级）/ NameMismatch 等透传
    #[error("导入 IO 失败：{0}")]
    Io(#[from] io::Error),
}

impl ImportError {
    #[must_use]
    pub fn code(&self) -> &'static str;
}
```

错误码映射（新增 `ERR_IMPORT_*`，复用既有 `ERR_CAPABILITY_*`）：

| 变体 | code |
|---|---|
| BadAddress | `ERR_IMPORT_ADDRESS_INVALID` |
| Unreachable | `ERR_IMPORT_UNREACHABLE` |
| NotGitRepo | `ERR_IMPORT_NOT_GIT_REPO` |
| SubdirMissing | `ERR_IMPORT_SUBDIR_MISSING` |
| SubdirMdAmbiguous | `ERR_IMPORT_SUBDIR_MD_AMBIGUOUS` |
| LocalUnreadable | `ERR_IMPORT_LOCAL_UNREADABLE` |
| BadShape | `ERR_IMPORT_SHAPE_INVALID` |
| MultipleEntries | `ERR_IMPORT_MULTI_ENTRY` |
| DuplicateName | `ERR_CAPABILITY_NAME_DUPLICATE` |
| LimitExceeded | `ERR_IMPORT_LIMIT_EXCEEDED` |
| UnsafeArchive | `ERR_IMPORT_ARCHIVE_UNSAFE` |
| Name(InvalidName) | `ERR_CAPABILITY_NAME_INVALID` |
| Name(NameMismatch) 等 | 透传内层 `CapabilityError::code()` |
| Io | `ERR_CAPABILITY_IO` |

---

## 2. 创建独占落盘与既有 swap 的隔离

- **不复用** `install::skill::write_tree_atomically` / `block::write_atomic`：两者都是「备份旧树 → rename → 失败回滚」的**替换式 swap**（`swap_in`，install/skill.rs L222），语义与创建独占相反。导入在 import.rs 内自建最小落盘：

```rust
// staging 与目标同卷（staging 建在 cap_root/skills|experts/ 下，命名为 .import-tmp-<token>）
fn rename_exclusive(staging: &Path, target: &Path) -> Result<(), ImportError> {
    if fs::symlink_metadata(target).is_ok() {
        return Err(ImportError::DuplicateName);
    }
    fs::rename(staging, target).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => ImportError::DuplicateName,
        _ => e.into(),
    })
}
```

- **Windows 语义**：`std::fs::rename` 在 Windows 走 `MoveFileExW` 不带 `MOVEFILE_REPLACE_EXISTING`，目标已存在（文件或目录）一律失败 → 创建独占天然成立；错误 kind 归为 AlreadyExists 映射 `DuplicateName`。
- **Unix 缺口补丁**：POSIX `rename(2)` 允许把目录 rename 到已存在的**空**目录上。上面的前置 `symlink_metadata` 检查堵住该缺口；窗口期竞态（锁外另一进程建同名目录）由导入互斥锁收敛到进程内一致，跨进程残余窗口靠 rename 失败兜底，行为仍是「失败报重名」，不产生覆盖。
- 专家落盘：同法，staging 文件 `.import-tmp-<name>.md` rename 到 `experts/<name>.md`；单文件 rename 目标已存在时两平台都失败，无缺口。
- 失败后 staging 由 TempImportDir Drop guard 清；rename 成功后 staging 已不存在，guard 清理 NotFound 静默忽略。

---

## 3. 导入互斥锁与写入顺序

```rust
// import.rs
static IMPORT_LOCK: Mutex<()> = Mutex::new(());
// lock().unwrap_or_else(|p| p.into_inner())——锁不投毒传播，导入不因单次 panic 永久卡死
```

- **位置**：import.rs 模块级进程内静态；**粒度 = 整次导入**（重名检查 → 落正本 → digests → sources 全程持锁），不是只锁 manifest——重名裁决必须与 rename 同锁，否则 TOCTOU 放行两个同名并发导入。
- 锁跨进程外 IO（git clone / HTTP / 解压），但导入是低频用户动作且同步函数（无 async），std Mutex 足够；不引入 tokio（forge-agents 无异步运行时）。
- **写入顺序**（spec：先正本后 manifest，同锁串行）：
  1. rename 正本（创建独占，重名最终裁决点）
  2. `digests::store` 记 canonical（复用 mod.rs `record_canonical`）
  3. `manifest::store` 写 sources
  2/3 失败 → 返回错误但**不回滚正本**（正本与手建条目完全同路径、自洽可读；sources 缺失仅损展示，日志级问题）。此取舍对齐 spec「任何失败零落盘」的口径边界：零落盘约束的是校验失败路径，落盘后段失败按部分成功上抛。

### manifest.rs 扩展

```rust
pub struct ManifestFile {
    #[serde(default)] pub disabled_skills: Vec<String>,
    #[serde(default)] pub disabled_experts: Vec<String>,
    #[serde(default)] pub sources: BTreeMap<String, String>, // name → URL 或 local:<名>
}
```

---

## 4. naming.rs 单路径分量检查与调用点清单

```rust
// naming.rs 新增；validate_name 原样保留
/// 单路径分量安全检查：read/save/delete/set_enabled 与解压条目段共用。
/// 拒：空、"."、".."、含 '/' '\\' ':' NUL、Windows 保留设备名（含带扩展名形式，如 CON.txt）、
/// 以 '.' 或空格结尾的段。不拒大小写与合法字符集之外的字符。
pub(crate) fn check_component(name: &str) -> Result<(), CapabilityError>; // InvalidName
```

- `validate_rel_path` 的 `Component::Normal` 分支改为逐段调用 `check_component`（保留既有 ADS 冒号/空段检查，收敛为一处）。
- **调用点改造清单**（capabilities/mod.rs，`naming::validate_name(name)?` → `naming::check_component(name)?`）：

| 函数 | 行（现状） |
|---|---|
| `read_skill` | L264 |
| `read_expert` | L274 |
| `save_skill` | L324 |
| `save_expert` | L345 |
| `delete` | L377 |
| `set_enabled` | L409 |

- **`validate_name` 保留入口**：`create_skill`（L233）、`create_expert`（L245）不变；`install_custom_skill` / `install_custom_expert` 入口**新增** `naming::validate_name(name)?`（评审裁决：派生名不合法允许导入，安装到 agent 时拒绝，由用户删除重建）。
- `check_duplicates`（内置重名）保留在 `create_*`；导入的重名检查走「内置清单 + 磁盘存在」双查，收敛到 rename_exclusive。

### frontmatter 一致性校验抽出

从 `save_skill`（L328–336）抽出：

```rust
// mod.rs，save_skill / import 共用
pub(crate) fn check_frontmatter_name(text: &str, expected: &str) -> Result<(), CapabilityError>;
```

导入侧用法：落正本前对 staged 副本的 SKILL.md / 专家 .md 调 `check_frontmatter_name`，名称不一致即拒绝（`CapabilityError::NameMismatch`，经 `ImportError::Name` 透传，code `ERR_CAPABILITY_NAME_MISMATCH`）；frontmatter 缺失或畸形视为无不一致、原样通过（安装时由 `render_expert` / save 路径再拒，与派生名不合法同口径）。save_skill / save_expert 保持既有拒绝语义不变。

---

## 5. 临时目录与 Windows 隔离点

```rust
pub(crate) struct TempImportDir { path: PathBuf }

impl TempImportDir {
    fn new(root: &Path) -> io::Result<Self> {
        let token = format!(
            "forge-import-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed) // AtomicU64，进程内唯一
        );
        let path = root.join(token);
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }
}

impl Drop for TempImportDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path); // 显式清理失败仅告警（eprintln，同 warn_backup_cleanup 口径）
    }
}
```

- 唯一 token：pid + 进程内单调计数器，不引入 uuid（forge-agents 依赖树无 uuid，计数器已满足「进程内唯一」）。
- git clone 子目录也落在同一个 TempImportDir 内（`clone` → 取子目录 → 视为 CopyDir 源）。
- **cfg(windows) 隔离点**（全部收在 import.rs，不落 UI）：
  - `is_windows_hidden(meta)`：`meta.file_attributes() & 0x2 != 0`（`FILE_ATTRIBUTE_HIDDEN`），经 `std::os::windows::fs::MetadataExt`；`#[cfg(not(windows))]` 下同名函数恒 false。仅本地文件夹复制遍历调用（压缩包内属性不可靠，只按名字判）。
  - 重解析点：复制遍历内 `meta.file_attributes() & 0x400 != 0`（`FILE_ATTRIBUTE_REPARSE_POINT`）即拒，同上 cfg 包裹。

---

## 6. 依赖选型

依赖树核查：根 Cargo.toml 与各 crate **均无 reqwest / zip / tar / ureq / flate2**（grep 证实），无法复用，全部新增。forge-agents 无异步运行时、kernel 同步风格，排除 reqwest（拉 tokio 全家）：

| 用途 | crate | 版本/feature | 理由 |
|---|---|---|---|
| HTTP 下载 | `ureq` | 默认（sync、rustls） | 同步阻塞 API 直接产 `impl Read`，零运行时依赖；体积远小于 reqwest |
| zip 解压 | `zip` | `default-features = false, features = ["deflate"]` | 唯一成熟 zip 读写库；关掉无关 feature 减依赖面 |
| tar 解压 | `tar` | 默认 | 流式 `Entry` 逐条目处理，天然满足「不用 Archive::unpack 一把梭」 |
| tar.gz 解压 | `flate2` | `default-features = false, features = ["rust_backend"]` | tar.gz/tgz 的 gzip 层；选 rust_backend（miniz_oxide，纯 Rust）避免系统 zlib |

- 三个版本挂根 Cargo.toml `[workspace.dependencies]`，forge-agents `[dependencies]` 引 `workspace = true`。
- 落地前跑 `cargo lint`（`docs/conventions/coding.md#deps`）：新增均为外部依赖，`internal_allowed` / `external_exclusive`（仅 rmcp/rusqlite/tokio/clap）不受影响，无需改 lints；`cargo deny`（deny.toml 在仓库根）与 `cargo machete` 过门为准，任一 crate 被拒则回报裁决再换型。
- 系统文件对话框用 gpui 0.3 自带 `App::prompt_for_paths`，不新增依赖（spec 已核销）。

---

## 7. forge-ui 侧：共享对话框落点与处理函数

- **落点**：`crates/forge-ui/src/common/widgets/import_dialog.rs`（新文件），在 `common/widgets/mod.rs` 登记。两页只装配，页面互不 import（lint `forge-ui-page-no-cross-import`：共用下沉 common/）。
- **不二次封装**：`widgets::segmented`（section.rs L96–112，`TabBar.segmented()` 已包装）、`widgets::dialog_footer_buttons`（dialog.rs L8）、`widgets::warning_alert` / `widgets::danger_alert`（alert.rs）、gpui-kit `Dialog`/`InputGroup`/`Attachment`/`DescriptionList`/`Notification`/`Spinner` 全部直用；import_dialog.rs 只写状态机与装配，不新增任何同语义薄包装。预览区取 gpui-kit `DescriptionList::horizontal()`（ui-usage §0 裁定 DescriptionList 优先于 kv_row）。
- 状态与装配形态沿用 `skills_page.rs` 的 `open_install_dialog` 模式（window.open_dialog + 实体状态），共享部分抽到 import_dialog.rs：

```rust
// common/widgets/import_dialog.rs
pub struct ImportDialogOptions {
    pub allow_dir: bool,        // 技能页 true 三段，专家页 false 两段（删段非禁用段）
    pub title: &'static str,    // 「导入技能」/「导入专家」
    pub hint: &'static str,     // §3.1 提示行文案，按页取
}

/// 段切换、输入、prompt_for_paths、预览、警告/错误行全部在此内聚；
/// 确认按钮回调把 ImportSource 交还页面，对话框不落盘不调 forge-agents。
pub struct ImportDialogState { /* source_tab, url, picked, preview, error, busy */ }

pub fn open_import_dialog(
    window: &mut Window,
    cx: &mut App,
    options: ImportDialogOptions,
    on_confirm: impl Fn(ImportSource, &mut Window, &mut App) + 'static,
);
```

- **页面处理函数**（对话框确认的唯一正式路径，无测试旁路）：

```rust
// skills_page.rs / experts_page.rs，同构
fn run_import(&mut self, window: &mut Window, cx: &mut App, source: ImportSource) {
    // busy 置位 → spawn 阻塞调用（std::thread 或 gpui 后台 executor）→
    // forge_agents::import(&ImportRequest::system(kind, source)) →
    // 成功：close_dialog + Notification::success + 列表重扫；失败：danger_alert 原位刷新、框不关
}
```

- 预览：输入即调 `forge_agents::preview_source(&source)`（URL 段纯字符串解析，无网络）；本地段同步快路径无骨架态（ui-usage §5）。
- forge-ui 依赖不变（仍只有 forge-agents 与 forge-mcp 等既有白名单面）；导入类型全部经 crate 根 re-export 引用（lint `forge-ui-no-kernel-internal-path`）。

---

## 8. file 级触点清单

| 文件 | 改动 |
|---|---|
| `Cargo.toml`（根） | `[workspace.dependencies]` 加 ureq / zip / tar / flate2 |
| `crates/forge-agents/Cargo.toml` | 引入上述四个 workspace 依赖；改后先跑 `cargo lint` |
| `crates/forge-agents/src/capabilities/import.rs` | 新建：ImportSource / ByteSource / TempRoot / 管道 / ImportError / TempImportDir / IMPORT_LOCK / rename_exclusive / cfg(windows) 属性位 |
| `crates/forge-agents/src/capabilities/mod.rs` | `pub mod import`；§4 六个调用点换 check_component；抽出 `check_frontmatter_name`；install_custom_* 加 validate_name；re-export 导入公开面 |
| `crates/forge-agents/src/capabilities/naming.rs` | 新增 `check_component`；`validate_rel_path` 逐段接入 |
| `crates/forge-agents/src/capabilities/manifest.rs` | `ManifestFile.sources`（`#[serde(default)]`） |
| `crates/forge-agents/src/lib.rs` | re-export `import::{import, preview_source, ImportRequest, ImportSource, ImportPreview, SourceShape, ImportError}` |
| `crates/forge-ui/src/common/widgets/import_dialog.rs` | 新建共享导入对话框（状态机 + 装配） |
| `crates/forge-ui/src/common/widgets/mod.rs` | 登记 import_dialog |
| `crates/forge-ui/src/skills_page.rs` | 页头「导入」按钮、装配对话框、`run_import` 处理函数 |
| `crates/forge-ui/src/experts_page.rs` | 同构，无文件夹段 |
| `crates/forge-ui/tests/` | 本地来源走查两例（技能文件夹、专家 .md），按 tests/AGENTS.md |

## 9. 未决事项

1. `ureq` / `zip` / `tar` / `flate2` 须实跑 `cargo deny` + `cargo machete` 确认；被拒则回报裁决再换型。

已裁决项（不再开放）：Git 子目录语法只支持 `…/tree/<ref>/<dir>` 形态（spec AC 已写），不做 `#subdir` 片段，`resolve` 的 URL 解析按此实现；上限初值 10 MiB / 10 MiB / 512；frontmatter 名称不一致按 spec AC 拒绝导入。
