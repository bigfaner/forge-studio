# 架构设计：spec-interview-mcp

> 对应 Spec：`.forge/specs/spec-interview-mcp/spec.md`（裁决 27 条已定，不重议）。
> 参照实现：dsh-forge `plugins` worktree @ `91a4736d`，功能地图 `.forge/spikes/dsh-forge-function-map/`。
> 本文只写结构与边界的结论；工具契约见同目录 `api-usage.md`。

## 1. 总体结构与依赖方向

五个 crate，依赖方向单向：`forge-cli → forge-mcp → forge-spec → forge-infra → forge-db`，forge-spec 另直接依赖 forge-db。

```mermaid
flowchart LR
    subgraph forge-cli["forge-cli（bin）"]
        main["main.rs<br/>mcp 与 install 子命令装配"]
        inst["install/<br/>托管块 · 专家 · mcp.json · claude"]
        assets["assets/<br/>grilling.md · tenets.md · experts/*.md"]
    end
    subgraph forge-mcp["forge-mcp（lib）"]
        srv["server<br/>rmcp ServerInfo + stdio"]
        gate["tool-facing service<br/>MCP 策略门"]
        tools["tools<br/>20 个工具"]
        rend["render · errors<br/>回执与错误映射"]
    end
    subgraph forge-spec["forge-spec（lib）"]
        svc["services<br/>规格 / 路线图 / 里程碑"]
        repo["repos（八张表仓储）"]
        mach["machines（四台边表）"]
        mig["migrations.rs（迁移语句）"]
        docw["doc_writer（落盘）"]
    end
    subgraph forge-infra["forge-infra（lib）"]
        fh["forge_home（四级发现）"]
        dkeys["forge_dirs（九键注册表）"]
        pkey["project_key"]
        sm["status_machine（通用引擎）"]
        tiers["tiers（六档词表）"]
        ports["ports（测试缝）"]
    end
    subgraph forge-db["forge-db（lib）"]
        openm["open（开库与迁移）"]
        dg["digest（指纹）"]
    end
    main --> srv
    inst --> ports
    srv --> gate --> svc --> repo --> openm
    svc --> mach
    svc --> docw
    svc --> mig --> openm
    mach --> sm
    tools --> gate
    tools --> dkeys
    tools --> pkey
    dkeys --> fh
    pkey --> fh
    pkey --> ports
    fh --> ports
```

- 依赖方向单向，违规依赖靠 Cargo 依赖闭包机械守住，不靠约定：
  - **forge-db 不依赖 forge-infra**：forge-db 的 Cargo.toml 不出现 forge-infra，它只有开库、迁移、指纹——不含任何路径、键、状态机。
  - **forge-mcp 不依赖 forge-cli**：forge-mcp 的 Cargo.toml 不出现 forge-cli（也不含 rmcp 之外的入口装配），二进制只在 forge-cli。
  - **forge-infra 不含任何 spec 字样**：契约测试扫 forge-infra 的公开 API 与源码无 `spec` 字样；目录键注册表里的 `spec.dir`、`spec.dossier_dir` 是键名字符串（数据），不构成对规格域的类型依赖。
- **forge-db 不含规格业务规则**：任何 `spec_*` 表名、边表、状态值都不出现在 forge-db。
- **forge-spec 不依赖 rmcp**：forge-spec 的对外面是纯 Rust 函数与结构体（入参结构体、返回 Result），MCP 的参数 JSON ↔ 结构体转换、工具描述、错误码到 MCP 错误的映射全部在 forge-mcp。
- **MCP 是协议适配，不是命令行**：工具层独立成 forge-mcp，节点 6 在这里扩任务与 bug 的工具；forge-cli 只剩两个子命令的装配与 install，内嵌方法文本与专家档案。
- 界面节点（总纲后续）复用 forge-spec：直接调 services 层，actor 传 `ui`；不经过 forge-mcp 的策略门。

## 2. 模块清单与对外接口

### 2.1 forge-db（只有数据库）

| 模块 | 职责 | 关键接口（签名级） |
|---|---|---|
| `lib.rs` | 模块声明与重导出 | — |
| `open.rs` | 开库、PRAGMA、迁移编排、四种打开判定 | `pub fn open_database(file: &Path, domain: &str, migrations: &[Migration]) -> Result<Connection, OpenError>`；`pub fn open_readonly(file: &Path) -> Result<Connection, OpenError>` |
| `migrations.rs` | `Migration` 类型与机制表 | `pub struct Migration { pub version: u32, pub statements: Vec<String> }`；机制表 `schema_meta`/`migration_digests` 的建表与升级（空域名旧形状行的 `ALTER TABLE` 改造） |
| `digest.rs` | 指纹 | `pub fn digest_of(statements: &[String]) -> String` |

forge-db 不含路径发现、目录键、项目键、状态机引擎、档位词表与测试缝——它们全部在 forge-infra。

### 2.2 forge-infra（跨域机制，按 feature 分组）

