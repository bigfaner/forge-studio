# AGENTS.md

本项目是 Forge Studio：以项目为单位管理产物、事件驱动调度的任务中心，用 Rust 实现，不依赖 agent 宿主。规格见 [`.forge/specs/forge-studio/spec.md`](.forge/specs/forge-studio/spec.md)，路线图见路线图 `forge-studio`（14 个节点，其中「规格 MCP 与访谈能力」是提前交付的切片，规格见 `.forge/specs/spec-interview-mcp/spec.md`），界面设计见 [`.forge/specs/forge-studio/design/ui-design.md`](.forge/specs/forge-studio/design/ui-design.md)（已裁决：一级导航四项，待人、运行与执行过程都收在「进行中」页）。写界面前先读它。

使用场景：用户在任意 agent 的对话里探索规格、拆解任务、执行任务；Forge Studio 以项目为单位管理规格、任务、worktree 等产物。由此三条原则贯穿所有实现：对话是一次性的，状态在应用里；应用是唯一权威；项目是单位。没有协调者，agent 之间靠数据衔接。dsh 用自带的 forge 插件、其它 agent 用 Forge Studio 的 MCP 工具，读写同一份存储。

## 参照仓库

本项目的内核按 dsh-forge 的 TypeScript 实现重写，界面建在 GPUI Kit 之上。两个仓库都只读，不改动它们的代码；本机检出路径见 `AGENTS.local.md`。

| 仓库 | 分支 | 远端 |
|---|---|---|
| dsh-forge | `plugins` | `git@github.com:bigfaner/dsh-forge.git` |
| gpui-kit | `main` | `git@github.com:bigfaner/gpui-kit.git` |

### dsh-forge：数据格式与内核行为的正本

- **参照分支为 `plugins`（同名 worktree）**。五个 Forge 插件（spec、task-loop、knowledge、project、expert-squad）与 `lib/` 的 9 个包均在 `plugins` 分支；主检出（`main` 分支）的 `plugins/` 只有 `input-history`，`lib/` 只有 4 个包，不作为参照。
- **这条分支在持续变动，且领先远端数十个未推送提交**。引用它时必须带上提交号。spec 钉住的参照提交是 `91a4736d`，查询某个事实时先确认该提交下的代码。
- **先查功能地图，再读源码**。`.forge/spikes/dsh-forge-function-map/README.md` 是总图，按领域归簇并标明去向（核心、混合、宿主绑定、资产、界面）；同目录七份明细按插件与 lib 列出每个功能点的依赖与 `文件:行号` 依据。地图按 `91a4736d` 盘点，不入 git。
- **真实共库只读不写**：与运行中 dsh 共享的 `forge.db` 为 WAL 模式，排查或比对时只读打开、不写入（本机路径见 `AGENTS.local.md`）。
- 需要查的事实：表结构与迁移链（各域的 `schema_meta` 版本）、状态机的合法边、台账字段、目录落点。

### Super-agent：调度与无人值守的参照

- Forge Studio 的调度借鉴 DeepSeek Harness 团队的 Super-agent 设计：事件驱动加效果队列，不跑循环；看板按工单阶段表分组。梳理见 `.forge/spikes/dsh-forge-function-map/task-center-model.md` 的 6.3 节。
- 原型的文档、提示词、技能与文章全文有本地副本：`.forge/spikes/superagent-reference/`，读法见其中的 `README.md`，提交号见 `SOURCE.txt`。它是研究原型，不是正式产品。

### gpui-kit：界面 API 的正本

- 本地版本号与项目所用的 crate `gpui-kit 0.13.0` 一致，锁定的 GPUI 是 `gpui-pre 0.3.16`。
- **写界面代码前先在这里查真实签名**，不凭记忆、不按网页文档或旧版 GPUI 类推。官网文档与实际 crate 有出入，本地源码与 `examples/` 目录为准。
- 常用位置：组件实现在 `crates/component/src/`，行为层在 `crates/base/src/`，可运行的样例在 `examples/`（`dock`、`fps_monitor`、`markdown`、`table_in_scrollable` 等）。

## 开发环境

- Rust 工具链由仓库根 `rust-toolchain.toml` 锁定（`1.100.1`，含 `rustfmt` 与 `clippy`），支持 Windows / macOS / Linux 全平台编译开发。
- 本机工具链路径、链接器、镜像源、环境变量与参照仓库本机路径等个人环境事项统一记在 `AGENTS.local.md`（不入 git）。

