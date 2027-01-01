# 质量门与 Lint 体系

优先采用成熟开源工具声明式承载规则，非必要不自研；仅将开源工具无法表达的 workspace 架构边界保留在极薄的 `forge-lints` 中，并通过 Cargo 原生别名统一全平台执行入口。

## 运行方式

全套质量门（提交前必跑，十一项检查全部通过才退出 0；跑完自动回收 `target/<profile>/build/*/*/out/` 下残留的测试二进制 PDB，再按 `cargo sweep --time 7` 清掉 `target/` 下超过 7 天的构建产物，两者失败均仅告警不影响门禁结果）：

```text
cargo gate
```

任务卡内只验改动影响的范围：`cargo gate --changed`（相对 `HEAD` 的改动，含未跟踪文件）、`cargo gate --changed=<rev>`（相对指定提交）或 `cargo gate -p <crate>`（显式指定，可重复；反向依赖先 `cargo tree -i <crate>` 自行列出），完整参数说明见 `cargo gate -h`，各子命令均支持 `-h`。多会话共用工作区时树里常有不属于本任务的改动，`--changed` 会回退全量，任务卡内优先用 `-p`。范围 = 改动所在的 workspace 成员 ∪ 其全部反向依赖，只收窄 6/7/8/11 四项编译与测试，其余七项始终全量；任一改动路径落在 workspace 成员之外（根 `Cargo.toml`、`lints/`、`vendor/`、`deny.toml` 等）或无改动时回退全工作区。任务循环全部完成后、进入收口评审前须跑一次不带参数的全量 `cargo gate`。

仅跑架构依赖边界快检可用 `cargo lint`，仅跑注释密度快检可用 `cargo run -p forge-lints -- comments`，仅校验一条提交信息可用 `cargo run -p forge-lints -- commit-msg <msgfile>`（由 `githooks/commit-msg` 钩子在本地提交时自动调用，见 `githooks/README.md`）。

首次在新开发机初始化开发期 CLI 工具（全平台支持，不进入任何产品 crate 依赖）：

```text
cargo install --locked ast-grep cargo-deny cargo-machete cargo-hack
```

任何必需工具缺失时，`cargo gate` 按 fail-closed 报错并直接打印对应的一键安装命令。

`cargo-sweep` 属可选工具：缺失时跳过构建产物回收并打 `warn[target-sweep]`，不阻断门禁；按期回收由它承担，避免陈旧编译产物把磁盘占满（安装：`cargo install --locked cargo-sweep`）。

### 结果读取协议

- **结果只看末行标记**：`cargo gate` 的最后一行以 `GATE RESULT: PASSED` 或 `GATE RESULT: FAILED` 开头（stdout）。输出经管道截取时 `$LASTEXITCODE` 不可靠，脚本与 agent 一律 grep 该标记，不读退出码。
- **红的回执是一段多行清单**，紧跟在逐项结果之后、末行之前，一行一条：

  ```text
  GATE FAILED: 1/12 项未通过
  只复跑（廉价项在前，修一项跑一项）：
      cargo run -p forge-lints -- comments
  未执行（前序失败即停，修复后整套复跑时再验）：
      6/11 cargo clippy（静态检查）
      7/11 cargo doc（文档与断链检查）
      …
  修完各失败项后用同样的参数复跑 `cargo gate` 确认全绿
  GATE RESULT: FAILED
  ```

  取回执时从 `GATE FAILED` 那行读到末行（写法见 `docs/conventions/windows.md`）。只复跑清单里的命令，不整套重跑。
