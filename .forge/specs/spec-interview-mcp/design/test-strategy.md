# 测试策略：spec-interview-mcp

> 依据：spec.md（第 3、4、6 节）钉住的参照实现 `dsh-forge@91a4736d`。架构模块与接口形状以 architect 文档为准，本策略只依赖 Spec 4.3 声明的五个测试缝，不预设具体 trait 名。
> 判据总数：按 spec 第 6 节逐行核对为 **195 条**（public-api 15、internal-api 106、function 70、chore 4），与已注册的 Spec 记录一致；此前引用的简报口径（public 17 / internal 134 / function 40 / chore 4）是主会话写错的旧数字，作废。下表按 spec 正文行号落位，恰好覆盖 195 条。

## 1. 分层选型总则

| 层 | 判别锚（装配位置） | 本切片的落点 |
|---|---|---|
| 单元 | 白盒，测试进程内、可触内部契约 | 状态机引擎、边表、词表、目录键注册表、指纹算法、安装的文件操作（临时 HOME 根）、方法文本与专家档案正本比对 |
| 集成 | 灰盒，测试进程内组装真实模块、进程外依赖用接口级替身 | 开库与迁移（真实 SQLite 内存库/临时文件库）、仓储与服务（真实库 + 假探针/假命令执行器/固定时钟）、项目键（规范化函数替身 + porcelain 替身）、MCP 工具契约（rmcp 进程内传输 + 临时库） |
| e2e（真机取证） | 黑盒，进程外驱动真实装配链 | stdio 真装配一条、真机 Claude Code 走通、真实 ~/.claude 安装闭环、本机真实共库只读核对 |
| 无测试层 | chore | 构建（cargo build/test、单可执行文件、无 Node 依赖）以质量门与逐条判据验证 |

执行策略：精确执行（改动面 = 执行面）；全量仅属回归面（真机取证即收口）；快层（单元/集成）进 `cargo test` 提交门禁，真机取证不进门禁、按 4.4 手工执行留证。

## 2. 判据落位表（按目标分组）

行号指 spec.md 第 6 节的判据行。模块名为建议落点（Rust 集成测试文件或 `#[cfg(test)]` 单测模块），最终以 architect 的模块划分为准做一一映射。

### 目标 1：基座（行 259–290，32 条）

| 判据（行号） | 层 | 去处 |
|---|---|---|
| 打开共库样本读出 spec 域八张表（259）、结构快照零差异（260）、其它域版本行不变（261） | 集成 | forge-db `tests/open_migration.rs::shared_db_sample`，对 fixture 共库样本断言 |
| 外键约束设为开并回读断言（262） | 集成 | `tests/open_migration.rs::foreign_keys_on`，对内存库开库后 `PRAGMA foreign_keys` 回读 |
| 忙等待上限 5000 毫秒（263） | 单元 | open 模块单测：开库后回读 busy_timeout 值；并发行为另由 274 条在集成层实测 |
| v1→v3 指纹与 dsh 一致（264） | 集成 | `tests/digest.rs::migration_fingerprints`，契约样本 × 固化期望值 |
| 空库自应用 v1→v3（265）、落下同算法指纹（266） | 集成 | `tests/open_migration.rs::empty_db_migrate` |
| BEGIN IMMEDIATE 内先重读版本（267）、延迟外键校验（268） | 集成 | `tests/open_migration.rs::migrate_transaction`（对 v3 整表重建样本断言期间可插入悬空外键行、提交时统一校验） |
| 已有库待迁移先备份再迁移（269） | 集成 | `tests/open_migration.rs::backup_before_migrate`（临时文件库，断言备份文件存在且原库未损） |
| 指纹不一致拒开（270）、缺指纹回填（271）、版本超前拒开（272）、空域旧形状行照常开并警告（273） | 集成 | `tests/open_migration.rs::open_gates`，四分支各改写 `schema_meta`/`migration_digests` 行后开库断言 |
| 两连接并发写成功或忙错（274）、提交后另一连接免重开可读（275） | 集成 | `tests/open_migration.rs::concurrency_two_connections`，**必须两连接 + 临时文件库**（内存库各连接独立，测不出共享） |
| 根发现前三级以库文件已在为命中（276）、全不命中落 ~/.dsh/forge 新建（277） | 单元 | forge-infra 根发现模块单测：假探针给候选存在性，临时目录当根 |
| 主检出样本键一致（278）、未登记目录（279）、worktree 形态（280）、大小写变体同键（281） | 集成 | forge-infra `tests/project_key.rs` 表驱动 × fixture 路径样本集；worktree 归拢用 porcelain 替身 |
| 相对路径明确错误（282）、不可达路径明确错误（283） | 集成 | `tests/project_key.rs::invalid_paths` |
| 引擎对非法边报错（284） | 单元 | forge-infra 状态机引擎单测：非法 (machine, from, event) 表驱动 |
| 六档位词表（285）、含义文本（286）、旧值换算（287） | 单元 | forge-infra 档位词表单测，期望值表驱动对照 dsh 词表快照 |
| 目录键注册表合并九键（288） | 单元 | forge-infra 目录键注册表单测：键集合与解析顺序断言 |
| 真实库指纹核对（289）、存量项目键核对（290） | 真机 | 见 §8 步骤 A |

