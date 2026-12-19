# Studio 能力写路径：capabilities 模块与单项安装——架构设计

spec：`studio-capability-edit`。只写设计结论与依据，引用为真实代码 `文件:行号`。已定裁决不重开，本文在其上落形状。

## 0. 结论速览

- `capabilities` 模块落在 `crates/forge-agents/src/capabilities/`（不新增 crate），是自定义正本的唯一读写权威：正本、manifest、digests.json 三类文件都归它，公开 API 只收 `&Path`（forge 根）与名字，不露 forge-infra 类型；目录键 `capabilities.home` 在 forge_dirs 登记，模块内解析。
- 树复制例程落 `install/skill.rs`（新 `install_tree_dir` / `uninstall_tree_dir`），与既有 `install_dir` / `uninstall_dir` / `MANAGED_REL_PATHS` 并列：内置走定表、自定义走整树。
- 四个单项入口以新瘦身结构 `AssetEnv`（scope、两个根、时钟）为环境，`InstallRequest` 增 `custom_skills` / `custom_experts` 两个字段承接注入；安装只含已启用的过滤发生在调用方（经 capabilities 的列出 API），`run` 不读 forge 根。
- 摘要写入顺序：落盘成功 → 记摘要；渲染产物摘要在渲染后、写盘前对内存字节计算（不回读）；digests.json / manifest.json 一律经 `write_atomic`；状态判定纯函数放 capabilities，catalog 只合并与展示。

---

## 1. capabilities 模块的形状

### 1.1 forge_dirs 登记

在 `forge-infra/src/forge_dirs/mod.rs` 的 `registry()` 里、紧跟 `forge.home`（`forge_dirs/mod.rs:69-75`）之后插一条：

```rust
DirKeyEntry {
    key: "capabilities.home",
    description: "自定义技能与专家正本根目录（capabilities/，含 skills/、experts/、manifest.json、digests.json）",
    deps: &["forge.home"],
    params: &[],
    resolve: |_sources, resolved, _params| {
        let home = resolved.get("forge.home").ok_or(DirError::UnresolvedDep {
            key: "capabilities.home", dep: "forge.home".to_owned(),
        })?;
        Ok(home.join("capabilities"))
    },
}
```

登记序约束满足（被依赖键在前，`forge_dirs/mod.rs:65`）；`deps`/`UnresolvedDep` 写法参照 `spec.dossier_dir`（`forge_dirs/mod.rs:147-160`）。

### 1.2 路径由模块内解析——结论

**调用方只传 forge 根（`&Path`），目录路径由 capabilities 模块内解析，不自拼也不让调用方拼。** 依据与推演：

- forge-agents 依赖 forge-infra，可在模块内调 `forge_dirs::resolve`（`forge_dirs/mod.rs:236-260`）拿 `capabilities.home`；`DirSources` 只需填 `forge_home` 字段（解析闭包只读它，`forge_dirs/mod.rs:74`）。
- 公开签名若露 `DirSources`/`DirParams` 即命中 `forge-domain-api-no-infra-leak-short-agents` 的清单（`forge-domain-api-no-infra-leak.yml:113`），违背 ADR（`.forge/adr/2026-12-16-domain-api-self-contained.md:17`）。所以解析是私有步骤：`fn capabilities_root(forge_home: &Path) -> Result<PathBuf, CapabilityError>`，内部装 `DirSources { forge_home, .. }` 走 registry；公开面只见 `std::path::Path`。
- 与既有口径对齐：`InstallRequest.home_root` / `project_root` 也是裸 `&Path`（`install/mod.rs:77-78`），调用方（CLI / forge-ui 的 `InstallEnv`）已有 forge 根可传。

### 1.3 存储布局与数据结构

```text
<forge 根>/capabilities/
  skills/<name>/SKILL.md      ← 技能整树，根下必有 SKILL.md，其余任意不解释
  experts/<name>.md           ← 专家单文件
  manifest.json               ← { "disabled_skills": [name…], "disabled_experts": [name…] }
  digests.json                ← { "skills": {name: {canonical, agents:{cli_name: sha256}}},
                                  "experts": {…} }
```