- **前序失败即停**：步骤按成本分两组——轻量项（1–7：不编译改动闭包，秒级）与重量项（8–12：都要编译改动闭包）。轻量项之间互不阻断、全部跑完；任一轻量项红则所有重量项不执行；重量项内部首败即停。被跳过的步骤在逐项结果里打 `SKIP  <步骤>`，不计入失败数；跳过原因决定何时再验（见下两条）。
- **feature 组合检查按条件执行**：`cargo hack`（10）只在改动触及 feature 面时跑——任一 `Cargo.toml` 变动，或改动的 `.rs` 里出现 `cfg(feature` / `cfg!(feature`；否则标 `SKIP`，回执写「本次改动不涉及依赖与 feature，下次条件满足时再验」。`--changed` 模式才做此判断，`-p` 与无参数全量模式照跑；无参数全量门（整批收口、合并点）一定会验到它。
- **文档测试按条件执行**：`cargo test --doc`（第 11 项第二次调用）只在文档里有代码示例时跑——扫 `crates/*/` 与 `lints/` 下 `.rs` 的 `///` / `//!` 行，含代码围栏才算有；一个都没有就标 `SKIP`，回执写「工作区无文档示例，出现示例时再验」（没有示例时该步只是把每个 crate 再编译一遍去跑 0 个用例）。文档本身的质量由 `cargo doc -D warnings` 守，不受影响。
- **未执行有三种原因**，回执按原因分组列出：`前序失败即停`（需要修）、`本次改动不涉及依赖与 feature` 与 `工作区无文档示例`（不需要修：前者在下次改动触及 feature 面或无参数全量门时再验，后者在工作区出现文档示例时再验）。
- 任务卡内只验改动范围：`cargo gate --changed`（反向依赖闭包，含消费本改动的下游 crate 的 golden 与快照）；手点 `-p` 只在确知无下游消费时用。

## 十一项质量门职责分工