### 目标 2：规格内核（行 296–342，47 条）

| 判据（行号） | 层 | 去处 |
|---|---|---|
| 创建（296）、同事务四落盘（297）、slug 重复拒（298）、路径占用拒（299）、挂链不存在拒（300）、跨项目拒（301） | 集成 | forge-spec `tests/specs_service.rs::create`（真实临时库，零落库断言查三张表计数） |
| 更新标题/档位/路径/挂链（302–305）、已完成/已废弃拒更新（306–307） | 集成 | `tests/specs_service.rs::update` |
| 目标判据整体替换（308）、替换为零目标拒（309） | 集成 | `tests/specs_service.rs::replace_goals` |
| 按 slug 查询（310）、带目标（311）、带判据（312）、带文档登记（313）、带流转台账（314） | 集成 | `tests/specs_service.rs::query`，一条查询断言五块 |
| 按状态过滤（315）、未过滤不含已废弃（316） | 集成 | `tests/specs_service.rs::list` |
| 流转按边表校验（317）、现值与台账同事务（318）、缺理由拒（319） | 集成 | `tests/specs_service.rs::transition` |
| 路线图创建/更新/流转/查询/列出（320–324）、缺理由拒（325） | 集成 | `tests/roadmap_service.rs` |
| 里程碑创建/更新/移动/流转/查询/列出（326–331）、缺理由拒（332） | 集成 | `tests/milestone_service.rs`（move 单独覆盖顺序重排） |
| 首个里程碑创建即开工（333）、带动路线图开工（334）、完成带动后继开工（335）、全部完成路线图转待验收（336）、废弃同事务摘链（337）、批准连跳待验收（338） | 集成 | `tests/implicit_transitions.rs`，每条隐含流转单独场景 + 同事务断言（中途读另一连接看无中间态） |
| 四台边表逐边一致（339–342） | 单元 | forge-spec `machines` 单测：边表与 dsh `status-machines.ts` 转写的期望边集逐边比对（含 humanOnly、须理由、隐含流转标记） |

### 目标 3：MCP 服务与工具面（行 348–389，42 条）

| 判据（行号） | 层 | 去处 |
|---|---|---|
| mcp 可启动 stdio 服务（348） | 真机 | 见 §8 步骤 B（唯一起真实进程的一条） |
| 工具清单恰 20 个（349）、无 enter_spec/exit_spec（384）、无派发循环类（385） | 集成 | forge-mcp `tests/mcp_contract.rs::tool_list`：进程内传输 tools/list 快照对照 20 名清单 + 负向断言 |
| 规格/路线图/里程碑/目录四组工具名与参数一致（350–359，10 条） | 集成 | `tests/mcp_contract.rs::tool_schemas`：一次 tools/list 的 inputSchema 快照逐工具对照 dsh 期望（按组分行断言，可合并执行） |
| forge_dirs 列目录键与解析路径（360）、返回带 forge 根（361） | 集成 | `tests/mcp_contract.rs::forge_dirs`（假探针 + 临时根） |
| resolve 规格目录（362）、卷宗目录（363） | 集成 | `tests/mcp_contract.rs::forge_resolve_path` |
| restore_context 存在（364）、返回正文（365）、目标判据（366）、最近流转（367）、路线图位置（368） | 集成 | `tests/mcp_contract.rs::restore_context`（先经服务造数据再调用断言五块） |
| project_path 可带（369）、缺省取进程工作目录（370） | 集成 | `tests/mcp_contract.rs::project_addressing`（缺省分支用假探针注入工作目录） |
| 人专边五条拒绝（371–375） | 集成 | `tests/mcp_contract.rs::human_only_edges`，每条断言明确错误 |
| 放行边三条 + 缺理由拒六条（376–383） | 集成 | `tests/mcp_contract.rs::reason_gated_edges` |
| 回执带连跳后终态（386）、下一步指引（387） | 集成 | `tests/mcp_contract.rs::receipt_tail`（用批准连跳场景断言终态） |
| 结构化错误码（388） | 集成 | `tests/mcp_contract.rs::error_codes` |
| 台账操作者记 plugin-tool（389） | 集成 | `tests/mcp_contract.rs::actor`（调用后直查临时库台账行） |