模块按子模块分目录；Cargo feature 两组：`paths`（三个路径相关模块）与 `machine`（引擎与词表）。`ports` 不挂 feature、无条件编译（被两组与 forge-spec、forge-cli 共用，见 4.4）。

| feature | 模块 | 职责 | 关键接口（签名级） |
|---|---|---|---|
| `paths` | `forge_home/` | forge 根四级发现 | `pub fn discover_forge_home(probe: &impl EnvProbe) -> ForgeHome`（含 `root: PathBuf`、`level: FoundLevel`、`created: bool`） |
| `paths` | `forge_dirs/` | 目录键注册表（九键）与解析 | `pub struct DirKeyEntry { key, description, deps, params, resolve }`；`pub fn registry() -> Vec<DirKeyEntry>`；`pub fn resolve(entries: &[DirKeyEntry], sources: &DirSources, params: &Params) -> Result<ResolvedDirs, DirError>` |
| `paths` | `project_key/` | 项目键派生与归拢 | `pub fn derive_dir_name(canonical: &str) -> String`；`pub fn resolve_project_key(raw: &Path, deps: &ProjectKeyDeps) -> Result<ProjectKeyResolution, KeyError>` |
| `machine` | `status_machine/` | 通用状态机引擎 | `pub struct StateMachine<S> { initial: S, edges: … }`；`StateMachine::define(config) -> Result<Self, MachineError>`（构建期校验）；`can_transition(&self, from, to) -> bool`；`edge_meta(&self, from, to) -> EdgeMeta { human_only, note_required }`；`assert_transition(&self, from, to) -> Result<(), MachineError>`；`available_transitions(&self, from) -> Vec<(S, EdgeMeta)>` |
| `machine` | `tiers/` | 六档词表与旧值换算 | `pub const DELIVERY_TIERS: [Tier; 6]`；`pub const TIER_MEANINGS: …`；`pub fn normalize_tiers(values: &[String]) -> Vec<Tier>`；`pub fn tiers_description() -> String` |
| 无（无条件编译） | `ports.rs` | 测试缝 traits | `EnvProbe` / `CommandRunner` / `Canonicalize` / `Clock` / `HomeRoot`（形状见 4.4） |

- 两个 feature 的依赖各自封闭：`paths` 依赖 `ports`（`EnvProbe`、`Canonicalize`、`CommandRunner` 供 `forge_home`、`project_key` 使用）；`machine` 依赖 `ports` 的 `Clock`（换算与测试时间）——`ports` 是两组的共同底座，故不挂 feature。`paths` 与 `machine` 之间互不依赖。
- 引擎与边表分开：`status_machine` 对状态类型泛型（`S: Copy + Eq + std::hash::Hash`），不含任何 `SpecStatus` 等具体类型；四台边表在 forge-spec `machines.rs`。
- lib.rs 按 feature 声明模块并重导出；forge-spec 同时启用两组 feature，只取单组的下游按需启用。

## 3. 开库流程与 Spec 3.6 四种判定的落点

`open_database` 的固定次序（单函数、无分支逃逸）：

```mermaid
flowchart TD
    a[open file<br/>WAL + busy_timeout=5000 + foreign_keys=ON + 回读断言] --> b[机制表 ensure<br/>schema_meta / migration_digests<br/>空域名旧形状行 ALTER 改造为分域形状]
    b --> c[读本域版本 schema_meta.domain=domain]
    c --> d{本域版本 vs 代码上限 3}
    d -->|高于上限| e[拒开：版本超前]
    d -->|一致或更低| f{逐版本核对 migration_digests 指纹}
    f -->|本域已应用版本指纹不一致| g[拒开：版本差]
    f -->|本域已应用版本缺指纹行| h[回填：按当前语句集算指纹写入]
    f -->|一致| i{有待应用迁移?}
    i -->|是 且 库文件已存在| j[备份 VACUUM INTO<br/>fail-closed]
    i -->|否 或 空库| k[逐版迁移]
    j --> k
    k --> l[每版：BEGIN IMMEDIATE<br/>事务内先重读版本<br/>PRAGMA defer_foreign_keys=ON<br/>执行语句 + 写版本行 + 写指纹行<br/>COMMIT]
    l --> m[返回 Connection]
```

四种判定各落一个私有函数，`open.rs` 内一测一判定：

| 判定 | 落点函数 | 行为 |
|---|---|---|
| 本域指纹不一致 → 拒开 | `check_digests` | 读 `(domain='spec', version)` 的 digest 与 `digest_of` 比对，不等即 `OpenError::DigestMismatch { version, expected, found }` |
| 本域已应用版本缺指纹 → 回填 | `backfill_missing_digests` | digest 行缺席而版本行在场的版本，按当前语句集算指纹补写（不做指纹比对） |
| 本域版本高于上限 → 拒开 | `check_version_ceiling` | `MAX(version) > migrations.last().version` 即 `OpenError::VersionAhead { found, max }` |
| 空域名旧形状行 → 警告照开 | `ensure_mechanism_tables` | 发现 `domain=''` 的旧行（或缺 `domain` 列的旧表）时经 `eprintln!` 写一行警告到标准错误，随后完成改造照常打开 |