| 序号 | 检查项 | 配置文件 / 位置 | 守什么 |
|---|---|---|---|
| 1 | `forge-lints` | `lints/src/lib.rs` | `githooks-executable`（`core.hooksPath` 已设而钩子文件无可执行位即红——git 只打一行 hint 就静默跳过钩子；受保护路径，修法须用户批准）、基于 `cargo metadata` 检查内部依赖白名单、受控外部库（`rmcp`/`rusqlite`/`tokio`/`clap`）按 crate 隔离、正式 `[dependencies]` 禁引入测试专用库与测试专用 feature、所有工作区成员继承 `[lints] workspace = true`、`version-literal-sync`（`forge-mcp` 的 `tool_handler(version = "…")` 字面量必须等于其 crate 版本；rmcp 宏只收字面量，字面量缺席按 fail-closed 报错——版本递增只改根 `Cargo.toml` 并单独成提交） |
| 2 | `ast-grep test --skip-snapshot-tests` | `sgconfig.yml`、`lints/rule-tests/*.yml` | 验证每条源码 AST 规则「该报的能报、不该报的不报」 |
| 3 | `ast-grep scan` | `lints/rules/*.yml` | AST 级扫描：注释禁任务号 / bug 编号与短 id / AC uuid / 任务卡号（如 `bug-paydown-3/4.4`）/ 文件行号（8 位十六进制 id 以 `dsh-forge@<hash>` 形态作参照仓库提交锚时豁免）、错误码 `ERR_*` 全大写、`forge-infra` 禁引规格域、`forge-db` 只有数据库、`forge-mcp` 禁豁免 stdout lint、正式源码禁读测试环境变量/禁定义显式测试替身/禁测试开关后门（开关字段/参数/方法/变体/`cfg!(test)`/函数内 `#[cfg(test)]`）/禁裸放 `#[test]` 函数、测试禁弱断言（`is_ok`/`is_err`/`is_some`/`!is_empty`/`len() > 0`）、`no-json-key-order-assertions`（测试禁对多键 JSON 对象文本字面量或 `serde_json::to_string(..)` 结果做 `assert!`/`assert_eq!` 字符串断言——serde_json `preserve_order` 特性随构建所选包集合开关，JSON 对象键序漂移属合法，改为解析成 `serde_json::Value` 按值比较；单键对象、数组与按键排序的规范形不在范围，稳定键序字面量带 `// ast-grep-ignore` + 理由豁免）、单元与集成测试禁触达真实数据库与生产环境（真实库路径片段、生产缝 `SystemProbe`/`SystemRunner`/`FsCanonicalize`/`SystemClock`、直读 `FORGE_HOME`/`DSH_HOME`/`APPDATA`/`HOME`；例外文件 `crates/*/tests/real_*.rs` 里的每个测试必须带 `#[ignore]`）、agent 应用单源守卫 `forge-agent-single-source`（详见下文专节）、`forge-ui-no-install-mcp`（forge-ui 禁引用 `forge_agents::install` 的 `mcp_*` 函数与 MCP 视图形状类型 `McpRegistered`/`McpRegistration`/`McpTarget`/`McpManualCommands`，覆盖完整限定路径（含类型位）与花括号/glob/别名 use 六写法，安装写径 `AssetEnv`/`SkillRef`/`ExpertRef`/`McpEnv`/`InstallRequest`/`InstallError`/`run`/`install_skill`/`install_expert`/`uninstall_skill`/`uninstall_expert`/`install_hook_entry`/`uninstall_hook_entry`/`install_mcp`/`uninstall_mcp`/`remove_external_skill`/`remove_external_expert` 放行（整体安装走 `capabilities::run_with_enabled_custom`；放行集合由此清单与 `crates/forge-ui/tests/install_surface_registry.rs` 结构钉共同守卫——forge-ui 新引入的 install 标识符不在登记表内即测试红，不靠命名不命中），glob/别名引入后的短名使用为已登记漏报面，MCP 页数据只经 `forge_agents::views` 取得）、`forge-ui-no-hooks-config`（forge-ui 禁引用 `hooks_config` 路径段，覆盖 use/调用/花括号/glob/别名六写法，Hooks 页数据只经 `forge_agents::views` 取得）、`forge-ui-no-shared-conn-read`（forge-ui `src/` 禁直取共享库连接：`open_forge_db` 的 use 引入与全/短路径调用、`.shared_conn()` 取连接写法一律报错，唯一豁免组合根 `crates/forge-ui/src/studio_read.rs`（`SqliteStudioReader` 持 `forge_db::open_readonly` 独立只读连接池）；页面与壳读面一律经构造注入的 `Arc<dyn StudioReader>`，内联 `#[cfg(test)]` mod tests 的夹具装配豁免；alias use 后短名调用为已知漏报面，由 review 兜底）、`forge-ui-no-timer` / `forge-ui-no-sleep` / `forge-ui-no-startup-precompute`（forge-ui 零定时器与首屏按需读结构守卫：禁 `Timer` 类型与 `BackgroundExecutor::timer` / `interval` / `setInterval` 方法调用，禁 `thread::sleep` / `sleep` / `Delay` 阻塞等待（循环轮询形态由此兜住），`lib.rs` / `shell.rs` / `shell/**/*.rs` 的 `new` / `init` 构造函数内禁同步聚合读（`load_shell_counts` / `task_stats` / `project_counts` / `list_*`）；构造期只登记读入口（值捕获放行），首屏读走写径失效触发的 reload 或一次性后台 Task（spawn 闭包内读放行）；pattern 按 gpui 0.3.0 真实 API 核对——`setInterval` / `cx.sleep` 是 gpui-kit shell 的 JS 脚本面，Rust 侧同形写法一并拦截）、领域内核（forge-agents/forge-spec/forge-task/forge-dispatch）公开签名禁直接引用 `forge-infra` 类型（限定路径与已知机制层短名双规则，短名按内核拆为 `forge-domain-api-no-infra-leak-short-{agents,spec,task,dispatch}` 四 id，清单=机制层全集−该 crate 门面已再导出，公开面收窄到 pub 字段/签名并覆盖 pub type 与 impl Trait；依据 `.forge/adr/2026-12-16-domain-api-self-contained.md`）、`forge-ui-no-overflow-scroll-y` / `forge-ui-no-overflow-scroll-x` / `forge-ui-no-overflow-scroll`（forge-ui 禁用 gpui 原生无滚动条的滚动容器方法 `overflow_y_scroll` / `overflow_x_scroll` / `overflow_scroll`，精确 method_call 匹配天然放行 `*_scrollbar` 变体；宏定义体内调用为已知漏报边界，见规则 note；随 studio-capability-edit ui-4 滚动容器替换落地启用）、`forge-ui-widgets-mod-reexport-only`（`crates/forge-ui/src/common/widgets/mod.rs` 只做 `mod` 声明与 `pub use` re-export，出现函数/结构/常量等其它顶层语句即报；实现一律移入 widgets/ 下按职责划分的子模块）、`forge-ui-page-no-direct-{tag,alert,empty,clipboard,description-list,list-item,group-box,tree,sidebar}`（页面文件 `crates/forge-ui/src/*_page.rs`、`shell.rs` 与 `shell/**/*.rs` 禁直接 `use` 或全限定路径取用 gpui-kit 有预设的展示组件 Tag/Alert/Empty/Clipboard/DescriptionList/ListItem/GroupBox 与 tree 模块的 Tree/TreeState/TreeItem/TreeEntry/TreeEvent，须经 `crates/forge-ui/src/widgets` 语义预设；文件树页面持有的 `Entity<TreeState>` 取 widgets 再导出的类型，渲染一律经 `widgets::file_list`；覆盖全限定路径与花括号 use，widgets 目录天然不在 `files` 面；宏定义体、页面内间接包装函数与通配导入为已知漏报边界，由 G2 结构规则与评审兜底，见规则 note；合法直用走显式豁免清单加评审，不放宽特征；sidebar 条的 `files` 只列页面文件、不含 `shell.rs`——shell.rs 直接取用 Sidebar 是 spec（studio-ui-kit-reuse）认可的唯一例外，见规则 note）、`forge-ui-no-hand-entry-card`（页面文件 `crates/forge-ui/src/*_page.rs` 内一条方法链同时携带 `.when(cond, |it| it.bg(...))` 选中态底色、`.on_click(...)`、`.border_b_1()` 三特征即判为手写条目卡片，只命中其一不报；须改用 widgets::entry_card 预设，内部 gpui-kit ListItem 的选中/悬停色走 list_active / list_hover 主题令牌；widgets/** 不在 files 面；宏定义体、链拆中间变量与页面内一层局部 fn 间接构造为已知漏报边界，见规则 note）、`assets-md-platform-neutral-{skills,experts}`（assets/skills/**/*.md 与 assets/experts/*.md 资产正文禁出现平台专有词：pwsh / cmd /c / Windows / macOS / CREATE_NO_WINDOW / ReplaceFileW、盘符路径及 `cargo gate` / `FORGE_VISUAL_` 本仓符号，基于 Markdown `inline` 节点匹配——frontmatter 的 `tools:` 行是工具白名单天然豁免；正反用例同名 `-*test.yml`）、`forge-ui-page-no-cross-import`（`crates/forge-ui/src/pages/**` 页面文件禁 `use crate::pages::<其它页面模块>::…`——页面间零依赖，共享类型经 pages 根（`NavEvent`/`PageSeed` 等）与数据模块交互；`*_data.rs`、`tree_source.rs`、`mod.rs`、`pages.rs` 数据/注册模块放行；存量耦合 `pages/project/config.rs`、`worker_inspector.rs` → overview 与 `overview.rs` ← config/worker_inspector 组件回引按路径豁免待收口；花括号混合 Item 的 use 整条判定，宁误报不漏报）、`forge-ui-no-kernel-internal-path`（forge-ui `src/**` 与 `tests/**` 禁直引内核持久层内部模块 `forge_project::repos` / `forge_spec::repos`，消费面一律走 crate 根 re-export；内核新增消费面先在内核 lib.rs 根再导出；嵌套花括号 use 与别名引入后的短名使用为已知漏报面，由 review 兜底）、`read-sql-no-uuid-id-tiebreak`（`crates/forge-*/src/**` 读面 SQL 字符串的 ORDER BY 子句禁 `, id` / `, t.id` 形态的 DESC/ASC tiebreak——UUID id 列无序，同毫秒并列时行序不稳定；tiebreak 改 rowid / seq / 业务键，UNION 结果集用各分支 `rowid AS ord` 别名；无方向后缀、`MIN(id)` 聚合与 `format!` 动态拼 ORDER BY 片段不在字面量扫描面内，由 review 兜底；核实 id 确属稳定序列时 `// ast-grep-ignore` + 理由豁免） |
| 4 | `comment-density` + `mojibake` | `lints/src/comment_density.rs` | **乱码检测**：`.rs` 含 U+FFFD 替换字符或 GBK 误解码特征串（`鈥` `锟` `鏍` `涓` `銆` `鐨` `鍦` `璇`）即报错——成因是文件被按错误编码读入又写回（见 `docs/conventions/windows.md`），修法是用 edit / write 工具按 UTF-8 重写；另基于 `ast-grep`（`tree-sitter-rust`）统计纯注释行占比：每个 `.rs` 文件纯注释行（含 `//`、`///`、`//!`、`/* */`，带代码尾随注释不计）不得超过 `max(1 行, 非空行 5%)` |




| 5 | `cargo fmt` | `rustfmt.toml` | Rust 2024 风格与统一 LF 行尾。**先自动格式化再核对**：门禁先跑 `cargo fmt --all`，把被改动的文件列出来提醒一并提交，格式问题不在检查时才暴露；rustfmt 报语法错误时该步失败 |
| 6 | `cargo deny` | `deny.toml` | 安全公告（RustSec）、开源许可证白名单、工作区依赖复用与未用检查、来源白名单 |
| 7 | `cargo machete` | 各 crate `Cargo.toml` | 检测未使用的依赖（骨架预留依赖需在 `[package.metadata.cargo-machete]` 显式声明，接入后移除） |
| 8 | `cargo clippy` | `Cargo.toml`、`clippy.toml` | 编译与 pedantic 检查、防上帝函数（行数 ≤ 100 / 认知复杂度 ≤ 20 / 嵌套 ≤ 5 / 参数 ≤ 7）、全套命名规范（`non_ascii_idents`/`nonstandard_style`/`upper_case_acronyms`/`wrong_self_convention`/`renamed_function_params`/`redundant_test_prefix`/`disallowed_names` 等）、正式路径与测试防假绿（`cfg_not_test`/`assertions_on_result_states`/`assertions_on_constants`）、API 规范（`missing_debug_implementations`/`unreachable_pub`）、禁 `unsafe`/`unwrap`/`expect`/`panic`/`todo`/`unimplemented`/`exit`、禁 `std::io::stdout` 与 `tokio::io::stdout`、强制 `#[expect(..., reason = "...")]` |
| 9 | `cargo doc` | `Cargo.toml` `[workspace.lints.rustdoc]` | 禁止文档断链与裸 URL |
| 10 | `cargo hack` | 各 crate `[features]` | 验证 `--feature-powerset` 下每个 feature 组合均可编译；`--changed` 模式下改动不触及 feature 面时跳过（见「结果读取协议」） |
| 11 | `cargo test` | 全工作区 | 按范围（默认全工作区）以 `--all-features` 分两次调用运行全部单测、集成测试（`--tests`）与文档测试（`--doc`）；不在同一次调用里混跑，因为同选多个包时 doctest 的依赖产物变体会解析错位（`-p forge-agents -p forge-lints` 即复现 E0463） |