- 启用态只记禁用名单（名单外即启用，spec.md:38）；skills / experts 分两个名单，二者名字空间独立。
- digests 每条目两类 sha256：`canonical`（正本）与 `agents.<agent>`（渲染产物）；agent 键用 `definition().identity.cli_name`——不含应用变体字面量（守 `lib.rs:78-89` 的变体扫描），且对 `session-identity-boundary` 改动稳健（cli_name 是 Identity 的既有字段，见 §6.3）。

### 1.4 公开 API 清单

子规则 g 对本目录按路径豁免（`forge-agent-single-source.yml` 子规则 g 的 `files.ignores` 增一行，见 §6.2），故以下函数**不再强行以 `Agent` 首参**；但仍不露 infra 类型：

```rust
pub struct CustomEntry {
    pub kind: CapabilityKind,        // Skill | Expert
    pub name: String,
    pub description: String,         // frontmatter 提取，缺失为空串
    pub enabled: bool,               // 名单外为 true
    pub canonical: Option<String>,   // sha256 hex；digests 缺失/不可读 → None
    pub agents: BTreeMap<String, Option<String>>, // cli_name → 上次安装渲染摘要
}
pub enum CapabilityKind { Skill, Expert }

pub fn list(forge_home: &Path) -> Result<Vec<CustomEntry>, CapabilityError>;
pub fn create_skill(forge_home: &Path, name: &str) -> Result<(), CapabilityError>;   // 落 frontmatter 模板
pub fn create_expert(forge_home: &Path, name: &str) -> Result<(), CapabilityError>;
pub fn read_skill(forge_home: &Path, name: &str)
    -> Result<BTreeMap<PathBuf, Vec<u8>>, CapabilityError>;   // 整树字节；越界/符号链接即错
pub fn read_expert(forge_home: &Path, name: &str) -> Result<String, CapabilityError>;
pub fn save_skill(forge_home: &Path, name: &str,
                  files: &BTreeMap<PathBuf, Vec<u8>>) -> Result<(), CapabilityError>;
pub fn save_expert(forge_home: &Path, name: &str, source: &str) -> Result<(), CapabilityError>;
pub fn delete(forge_home: &Path, kind: CapabilityKind, name: &str) -> Result<(), CapabilityError>;
pub fn set_enabled(forge_home: &Path, kind: CapabilityKind, name: &str, enabled: bool)
    -> Result<(), CapabilityError>;

// 安装编排包装（内部调用 install 单项入口，落盘成功后记渲染摘要）
pub fn install_custom_skill(forge_home: &Path, agent: Agent, env: &AssetEnv<'_>,
                            name: &str, emit: &mut dyn FnMut(bool, &str)) -> Result<(), CapabilityError>;
pub fn uninstall_custom_skill(forge_home: &Path, agent: Agent, env: &AssetEnv<'_>,
                              name: &str, emit: &mut dyn FnMut(bool, &str)) -> Result<(), CapabilityError>;
pub fn install_custom_expert / uninstall_custom_expert  // 同构

// 摘要读取与状态判定（供 catalog 与 CLI 复用，见 §4）
pub fn tree_digest(files: &BTreeMap<PathBuf, Vec<u8>>) -> String;
pub fn dir_digest(dir: &Path) -> Result<String, CapabilityError>;   // 落点现算（被手改判定）
pub fn rendered_digest(forge_home: &Path, kind: CapabilityKind, name: &str,
                       agent: Agent) -> Result<Option<String>, CapabilityError>;  // 重渲染现算
pub fn status(kind, name, agent) -> EntryStatus;                    // 纯判定，输入为三个摘要 + 在盘事实
```

要点：

