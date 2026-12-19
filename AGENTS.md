# AGENTS.md

本项目是 Forge Studio：以项目为单位管理产物、事件驱动调度的任务中心，用 Rust 实现，不依赖 agent 宿主。总规格见 [`.forge/specs/forge-studio/spec.md`](.forge/specs/forge-studio/spec.md)，界面设计见 [`.forge/specs/forge-studio/design/ui-design.md`](.forge/specs/forge-studio/design/ui-design.md)（已裁决：一级导航四项，待裁决、运行与执行过程都收在「进行中」页；写界面前先读它）。开发路线与进展见 [`.forge/docs/roadmap.md`](.forge/docs/roadmap.md)，本文只放长期有效的约束与规则。

三条架构原则贯穿全部实现：**对话是一次性的，状态在应用里**；**应用是唯一权威**；**项目是单位**。没有协调者，agent 之间靠数据衔接；dsh 用自带 forge 插件、其它 agent 用 Forge Studio 的 MCP 工具，读写同一份存储。

## 项目文档

本项目的说明文档，按需读取。`.forge/` 下规格、探针、Spike、ADR、知识库的用法由 Forge 插件说明，这里不重复。

```text
lints/README.md                质量门十一项：每项守什么、配置在哪；改代码前必读
.forge/docs/
├─ architecture.md             架构原则、分层、依赖方向、各模块的职责与边界；动 crate 结构前必读
├─ references.md               参照仓库的用法、技术选型、各 spec 设计文档索引
└─ roadmap.md                  开发路线与进展：两条路线图、节点、各 spec 状态
```

本项目特有的参考资料：dsh-forge 的功能地图在 `.forge/spikes/dsh-forge-function-map/`，读 dsh 源码前先查；界面设计与各 spec 的规格在 `.forge/specs/` 下。各 spec 与路线图的状态以管线工具的查询为准。


## 事实核查纪律

- **真实共库只读不写**：与运行中 dsh 共享的 `forge.db` 是 WAL 模式，排查或比对时只读打开、绝不写入。
- **引用 dsh-forge 的事实须基于钉住的提交**，带 `文件:行号`；提交号见 `docs/references.md`。
- **写界面代码前必查 gpui-kit 本地源码的真实签名**，不凭记忆、官网文档或旧版 GPUI 类推。
- **工具结果与文档冲突时以工具为准**：目录、spec 状态、路线图进展都先查工具。

## 编码与架构纪律（事前红线）