## 源码规则登记：`forge-agent-single-source`

三个 agent 应用（Claude Code / Antigravity / Codex）的差异只允许出现在 `crates/forge-agents/src/agents/<应用>.rs` 的纯数据定义里；其余源码一律经 `forge-agents` 统一 API 按格式/行为枚举分派，不按应用分派。规则文件 `lints/rules/forge-agent-single-source.yml`（五个 id，同主题共文件），正反用例在 `lints/rule-tests/forge-agent-single-source-test.yml`。

- **扫描范围**：`crates/*/src/**/*.rs` 非测试源码；豁免 `crates/forge-agents/src/agents/**`（纯数据文件本体）与全部测试文件（内联 `#[cfg(test)] mod tests` 经豁免链排除，`crates/*/tests/` 与 `**/tests.rs` 经 `ignores` 路径级排除）。forge-dispatch 的 `DispatchTool::{Claude, Agy}` 表达派发入参形状，属既有裁决范围外，不在守卫面内。`crates/forge-agents/src/capabilities/**`（能力域自持 API）与 `crates/forge-agents/src/digest.rs`（中立叶子摘要助手）按路径豁免，不适用子规则 g 的首参约定（digest.rs 的豁免于 2026-12-19 经用户追认）。
- **子规则 a**（独立 id `forge-agent-single-source-enum-redefine`）：禁止在既有定义点之外定义含应用名变体（`Claude`/`ClaudeCode`/`Antigravity`/`Agy`/`Codex`）的 agent/host 枚举；`Agent` / `AgentArg` / 会话身份 `Agent` 三个既有定义点按**文件路径**豁免（`crates/forge-agents/src/definition.rs`、`crates/forge-cli/src/install/args.rs`、`crates/forge-dispatch/src/session_identity.rs`——调度域不依赖 forge-agents，自持同名轻量枚举），其它文件里的同名或换名重定义一律报错。
- **子规则 b**：禁止 `.claude` / `.gemini` / `.codex` 应用配置目录片段字面量（须以 `.` 开头才命中；`.agents` 等非清单路径不命中）。
- **子规则 c**（独立 id `forge-agent-single-source-prefix-literal`）：禁止 `claude-code:` / `agy:` / `codex:` 会话前缀字面量（须以冒号结尾才命中；裸应用名词面量不命中）。前缀字面量作为「表」唯一合法出现点是 `crates/forge-dispatch/src/session_identity.rs`（该文件头标记注释与规则 note 互引），按路径豁免登记于该规则的 `ignores`。
- **子规则 d**：禁止 `Agent::$V` 变体作 `match` 匹配臂。
- **子规则 e**：禁止 `Agent::$V` 参与等值/不等比较（`==` 与 `!=` 双向）。
- **子规则 f**：`crates/forge-agents/src/agents/**` 纯数据文件内禁止任何 `fn`。
- **子规则 g**：`crates/forge-agents` 公开函数首参必须是 `Agent` 或 `&AgentDefinition`；按函数名白名单豁免 `RelPath::resolve`（数据类型自身解析方法）。
- **函数级豁免与同名误放行面**：`fn definition`（forge-agents definition.rs 的 `Agent::definition`）是约束圈定的唯一合法变体名查表点，按函数名豁免；代价是该函数名下若新增非查表的 `Agent::$V` 匹配/比较，守卫同样不报——豁免不得复用扩散到其他文件或同名函数，此面靠 review 收口。`From<AgentArg> for Agent` 一处豁免同理。
- **已知残余（守卫不覆盖，靠 review 约定收口）**：`matches!(agent, Agent::Codex)` 宏调用、`use …::Agent::*` 后的裸变体臂、`crate::Agent::` / `foo::Agent::` 限定路径三类写法，d/e 均不命中；残余样本固化在 rule-test 的 valid 用例中。若真实代码出现并造成实质漏报风险，再评估 regex 兜底并在本节登记其误报面。