- **名称校验**在 create/save 入口：小写字母数字连字符（spec.md:42）；与 `SKILLS` / `EXPERTS`（`assets.rs:7-35`）及既有条目重名即拒；技能保存校验根下有 `SKILL.md`、frontmatter `name` 与目录名一致。
- **保存专家的三 Agent 干跑**：`save_expert` 内对 `AGENTS` 逐个 `render_expert(definition, source)`（`render.rs`，门面 `lib.rs:59`），任一失败拒保存、零落盘（spec.md:57）。
- **保存即更新 canonical**：`save_skill` / `save_expert` 落盘成功后按刚写入的字节算 `tree_digest` 并写 digests.json（`agents.*` 不动）。
- **删除**：级联清理 manifest 名单与 digests 条目（spec.md:56）；已装落点的级联卸载由页侧先调 `uninstall_custom_*` 再 `delete`（§5）。
- **写入原子**：单文件复用 `install::write_atomic`（`install/mod.rs:26` 已 `pub(crate)`）；技能整树落「临时兄弟目录 + 目录级 rename」，与安装侧同一例程（§2）。
- **容错**（spec.md:54、56）：manifest 缺失/非法 → 视为空名单并经返回值或日志报告；digests 缺失/非法 → 视为空表，`canonical`/`agents` 记 `None`，状态「未知」；都不阻断 `list`。

### 1.5 公开 API 自洽核对

- 所有签名只含 `std` 类型（`Path`、`String`、`BTreeMap`）与本 crate 类型（`Agent`、`AssetEnv`、`CapabilityKind`），无 `forge_infra::` 限定、无 19 名机制层短名（`forge-domain-api-no-infra-leak.yml:113` 清单）。
- `install_custom_skill` 首参虽非 `Agent`，但该路径已被子规则 g 豁免；`AssetEnv` 内不含机制层类型（§3）。

---

## 2. 树复制例程：落 `install/skill.rs`

### 结论

字节级整树复制例程放 **`install/skill.rs`**，与既有写入/卸载例程并列，不进 capabilities。分界判据：capabilities 是「正本的权威与校验」，install 是「落点解释器」——复制到 `<skill_dir>/<name>/` 是落点行为，须与 `install_dir`（`skill.rs:48-75`）、`BackupBatch`（`skill.rs:14-46`）共享备份与原子机制，分开会复制粘贴备份逻辑。

```rust
// install/skill.rs 新增（pub(crate)，经 install 单项入口对外）
pub(crate) fn install_tree_dir(
    skill_dir: &Path,
    name: &str,
    files: &BTreeMap<PathBuf, Vec<u8>>,      // 字节级，不经字符串管道
    backup: Option<&mut BackupBatch>,
) -> io::Result<()>;

pub(crate) fn uninstall_tree_dir(skill_dir: &Path, name: &str) -> io::Result<()>;
```

行为逐条对应裁决（spec.md:44-49）：

- **字节级**：值类型 `Vec<u8>`，不经 `install_dir` 的 `String` 管道（既有 `install_dir` 保持不动，内置继续用）。
- **拒符号链接/非常规文件**：两处入口都拦——`read_skill` 读正本时复用 `collect_tree` 的判型（`skill.rs:157-170`）；`install_tree_dir` 写前对落点现状同样判型。错误上抛为 `io::Error(InvalidData)`，单项入口转 `InstallError::Io` 并 emit 报告。
- **整目录替换**：仿 `install_dir` 的分支（`skill.rs:55-70`），但自定义不走 `clean_stale_managed_files`（那是 `MANAGED_REL_PATHS` 定表逻辑，`skill.rs:202-231`）——已装树存在且与应落盘不一致时：项目级先 `BackupBatch` 备份（`copy_tree`，`skill.rs:175-200`）再 `remove_target`（`skill.rs:233-239`），字节级比对用 `trees_match` 的字节版（现有实现即按字节比，`skill.rs:121-125`）。
- **目录级原子**：整树写 `target_dir` 的临时兄弟目录（同父、前缀 `.tmp-`），全部成功后 `fs::rename` 换名；失败清理临时目录，不留半态。
- **路径越界校验**：`read_skill` / `save_skill` 对树内每个相对路径做分量检查：拒绝 `..`、绝对路径、盘符（Windows `C:` 形态）、空分量；越界即 `CapabilityError`。capabilities 树内新建与安装落盘两侧同用这一个校验函数。

### 与 `install_dir` / `MANAGED_REL_PATHS` 的分界