- 版本门与指纹校验只读本域行，`WHERE domain = ?`；空域名行不参与判定（Spec 裁决 25）。
- **迁移语句**：v1→v3 的语句文本原样从参照 `plugins/spec/host/db/migrations/version-{1,2,3}.ts` 抄入 forge-spec 的 `migrations.rs`，forge-cli 装配时传给 `open_database`；语句是纯字符串数组。
- **指纹的 Rust 等价实现**：`digest_of = SHA-256(serde_json::to_string(statements)?)`，对字符串数组的序列化不会失败，错误原样上抛而不用 `unwrap`。`serde_json::to_string(&Vec<String>)` 与 JS `JSON.stringify(string[])` 逐字节一致（无空格分隔、非 ASCII 原样输出、控制字符与引号转义规则相同）；固化的三个真实库指纹是契约测试的期望值。
- **备份命名**：`{db 文件全路径}.bak-{YYYY-MM-DD}-pre-v{目标版本}`，日期取 UTC（`Utc::now().format("%Y-%m-%d")`，同参照）；先 `VACUUM INTO '{同名}.{pid}.tmp'` 再改名为落点，落点已存在则不覆盖（fail-closed：任一步失败删临时文件并拒迁移）。
- 忙语义：`busy_timeout = 5000`；写冲突由 rusqlite 返回 busy 错误原样上抛，不重试包装。

## 4. forge 根发现、目录键、项目键（均在 forge-infra）

### 4.1 forge 根四级发现（forge-infra::forge_home，feature `paths`）

按序探测，前三级以「库文件 `{root}/db/forge/forge.db` 已存在」为命中条件，第四级无条件命中并新建：

1. `FORGE_HOME` 环境变量
2. `DSH_HOME` 环境变量下的 `forge`
3. `%APPDATA%\dsh-desktop\harness\forge`
4. `~/.dsh/forge`

探测顺序经 `EnvProbe` 注入（环境变量读、路径存在性判），生产探针读真实环境，测试探针给临时目录与假变量。

### 4.2 目录键注册表（forge-infra::forge_dirs，九键，feature `paths`）

| 键 | 参数 | 依赖 | 解析规则 |
|---|---|---|---|
| `forge.home` | 无 | 无 | forge 根（发现结果） |
| `project.runtime_dir` | 无 | forge.home、projectRoot | `{forge.home}/projects/{derive_dir_name(projectRoot)}` |
| `project.docs_dir` | 无 | workspaceRoot | `{workspaceRoot}/.forge/docs` |
| `project.probes_dir` | 无 | workspaceRoot | `{workspaceRoot}/.forge/probes` |
| `project.spikes_dir` | 无 | workspaceRoot | `{workspaceRoot}/.forge/spikes` |
| `project.tmp_dir` | 无 | workspaceRoot | `{workspaceRoot}/.forge/tmp` |
| `project.worktrees_dir` | 无 | workspaceRoot | `{workspaceRoot}/.forge/worktrees` |
| `spec.dir` | slug | workspaceRoot | `{workspaceRoot}/.forge/specs/{slug}` |
| `spec.dossier_dir` | slug、localId | spec.dir | `{spec.dir}/issues/{localId}` |

- `workspaceRoot` = 本次调用的项目检出根（project_path 规范化后的真实路径）；`resolve` 是纯函数零 IO。
- 描述文本与参照 `plugins/project/host/dirs/project-entries.ts`、`plugins/spec/host/forge-dir-entries.ts` 逐字一致（含探针/Spike 的长描述）。
- `forge_dirs` 回执（forge-mcp 组装）里，解析到的 forge 根由 `forge.home` 那一行给出，不另加顶层字段；目录键行形状同参照：`{dirKey, dir|null, params?, description}`——见 `api-usage.md`。
- `spec.dir`、`spec.dossier_dir` 两个键以字符串数据登记在 forge-infra，键名含 `spec` 不构成对规格域的类型依赖（守约口径见第 1 节）。

### 4.3 项目键派生（forge-infra::project_key，feature `paths`）

流程同参照 `lib/path/src/project-key.ts` 与 `derive-dir.ts`：