## 源码规则登记：`forge-ui-tree-rail-set-model`

规则文件 `lints/rules/forge-ui-tree-rail-set-model.yml`，正反用例在 `lints/rule-tests/forge-ui-tree-rail-set-model-test.yml`。

- **守卫面**：`crates/forge-ui/src/**` 与 `crates/forge-ui/tests/**`；文件级判定——同文件出现 `TreeRailState::new(TreeRailModel::default(` 字面构造，则同文件必须出现 `.set_model(` 换入真实模型（占位装配后必须 set_model，否则左树停在空默认模型上）。
- **已知漏报面（review 兜底）**：非 default 的字面构造（`TreeRailModel { .., ..Default::default() }` 内联传入）不命中；同文件出现任意接收者的 `.set_model(` 即视为满足，receiver 不是 `TreeRailState` 时守卫不区分。

## 源码规则登记：`forge-ui-no-hardcoded-path-separator`

规则文件 `lints/rules/forge-ui-no-hardcoded-path-separator.yml`，正反用例在 `lints/rule-tests/forge-ui-no-hardcoded-path-separator-test.yml`。

- **守卫面**：`crates/forge-ui/src/**` 与 `crates/forge-ui/tests/visual/**`；四类形态——`.join("…/…")` / `.join("…\…")`（join 参数含分隔符字面量，多段应逐段 join）、`.replace('\\', …)` / `.replace('/', …)`（分隔符改写，显示侧统一 `Path::display`）、`.split('/')` / `.split("\\")` / `.rsplit('/')` / `.rsplit("\\")`（按分隔符切路径，改用 Path 结构化 API）。
- **文字约定（规则不覆盖）**：路径语境的 `contains` 无法静态判型，不入规则——路径拼接一律 `PathBuf::join` 逐段、显示一律 `Path::display`，`contains` 判断用 `Path::starts_with` / `ends_with` 等结构化 API。
- **已知误报面（已接受取舍）**：非路径串（SQL、URL 等以 `/` 为业务分隔符）的 `.split('/')` 同样会被报——路径性无法静态判型，此类代码经变量传入分隔符（如 `split_once`）或改用结构化 API 绕开字面量形态；边界例固化在 rule-test 中。字符串字面量内的 `\n` 等转义序列不作分隔符计（规则按成对 `\\` 判定反斜杠）。
- **已登记豁免**：`crates/forge-ui/src/skills_page.rs` 两处 `// ast-grep-ignore`（文件树 `FileNode.rel` 与 `sync_file_tree` 的 active 归一）——元素 id / 树选中 id 归一为斜杠形以保跨平台稳定并供走查断言命中，非显示面与拼接面；豁免带理由、可随代码演进收口。