| | 内置条目 | 自定义条目 |
|---|---|---|
| 安装 | `skill::install_dir`（定表逐文件原子写，`install/mod.rs:285-288`） | `skill::install_tree_dir`（整树字节 + 整目录替换） |
| 清陈旧 | `clean_stale_managed_files` 按 `MANAGED_REL_PATHS`（`skill.rs:12`） | 不需要——整目录替换天然无孤儿 |
| 卸载 | `skill::uninstall_dir` 按定表逐文件（`install/mod.rs:248-250`） | `skill::uninstall_tree_dir` 整目录移除 |
| 二进制 | 不适用（内置都是文本） | 字节级 |

---

## 3. 四个单项入口与 `InstallRequest` 的关系

### 3.1 瘦身环境：新结构 `AssetEnv`，不复用 `InstallRequest` 字段子集

**结论：新建 `AssetEnv<'a>`，不复用 `InstallRequest`。** 理由：单项入口明确不含 exe / 执行器 / eager（spec.md:51），若复用 `InstallRequest` 则这些字段只能填哑值，语义撒谎且调用方被迫伪造 `exe` 与 `runner`；新结构让「环境缺什么」在类型上可见。

```rust
// install/mod.rs
pub struct AssetEnv<'a> {
    pub scope: Scope,
    pub home_root: &'a Path,
    pub project_root: &'a Path,
    pub now_utc: DateTime<Utc>,
}
```

- 四个字段正是 `install_assets` / `uninstall_assets` 实际用到的输入：skill_dir / agents_dir 由 `definition().install` 布局 + scope 根解析（`install/mod.rs:120-130` 同法），`BackupBatch` 用 `project_root` + `now_utc`（`skill.rs:21-30`）。不含 hooks 校验、MCP、permissions、托管块、registry——这些是 `run` 编排层的事（`install/mod.rs:131-175`），单项入口不碰。
- 类型全部为 std/本 crate（`Scope` 来自 `crate::layout`，门面 `lib.rs:28`），自洽。

### 3.2 四个入口签名

```rust
pub enum SkillRef<'a> {
    Builtin,
    Custom { files: &'a BTreeMap<PathBuf, Vec<u8>> },   // capabilities 读出的整树
}

pub fn install_skill(agent: Agent, env: &AssetEnv<'_>, skill: &SkillRef<'_>,
                     emit: &mut dyn FnMut(bool, &str)) -> Result<InstalledDigest, InstallError>;
pub fn uninstall_skill(agent: Agent, env: &AssetEnv<'_>, name: &str,
                       emit: &mut dyn FnMut(bool, &str)) -> Result<(), InstallError>;
pub fn install_expert(agent: Agent, env: &AssetEnv<'_>, expert: &ExpertRef<'_>,
                      emit: &mut dyn FnMut(bool, &str)) -> Result<InstalledDigest, InstallError>;
pub fn uninstall_expert(agent: Agent, env: &AssetEnv<'_>, name: &str,
                        emit: &mut dyn FnMut(bool, &str)) -> Result<(), InstallError>;

pub struct InstalledDigest { pub rendered_sha256: String }   // 本 Agent 落点内容的树摘要
```

- 首参 `Agent`，满足子规则 g（不占豁免面）。
- `emit` 沿用 `run` 的报告通道形状（`install/mod.rs:106`）。
- **摘要返回而非自记**：install 入口算出落点内容摘要返回（渲染后、写盘前对内存字节算，见 §4.2）；记入 digests.json 由 capabilities 包装层做（`capabilities::install_custom_skill` 内「先调入口、成功后 `record`」）。这样 install 不依赖 forge 根语义（`AssetEnv` 里只有 Agent 落点根），职责边界干净：install 管落盘，capabilities 管摘要账本。
- 自定义技能安装 = `install_tree_dir`；内置技能安装 = 既有 `render_skill_files` + `install_dir`（`install/mod.rs:285-288` 原步骤原样复用）。自定义专家安装 = `render_expert(definition, source)` + `write_atomic`（形态同 `expert.rs:17-34`，新增 `expert::install_custom` pub(crate)）；卸载自定义专家按 marker 判归属后删（同 `expert.rs:36-54` 的形态分支）。

### 3.3 `InstallRequest` 承接注入