## 已知约束

来自 [界面栈 spike](.forge/spikes/gpui-windows/README.md)，实现时遵守：

- **中文字体用本地化族名**。中文系统上 GPUI 只认「宋体」「黑体」等名字，`SimSun` 这类英文名解析不到。指定中文字体用 `Microsoft YaHei UI`，或内置字体并用文件内的族名。
- **性能取证与界面走查一律用 release 构建**。debug 构建的帧耗时高一个数量级，读数没有参考价值。
- `gpui-kit` 与 GPUI 的版本精确锁定，升级按一次迁移对待。

## 编码纪律

- **非必要不添加注释**：写代码时默认不写注释（含 `///`、`//!`、`//`、`/* */`），靠命名、类型签名与函数拆分自洽自解释；仅在代码本身无法表达「为什么」（外部协议约定、并发/事务不变量、非显而易见的取舍）时写极短说明，避免过期注释误导人与 agent；要靠长注释才讲得清的先重构代码；严禁复述代码、字段/签名或修改历史。

## 提交纪律

- 按逻辑单元分批提交，只 `add` 指名路径；不夹带无关改动与超范围修改。
- 不入 git 的目录与过程产物统一由 `.gitignore` 机械拦截，禁止 `git add -f` 绕过。
- **工作区 HEAD 恒挂在分支上，禁止游离 HEAD 下提交**：对比历史用 `git show` / `git diff`，不直接 `git checkout <提交>`。
- **禁止 agent 直接合并到 `main`**：合入前须列出 commit 清单、diffstat 与回归证据，经用户明示批准后才可执行合并。
- **修改受保护 lint 文件须经用户显式批准**：根 `Cargo.toml` 的 `[workspace.lints]`、`clippy.toml`、`rustfmt.toml`、`rust-toolchain.toml`、`deny.toml`、`sgconfig.yml`、`.cargo/config.toml` 与 `lints/` 下的规则和自测，不得为让红灯变绿擅自放宽或删改。

## 质量门与评审重点

改代码后跑唯一质量门入口 `cargo gate`（缺失开发期 CLI 时按报错提示安装），全绿再提交；机械规则明细见 `lints/README.md`，选型原则与新增流程见 `lints/AGENTS.md`。

### 评审重点（无法机械检查的事项）

约束落地优先级：**能程序实现（类型系统、编译期断言、运行期校验）的优先程序，其次 lint，最后才是评审与文字约定**。以下七类事项无法由静态分析或 `cargo gate` 可靠判定，作为代码评审必查项（参照 `dsh-forge@a405760b` 实战沉淀并按本项目适配）；评审或 bug 台账中若出现同类复发问题，收口时须评估能否按 `lints/AGENTS.md` 沉淀为机械拦截：

#### 1. 抽象边界、豁免审计与范围清理

- 核查命名领域语义与抽象边界是否清晰合理，防止用冗余抽象或隐晦写法绕过代码自解释。
- 逐处核查 `#[expect(..., reason = "...")]`、`deny.toml` 忽略项与 `[package.metadata.cargo-machete]` 预留登记的理由是否真实必要；骨架接入后及时清理预留项，防止豁免长期残留。
- 对照任务声明范围逐文件核对超范围改动、死代码、调试残留与退役路径清理遗漏。

#### 2. 数据库迁移、事务原子性与查询计划

- **已发布迁移禁改语句**：可能已被活库应用的 `Migration` 严禁修改任何语句（含注释与重排），只能追加 `N+1` 版本；`ADD COLUMN` 须收敛式书写；不兼容结构变更须以同事务 DDL+DML 搬数脚本承载（append-only 表先撤触发器→回填→按原文复建），禁止废弃重建丢历史数据。
- **短写事务与双写零残留**：写事务保持短小（≤ 5 秒口径），事务内不做慢操作（网络、外部命令、重 IO）；库+文件双写路径（如 `create_spec`）失败须回滚并清理半态文件。
- **同事务联动与锁边界**：状态现值更新、`spec_transitions` append-only 台账与链式隐含联动（废弃摘链、批准连跳、里程碑链式开工）须同事务完成，不暴露跨连接中间态；同步连接锁不跨 `spawn_blocking` / `.await` 边界；SQLite busy 错误按约定原样上抛，不静默重试掩盖争用；与 dsh 共库时迁移指纹与 `schema_meta` 语义保持严格一致。
- **热查询计划防退化**：就绪集、前置守卫、列表与反查等热路径 SQL 须命中索引，避免全表扫描回归。