## 源码规则登记：`forge-ui-no-raw-status-display`

规则文件 `lints/rules/forge-ui-no-raw-status-display.yml`，正反用例在 `lints/rule-tests/forge-ui-no-raw-status-display-test.yml`。

- **守卫面**：`crates/forge-ui/src/**` 非测试源码（内联 `#[cfg(test)] mod tests` 豁免）。守三类形态：① 状态枚举原值字符串字面量（spec 七态 / task 八态 / objective 四态的封闭词表，见规则内 `raw-status-key-literal`）进入 `.child` / `SharedString::from` 显示文案位（含嵌套组件实参，如 pill 文本位字面量）；② 名字匹配 `*status*` / `*state*` 的字段（末段名或带 `*_` 前缀；排除 `label` / `text` / `pill` 等显示件后缀——那是已映射的显示值）直接出现在 `.child` / `SharedString::from` 实参位（含 `x.status.clone()` 包装）或作 `format!` 实参（宏 `token_tree` 关系规则不可下钻，以「模式整体匹配 + 节点文本正则」承载）；③ `format!` 文案串内 `{status}` / `{status:?}` Display/Debug 内插直渲。正确写法一律经 `crate::common::labels` 词表映射（`StatusLabel` 的 `From`、`spec_status_label` / `task_status_label` / `objective_status_label` 反查）。
- **实现约束**：实参位不深搜——`*_variant(&x.status)` 变体查键与闭包内 `page.state` 与文案位同为 `*status*/*state*` 字段形态，深搜无法静态区分文案位与查键位，会连带误报存量（38 处）；`format!` 的宏 `token_tree` 内层表达式节点关系规则不可下钻，字段实参形态以「模式整体匹配 + 节点文本正则」承载（正则锚定 `,` 与 `)`，只认末段名为 status/state 的字段）。
- **已知漏报面（review 兜底）**：改名后的变量携带原值（如 `let s = status; child(s)`）、自定义 `Display` / `to_string` 包装、裸 `status` / `state` 变量进 `.child` / `format!`（AST 无法与 pill / widget 变量判型，存量 `header.rs` / `shell.rs` 即持 pill 元素的合法命名）、组件构造函数中间实参位的原值字段（如 `pill(cx, objective_variant(&head.status), head.status.clone())` 文本位——深搜会连带命中查键位，不进规则面，靠 review 收口）、`format!` 多实参形态、`to_string` / `to_owned` 等非 `.clone()` 包装、带显示件后缀的字段恰持原值。