1. **可达性门**：`project_path` 必须是绝对路径且真实可达，否则 `KeyError::Unresolvable`（相对路径/不可达各一个码）。真实路径取 `std::fs::canonicalize`——Windows 下同时收敛大小写、junction、8.3 名，这保证「仅大小写不同的变体算出同一个键」。
2. **归拢预检**：规范化后路径含 `[\\/]\.forge[\\/]worktrees[\\/]/` 标记才调 git（`git worktree list --porcelain` 经 `CommandRunner` 缝），清单含该路径则取首条目主根重写为 cwd 同分隔符拼写再规范化；git 失败或清单不含则回退 cwd 键。
3. **派生**：`{flatten}@{hash8}`——flatten = 分隔符归一（`/`→`\`、去尾分隔符）后去盘符冒号、`\`→`-`；hash8 = SHA-256(归一拼写, UTF-8) 前 8 位小写 hex。**派生输入是归一拼写而非小写折叠**——大小写一致性来自第 1 步的真实路径，派生本身大小写敏感（同参照）。
4. 本切片 `registryQuery` 恒返回空（不查项目注册表，Spec 3.4）。

### 4.4 测试缝的形状（Spec 4.3）与贯通

五个缝定义在 forge-infra 的 `ports.rs`（一处声明），供 forge-infra 自身、forge-spec 与 forge-cli 使用：

```rust
pub trait EnvProbe: Send + Sync {          // forge 根候选、库文件存在性、进程 cwd
    fn env_var(&self, name: &str) -> Option<String>;
    fn path_exists(&self, p: &Path) -> bool;
    fn cwd(&self) -> PathBuf;
}
pub trait CommandRunner: Send + Sync {     // git porcelain、claude mcp add/remove
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>)
        -> Result<RunOutput, RunError>;    // RunOutput { stdout, stderr, code }
}
pub trait Canonicalize: Send + Sync {      // 路径规范化
    fn canonical(&self, p: &Path) -> io::Result<PathBuf>;
}
pub trait Clock: Send + Sync {             // 时间（applied_at、备份日期）
    fn now(&self) -> DateTime<Utc>;
}
pub struct HomeRoot(pub PathBuf);          // 安装目标根（~ 的替身位），参数类型非 trait
```

- **ports 不挂 feature**：`paths` 组的 `forge_home`（`EnvProbe`）、`project_key`（`EnvProbe`/`Canonicalize`/`CommandRunner`）与 `machine` 组的换算测试都要用它，两组共用即不能归入任何一组——挂进任一 feature 都会让另一组在只启用该 feature 时拿不到缝。放法：`ports.rs` 无条件编译，两个 feature 都依赖它；只启用单一 feature 的下游随之自动带上 `ports`。
- forge-db 不依赖 forge-infra，因此 forge-db 不用缝、签名里不出现任何 port：开库所需的全部输入（文件路径、迁移语句）都是纯参数；备份命名所需的日期由调用方在装配点经 `Clock` 算好后传入。
- 贯通方式：`forge_infra::forge_home` 与 `project_key` 接 `&dyn` 缝参数；`forge_spec` 不直接需要缝（时间戳经 `Clock` 由服务层传入写入值）；forge-cli 在装配点（`main.rs`）把生产实现（`SystemProbe`/`SystemRunner`/`FsCanonicalize`/`SystemClock`）注入，测试注入替身。
- `CommandRunner` 是三条命令唯一的出缝：worktree 归拢的 git、install 的 `claude mcp add/remove`、claude 是否在 PATH 的探测——替换面一处收齐。

## 5. forge-spec 的分层与隐含流转

```mermaid
flowchart TD
    subgraph mcp["forge-mcp：tool-facing（MCP 策略门，gate.rs）"]
        g1[human_only 边拒绝]
        g2[note_required 边强制]
        g3[actor 恒 plugin-tool]
    end
    subgraph spec["forge-spec"]
        subgraph svc["services"]
            s1[specs: create/update/replace_goals/transition/query/list]
            s2[roadmap-service]
            s3[milestone-service + objective-lifecycle]
            s4[restore_context 装配]
        end
        repos[repos: SpecRepo / RoadmapRepo / MilestoneRepo / DocsRepo / TransitionsRepo]
        mach[machines: 四台边表]
        docw[doc_writer]
    end
    infra["forge-infra::status_machine"]
    db[(rusqlite Connection)]
    mcp --> svc --> repos --> db
    svc --> mach --> infra
    svc --> docw