```rust
pub struct CustomSkill<'a>  { pub name: &'a str, pub files: &'a BTreeMap<PathBuf, Vec<u8>> }
pub struct CustomExpert<'a> { pub name: &'a str, pub source: &'a str }
// InstallRequest 增两字段（默认空切片语义由构造方给 &[]）：
pub custom_skills: &'a [CustomSkill<'a>],
pub custom_experts: &'a [CustomExpert<'a>],
```

`run` 遍历点改动（最小侵入）：

- **安装侧** `install_assets`（`install/mod.rs:261-300`）：`SKILLS` 循环（285-288）之后追加自定义循环——对 `request.custom_skills` 逐条 `skill::install_tree_dir`；`expert::install`（289）之后对 `request.custom_experts` 逐条渲染落盘。损坏条目 fail-closed：任一条目树非法（缺 SKILL.md / 符号链接）即整装中止并报出条目名（与单条渲染失败即中止一致，`install/mod.rs:286` 的 `?` 语义）。
- **卸载侧** `uninstall_assets`（`install/mod.rs:233-255`）：`SKILLS` 卸载循环（248-250）后对 `request.custom_skills` 逐条 `uninstall_tree_dir`；`expert::uninstall`（251）后对 `request.custom_experts` 逐条按 marker 删。**卸载含全部注入条目，不论启用**（spec.md:50）。
- **「安装只含已启用」的实现位置**：在调用方。capabilities 提供 `list`（含 `enabled`），CLI / 页面装 `InstallRequest` 时安装注入 `enabled == true` 的条目、卸载注入全部；`run` 不读 forge 根、不知 manifest 存在（spec.md:50）。两处调用方共用同一 capabilities API，口径天然一致。
- **无 manifest 即无自定义**：`list` 返回空 → 注入空切片 → 既有 golden 不变。
- `InstallRequest::system` 归壳 spec（studio-shell-skills-experts §4，`design/architecture.md:138-157`）：本 spec 只加两个字段，构造函数签名由壳 spec 的裁决给出，字段默认 `&[]`。

---

## 4. 摘要的写入顺序与一致性

### 4.1 落点与时序

```text
保存正本   save_*:      落盘（原子） ──成功──▶ 算 canonical ──▶ 写 digests.json（write_atomic）
单项安装   install_*:   落盘（原子） ──成功──▶ install 返回 InstalledDigest ──▶ capabilities 记 agents.<agent>
整体安装   run:         run Ok 返回后，调用方对本次注入的每条自定义条目记 agents.<agent>（逐 Agent 记）
卸载       uninstall_*: 清落盘 ──成功──▶ capabilities 清 agents.<agent> 条目
删除条目   delete:      级联卸载完成后 ──▶ 删 digests 整条 + manifest 名单清理
```

- 「落盘成功 → 记摘要、落盘失败 → 不记」（spec.md:53）由顺序保证：摘要写入永远在落盘调用返回 `Ok` 之后。
- 整体安装（`forge install`）的摘要记录同样在调用方：CLI 拿到 `run` 的 `Ok` 后调 `capabilities::record_rendered(...)` 逐条记。崩溃窗口 → 某 Agent 条目缺失 → 状态「未知」，符合 spec.md:54 的容错语义，不做补偿写。

### 4.2 渲染产物摘要的计算点

**渲染后、写盘前，对内存字节计算；不写完读回。** 依据：

- 渲染确定性是裁决前提（spec.md:52「渲染确定性保证等价」），内存字节与最终落盘字节一致；回读多做一次全树 IO 且引入读时窗口。
- 内置技能：`render_skill_files` 产出的 `BTreeMap<PathBuf, String>` 直接喂 `tree_digest`；自定义技能：落盘内容即正本字节，`InstalledDigest` 等于 canonical（跨 Agent 天然一致）。
- 摘要算法（唯一实现，crate 根中立叶子模块 `src/digest.rs`）：相对路径分隔符归一为 `/`，按归一路径的 UTF-8 字节序排序，逐文件 `sha256(file_bytes)`，再对逐行 `<归一路径>\n<文件sha256>\n` 拼接做总 sha256。与遍历顺序、平台分隔符无关（spec.md:55，AC G1-3）。capabilities 与 install 都从 `digest.rs` 引入，二者不互相引用摘要助手。