## 源码规则登记：`forge-ui-no-disk-scan-in-render`

规则文件 `lints/rules/forge-ui-no-disk-scan-in-render.yml`，正反用例在 `lints/rule-tests/forge-ui-no-disk-scan-in-render-test.yml`。

- **守卫面**：`crates/forge-ui/src/**`。两类形态：① `catalog::rescan` 全限定调用——forge-ui src 内零合法点，扫描入口收敛到 catalog.rs 的 `rescan` / `scan_two_level`（后者只允许装配期与写径回流的后台 Task 调用）；② `catalog::scan_delete_targets` 出现在 `fn render` 或 `impl Render for` 块内（render 内联 listener 闭包在 fn render 体内，同被拦截）。
- **正确写法**：页面装配期与写径完成后经 `cx.spawn` + `background_spawn` 调 `catalog::scan_two_level` 把两级快照存入页状态，render 与事件处理器只读内存；删除对话框的级联扫描在 `cx.spawn` 后台闭包内完成，回 UI 线程再开对话框。
- **已知漏报面（review 兜底）**：`render_list` / `render_detail` 等 render 辅助函数内的 `scan_delete_targets`、事件处理器方法体内的同步级联扫描、alias use 引入后的短名调用——AST 无法判型，靠 review 收口。

## 源码规则登记：`forge-ui-tag-only-in-widgets-tag`