```

- **仓储**：行级 SQL 收在 `repos.rs`（八张表按参照仓储面裁剪：本切片不迁移 `spec_reviews` 相关面——task-loop 未在范围，但 v3 表结构原样建；`ReviewsRepo` 不暴露）。台账追加与读取统一走 `TransitionsRepo`。
- **边表判定**：四台机器的 `StateMachine` 实例与状态枚举、`humanOnly`/`noteRequired` 元数据全在 `machines.rs`，逐边同参照 `domain/status-machines.ts`（契约测试遍历比对）；`StateMachine` 类型来自 forge-infra。
- **事务边界**：单事务写族集中在服务层——`create_spec`（spec 行 + goals + acs + docs 登记 + spec.md 文件，文件写在事务提交前、失败即回滚删文件）、`transition*`（现值 UPDATE + 台账 INSERT）、`create_milestone`/`move_milestone`/隐含联动。事务用 `rusqlite` 的 `unchecked_transaction`/显式 BEGIN IMMEDIATE，服务层持 `&Connection` 不自开连接。
- **隐含流转三处**，全部同参照位置：
  - 废弃摘链：`transition_spec` 落 `discarded` 后同事务 UPDATE 摘除 `milestone_id`（`specs.rs`）。
  - 批准连跳：`transition_spec` 落 `approved` 时若 goals 全部 completed，同事务连写 `in_progress → awaiting_acceptance`（两跳各带台账，`specs.rs` 单点）。
  - 里程碑链式开工：`objective_lifecycle.rs`——首个里程碑创建即开工并带动 roadmap 开工；里程碑完成后同事务让后继开工；全部完成时 roadmap 转待验收。
- **回执「当前阶段取连跳后终态」的产生点**：服务层的 transition 返回值就是终态后的 spec/roadmap/milestone 快照（连跳在服务层内部完成后才返回），forge-mcp 直接把返回快照的 status 拼进回执末尾——工具层不做第二次查询。
- **人专边拒绝放策略门**：策略门随 MCP 协议适配归 forge-mcp（`gate.rs`）；forge-spec 的服务核心不拦 actor（同参照，保持 UI 节点可复用）。gate 提供 `ToolFacingSpecService` 包装 forge-spec 的服务，流转入口先查 `machine.edge_meta(from, to)`：`human_only` → 拒（码见待裁决 2），`note_required` 且 note 缺 → `ERR_SPEC_REJECT_NOTE_REQUIRED`，然后才调核心。forge-mcp 只见这个包装面。
- 文档落盘 `doc_writer.rs`：相对路径锚定项目检出根，临时文件 + rename 原子写；slug 含分隔符或 `..` 拒绝（`spec_doc_rel_path` 纯函数）。

## 6. forge-mcp 与 forge-cli 的组织

### 6.1 forge-mcp：MCP 协议适配

```mermaid
flowchart LR
    srv["server.rs<br/>rmcp Server + stdio"] --> reg["tools/mod.rs<br/>注册 20 个工具<br/>名→handler 一张表"]
    reg --> ctx["tools/context.rs<br/>逐调用解析 project_path<br/>探针注入 · 项目键缓存"]
    reg --> spec1["tools/spec_tools.rs<br/>6 个规格工具"]
    reg --> spec2["tools/roadmap_tools.rs<br/>5 个"]
    reg --> spec3["tools/milestone_tools.rs<br/>6 个"]
    reg --> spec4["tools/dir_tools.rs<br/>forge_dirs · forge_resolve_path"]
    reg --> spec5["tools/restore.rs<br/>restore_context"]
```

- **注册**：每个工具一个 `struct` 实现 rmcp 的 tool trait（name、description、JSON Schema、handler），`tools/mod.rs` 汇总成固定清单——清单长度恰 20 由契约测试钉住。
- **参数解析**：handler 收 `JsonObject`，逐工具定义 `#[derive(Deserialize)]` 的入参结构体，serde 缺省/必填与 dsh schema 对齐；解析失败映射 `ERR_TOOL_ARGS_INVALID`。
- **project_path**：每个 handler 先取可选 `project_path`，缺省取 `EnvProbe::cwd()`；送 `resolve_project_key` 后作为本次调用的项目上下文。键在进程内按原始串缓存，避免逐调用 canonicalize。
- **错误映射**：`errors.rs` 把 `SpecError/OpenError/KeyError/DirError` 归一为结构化错误（code + data），按 rmcp 的 `ErrorCode`/`ErrorData` 返回，见 `api-usage.md` 的错误码表；**人专边拒绝发生在 forge-mcp 的 gate 层**，工具层只透传。
- **回执拼装**：`render.rs`——写工具回执 = 中文首行 + 快照键值行 + 「当前阶段」「下一步可做」两行；阶段名取服务层返回快照，下一步指引按状态查一张静态表（状态 → 指引文案，来源参照 `collab/sections.ts` 的 next-actions 收窄版）；送审边（draft → awaiting_approval）与批准边（awaiting_approval → approved）另附阶段指令（评审派发 / 设计）——dsh 侧由阶段问询弹框承载的同一决定，MCP 没有问询缝，改由回执的自然语言指示交 agent 在对话里向用户确认后执行；七态「下一步可做」文案逐条对齐 dsh `sections.ts` 的 next-actions。stdout 只有 MCP 协议帧。
- **restore_context**（本切片新增，契约由本设计定义）：见 `api-usage.md` §2.21；服务装配在 forge-spec 的 `restore.rs`——读 spec 父链 + 文档正文 + 最近 10 条流转 + 所属 roadmap/milestone 位置。

### 6.2 forge-cli：二进制入口与 install