#### 3. 错误处理、契约与可观测性

- 错误一律按 typed 错误码判断与分支，禁止按 `message` 文案子串或格式匹配；UI 面对未映射错误码须有通用兜底，不向终端用户裸露内部错误码。
- 人专边（`human_only`）、必填理由边（`note_required`）与冻结态写拒绝须守住零落库契约；外部输入（路径、slug、相对路径、AC 结构）须 fail-closed 校验。
- 关键流程的失败与降级路径须输出结构化诊断（写 stderr 或关键日志，绝不污染 MCP stdout），不得以 fail-soft 为由静默吞错。

#### 4. 测试边界、防假绿与分层落位

- **无特征词缀的隐蔽替身与伪装开关核验**：静态规则只能拦测试库/测试 feature、`#[cfg(not(test))]`、`cfg!(test)`、函数内 `#[cfg(test)]`、测试环境变量、显式 `Fake*`/`Mock*`/`Stub*`/`Dummy*` 与含测试词缀的开关字段/参数/方法/变体，拦不住用普通名字伪装的后门开关或替身（如 `dry_run`、`fallback_mode`、`InMemoryStore`、`NoopRunner`）；评审须沿真实调用链与组合根（`main` / 注册表 / 工厂）逐点核实正式路径零测试后门、只触达真实实现。**默认关闭 ≠ 边界正确**；开发期临时桩须在提交说明声明并配套退出任务。
- **断言可红性与夹具生产可达性（核心防假绿）**：静态规则只能拦恒真断言与表层弱断言（`is_ok`/`is_err`/`is_some`/`!is_empty`/`len() > 0`），无法判定断言是否真钉住行为；评审须核实**撤掉对应实现修复或注入反例时测试必红**（错误路径须校验精确错误码与零落库，不靠桩面自证）、**测试夹具构造的状态在生产写径下真实可达**（手工种入生产写不出来的状态即假绿）、以及**业务结果经公开接口核对**（不靠内部态直读短路）。
- **失败先归因与三层落位**：测试失败先归因（实现缺陷 / 断言过时经裁决再改 / 环境问题），不为红转绿擅动正式实现或删改既有断言；纯逻辑写单元，SQLite 事务/迁移/并发写集成并用真实临时库（并发锁用临时文件库而非内存库），黑盒装配与协议走端到端。

#### 5. 外部依赖装配面真机取证

- 凡与进程外世界交互的装配代码（`git`/`claude` 等子进程、真实文件系统布局、stdio MCP 传输、网络与 OS 特性），**fake 契约测试全绿不算交付**，须补同成因真机端到端取证，并确认失败路径收敛到显式报错而非无限进行态。
- 对齐上游或参照实现（`dsh-forge`、`gpui-kit`）时，逐行核对**装配与流接线**（如 stdout/stderr 分流、父目录创建时机），不止抄常量与正则。

#### 6. 跨平台行为与 Windows 子进程纪律

- 路径分隔符、大小写、工作区相对路径与符号链接/目录联接须兼容 Windows / macOS / Linux；平台专有命令与路径大小写归一须显式隔离在 `#[cfg(windows)]` / `#[cfg(unix)]` 分支内，不写死单平台反斜杠路径或 shell。
- 外部命令一律传参数数组，禁止 `cmd /c` 壳包装与 shell 字符串拼接；Windows 无控制台/桌面父进程下启动子进程须隐藏窗口（`CREATE_NO_WINDOW`），子进程退出须整树回收；质量门与任务执行一律 run-once，禁用 `--watch` 常驻进程。

#### 7. 产品分层、所见即所得与界面约束

- **产品能力进代码与工具，不靠文档硬记**：换一个宿主项目仍成立的事实（目录解析、项目键算法、状态边表等）由程序与工具暴露，文档与工具结果冲突时以工具为准。
- **所见即所得（WYSIWYG）**：界面控件显示的状态 = 实际生效的状态，用户操作显式传参，不依赖不可见的隐式记忆或「先落别处再纠正」的中间态；界面代码核对本地 `gpui-kit` 真实签名与 `.forge/specs/forge-studio/design/ui-design.md`，落实中文字体本地化族名与 release 构建性能取证约束。