### 目标 4：安装与卸载（行 395–421，27 条）

| 判据（行号） | 层 | 去处 |
|---|---|---|
| 用户级技能写入（395）、托管块写入 CLAUDE.md（396）、标记外逐字节不变（397）、重复安装替换（398–399）、标记间手工改动仍整块删（400）、标记不成对报错不动文件（401） | 单元 | forge-cli `tests/install_user.rs`，临时目录当 HOME 根 |
| 项目级技能（402）、.mcp.json 写条目（403）、只增改本服务键（404）、同名跳过报告（405）、不改指令文件（406） | 单元 | `tests/install_project.rs` |
| 卸载托管块（407）、移除技能目录（408）、项目级技能目录（409）、.mcp.json 摘除本服务（410） | 单元 | `tests/install_uninstall.rs` |
| 经命令执行器调 claude mcp add --scope user（411）、remove（412） | 单元 | `tests/install_uninstall.rs::command_executor`：记录调用的假执行器断言 argv 逐参数 |
| claude 不在 PATH 报错（413）、打印可复制登记命令（414） | 单元 | 假执行器注入「命令不存在」错误，断言错误与输出文本 |
| 真机 mcp list 列出（415）、卸载后不再列出（416）、CLAUDE.md 无标记（417） | 真机 | 见 §8 步骤 C（三条合一次取证执行） |
| 单可执行文件（418）、不依赖 Node（419） | chore | 质量门脚本：检查 `target/release` 产物数量与扩展名；产物二进制 strings 无 node 调用面，人工核对留证 |
| cargo build（420）、cargo test（421） | chore | 质量门 |

### 目标 5：专家分发（行 427–442，16 条）

| 判据（行号） | 层 | 去处 |
|---|---|---|
| 文件名集合用户级（427）、项目级相同（428） | 单元 | forge-cli `tests/experts.rs::file_set` |
| 五份白名单映射（429–432, 434）、test-master 不写工具字段（433） | 单元 | `tests/experts.rs::tool_mapping`，表驱动断言 frontmatter `tools` 字段 |
| name 与 dsh 一致（435）、正文按替换表变换后逐字节相同（436） | 单元 | `tests/experts.rs::body_snapshot`：对 fixture 的 dsh 档案快照按 3.8 替换表变换后逐字节比对 |
| 不带标记不覆盖并报出（437）、带标记覆盖（438）、卸载移除带标记（439）、不动不带标记（440） | 单元 | `tests/experts.rs::ownership_marker` |
| 真机委派 design-reviewer（441）、无工具不可用错误（442） | 真机 | 见 §8 步骤 D |

### 目标 6：方法文本与真机走通（行 448–478，31 条）

| 判据（行号） | 层 | 去处 |
|---|---|---|
| SKILL.md 17 条内容判据（448–464） | 单元 + 人核 | forge-cli `tests/method_text.rs` 对 `assets/grilling.md` 正本做机械可判的断言（含/不含关键行、工具名为 Claude Code 名）；「含五步流程」「含判别流程图」等结构性条目按 Spec 4.4 由人对照正本逐条核对，核对记录留 probes |
| 托管块 7 条内容判据（465–471） | 单元 + 人核 | `tests/method_text.rs::tenets` 对 `assets/tenets.md` 同上 |
| 会话按 SKILL.md 调 forge_dirs（472）、调 create_spec 成功（473） | 真机 | §8 步骤 E |
| dsh 侧 list_specs 列出（474）、读到草稿（475）、送审后读到待评审（476） | 真机 | §8 步骤 E（dsh 侧观察） |
| forge-studio 路径 list_specs 不含测试规格（477）、测试目录 project_path 含（478） | 真机 | §8 步骤 E（项目键隔离验证） |