```
main.rs             子命令分发与装配：mcp → 装配 forge-mcp 的 server；install → 装配 install 模块；
                    生产缝实现（SystemProbe/SystemRunner/FsCanonicalize/SystemClock）在此注入
install/mod.rs      install 子命令的编排：MCP 登记最先执行（含用户级 claude mcp 与项目级 .mcp.json），
                    失败在任何文件写入之前上抛；登记成功后才落托管块、技能与专家档案
install/args.rs     install 子命令的参数结构：由本模块拥有，顶层入口只引用、不重复定义
install/resolve.rs  Windows 下按 PATH 与 PATHEXT 把程序名解析成可执行文件绝对路径再 spawn：
                    npm 安装的 .cmd/.bat shim 必须先解析出来；仍经参数数组 spawn，不走 cmd /c 壳包装
install/registry.rs 用户级 MCP 登记：经 forge-infra 的命令执行器缝调 `claude mcp add/remove`；
                    claude 不在 PATH 上时显式报错并给出可复制的完整手工命令
install/mcpjson.rs  项目级 .mcp.json：只增改本服务的键，其余条目与顶层键保持不动
install/block.rs    托管块：信条文本在 CLAUDE.md 里的追加、原位替换与按标记卸载
install/skill.rs    grilling 技能文件的写入与移除，重复安装覆盖
install/expert.rs   专家分发：六份 Claude Code 子代理文件，按文件尾归属标记决定覆盖与卸载
```

- 专家工具名映射按 Spec 3.8 表：read→Read、write→Write、edit→Edit、grep→Grep、glob→Glob、pwsh→Bash、todo_write→TodoWrite；`job_*` 与 `title`、`provider` 丢弃；`test-master` 不写 `tools` 字段。逐字节比对基准 = 随仓库固化的 dsh 档案快照经同一变换后的文本。
- 资产正本 `assets/grilling.md`、`assets/tenets.md`、`assets/experts/*.md` 经 `include_str!` 编译内嵌（单可执行文件、无 Node 运行时）。
- 文件写入一律先建目录再原子写；写前已存在文件按上表归属规则处理，**标记之外的内容逐字节不动**。

## 7. 错误处理与日志口径

- **stderr 只放警告与诊断**：旧形状版本行警告、worktree 归拔回退原因、install 的「跳过」报告。每事件一行，带来源前缀。
- **stdout 归属**：`mcp` 子命令下 stdout 是协议通道，任何非协议内容（含 panic hook 输出）改道 stderr；`install` 子命令下 stdout 放正常输出（复制用命令、清单）。
- 错误单源：各 crate 定义自己的错误类型与码（forge-db 的 `OpenError`、forge-infra 的 `KeyError/DirError`、forge-spec 的 `SpecError` 码表同参照 29 码裁剪、forge-mcp 的归一层），禁止 message 字符串判据。

## 8. 技术选型

工具链与依赖版本、数据库与 SDK 选型、版本升级口径均经用户裁定（事实取自 crates.io 当日查询），本节照录不重议；同步 rusqlite 接异步 rmcp 的包装设计为本节新增内容。

### 8.1 工具链与版本策略

| 项 | 选型 | 口径 |
|---|---|---|
| 工具链 | Rust stable 1.100.1，edition 2024 | `rust-toolchain.toml` 钉住；只做 Windows |
| 数据库 | rusqlite 0.44，只开 `bundled` | 不开 backup、functions、hooks 等特性 |
| MCP SDK | rmcp 3.13（MCP 2026-07-28），默认特性（server、macros、chrono、schemars、base64）+ `transport-io` | `transport-child-process` 只进 dev-dependencies，供测试拉起真实进程 |
| 运行时 | tokio 1.54 | rmcp 的硬依赖，只出现在 forge-mcp |
| JSON / 标识 / 哈希 | serde、serde_json 1.x；uuid 1.x（v4）；sha2 0.11 | — |
| 时间 | chrono 0.4 | — |
| 命令行 | clap 4.6，derive 方式 | 只在 forge-cli |
| 错误 | 各 crate 用 thiserror 2 定义自己的错误类型 | 不引 anyhow（错误单源见第 7 节） |
| 日志 | 不引框架，标准错误上每事件一行、带来源前缀 | 口径见第 7 节 |
| 测试 | Rust 自带 `#[test]`；tempfile 3 做临时目录与临时文件库 | 不引第三方测试框架 |
| 方法文本与专家档案 | `include_str!` 编译内嵌 | 见 6.2 |
| 版本策略 | 提交 Cargo.lock | rmcp 与协议版本相关、rusqlite 与库文件格式相关，二者升级各按一次迁移对待 |

### 8.2 数据库连接的所有权与共享形态