### 4.3 digests.json 与 manifest.json 的原子写与崩溃窗口

- 两文件都经 `write_atomic`（`install/mod.rs:26`）：临时文件写全 → rename。崩溃窗口只剩「旧版或新版」二值，不存在半截 JSON；半截临时文件残留由下次写入覆盖同前缀，读取端只认正式名。
- digests 是多字段单文件，崩溃可能丢「最后一次安装的 agents.<agent>」，语义收敛为「未知」而非误报——这正是裁决选「未知」的原因（spec.md:54）。
- 状态判定函数放 **capabilities**（`pub fn status`，§1.4）：它需要读 digests、按需重渲染（调本 crate 的 `render_*`）、算落点摘要——这些语义都属能力域；catalog（forge-ui）只做合并（内置 + 自定义两清单）与展示，不复制判定逻辑（「catalog 读、capabilities 写」，但 capabilities 的 status 是只读判定，catalog 是它的调用方）。

---

## 5. 页面侧：技能页 / 专家团页的状态扩展

### 结论

- **状态扩展**（沿用壳 spec 三段式，`studio-shell-skills-experts/design/architecture.md:49-61`）：
  - `SkillsState` 增：`edit: Option<EditDraft>`（`EditDraft { name, files, is_new }`——技能编辑态是整树缓冲，文件树页内新建文件/子目录改的是缓冲，保存时一次 `save_skill`）、`install_pick: Option<InstallPick>`（安装对话框：候选 Agent 下标集合 + 待装条目名）、`reports: Vec<ReportLine>`（报告区）。专家团页同构（`ExpertDraft { name, source, is_new }`）。
  - `Entry` 扩展：`origin: Origin`（`Builtin | Custom`）+ `enabled: bool` + `status` 从二元（Installed/Missing/Foreign）扩为 `EntryStatus { Installed, Missing, Foreign, Stale, PendingUninstall, Unknown }`。`Stale` = 重渲染摘要 ≠ 记录（capabilities::rendered_digest 对比）；`PendingUninstall` = 已装但 `enabled == false`；`Unknown` = 摘要记录缺失/不可读；「被手改」= `capabilities::dir_digest`（落点现算）≠ 记录的渲染摘要，页面以徽标/提示呈现。摘要展示前 8 位（spec.md:55）。
- **catalog 与 capabilities 的边界**：catalog 保持纯读——`rescan` 扩为「内置清单（现状逻辑）+ `capabilities::list` 合并」，每条自定义条目的 status 调 `capabilities::status`，落点事实（在盘、形态）仍走 catalog 既有的 `skill_state` / `expert_state`（`architecture.md:105-106`）；capabilities 的写 API 页面一律经它调，不自己拼落点路径。catalog 不新增写函数。
- **写动作的后台执行与重扫**：全部沿用壳 spec §4 的形态（`architecture.md:120-137`）——确认对话框（`dialog`）→ `cx.spawn` + `background_executor().spawn` 执行 `capabilities::*` 同步函数 → 报告行收集回 UI → `finish_run` 内 `catalog::rescan` + `set_global` → 各页 `observe_global` 刷新徽标。执行期间 `busy` 禁用按钮。删除对话框按 `Entry.agents` 列出已装 Agent，确认后后台执行「逐 Agent `uninstall_custom_*` → `capabilities::delete`」，不留孤儿。
- **内置条目**：`Origin::Builtin` 渲染为「内置」徽标，编辑/删除/启用入口不渲染（spec.md:98）。

---

## 6. 模块清单、依赖方向、冲突面

### 6.1 模块清单与依赖