- **非必要不添加注释**：写代码时默认不写注释（含 `///`、`//!`、`//`、`/* */`），靠命名、类型签名与函数拆分自洽自解释；仅在代码本身无法表达「为什么」（外部协议约定、并发/事务不变量、非显而易见的取舍）时写极短说明，避免过期注释误导人与 agent；要靠长注释才讲得清的先重构代码；严禁复述代码、字段/签名或修改历史。
- **约束落地优先级**：能用类型系统、编译期断言或运行期校验表达的优先程序实现，其次落 lint，最后才是文字约定；评审或 bug 台账中同类错误复发时，收口须评估能否按 `lints/AGENTS.md` 沉淀为机械拦截。
- **数据库迁移不可变**：已发布（可能已被活库应用）的 `Migration` 严禁修改任何语句（含注释与重排），只能追加 `N+1` 版本；`ADD COLUMN` 须收敛式书写；不兼容结构变更须以同事务 DDL+DML 搬数脚本承载（append-only 表先撤触发器 → 回填 → 按原文复建），禁止废弃重建丢历史数据。
- **短事务、同事务联动与锁边界**：写事务 ≤ 5 秒且事务内不做慢操作（网络、外部命令、重 IO）；状态现值更新、`spec_transitions` append-only 台账与链式隐含联动（废弃摘链、批准连跳、里程碑链式开工）须同事务落盘；库+文件双写路径（如 `create_spec`）失败须回滚并清理半态文件；同步连接锁不跨 `spawn_blocking` / `.await` 边界；SQLite busy 错误原样上抛，不静默重试掩盖争用；与 dsh 共库时迁移指纹与 `schema_meta` 语义保持严格一致。
- **错误码契约与可观测性**：错误一律按 typed 错误码分支与判断，禁止按 `message` 文案子串或格式匹配；人专边（`human_only`）、必填理由边（`note_required`）、冻结态写拒绝与外部输入（路径、slug、相对路径、AC 结构）须 fail-closed 拒收且零落库；关键失败与降级路径必须输出结构化诊断，不静默吞错；UI 面对未映射错误码须有通用兜底，不向终端用户裸露内部错误码。
- **正式路径零测试后门与外部装配真机取证**：正式装配路径（`main` / 注册表 / 工厂）禁止任何测试替身、测试开关或测试环境变量（**默认关闭 ≠ 边界正确**），替身只经构造参数或 trait 在测试组合根注入；凡与进程外世界交互的装配代码（`git`/`claude` 等子进程、真实文件系统布局、stdio MCP 传输、网络与 OS 特性），**fake 契约测试全绿不算交付**，须补同成因真机端到端取证，对齐上游时逐行核对装配与流接线（不止抄常量），并确认失败路径收敛至显式报错。
- **跨平台与子进程纪律**：路径分隔符、大小写、相对路径与符号链接/目录联接须兼容 Windows / macOS / Linux，平台专有命令与大小写归一显式隔离在 `#[cfg(windows)]` / `#[cfg(unix)]`；外部命令一律传参数数组，禁 `cmd /c` 壳包装与字符串拼接；Windows 桌面/无控制台父进程下起子进程须 `CREATE_NO_WINDOW` 且退出整树回收；质量门与任务一律 run-once，禁用 `--watch`。
- **产品分层与界面硬约束**：换一个宿主项目仍成立的能力（目录解析、项目键算法、状态边表等）必须落进程序与工具，文档与工具结果冲突时以工具为准；界面遵守**所见即所得（WYSIWYG）**（显示态 = 生效态，动作显式传参，不依赖不可见隐式记忆或「先落别处再纠正」中间态）；中文系统指定中文字体须用本地化族名（如 `Microsoft YaHei UI` 或内置字体族名，不用 `SimSun` 等英文名）。

## 提交与质量门纪律

- **走查与构建档位**（先选对档位再跑，不要跑错再改）：
  - 日常开发走查：`cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run`（继承 release、opt-level 1，热态 2s，画面像素等价）。
  - 最终取证截图与性能取证：加 `--release`。
  - **不要**用默认 debug 跑 `--run`：入口会 panic 拒绝（GPUI 在 debug 下渲染不代表真实画面）。
  - 只跑一个场景：`FORGE_VISUAL_ONLY=<场景名>`；截图落点 `FORGE_VISUAL_OUT` 必须是绝对路径。