- **进程内一个连接**。20 个工具全部落在同一个库文件上，单连接把进程内的访问天然串行化——不做任何进程内 `SQLITE_BUSY` 自相争；跨进程的写冲突才交给 WAL 与 `busy_timeout`。
- **连接归 forge-spec，对外只暴露服务 API**。forge-spec 的服务对外是一个 `open(...)`（内部调 forge-db 的 `open_database`，带入 forge-infra 解析出的 forge 根、项目键与迁移语句）加上创建、更新、流转、查询这些业务方法。连接是服务的私有字段：forge-spec 之外的任何 crate 都拿不到连接、不出现 `rusqlite` 的类型名，也不接收任何从别处传进来的存储对象。这样 forge-mcp 不需要依赖 `rusqlite`，与 lint 规则「`rusqlite` 只允许出现在 forge-db、forge-spec」一致。
- 服务对象非 `Sync`，由 **forge-mcp 持有**并放进 **`std::sync::Mutex`**（不是 tokio 的 `Mutex`）：被护的整段工作是同步代码，在阻塞线程池里跑，锁只在阻塞闭包内被持有与释放，不需要跨 `.await` 持锁。forge-mcp 在自己的装配点调 `open` 建服务（`server.rs` 建 `Arc<Mutex<SpecService>>` 随上下文分发），闭包里调业务方法；forge-spec 自身不感知锁，界面节点复用服务时可自带别的并发形态。forge-cli 不经手连接，只负责把探针、命令执行器这些缝的生产实现装配给 forge-mcp。

### 8.3 一次工具调用的完整路径

```mermaid
sequenceDiagram
    participant H as 异步 handler（rmcp）
    participant W as BlockingDb 包装（forge-mcp）
    participant P as tokio 阻塞线程池
    participant S as 规格服务（forge-spec）
    participant L as Mutex<规格服务>
    H->>W: call(闭包)
    W->>P: spawn_blocking(闭包)
    P->>L: lock()（被占用则在此等待）
    L-->>P: MutexGuard
    P->>S: 调业务方法
    S-->>P: Result<T, SpecError>
    P-->>W: JoinHandle 结果
    W-->>H: Result<T, SpecError>
```

- 锁的持有范围 = 阻塞闭包内 `lock()` 到闭包结束，覆盖整次同步服务调用（含服务层内部事务），跨 `spawn_blocking` 边界不持锁、也不跨任何 `.await` 持锁。
- 锁被占用时，后到的阻塞任务在 `lock()` 上阻塞等待（占用的是阻塞线程池线程，不是 runtime worker），无超时、无抢占。
- 与 Spec「写事务不超过 5 秒、忙等待 5000 毫秒」的关系：这两条约束的是**库级写事务时长**与**跨进程 busy 等待**；进程内因为单连接 + 互斥锁，不会自己给自己制造 busy。工具调用的等待上限即「在途那个写事务 ≤ 5 秒」——读工具最多被一个 5 秒写事务挡住，跨进程冲突由 `busy_timeout = 5000` 以 busy 错误原样上抛（同第 3 节忙语义，不重试包装）。

### 8.4 包装的落点与接口形状

- 规格服务落在 forge-spec（新增 `service.rs`）：保持完全同步、零 tokio 依赖。它把第 5 节里入参为 `&Connection` 的服务函数收成自己的方法，连接不对外暴露；需要借出连接的只有 forge-spec 自己的测试。
- 并发包装只能放在 forge-mcp——具体是 `db.rs` 模块（装配点旁，`server.rs` 创建后经 `Arc` 分发给各工具 handler）。
- 接口形状（闭包收服务的引用，闭包体里调业务方法，返回服务层自己的 `Result`，不引入新错误类型；forge-mcp 不 import `rusqlite`，服务对象始终由 forge-mcp 持有，不流到更外面）：

```rust
pub struct BlockingDb { service: Arc<Mutex<SpecService>> }   // 由 forge-mcp 自己调 forge_spec::open 建好
impl BlockingDb {
    pub async fn call<T, E>(&self, f: impl FnOnce(&SpecService) -> Result<T, E> + Send + 'static)
        -> Result<T, E>                                        // T: Send + 'static, E: Send + 'static
    { /* spawn_blocking(move || f(&self.service.lock()?)) */ }   // 锁中毒映射为错误，不用 unwrap
}
```
- forge-mcp 的测试要直查库时，把 `rusqlite` 放进它的 dev-dependencies；lint 只查正式依赖。

### 8.5 工具定义与 JSON Schema 的一致性

- **用 rmcp 的 macros**（`#[tool_router]` / `#[tool]`）而非手写 tool trait：20 个工具的 name、description、schema、handler 四件套样板量大，macros 是 rmcp 默认特性的一部分，契约测试钉住清单恰 20（见 6.1），样板收益大于可控性损失。
- JSON Schema 由 schemars 从入参结构体派生。派生形状与手写的 dsh schema 可能不一致，用两条机械保证一致：
  1. **属性对齐**：入参结构体的 serde 属性（`rename`、缺省、`skip_serializing_if`）逐字段对齐 dsh schema；字段说明用 `#[schemars(description = "…")]` 钉死，不依赖 doc 注释的派生行为。
  2. **快照契约测试**：对 20 个工具的 `tool.inputSchema` 逐个与固化的期望 JSON 做全文比对；任何派生形状漂移（如 `additionalProperties`、required 排序、nullable 写法）在测试红线上暴露。个别工具若派生形状无法对齐，该工具改手写 schema 并在测试里注明——以测试为闸，不做全局兜底。