```text
crates/forge-infra/src/forge_dirs/mod.rs     登记 capabilities.home（§1.1）
crates/forge-agents/src/capabilities/        新模块：mod.rs（API/错误/状态判定）、manifest.rs、digests.rs、
                                             naming.rs（digests.json 账本与命名校验；树摘要下沉 digest.rs）
crates/forge-agents/src/digest.rs            中立叶子模块：file_digest / tree_digest（唯一实现），
                                             capabilities 与 install 都从它引，不互相引用
crates/forge-agents/src/install/mod.rs       AssetEnv、CustomSkill/CustomExpert、InstallRequest 两字段、
                                             四个单项入口、run 遍历点扩展
crates/forge-agents/src/install/skill.rs     install_tree_dir / uninstall_tree_dir / write_tree_atomically（整树原子写唯一例程，
                                             pub(crate)，capabilities::save_skill 共用）
crates/forge-agents/src/install/expert.rs    install_custom / uninstall_custom（pub(crate)）
crates/forge-agents/src/lib.rs               pub mod capabilities + 门面 pub use；扫描清单无需改
                                             （新文件自动入扫描，capabilities 源码无 Agent:: 变体）
crates/forge-agents/Cargo.toml               增 sha2 依赖
lints/rules/forge-agent-single-source.yml    子规则 g ignores 增一行（§6.2）
crates/forge-ui/src/{skills_page,experts_page,catalog}.rs   §5
```

```mermaid
flowchart LR
    subgraph fa["forge-agents"]
        DIG["digest.rs\nfile_digest / tree_digest"]
        CAP["capabilities\n正本/manifest/digests/状态判定"]
        INST["install\nrun + 四个单项入口 + AssetEnv"]
        SKILL["install/skill.rs\ninstall_dir | install_tree_dir"]
        EXP["install/expert.rs"]
        DEF["definition/assets/render\n(既有)"]
    end
    FI["forge-infra\nforge_dirs (capabilities.home)"]
    CLI["forge-cli\n(forge install/uninstall)"]
    UI["forge-ui\ncatalog + 两页"]
    CAP -->|"解析 capabilities.home（私有）"| FI
    CAP -->|"读正本→调单项入口→记摘要"| INST
    CAP -->|"算摘要"| DIG
    INST -->|"算落点摘要"| DIG
    INST --> SKILL
    INST --> EXP
    CAP -->|"save_skill 共用 write_tree_atomically"| SKILL
    CAP --> DEF
    INST --> DEF
    CLI -->|"list(enabled) 注入 InstallRequest"| INST
    UI -->|"list/status/save/install_custom_*"| CAP
    UI -->|"catalog 读落点/内置"| DEF
```

依赖方向不变量：forge-ui 仍只依赖 forge-agents 与 forge-mcp（G4）；capabilities 与 install 同 crate 互调，方向是 capabilities → install（install 不 back-call capabilities，摘要账本只由 capabilities 写）；摘要助手（digest.rs）与整树原子写例程（install/skill.rs `write_tree_atomically`）各只有一份实现，capabilities 只引不复写；forge-infra 只被私有解析触到，公开面零泄漏。

### 6.2 lint 豁免写法与冲突面

`lints/rules/forge-agent-single-source.yml` 子规则 g（`forge-agent-single-source-fn-first-param`，yml:184-246）的 `files.ignores`（现无文件级 ignores，yml:189-191）加：

```yaml
ignores:
  - "crates/forge-agents/src/capabilities/**"
  - "**/tests.rs"
  - "**/tests/**/*.rs"
```

只动子规则 g；主规则与其余子规则 ignores 不动——capabilities 代码仍禁 `.claude` 等字面量与 `Agent::` 变体匹配（spec.md:58）。rule-tests 只写规则本体正反用例，路径豁免靠 ast-grep 全仓回扫核实。

### 6.3 与两个并行 spec 的冲突面与时序

- **`domain-api-leak-paydown`（in_progress）**：动 `lints/rules/forge-domain-api-no-infra-leak.yml` 的 `short-agents` ignores（现豁免 `crates/forge-agents/src/install/mod.rs`，yml:92）与 `InstallRequest::system` 归壳（其 ADR 影响条款，`adr:30`）。
  - 冲突核对：本 spec 给 `InstallRequest` 加的两个新字段类型是本 crate 的 `CustomSkill/CustomExpert` + std 引用切片，**不引入任何 19 名机制层短名**（`forge-domain-api-no-infra-leak.yml:113` 清单逐一核对：`Scope`、`Path`、`BTreeMap`、`DateTime` 均不在清单）——paydown 将来收紧或摘除 `install/mod.rs` 的 ignore 时，本 spec 的新字段不会成为新违规。无规则死锁。
  - 时序建议：本 spec 的 install/mod.rs 改动在 paydown 对该文件的 ignore 清理**之后**合入（同文件改动的顺序冲突，非语义冲突）；若并行，paydown 摘 ignore 时以当时 lint 结果为准，本字段天然绿。