- 质量门：提交前跑 `cargo gate` 全绿。任务卡内用 `cargo gate -p <改动 crate>`，任务循环收尾跑一次不带参数的全量；迭代中只用 `cargo check -p` 与 `cargo test -p <crate> <过滤>`，不跑全量；不自设 `CARGO_TARGET_DIR`；gate 有红项时只复跑汇总里「只复跑失败项」列出的命令，不整套重跑。参数见 `cargo gate -h`，明细见 `lints/README.md`，新增流程见 `lints/AGENTS.md`。
- 后台 cargo 编译未结束时，不编辑正在被编译的 crate 的源文件：rustc 此期间持有源文件句柄，写入会报 `ReplaceFileW EIO (Win32 1175)`，等编译结束再改，不重试。
- **提交信息须带归属键**：首行形式 `<type>(<owner>)!: <subject>` 或 `<slug>/<local_id>: <subject>`；规范全文（type 枚举、六类 owner 判定、保留放行）见 [`githooks/README.md`](githooks/README.md)。每个 clone 须配置一次 `git config core.hooksPath githooks` 启用本地 commit-msg 校验；`--no-verify` 可绕过，但绕过的提交须在提交说明正文或任务结算 notes 写明原因。
- 按逻辑单元分批提交，只 `git add` 指名路径，不夹带无关改动与超范围修改；禁止 `git add -f` 绕过 `.gitignore`。
- **工作区 HEAD 恒挂在分支上，禁止游离 HEAD 下提交**：对比历史用 `git show` / `git diff`，不直接 `git checkout <提交>`。
- **禁止 agent 擅自将分支合并到 `main`**：将功能分支或 worktree 分支合入 `main` 前，须列出 commit 清单、diffstat 与回归证据，经用户明示批准后才可执行合并。
- **修改受保护 lint 文件须经用户显式批准**：根 `Cargo.toml` 的 `[workspace.lints]`、`clippy.toml`、`rustfmt.toml`、`rust-toolchain.toml`、`deny.toml`、`sgconfig.yml`、`.cargo/config.toml` 及 `lints/` 下全部检查代码、规则与测试，以及 `githooks/` 与 forge-lints 的 `commit-msg` 子命令，不得为让红灯变绿擅自放宽或删改。
- **版本号遵循语义化版本 `MAJOR.MINOR.PATCH`**，全工作区统一取根 `Cargo.toml` 的 `[workspace.package] version`，各 crate 以 `version.workspace = true` 继承；对外面读 `CARGO_PKG_VERSION`（`forge version`），唯 rmcp 的 `tool_handler(version = …)` 只收字面量，在 `crates/forge-mcp/src/server.rs` 写死并随递增同步。1.0 之前：`MINOR` 随每份已验收的 spec 交付或一次不兼容改动递增，`PATCH` 只用于修复与行为中性的事务；三段数字各可达三位数（100 及以上），不得为凑位数省略或拆分。版本递增单独成一个提交，不与功能改动混提。

## 评审重点（机械门禁无法覆盖的事后核验）

1. **范围、抽象与豁免审计**
   - 逐文件核对改动是否超出任务声明范围，清点死代码、调试残留与退役路径清理遗漏。
   - 核查命名领域语义与抽象边界是否清晰自解释，防止以冗余抽象或隐晦写法敷衍自说明要求。
   - 逐处审计 `#[expect(..., reason = "...")]`、`deny.toml` 忽略项与 `[package.metadata.cargo-machete]` 预留登记的理由是否真实必要，骨架接入后及时清理预留项。
2. **测试真实性（防假绿）与分层落位**
   - **断言可红性**：核实撤掉对应实现修复或注入反例时测试必红；错误路径须校验精确错误码与零落库，禁桩面自证。
   - **夹具生产可达性与公开面核对**：测试夹具构造的状态须在生产写径下真实可达（手工种入生产写不出来的行即假绿）；业务结果经公开接口核对，不靠内部态直读短路。
   - **归因与三层落位**：测试失败先归因（实现缺陷 / 断言过时经裁决再改 / 环境问题），不为凑绿擅动正式实现或删改既有断言；纯逻辑写单元，SQLite 事务/迁移/并发写集成并用真实临时库（并发锁用临时文件库而非内存库），黑盒装配与协议走端到端。
3. **隐蔽后门与调用链核验**
   - 沿真实调用链与组合根（`main` / 注册表 / 工厂）核查无用普通名字伪装的替身或后门开关（如 `dry_run`、`fallback_mode`、`InMemoryStore`、`NoopRunner`）；开发期过渡临时桩须在提交说明声明并配套退出任务，且不得以开关形式隐藏在正式逻辑中。
4. **并发一致性与热查询计划**
   - 核查同事务联动与库+文件双写无跨连接可见中间态或失败半态残留。
   - 核查就绪集、前置守卫、列表与反查等热路径 SQL 命中索引，防止全表扫描退化。