## 3. 分层复核与建议换层

上一轮已认可档位标注。从「怎么测」再过一遍：

- **总体合规**：internal-api 106 条全部可在测试进程内（真实 SQLite + 替身）覆盖，无一依赖真机；function 70 条全是纯逻辑/文件操作，单元层足够；public-api 15 条是真实装配链，无法降层。无「该集成的不该上真机」「该单元的不该写集成」的系统性问题。
- **建议合并（非换层）**：目标 3 的工具名/参数一致性 10 条（350–359）共享同一份 tools/list 快照，实现为一次快照对照、按组断言；目标 4 真机三条（415–417）合并为一次安装闭环取证。
- **建议换层**：无强制换层项。两处观察供裁决：
  1. 行 289（真实库指纹核对）标 public-api，但它不涉及 Claude/网络装配，只是对开发机真实库文件的只读核对——严格按装配位置应属「本地脚本化契约检查」，可降为质量门脚本（仍不进 CI），保留真机性质不变。
  2. 行 348（stdio 真装配）是 42 条 MCP 判据中唯一必须起真进程的；其余 41 条经进程内传输已覆盖，不再有第二条 stdio 测试的必要。

## 4. fixture 清单与制作方法

fixture 按使用方放，不设统一目录（对应 spec 3.1 新五 crate 划分）：

| 落点 | fixture |
|---|---|
| `crates/forge-spec/tests/fixture/` | 共库样本、指纹期望值（forge-db 与 forge-spec 测试共用，由 forge-db/forge-spec 的 dev-dependencies 或相对路径 `CARGO_MANIFEST_DIR` 引用） |
| `crates/forge-infra/tests/fixture/` | 路径样本集与期望键 |
| `crates/forge-cli/tests/fixture/` | dsh 档案快照 |

不再有「forge-cli 经 `include_str!` 统一引用共库 fixture」的说法；迁移语句常量现在在 forge-spec 的 `migrations.rs`，forge-db 与 forge-mcp 需要时经 dev-dependency 引 forge-spec 使用。