### 8.6 各 crate 直接依赖清单

| crate | 依赖（特性） |
|---|---|
| forge-db | rusqlite 0.44（`bundled`）、serde_json 1.x、sha2 0.11、thiserror 2 |
| forge-infra | sha2 0.11（项目键 hash8）、chrono 0.4（`Clock` 的 `DateTime<Utc>`）、thiserror 2 |
| forge-spec | forge-db、forge-infra、rusqlite 0.44（`bundled`，连接由规格服务私有持有，不对外暴露）、serde 1.x（`derive`）、serde_json 1.x、uuid 1.x（`v4`）、chrono 0.4、thiserror 2 |
| forge-mcp | forge-db、forge-spec、forge-infra、rmcp 3.13（默认特性 + `transport-io`）、tokio 1.54（`rt-multi-thread`、`macros`、`sync`）、serde 1.x（`derive`）、serde_json 1.x、schemars、chrono 0.4、thiserror 2；dev-dependencies：rmcp 3.13（`client`、`transport-child-process`，供测试拉起真实进程）、forge-db、forge-spec、forge-infra、tempfile 3 |
| forge-cli | forge-infra（生产缝实现）、forge-mcp（开库与建服务被 `open_service` 吸收，装配时把缝的生产实现交给它）、clap 4.6（`derive`）、serde_json 1.x；dev-dependencies：tempfile 3 |

- tokio 只在 forge-mcp：forge-mcp 的 `server.rs` 对外暴露**同步**入口（内部自建 tokio runtime 驱动 rmcp 的异步 `serve`），forge-cli 因此保持全同步、不出现 tokio。
- `rusqlite` 只在 forge-db 与 forge-spec 两个 crate 的依赖里；其余 crate 的依赖（含 dev-dependencies）都不出现它。
- 开库在 forge-mcp 的 `open_service` 里完成：forge-cli 不经手连接，只负责把探针、命令执行器这些缝的生产实现装配给 forge-mcp。
- 测试依赖统一口径：全部 crate 的 dev-dependencies 都含 tempfile 3；`transport-child-process` 只进 forge-mcp 的 dev-dependencies。

## 9. 与总纲后续节点的接缝

| 后续节点 | 接缝 | 本切片预留 / 不预留 |
|---|---|---|
| 界面节点 | 复用 forge-spec services | **预留**：services 层 actor 参数化（`ui` 合法），核心层不拦人专边；forge-spec 不依赖 rmcp 保证可直接挂进界面进程。**不预留**：任何界面 DTO 与查询缓存 |
| 节点 6 扩工具 | forge-mcp 工具清单扩容 | **预留**：`tools/mod.rs` 的注册表形态与错误归一层（新工具只加行）；目录键注册表按键追加（project 域其余键随该节点进 forge-infra）。**不预留**：任务/bug 的表结构与工具实现 |
| 节点 9 短桩 + 托管块接管 | install 原位替换 | **预留**：托管块标记带版本字段 `v0`（节点 9 只需发新版本号，不迁移用户旧块）；专家文件尾标记判归属，替换与卸载路径同一段代码。**不预留**：能力包版本号、校验和、对账逻辑 |
| 项目与 worktree 节点 | 项目注册表 | **不预留**：`registryQuery` 恒空的行为固化在装配点，届时换实现即可；`project.runtime_dir` 键已按终态口径注册 |

## 10. 设计期裁决

以下事项 Spec 未写到，设计时提出，已由用户裁定（技术选型经用户裁定，见第 8 节）：

| # | 事项 | 结论 |
|---|---|---|
| 1 | spec 域迁移语句放哪 | forge-spec 的 `migrations.rs`；forge-cli 装配时传给 `open_database` |
| 2 | 人专边拒绝的错误码 | 新码 `ERR_SPEC_HUMAN_ONLY_EDGE`，data 带边与理由要求 |
| 3 | `transition_spec` 的 `user_granted` | 不暴露；Spec 判据已写明此例外 |
| 4 | forge 根在 `forge_dirs` 回执里怎么给 | 不加顶层字段，由 `forge.home` 键那一行给出，回执形状同 dsh |
| 5 | 备份文件日期口径 | UTC |
| 6 | 工具入参结构错误的错误码 | `ERR_TOOL_ARGS_INVALID`，同 dsh |
| 7 | `restore_context` 流转条数 | 最近 10 条 |
| 8 | `claude mcp add` 的服务命令形态 | `<exe 绝对路径> mcp`；带空格路径的行为以真机取证为准 |
| 9 | MCP 服务注册名 | `forge` |
| 10 | 真机类测试怎么跑、多久跑 | 做成默认跳过、手工点名的测试；不进 CI、不定时，交付前跑一次 |
| 11 | crate 划分 | 五个：forge-db 只有数据库；forge-infra 是跨域基础设施（paths/machine 两 feature）；forge-mcp 是协议适配；另加 forge-spec 与 forge-cli |