- **`session-identity-boundary`（approved）**：改 `definition.rs`（前缀表迁 dispatch、forge-mcp 解依赖 forge-agents）。
  - 冲突核对：capabilities 依赖 definition 的点只有 `identity.cli_name`（digests 键）与 `install` 布局——都是 Identity/InstallDefinition 的既有字段，不在该 spec 的迁移面（会话前缀表）内。无语义冲突。
  - 时序建议：digests.json 的 agent 键从第一天就用 `cli_name`，边界落地后键语义不变；若该 spec 尚未合入，`definition.rs` 的并发改动与本 spec 无交集文件（本 spec 不改 definition.rs），可并行。
- **`studio-shell-skills-experts`（approved，前置）**：`InstallRequest::system` 构造函数归它（`architecture.md:299-301`）；本 spec 增字段后其构造函数需补 `custom_skills: &[]` / `custom_experts: &[]` 默认值——这是对该 spec 产物的追加改动，拆解时登记为本 spec 的 forge-agents 触点。

### 6.4 G1–G4 对齐表

| Goal | 设计落点 | AC 对应 |
|---|---|---|
| G1 自定义正本存储 | forge_dirs 登记（§1.1）；capabilities 模块 API / manifest / digests / 名称与越界校验（§1.3-1.5）；原子写复用 `write_atomic` + 整树临时目录 rename（§1.4、§2）；canonical 在 save 时记（§4.1）；lint 豁免（§6.2）；集成测试经 `forge_home` 传临时目录 | spec.md:86-88 全条 |
| G2 按单项安装与卸载 | `AssetEnv` + 四入口签名（§3.1-3.2）；`install_tree_dir` / `uninstall_tree_dir`（§2）；`InstallRequest` 两字段与 run 遍历点（§3.3）；启用过滤在调用方、卸载含全部（§3.3）；损坏 fail-closed；InstalledDigest 返回、capabilities 记账（§3.2、§4.1） | spec.md:90-92 |
| G3 界面写路径 | 页状态扩展 `edit` / `install_pick` / `reports` 与 `EntryStatus` 六态（§5）；待更新/被手改/未知判定走 `capabilities::status`（§4.3）；安装对话框多选 Agent 下标；删除确认列落点 + 级联卸载；后台执行 + rescan + Global 广播沿用壳 spec §4 形态（§5）；内置只读 | spec.md:94-98 |
| G4 质量门 | 不新增 crate；forge-ui 依赖集不变（§6.1 依赖图）；公开签名零 infra 泄漏（§1.5）；release 截图取证沿用壳 spec 走查口径 | spec.md:100-101 |

## 时序图：保存 → 安装 → 摘要 → 状态判定

```mermaid
sequenceDiagram
    participant P as 页面(skills_page)
    participant C as capabilities
    participant I as install(单项入口)
    participant D as 落点(<skill_dir>/<name>/)
    participant G as digests.json
    P->>C: save_skill(forge_home, name, files)
    C->>C: 名称/越界校验
    C->>D: 整树写临时兄弟目录 → rename（原子）
    C->>G: tree_digest(内存字节) 记 canonical（write_atomic）
    P->>P: 重扫：catalog::rescan → set_global
    Note over P: 徽标 = 待更新（重渲染摘要 ≠ 记录）
    P->>C: install_custom_skill(forge_home, agent, env, name)
    C->>I: install_skill(agent, env, Custom{files})
    I->>D: 已装树与应落盘不一致→备份+整目录替换；写临时目录→rename
    I-->>C: InstalledDigest{rendered_sha256}
    C->>G: 记 agents.<cli_name>（落盘成功后才记）
    C-->>P: Ok（报告行）
    P->>P: rescan → 徽标 = 已装
    P->>C: status(kind, name, agent)
    C->>C: 重渲染算摘要 A；读 G 记录 B；落点现算 C
    C-->>P: A≠B→待更新；C≠B→被手改；B 缺失→未知；否则已装
```