| fixture | 内容与生成方法 | 防过期 |
|---|---|---|
| 共库样本 | 按 `plugins/spec/host/db/migrations/version-{1,2,3}.ts@91a4736d` 的语句数组原样建：测试助手按序执行三版语句到临时文件库，分三步落版本行与指纹行（模拟 dsh 逐版迁移史），再写入少量 spec 域种子数据。生成逻辑进一个 `fixture.rs` 助手，不落二进制库文件（避免提交 SQLite 文件与 WAL 残留） | 三版语句文本即 forge-spec `migrations.rs` 里的 Rust 常量（带来源路径与提交号注释），助手直接引用；真机取证步骤 A 对真实库指纹核对即漂移探针 |
| 指纹期望值 | `SHA-256(JSON.stringify(语句数组))`，三版各一，固化常量；由 dsh 侧同算法本机算出后填入 | 真机步骤 A 复核 |
| 路径样本集 | 表驱动数据文件（Rust 常量表即可）：已登记主检出、未登记目录、`.forge\worktrees\` 下 worktree 三形态、仅大小写不同的变体；worktree 形态的 porcelain 输出文本一并固化（`git worktree porcelain` 三段式：主检出 + worktree 行 + branch 行） | 期望键值以 dsh `derive-dir` 同算法在样本上算出后固化，注明生成日期与提交号；真机步骤 A 的存量项目键核对做交叉校准 |
| dsh 档案快照 | 六份专家正文从 `plugins/spec/experts/` 与 `plugins/forge/experts/security-auditor.md@91a4736d` 原样复制，存 `fixture/experts-dsh/<name>.md`；替换表（dsh 工具名→Claude Code 工具名、丢弃 job_*/title/provider）写成常量表 | 快照文件头注释写来源路径+提交号+复制日期；dsh 侧档案变更时人工重拷并更新注释 |

## 5. 替身装配（五个缝）

| 缝 | 测试进程内装配 | 装配位置 |
|---|---|---|
| 环境探针 | 假探针持有 `HashMap<候选, 是否存在>` 与假的进程工作目录；forge 根发现测试按级命中/全不命中驱动；MCP 缺省寻址测试注入假工作目录 | 构造参数注入，全部集成测试 |
| 命令执行器 | 两种：①记录调用的假执行器——收 argv 返回预置 stdout/exit code，测试断言逐参数（`claude mcp add --scope user <name> <command>`、`claude mcp remove <name>`）；②固定 porcelain 输出执行器——worktree 归拢测试按样本集回放固化 porcelain 文本 | project_key 与 install 测试 |
| 路径规范化函数 | 测试注入「按样本表给出真实路径」的规范化替身：样本键 → 规范化结果查表返回；不可达样本返回错误。真实规范化另有真机步骤 A 交叉校准 | project_key 测试 |
| 时钟 | 固定时钟返回常量 Instant/时间戳；用于台账时间戳、文档登记时间的确定性断言 | forge-spec 服务测试 |
| HOME 根参数 | 直接传临时目录路径（`tempfile` crate），测试结束清理；安装测试全部经此缝，不触真实 `~/.claude` | install/experts 测试 |

真实替身取舍：

- **单元与集成测试一律不连真实库**：不连真实的 `forge.db`、不读生产环境变量、不用生产缝实现，全部走临时目录、临时库与假探针。这条由 `ast-grep` 规则 `test-no-real-environment` 与 `test-unit-no-real-environment` 机械守住；唯一例外是 `crates/*/tests/real_*.rs` 里的真机取证测试（public-api 档，手工点名运行），由 `real-env-test-must-be-ignored` 要求那里的每个测试都带 `#[ignore]`。

- **真实 SQLite 必须用**：全部 forge-db/forge-spec 集成测试与 MCP 契约测试。开库/迁移/事务/台账语义无法用假库测。内存库用于纯 SQL 语义；**两连接并发（行 274–275）必须用临时文件库**（内存库每连接独立，共享不可见）。
- **临时文件库另需**：备份再迁移（269）——要断言磁盘上出现备份文件。
- **porcelain 固定输出驱动**：worktree 归拢三形态（行 280）——真实 git 调用在测试里既慢又依赖机器状态，全部走命令执行器替身；真实 git 行为由真机步骤 A 对存量库核对兜底。
- **正式装配零测试痕迹**：`forge mcp` / `install` 的 main 路径不接受任何测试配置切换；替身只在库的构造参数上。

拆 crate 后的依赖与契约测试落点：

- **forge-mcp 集成测试的开发依赖**：同时用到 forge-infra 的五个测试缝（假探针/假命令执行器/固定时钟）与 forge-spec 的服务——在 forge-mcp 的 `[dev-dependencies]` 声明 forge-infra（按需开 `paths`/`machine` feature 以启用测试缝导出）与 forge-spec；替换缝仍全部经构造参数注入，不改正式装配。
- **跨 crate 结构契约**：`forge-infra 不引用规格域`、`forge-db 不依赖 forge-infra` 属结构守卫，不归属某一 crate 的行为测试——由 `lints/` 下的 `forge-lints` 承担（读各 crate 的 Cargo.toml 判依赖边界，扫源码判引用），自身带「该报的能报、不该报的不报」的自测，不做进程内断言。
- **fixture 跨 crate 复用**：forge-mcp 契约测试造数据走 forge-spec 服务 + forge-spec tests/fixture 的共库样本助手（dev-dependency 引用），不在 forge-mcp 里复制 fixture。

## 6. MCP 层测试方案

**进程内传输用法**：rmcp 官方 SDK 提供 server/client 成对的进程内（in-memory）transport——测试里把装好工具面的 server service 与 rmcp client 经该成对传输直连，不走 stdio 子进程、不起真实进程。具体 API 名以实现时 rmcp 锁定版本文档为准，传输装配隔离在 forge-mcp `tests/mcp_contract.rs` 的一个 helper 内，测试体不感知传输细节。

**断言点（顺序）**：

1. initialize 握手成功，server info 可读；
2. `tools/list` 恰返回 20 个工具，名字集合与期望清单全等（负向：无 enter_spec/exit_spec、无派发循环类）；
3. 逐工具 inputSchema 与 dsh 内置工具的期望 schema 快照对照（名字 + 参数）；
4. `tools/call` 行为断言：先经 forge-spec 服务在临时库造数据，再调工具断言返回内容（forge_dirs 带 forge 根、restore_context 五块、回执末尾阶段与指引）；
5. 错误路径：人专边五拒、缺理由六拒、结构化错误码；
6. 落库事实：调用后直查临时库（另一连接）断言台账 actor=plugin-tool、状态与回执一致。

**stdio 真装配（行 348，唯一真进程测试）**：真机取证步骤 B 执行——起 `forge mcp` 子进程，向 stdin 写 initialize 与 tools/list JSON-RPC，从 stdout 读响应断言握手成功与 20 工具清单。不进 `cargo test` 门禁。

## 7. install 层测试方案

全部在测试进程内，HOME 根 = 临时目录，命令执行器 = 记录调用假执行器：

| 场景 | 判据行 | 断言要点 |
|---|---|---|
| 首次安装（用户级） | 395–397, 411 | SKILL.md 落 `HOME\.claude\skills\grilling\SKILL.md`；CLAUDE.md 末尾追加托管块且标记外逐字节不变；假执行器收到 `claude mcp add --scope user` 完整 argv |
| 重复安装 | 398–399 | 托管块替换为当前内容、标记外不变；专家带标记文件被覆盖 |
| 标记不成对 | 401 | 安装报错、文件 mtime 与内容零变化 |
| 标记间手工改动 | 400 | 卸载按标记删整块、标记外不变 |
| .mcp.json | 403–405 | 预置含其它服务的 JSON：只增改本服务键、其余键原样（含键序可不做字节级保证，断言 JSON 语义）；预置同名条目：跳过并报告 |
| 项目级 | 402, 406 | 技能与专家落项目 `.claude\`；项目指令文件不存在/不变 |
| 卸载 | 407–410, 412 | 四样复原：托管块删、技能目录删、专家带标记文件删、.mcp.json 摘本服务；假执行器收到 `claude mcp remove` |
| claude 缺席 | 413–414 | 假执行器返回命令不存在：安装报错且打印可复制的登记命令文本 |
| 专家覆盖判定 | 437–440 | 预置带/不带本应用标记的同名文件，断言四种处置 |

## 8. 真机取证（public-api 15 条）

证据统一放 `.forge/probes/spec-interview-mcp/`（不入 git）：每步骤一份 md 记录操作、时间、观察值；会话导出与截图同目录。测试项目用 `.forge/tmp/e2e-<日期>/`（一次性目录，项目键独立）。

| 步骤 | 覆盖判据 | 操作与观察面 | 证据 | 可重复/复原 |
|---|---|---|---|---|
| A. 真实库只读核对 | 289, 290 | 只读打开 `Z:\dsh_desktop_data\harness\forge\db\forge\forge.db`：spec 域三指纹 vs 期望值；forge-studio 项目存量键 vs 本机算键 | probes 记录两对值 + 日期 | 纯只读，零复原；重跑即重复 |
| B. stdio 真装配 | 348 | 起 `forge mcp` 子进程，stdin 发 initialize + tools/list，读 stdout | 记录请求/响应 JSON 与进程工作目录（按 4.4 记入证据不判验收） | 结束杀进程即复原 |
| C. 安装闭环 | 415–417 | 安装前记录 `claude mcp list` 与 `~/.claude` 快照 → 真实安装 → `claude mcp list` 含服务 → 卸载 → list 不含、CLAUDE.md 无标记 | 前后两次 list 输出、目录 diff | **先备份 `~/.claude`（CLAUDE.md、agents/、skills/）到 probes，卸载后逐文件 diff 确复原**；安装期间 `~/.claude` 短暂被改，需开发者知情 |
| D. 专家委派 | 441, 442 | Claude Code 会话按名委派 design-reviewer，确认子代理唤起、返回评审产出、无工具不可用错误 | 会话导出片段 | 无环境改动 |
| E. 端到端走通 | 472–478 | 按 SKILL.md 流程：调 forge_dirs（观察解析 forge 根）→ create_spec（观察成功返回）→ dsh 侧 list_specs/query_spec 读同一行（草稿 → 送审后待评审）→ 两个 project_path 各调一次 list_specs 验证键隔离 | 会话导出、spec slug 与项目键、dsh 侧查询截图 | 测试规格由人在 dsh 里废弃收尾（4.4）；测试目录即删 |

**依赖模型行为的判据**（断言只落在工具调用与落库事实上，对话质量不设判据）：472（会话是否按 SKILL.md 调 forge_dirs——只能断言 forge_dirs 被调用的会话记录事实）、473–478（工具调用成功与 dsh 读数是确定性事实，可硬断言）、441–442（子代理唤起与产出存在性可断言，产出质量不断言）。证据是会话导出而非自动断言，这几条本质是人工判定 + 落库事实核对。

## 9. 质量门

唯一入口是 `cargo gate`，它串起下列各道，提交前必须全绿。入口与各道的职责清单以仓库根 `AGENTS.md` 的「代码规范与 lint」一节与 `lints/README.md` 为准，本表只说明本切片的判据落在哪一道：

| 门 | 承载什么 |
|---|---|
| `cargo build`、`cargo test` | 判据「cargo build 通过」「cargo test 通过」；快层的单元与集成测试全在这里跑 |
| 格式 | `rustfmt.toml`，统一 LF 行尾 |
| Lint 与命名、复杂度上限 | `cargo clippy`，告警清零；禁 `unwrap`、`expect`、`panic`、直接写标准输出 |
| 文档 | `cargo doc`，断链与裸 URL 清零 |
| 依赖 | `cargo deny`、`cargo machete`、`cargo hack`：安全公告、许可证、未用依赖、多 feature 组合可编译 |
| 源码规则 | `ast-grep`：`forge-infra` 不引用规格域、`forge-db` 只有数据库、`forge-mcp` 不豁免 stdout lint、错误码全大写、注释不写任务号与文件行号 |
| crate 结构契约 | `cargo lint`：crate 内部依赖白名单、受控外部库归属、`forge-mcp` 正式依赖不含测试缝 feature、全部成员继承工作区 lint |
| 真实库核对 | 手工点名运行的已忽略测试（开发机限定，不进 CI） | 见 §8 步骤 A |

受保护的 lint 文件（规则、自测、根配置）的修改须经用户显式批准；质量门因规则本身而红时停下上报，不为变绿改规则。

**dsh 侧测试转写为契约测试的优先级**（先转写后写实现，源见 `@91a4736d`）：

- P0（实现前必须转写完）：`plugins/spec/tests/domain/status-machines.test.ts`（四台边表）、`plugins/spec/host/db/migrations/version-{1,2,3}.ts` 语句与指纹、`lib/path/src/project-key.test.ts` + `derive-dir.test.ts`（键算法）、`lib/db/src/open*.test.ts`（开库四判定与并发）。
- P1（服务实现前）：`plugins/spec/tests/domain-specs/*`（创建/更新/流转/隐含联动）、`db/repositories*.test.ts`。
- P2（工具面前）：`plugins/spec/tests/tools/spec-tools.test.ts` 等工具 schema 与行为；P0/P1 已覆盖大部分，工具层主要转 schema 快照期望。

## 10. 风险五条

| 风险 | 缓解 |
|---|---|
| dsh 侧持续变动，迁移语句/指纹/边表漂移导致 fixture 过期 | 期望值全部带来源提交号固化；P0 契约测试先转写；真机步骤 A 做真实库漂移探针；dsh 更新时重跑 A 即发现 |
| 真机走通依赖模型行为，结果不可复现、无法自动判红 | 断言收窄到工具调用与落库事实（§8）；证据是会话导出；这些条目不进门禁，接受人工执行 |
| Windows 路径（大小写不敏感、Z: 目录联接、`%APPDATA%` 联接）使键算法与根发现行为机器相关 | 路径样本集固化 + 规范化函数替身隔离机器差异；联接盘行为仅在真机步骤 A 核对一次并记录 |
| 两连接并发测试时序不稳（WAL 忙等待窗口） | 断言放宽为「成功或忙错误」二择一（判据原文即此口径）；固定忙等待 5000ms 上限，避免真实竞争窗口内 flaky |
| 真机安装改 `~/.claude`，污染开发者环境且难复原 | 步骤 C 强制先备份后安装、逐文件 diff 复原核对；假执行器已覆盖命令参数语义，真机只收口官方命令真实行为，最小化改动窗口 |

## 11. 设计期裁决

以下四项已由用户裁定：

| 事项 | 结论 |
|---|---|
| 步骤 C 短暂改真实 `~/.claude` | 接受；先备份该目录，卸载后逐文件比对复原 |
| 模型依赖判据（472、441–442）的证据 | 接受「会话导出 + 人工确认」，断言只落在工具调用与落库事实上 |
| 行 289 的跑法 | 做成 `cargo test` 里默认跳过、手工点名才跑的测试，层位不变 |
| 步骤 A、B 多久跑 | 不进 CI、不定时，交付前手工跑一次 |