规则文件 `lints/rules/forge-ui-tag-only-in-widgets-tag.yml`，正反用例在 `lints/rule-tests/forge-ui-tag-only-in-widgets-tag-test.yml`。

- **守卫面**：`crates/forge-ui/src/**`（`common/widgets/tag.rs` 豁免）内 receiver 以 `*_preset(..)` 或 `TagPreset::*` 结尾的 `.tag()` 调用。gpui-kit Tag 是块级 flex 盒，裸 chip 放进块级或列向父容器会撑满整格（ui-layout 判例 48c58c56）；chip 一律经 `widgets::chip(id, preset, content)` 或 `pill` / `mini_badge` / `status_tag` / `branch_pill` 产出，由 chip 外壳保证带查询 id 并在任何父布局下收缩到内容。
- **已知漏报面（review 兜底）**：TagPreset 之外的 Tag 构造（`Tag::secondary()` 等，`forge-ui-page-no-direct-tag` 只守页面与 shell）；receiver 为变量（`let preset = pill_preset(v); preset.tag()`）或别名 use 引入后的短名；同名无关方法（如 `phase.tag()`）不在 receiver 正则内不报。

## 检查项登记：`commit-msg`（提交信息归属键）

forge-lints 的 `commit-msg <msgfile>` 子命令对提交信息首行做归属键校验：`<type>(<owner>)!: <subject>` 或任务卡简写 `<slug>/<local_id>: <subject>`；type 固定枚举，owner 六类（文档域保留字、工程事务保留字、crate、spec、任务卡、Spike）按固定判定顺序逐段校验，`Revert "`、`Merge `、`fixup! `、`squash! `、`amend! `前缀放行，其余拒绝（fail-closed）。正反用例在 `lints/tests/`，随 `cargo gate` 跑（不依赖 sh）。钩子薄壳在 `githooks/commit-msg`，配置与规范全文见 `githooks/README.md`；`githooks/` 与本子命令列入根 `AGENTS.md` 受保护清单。

## 告警与豁免规范

- 所有自定义诊断（`forge-lints`、`ast-grep`、`cargo-deny`）均包含精确位置、规则 ID、原因说明与可执行修复指引，与 `rustc`/`clippy` 格式一致。
- 确需豁免 Clippy/rustc 告警时，一律使用 `#[expect(lint_name, reason = "...")]`，禁用裸 `#[allow(...)]`；当豁免不再需要时编译器会自动提示清理。
- 单元测试（`#[cfg(test)] mod tests`）自动复用 `clippy.toml` 的 `allow-*-in-tests`；集成测试文件（`tests/*.rs`）中的顶层辅助函数/实现块标上 `#[cfg(test)]` 即可获得同等豁免，不再手写整文件 `#![allow(..., clippy::pedantic)]`。

## 新增规则与新 crate

- **新增 workspace crate**：先在 `lints/src/lib.rs` 的 `internal_allowed()` 登记其允许的内部依赖，并在其 `Cargo.toml` 中添加 `[lints] workspace = true`。
- **新增源码级规则**：在 `lints/rules/` 下新增 `ast-grep` YAML 规则（必填 `message` 与可操作 `note`），并在 `lints/rule-tests/` 下新增同名正反用例，跑 `cargo gate` 验证。
- **修改边界规则**：更新 `lints/src/lib.rs` 并同步在 `lints/tests/self_test.rs` 补充正反用例，跑 `cargo test -p forge-lints` 验证。
- **依赖边调整**：crate 级内部依赖边以 `internal_allowed()` 为唯一事实源；forge-ui 现行登记允许依赖 forge-agents / forge-mcp / forge-infra / forge-project / forge-spec / forge-task / forge-dispatch（登记在先、依赖在后，未实际依赖不报错）。

## 无法机械判定的评审重点

无法由 `cargo gate` 机械判定的事后核验项统一维护在根 `AGENTS.md` 的「评审重点」小节。
