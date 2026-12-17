# host-descriptions 测试策略

> Spec：[../spec.md](../spec.md)。用法口径：[declarative-usage.md](declarative-usage.md)。档位 `function` + `chore`，对外契约不变由既有黑盒测试证明，不立 `public-api` 判据（spec §4）。本文只定「验证什么、在哪验证、拿什么替身」，测试产物归各层作者。
>
> 结构基线（用户裁决）：定义与解释器从 forge-infra/forge-cli 独立为新 crate **forge-agents**（agent 应用域内核：`Agent`、`AgentDefinition { identity, install, hook }`、三个格式枚举（含 `ExpertFormat::{Markdown(MarkdownRules), Toml(TomlRules)}`）、每应用一条 const，以及资产渲染、hooks 配置读写、hook 归一、信封渲染、专家探测目录/文件形态的解释器）；forge-agents 依赖 forge-infra，不依赖 forge-spec/task/dispatch。每应用定义位于 `crates/forge-agents/src/agents/<应用>.rs`（纯数据，一条 const），通用解释器在 `src/{hooks_config,render,normalize,envelope,probe}.rs`，门面 `lib.rs`；`Agent::definition()` 返回 `&'static AgentDefinition`。forge-cli 退为 clap 解析、子命令装配、与调度内核对接、文件写入调用（`install::run` 与 CLI 编排留在 forge-cli）。本表行号均按改动前 forge-cli 源码标注，迁移后随模块走；forge-agents 内具体文件名以 architect 修订中的 architecture.md 为准，本文以「forge-agents 内联 / src/agents/<应用>.rs 内联 / forge-agents tests/」表述。

## 1. AC → 测试层映射表

分层判据恒为装配位置：纯数据 pin 归单元；测试进程内组装真实 install/hook 编排、进程外依赖经 `CommandRunner`（forge-infra `ports`）替身归进程内集成；`--agent` CLI 行为经 `CARGO_BIN_EXE_forge` 黑盒驱动；机械守卫归 ast-grep rule-test + `cargo gate`。承载文件按 crate 归属：解释器面（渲染/归一/信封/hooks 读写/专家探测形态）归 forge-agents，编排与 CLI 面归 forge-cli。

AC 编号 = goals 顺序号：G1-x＝Goal1 第 x 条（共 14 条），G2-1~G2-30、G3-1~G3-20、G4-1~G4-2 同理（编号以 spec 当前 goals 全集为准，合计 66 条；旧 G2-22「CLI 缺必填字段诊断与退出码」已并入新 G2-16 的同一判据）。Goal1 新增的 G1-3、G1-12、G1-13、G1-14 为结构守卫类判据，验证层见下表与 §6。Goal3 的 G3-11（src/agents/ 内禁止 fn）、G3-12/G3-13（公开函数首参规则及白名单豁免）为主会话追加的机械守卫 AC，见 §6。

| AC | 验证层 | 承载文件 | 用例名 / 形态 |
|---|---|---|---|
| G1-1 Agent 变体恰三个 | 单元 | `crates/forge-agents/src/lib.rs` 内联 | `agent_has_exactly_three_variants`（穷尽 match pin） |
| G1-2 AgentDefinition 顶层仅 identity/install/hook 三组 | 单元 | 同上 | `agent_desc_groups_are_identity_install_hook`（结构 pin） |
| G1-3 session_prefix 与专家文件形态在定义中各只有一处 | 单元 + ast-grep 兜底 | forge-agents 内联 | `definition_single_source_fields`（遍历三定义收集，断言各恰好出现一次）；前缀字面量另由 G3-5 规则兜底 |
| G1-4 每应用每范围一条显式布局 | 单元 | 同上 | `each_agent_has_user_and_project_layout` |
| G1-5 必然落点非 Option | 单元 | 同上 | 类型级：`Layout` 必选字段直接为 `PathBuf`，用例断言三应用六布局字段可达 |
| G1-6 三格式枚举变体名不含应用名 | ast-grep 守卫 + rule-test | `lints/rules/forge-agent-single-source.yml` | 变体名含应用名且枚举名含 agent/host 的正向命中（G3-1 同规则） |
| G1-7 会话前缀互不相同 | 单元 | forge-agents 内联 | `session_prefixes_are_pairwise_distinct` |
| G1-8 hook 入口名都在四入口枚举内 | 单元 | forge-agents 内联 | `hook_entries_are_within_entry_enum`（编译期穷尽 + 断言） |
| G1-9 提示文案按应用与范围 | 单元 | forge-agents 内联 | `hints_are_keyed_by_agent_and_scope` |
| G1-10 AgentArg match 只在 From/as_str | ast-grep 守卫 | 同上规则 | `AgentArg` 定义点留 forge-cli（clap 解析），G3-8 反向规则覆盖 |
| G1-11 forge-agents 不依赖 forge-spec/task/dispatch | ast-grep 白名单规则 + `cargo test -p forge-lints` | 依赖白名单规则（lints/ 侧） | forge-agents→forge-spec 依赖的正例用例红即守卫有效；正反 rule-test 见 G3-16，`cargo test -p forge-lints` 自测收口 |
| G1-12 公开函数不以应用变体为分支，入参为 Agent 或 &AgentDefinition | ast-grep 守卫 + 评审 | `lints/rules/`（分支面 G3-6/G3-10 同规则；签名面 G3-12/G3-13）+ 公开 API 评审核验 | 分支面：非豁免源码的 `Agent::X` 匹配臂正例命中即守卫有效；签名面：G3-12 首参规则正例 + G3-13 白名单反例机械守卫（architecture.md §3.9），评审对照公开 API 清单逐函数核验兜底（见 §6） |
| G1-13 每应用特有信息只在 src/agents/<应用>.rs 一个文件且只有数据 | ast-grep 守卫 + rule-test + 定义 pin | `lints/rules/`（src/agents/ 豁免 G3-9、变体名规则 G3-10、禁 fn 规则 G3-11）+ forge-agents 内联 | ① 在 `src/agents/*.rs` 之外放带应用名的 const/枚举：路径/前缀字面量与变体匹配臂正例命中（G3-4/G3-5/G3-10）；② 应用文件内出现 `fn`：G3-11「src/agents/ 内禁止 fn」规则正例命中；③ 同一信息两处定义：G1-3 唯一性 pin 红 |
| G1-14 除 src/agents/ 与 Agent::definition() 查表外不出现应用变体名 | ast-grep 守卫 + rule-test | 同上规则 | 字面量与匹配臂正例命中（G3-4~G3-7、G3-10），src/agents/ 与 definition() 查表反例不命中（G3-9） |
| G2-1 金样来源提交 | 质量门（夹具元数据 + 评审） | `crates/forge-cli/tests/fixture/golden/*/ORIGIN.md` | 见 §2，无运行期用例 |
| G2-2~G2-7 三应用×两范围目录树金样 | 进程内集成 | `crates/forge-cli/tests/install_golden.rs`（驱动 `install::run`，留 forge-cli） | 六个用例 `golden_<agent>_<scope>_tree_matches`（见 §2） |
| G2-8 提示行序列逐行相等 | 进程内集成 | 同上 | `hints_sequence_matches_baseline`（`run_with_reporter_at` 收集 stdout 行序） |
| G2-9 Codex 项目级额外两条 | 进程内集成 | 同上 | `codex_project_has_two_extra_hints`（并入 G2-8 用例或独立） |
| G2-10 Outcome Display 逐字符 | 单元 | forge-agents `src/hooks_config.rs` 内联（迁自 `crates/forge-cli/src/install/hooks.rs`） | `outcome_display_strings_unchanged`（pin hooks.rs:29-37 三条文案，行号随模块迁移） |
| G2-11 混合第三方条目卸载产出与改动前逐字节相等 | 进程内集成 | `crates/forge-cli/tests/uninstall_mixed.rs`（驱动 `install::run` 卸载支路，留 forge-cli） | `uninstall_preserves_third_party_bytes`（三应用参数化，见 §4） |
| G2-12 卸载夹具覆盖全部分组形状 | 进程内集成 | 同上 | 夹具形状枚举见 §4；用例 `uninstall_covers_all_declared_group_shapes` |
| G2-13 Claude 删空 hooks 键 | 进程内集成 | 同上 | `claude_uninstall_removes_empty_hooks_key` |
| G2-14 Codex 保留空对象 | 进程内集成 | 同上 + forge-agents `src/hooks_config.rs` 内联（既有 codex_uninstall_empty_keeps_empty_hooks_object，hooks.rs:544，随模块迁） | `codex_uninstall_keeps_empty_hooks_object` |
| G2-15 Antigravity 卸载移除 forge-studio 顶层键，其余顶层键逐字节保留 | 进程内集成 | `crates/forge-cli/tests/uninstall_mixed.rs` | `agy_uninstall_removes_top_level_key_only`（期望夹具逐字节承载，见 §4） |
| G2-16 缺必填字段诊断与退出码不变 | 进程内集成 + 黑盒 | forge-agents `src/normalize.rs` 内联（迁自 `hook/normalize.rs`）；CLI 诊断与退出码经黑盒断言 | 既有 `normalize.rs` 内联 codex_missing_required_fields…（normalize.rs:714）随模块迁；诊断文本/退出码经 `hook_cli.rs` 黑盒补断言（旧 G2-22 已并入本条） |
| G2-17 缺非必填字段三应用不报错 | 单元 | forge-agents `src/normalize.rs` 内联 | 既有容错用例随模块迁，补三应用 × 缺非必填字段参数化 |
| G2-18 信封每格全 JSON 相等 | 进程内集成 | `crates/forge-agents/tests/envelope_matrix.rs`（render 归解释器，随迁 forge-agents） | `envelope_<format>_<entry>_<shape>` 参数化（见 §3） |
| G2-19 矩阵覆盖全部组合 | 进程内集成 | 同上 | 矩阵枚举即 §3 表，缺格编译失败 |
| G2-20 含 Deny 与 Diagnostics 两形状 | 进程内集成 | 同上 | Deny 格 + Diagnostics→None 格均在矩阵 |
| G2-21 hook 失败路径 stderr/退出码 | 黑盒 | 既有 `crates/forge-cli/tests/hook_cli.rs`（CARGO_BIN_EXE_forge，hook_cli.rs:47）零改动 | 既有失败路径用例 |
| G2-22 transcriptPath/transcript_path 双键回退 | 单元 | forge-agents `src/normalize.rs` 内联（迁自 `hook/normalize.rs`） | `stop_transcript_path_falls_back_to_snake_case`（pin normalize.rs:152-153） |
| G2-23 --agent 非法值退出码 2 | 黑盒 | 新 `crates/forge-cli/tests/agent_arg_cli.rs`（CARGO_BIN_EXE_forge） | `invalid_agent_value_exits_2` |
| G2-24 --agent 帮助文案逐项相等 | 黑盒 | 同上 | `agent_help_lists_exact_values`（锚 args.rs:41 help 文案） |
| G2-25 forge-mcp 四公开签名不变 | 单元（结构 pin）+ 既有黑盒 | `crates/forge-mcp/src/tools/claim_tools.rs` 内联 + 既有 `crates/forge-mcp/tests/mcp_contract.rs` | 既有 `probe_host_parses_known_session_id_prefixes`（claim_tools.rs:497-515）保留；mcp_contract.rs 原样通过即编译面 pin |
| G2-26 from_session_id 改读前缀表 | 单元 + ast-grep 兜底 | claim_tools.rs 内联（既有）+ G3-5 前缀字面量规则 | 既有 497-515 三前缀用例保留 |
| G2-27 未匹配前缀返回 None | 单元 | claim_tools.rs 内联（既有 claim_tools.rs:513-515） | 保留原样 |
| G2-28 六专家目录判定不变 | 进程内集成 | `crates/forge-mcp/tests/expert_probe_dirs.rs`（forge-mcp 依赖 forge-agents，经其公开目录/文件形态表驱动） | `probe_sees_six_agent_dirs`（真实 tempdir 布局 + `HostAgentDirProbe`，专家存在性经 `ExpertProbe` 注入断言） |
| G2-29 experts/skills 快照原样通过 | 进程内集成（既有迁移） | `crates/forge-agents/tests/experts.rs`、`skills.rs` | 快照夹具随迁 `crates/forge-agents/tests/fixture/experts-dsh/`、`agy-baseline/` 零改动，迁移处置见 §5 |
| G2-30 黑盒源文件零改动并通过 | 黑盒（既有） | §5.1 清单 | `cargo test -p forge-cli` 原样 |
| G3-1~G3-10 各守卫正反用例 | ast-grep rule-test | `lints/rule-tests/forge-agent-single-source*.yml` | 见 §6 守卫行与规则表；G3-9（src/agents/ 与 definition() 查表豁免反例）、G3-10（forge-agents 其余源码匹配臂正例）由 G1-13/G1-14 引入 |
| G3-11 src/agents/ 下出现函数定义的正向 rule-test 命中 | ast-grep rule-test | `lints/rule-tests/`「src/agents/ 内禁止 fn」规则用例 | 正例＝应用文件内 `fn` 样本（invalid 段）；反向＝src/agents/ 纯 const 数据文件（valid 段）；承接 G1-13 后半句「只有数据」 |
| G3-12 公开函数首参不是 Agent/&AgentDefinition 且不在白名单的正向 rule-test 命中 | ast-grep rule-test | `lints/rule-tests/`「公开函数首参规则」用例（规则见 architecture.md §3.9） | 正例＝forge-agents 非豁免源码首参为其他类型的 `pub fn` 样本（invalid 段）；承接 G1-12 签名面的机械守卫 |
| G3-13 from_session_prefix/agent_index/RelPath::resolve 的首参规则反向不命中 | ast-grep rule-test | 同上规则用例 | 反向＝三个白名单函数的真实签名样本（valid 段）；白名单清单以 architecture.md §3.9 为准，`Agent::definition()` 查表亦不命中 |
| G3-14 内联 mod tests 的反向 rule-test 用例对每条规则都不命中 | ast-grep rule-test | 各规则用例 valid 段 | 反向样本＝内联 `mod tests`（含迁入 forge-agents 的内联测试）不被任一规则误伤 |
| G3-15 crates/*/tests/ 目录的反向 rule-test 用例对每条规则都不命中 | ast-grep rule-test | 同上 | 反向样本＝`crates/*/tests/`（forge-cli/forge-agents/forge-mcp 全部集成测试目录）不被任一规则误伤 |
| G3-16 白名单登记后 forge-lints 自测：forge-agents 依赖 forge-spec 被判违规 | ast-grep rule-test + `cargo test -p forge-lints` | 依赖白名单规则 + `lints/rule-tests/` 对应用例 | 正例样本＝forge-agents 的 `Cargo.toml` 加 forge-spec 依赖（invalid 段）；反向＝白名单内 forge-agents→forge-infra（valid 段）；`cargo test -p forge-lints` 全绿为门禁 |
| G3-17 ast-grep test 通过 | 质量门 | lints/ 全量 | 门禁本身 |
| G3-18 cargo gate 全绿 | 质量门 | 全仓 | 门禁本身 |
| G3-19 lints/README 登记 | 质量门（文档） | `lints/README.md` | 评审逐条判据：规则 ID、扫描范围、豁免点三要素在场（含依赖白名单规则、src/agents/ 豁免链、首参规则白名单） |
| G3-20 PATCH 递增独立提交 | 质量门（流程） | 根 `Cargo.toml` + 提交历史 | 评审判据：`git log` 该提交只含版本文件 |
| G4-1 architecture.md 含 forge-agents | 质量门（文档） | `.forge/docs/architecture.md` | 评审判据：模块清单与依赖图含 forge-agents，职责写明 agent 应用集成词表与外部应用契约数据（architect 同步修订中，文件名不在此预判） |
| G4-2 写明独立成包判据 | 质量门（文档） | 同上 | 评审核验：文档写明「有自己的状态或持久化，或有两个以上跨层消费者」判据 |

守卫规则与 AC 对应（G3-1~G3-16）：变体名含应用名的枚举定义（正，G3-1）；`AgentArg`/`ProbeHost` 定义点豁免（反，G3-2/G3-3）；`.claude`/`.gemini`/`.codex` 路径字面量（正，G3-4）；`claude-code:`/`agy:`/`codex:` 前缀字面量（正，G3-5）；`Agent::X` 匹配臂（正，G3-6）；`Agent::X` 等值比较（正，G3-7）；`AgentArg::X` 匹配臂/等值比较（反，G3-8）；`src/agents/` 应用文件与 `Agent::definition()` 查表豁免（反，G3-9）；forge-agents 其余源码的 `Agent::` 匹配臂（正，G3-10，与 G3-6 同规则、样本面限定 forge-agents crate）；src/agents/ 内出现 `fn`（正，G3-11，独立规则）；公开函数首参不是 `Agent`/`&AgentDefinition`（正，G3-12）与其白名单 `from_session_prefix`/`agent_index`/`RelPath::resolve`（反，G3-13，独立规则，白名单见 architecture.md §3.9）；内联 `mod tests` 豁免（反，G3-14）；`crates/*/tests/` 豁免（反，G3-15）；依赖白名单（forge-agents 禁依赖 forge-spec/task/dispatch，G3-16）。禁 fn 与首参两条独立规则的豁免链同样沿用 `not` + `inside` 写法并受 G3-14/G3-15 反向约束。祖先约束沿用 `lints/rules/prod-no-test-backdoor.yml` 的 `not` + `inside` 写法；字面量规则豁免链不稳时按 spec §3 退为 lints/README 白名单。

## 2. 金样方案

### 2.1 产出步骤（改动前实现，refactor 开工前一次完成）

1. 在改动前提交上 `cargo build -p forge-cli --release`（或任一 profile，记录即可），得到真实 `forge` 二进制。
2. 对每个（应用 × 范围）格：准备空 tempdir 作 `HOME`/`USERPROFILE` 与 project root，`PATH` 前置一个 stub `claude` 可执行脚本（吞掉 `claude mcp add` 参数、退出 0，避免金样依赖真 claude），运行真实 `forge install --agent <X> --scope <Y>`。
3. 收集落点根下的整棵目录树（`.claude/`、`.gemini/`、`.codex/`、`.agents/`、`.mcp.json`），按相对路径归档进 `crates/forge-cli/tests/fixture/golden/<agent>-<scope>/`。
4. 记录来源：`fixture/golden/ORIGIN.md` 写明产出用的 forge 仓库提交号与构建命令（G2-1 判据）。

金样归 forge-cli：六个格驱动的是 `install::run`（编排留 forge-cli），夹具与比对源码随编排面走，不随解释器迁。

### 2.2 环境相关内容的处理

| 噪声 | 处理 |
|---|---|
| hooks 命令里的 exe 绝对路径（hooks.rs:117-124 写入 `"…forge.exe" hook …`；`.mcp.json` 的 args 同理） | 比对前把「金样与实际产物」两侧的测试进程 `std::env::current_exe()` 绝对路径字符串统一替换为 `<EXE>` 占位符，再逐字节比对。不做正则模糊匹配 |
| 时间戳 | 技能备份目录仅在预置冲突技能时产生（`BackupBatch`，mod.rs:249-263）；金样与比对运行均不预置冲突，时间戳不进入金样 |
| 平台路径分隔符 | 金样在目标平台产出；比对用 `Path` 相对路径归一后走文件集合比较，字节比较按文件整体进行 |
| `claude mcp` 登记产物 | 走进程外 `claude`（Registry 通道），不在目录树内，金样不含 |

### 2.3 比对函数落位与写法

- 落位：`crates/forge-cli/tests/install_golden.rs`（测试源码树，不进正式 crate）。
- 写法：`walk(golden_dir)` 收集相对路径集合 → 与实际落点根 walk 集合断言相等（双向差集打印）→ 对每个相对路径 `fs::read` 双侧字节 `assert_eq!`，exe 路径替换在读取后即时进行。禁弱断言（不比 `len()`、不比「存在性」了事）。
- 参数化：六个格共用一个比对函数，六个 `#[test]` 外壳分别传（`Agent`、`Scope`、落点根 = home 或 project tempdir）；`Agent`/`Scope` 自 forge-agents 公开接口取用。

## 3. 信封矩阵（格式 × 入口 × 输出形状）

基线：改动前实现的 `hook::render::render`（render.rs:38-43）对每格的返回 `Option<Value>` 逐格经 `to_string()` 固化为字符串期望表（`Option<&str>`），硬编码进测试（改动前一次性生成，评审留痕）。

实际存在的组合（2 信封格式 × 4 入口 × 6 输出形状 = 48 格全枚举，出 JSON 的格加粗）：

| 形状 | HookSpecific（claude、codex 共用） | Decision（agy） |
|---|---|---|
| RewriteInput | **PreToolUse：`hookSpecificOutput`+allow+updatedInput**（render.rs:47-53） | **PreToolUse：`{decision:allow, overwrite}`**（render.rs:76-78） |
| Deny | **PreToolUse：deny+reason**（render.rs:54-60） | **PreToolUse：`{decision:deny, reason}`**（render.rs:80-82） |
| Inject | **WorkerStart：additionalContext**（render.rs:61-66） | **WorkerStart：injectSteps/systemMessage**（render.rs:83-85） |
| StopReason | **WorkerStop、Stop：`{decision:block, reason}`**（render.rs:67-69） | **WorkerStop、Stop：`{decision:continue, reason}`**（render.rs:86-88） |
| Pass | 四入口全 `None`（Claude 放行零输出；render.rs:70-71） | **PreToolUse 显式 `{decision:allow}`**；**Stop `{decision:stop}`**；WorkerStart/WorkerStop `None`（render.rs:79、89-92） |
| Diagnostics | 四入口全 `None`（render.rs:70-71） | 四入口全 `None`（render.rs:92） |

- claude 与 codex 共格：矩阵按格式断言，claude、codex 各跑一遍同表（spec 改造后 Codex 引用 `HookEnvelope::HookSpecific`，共用格保证两应用逐字符一致）。
- 断言形态：每格 `assert_eq!(render(agent, entry, &outcome).map(|v| v.to_string()), expected)`，`expected` 为改动前固化并硬编码的字符串基线（`Option<String>`，由改动前实现的 `Option<Value>` 经 `to_string()` 一次性生成，评审留痕），与实际渲染结果的再序列化输出**逐字符相等**——直接对齐 G2-18「逐字符相等」判据，不做 `Option<Value>` 结构相等弱化。`None` 格显式断言 `None`，不放过「意外有输出」。
- 逐字符等价性说明：基线两侧都经 `serde_json` 默认序列化器产出，键序由 map 类型决定；`render` 返回的 `Value` 用 `serde_json::Map`（BTreeMap 序）时，同结构 `Value` 相等 ⇒ 再序列化字节相等，逐字符比较不引入对键序的额外敏感性。若实现侧改用 preserve_order feature，基线须随实现重新固化并留痕。
- 落位：`crates/forge-agents/tests/envelope_matrix.rs`——信封渲染归解释器（forge-agents `src/render.rs`/`src/envelope.rs`），矩阵随 render 迁移；进程内集成（真实 render 函数，无进程外依赖，不需替身）。
- 参数化：`const MATRIX: &[(Agent, EntryKind, HookOutcome, Option<&str>)]` 全 48 格（claude/codex 分列），基线以字符串字面量承载，一个循环 + 每（格式 × 入口 × 形状）可独立定位的失败消息。

## 4. 卸载夹具（混合第三方条目）

夹具落位 `crates/forge-cli/tests/fixture/uninstall/`（驱动 `install::run` 卸载支路，随编排面留 forge-cli），输入夹具（卸载前）与期望夹具（卸载后）均由改动前实现产出（与金样同一来源纪律，ORIGIN.md 一并登记），比对为卸载后整文件与期望夹具逐字节相等。

| 文件 | 内容设计 |
|---|---|
| `claude-hooks.json` / `codex-hooks.json` | `hooks` 对象含：① PreToolUse 事件数组两条组——forge 组（带 matcher，`mcp__forge__…` 形状，hooks.rs:231-239）与**同事件第三方组（带 matcher）**；② SubagentStart forge 组（**不带 matcher**，hooks.rs:235-238）与第三方不带 matcher 组；③ 第三方专属事件（如 `Notification`）整个数组；④ 顶层第三方键（如 `"otherKey": true`）。覆盖 hooks 配置全部已声明分组形状：带 matcher 组 + 不带 matcher 组（G2-12） |
| `agy-hooks.json` | `forge-studio` 顶层键下两种组形状（hooks.rs:276-293）：PreToolUse 为**组数组带 matcher**、SessionStart/Stop 为**直接 handler 数组**；另置独立第三方顶层键（如 `"otherTool"` 事件映射），卸载后逐字节保留（G2-11 中 Antigravity 支路 = G2-15「移除 forge-studio 顶层键、其余顶层键保留」） |
| `claude-hooks-expected.json` 等 | 上述各文件经改动前 `forge uninstall` 的产物基线：Claude 侧 forge 条目全摘且事件数组空时**事件键移除**，第三方组/事件/顶层键原样；Codex 侧同形态（空 `hooks` 键保留为 `{}`，hooks.rs:269）；agy 侧整个 `forge-studio` 键移除、第三方顶层键原样 |
| `validate-partial.json` | 供 hooks 配置校验仅部分应用触发的判据：`hooks.Stop` 为合法数组但 `hooks.PreToolUse` 缺席、`hooks.SubagentStart` 为非法对象——断言 claude/codex `validate` 只按**本应用条目表**检查（hooks.rs:134-151），agy `validate` 恒放行；诊断文本与改动前一致（校验逻辑随 `src/hooks_config.rs` 迁 forge-agents，夹具驱动面不变） |
| hook 输入必填/非必填夹具 | 进程内（forge-agents `src/normalize.rs` 内联，不用文件夹具）：Codex 四入口的必填字段缺失逐字段参数化（既有 normalize.rs:714-779 保留，随模块迁）+ 三应用缺非必填字段不报错；必填表（normalize.rs:199-204）改读定义后由同一组用例 pin |

用例组织：`crates/forge-cli/tests/uninstall_mixed.rs` 三应用 ×（安装→预置夹具→卸载→比对期望夹具）参数化；Claude 删空键、Codex 保留空对象、agy 顶层键移除三行为由各自期望夹具逐字节承载，不单写值断言短路。

## 5. 既有用例处置

### 5.1 原样保留（黑盒，CARGO_BIN_EXE_forge，源文件零改动——确认仍成立）

`cli_install_uninstall.rs`、`hook_cli.rs`、`cli_claude_passthrough.rs`、`cli_claude_flags_exit.rs`、`cli_claude_dir.rs`、`cli_agy_passthrough.rs`、`cli_agy_flags_exit.rs`、`cli_codex_passthrough.rs`、`cli_codex_flags_exit.rs`、`cli_version_and_precheck.rs`、`worktree_cli.rs`（support `cli_aux_support/mod.rs`、`worktree_cli_support/mod.rs`，均经 `CARGO_BIN_EXE_forge`，如 cli_aux_support/mod.rs:75）、`hook_codex.rs` 的子进程支路（hook_codex.rs:79、307）、`crates/forge-cli/tests/resolve_windows.rs`。这些文件只经二进制子进程驱动公开 CLI，不引用被替换私有项、不含任何 `#[path]` 进程内挂载，解释器迁 forge-agents 对它们零影响；G2-30 即以它们全绿为判据。

### 5.2 进程内挂载用例的处置（`#[path = "../src/…"]` 最小改法）

原则：**驱动 `install::run` 编排面的测试留 forge-cli tests/ 并保留 `#[path]`；只驱动解释器函数（渲染/归一/信封）的测试迁 forge-agents tests/ 并改 `use forge_agents::…`**。迁移纪律：只做让编译恢复的机械替换与 import 调整，不改断言内容、不重写用例结构。

| 文件 | 现挂载 / 引用点 | 处置 |
|---|---|---|
| `experts.rs` | `#[path="../src/install/mod.rs"]`；`Host::{ClaudeCode,Antigravity,Codex}`、`render_expert`、`render_method_text`、`expert::MARKER`（experts.rs:15、212、351、535） | **迁 forge-agents tests/（不随 `src/render.rs` 内联）**：用例依赖 `tests/fixture/` 快照夹具，内联进 src 无法干净引用测试夹具；删 `#[path]`，改 `use forge_agents::{Agent, 渲染函数, …}`；`Host::X` 机械替换为 `Agent::X`；快照夹具随迁 `crates/forge-agents/tests/fixture/`，断言逐字节不变 |
| `skills.rs` | 同挂载；`render_method_text(Host::…)`（skills.rs:14、109、190、262、288） | **迁 forge-agents tests/**，同上机械替换；同样因快照夹具走 tests/，不内联 |
| `method_text.rs` | 同挂载；`Host::…` 全文遍历（method_text.rs:10、253、311…） | **迁 forge-agents tests/**；`for host in [Host::…]` 改 `[Agent::…]`；无文件夹具、纯驱动渲染函数，但为与 experts/skills 同类同放，统一落 tests/，不随 `src/render.rs` 内联 |
| `install_user.rs`、`install_antigravity.rs`、`install_block_host.rs`、`install_codex.rs` | 同挂载；驱动 `install::run`，另引 `render_expert`/`render_method_text`（install_user.rs:15,23；install_antigravity.rs:16,74,171 等） | **留 forge-cli tests/**，保留 `#[path]`；仅把渲染函数与 `Agent` 的取用改经 forge-agents 公开接口（`use forge_agents::…`），`Host::`→`Agent::` 机械替换，断言文本与预期产物不变 |
| `install_project.rs`、`install_uninstall.rs`、`install_hooks.rs`、`install_codex_hooks.rs`、`install_skill_backup.rs` | 同挂载，间接受 `render_host`（mod.rs:93-99）删除影响 | **留 forge-cli tests/**，保留 `#[path]`：`render_host` 消失后这些文件多数只调 `install::run`/`run_with_reporter_at`，预期零改动或只改 `Agent` 的 import 来源 |
| `hook_codex.rs` 进程内支路 | `#[path="args.rs"]` 引 `Agent`、`#[path="../src/hook/mod.rs"]`（hook_codex.rs:2、13、47） | **迁 forge-agents tests/**：进程内支路驱动的是归一与信封渲染（归解释器 `src/normalize.rs`/`src/envelope.rs`）；删 `#[path]` 改 `use forge_agents::…`；子进程支路（hook_codex.rs:79、307）留 forge-cli tests/ 归入 §5.1 黑盒清单（同文件拆分或拆为两个文件，以拆两文件为宜，黑盒侧源文件仍零改动）。**实现备案**：实际未拆分，整文件留 forge-cli tests/，只做 `Agent`→`AgentArg` 与 `HookOutcome` 取用路径的机械替换（子进程支路与断言零变化）；驱动 forge-cli 入口装配的部分本就应留 forge-cli，拆分收益不抵成本，口径以此为准 |
| `install_hooks.rs` 等中的第三方保留断言 | `install_hooks.rs:176` 等 | 逐字不动（无论留驻还是迁移） |

新增归属：信封矩阵 `crates/forge-agents/tests/envelope_matrix.rs`（render 随迁）；金样 `crates/forge-cli/tests/install_golden.rs` 与卸载夹具 `crates/forge-cli/tests/uninstall_mixed.rs`（`install::run` 留 forge-cli）。

迁移后的内联测试随模块走：forge-cli `install/hooks.rs` 内联（hooks.rs:544 等）随 hooks 配置读写迁 forge-agents 成为 `src/hooks_config.rs` 内联测试；`hook/normalize.rs` 内联（normalize.rs:714-779 等）随归一迁 `src/normalize.rs` 成为内联测试；`hook/mod.rs` 内联（hook/mod.rs:512-516，`session_params`）属归一面，随 normalize 迁 forge-agents（以实现拆分为准，见未决事项）。forge-mcp 侧零改动：`forge-mcp/tests/`（`mcp_contract.rs`、`claim_receipt.rs`、`support/mod.rs` 的 `FixedExpertProbe`）不涉被替换项；`claim_tools.rs` 内联测试（claim_tools.rs:497-515）保留并随 `from_session_id` 改读 forge-agents 前缀表继续 pin 三前缀与未匹配 `None`。

**render.rs 内联测试按依赖面拆分，不整段迁 forge-agents**：`crates/forge-cli/src/hook/render.rs` 的内联 `mod tests` 中——

- **迁 forge-agents**：只驱动信封纯函数 `render` 的用例（如 `codex_reuses_claude_envelope_and_renders_none_on_pass`，render.rs:244 起，Pass/Diagnostics 放行断言等）随 `render` 迁为 forge-agents `src/render.rs`/`src/envelope.rs` 内联测试。
- **留 forge-cli**：`stop_reason_delegates_to_the_single_source_claim_receipt_renderer`（render.rs:222-241）断言 `stop_reason` 回执与 `forge_mcp::render::render_claim_receipt` 逐字一致，import `forge_dispatch::claim` 与 `forge_mcp::render`（render.rs:105-106）；该用例与其 `claimed()` 夹具随 `stop_reason` 函数留 forge-cli（与 `hook/mod.rs` 的 `session_params` 内联测试同类：随编排面归属走）。整段迁入 forge-agents 会要求 forge-agents 增加 forge-dispatch/forge-mcp dev-dependency，违反 G1-11/G3-16 依赖白名单——不采用。
- 拆分纪律同上：只做机械替换与 import 调整，不改断言内容。

## 6. 断言可红性核查

| 用例类 | 撤掉/破坏什么会红 | 注入缝（测试侧） | 正式路径零后门 |
|---|---|---|---|
| 定义 pin（G1-1~5、G1-7~9、G1-3 唯一性） | 删任一变体/布局字段/前缀、session_prefix 或专家文件形态出现第二处定义，即编译失败或断言红 | 无需替身（纯数据） | 不涉 |
| 公开函数不以应用变体为分支（G1-12） | ① 在 forge-agents 非豁免源码种入 `Agent::ClaudeCode =>` 匹配臂样本，rule-test 正例命中即红；② 把任一公开函数改成首参不是 `Agent`/`&AgentDefinition` 且不在白名单（G3-12 正例红）或动白名单三函数签名（G3-13 反例红）；③ 入参改 `AgentArg`/按应用命名，评审对照公开 API 清单核验即不通过 | rule-test 触发样本即反例（lints/ 侧）；签名面有 G3-12/G3-13 机械守卫，评审兜底 | 不涉（lints/ 侧 + 评审） |
| 每应用单文件纯数据（G1-13） | ① 在 `src/agents/*.rs` 之外放一条带应用名的 const/枚举变体：路径字面量、前缀字面量或变体匹配臂规则正例命中即红；② 在应用文件里放 `fn`：G3-11「src/agents/ 内禁止 fn」规则正例命中即红；③ 同一信息（如 session_prefix）两处定义：G1-3 唯一性 pin 断言红 | rule-test 触发样本即反例；定义 pin 无替身（纯数据） | 不涉（lints/ 侧 + forge-agents 内联） |
| forge-agents 依赖白名单（G1-11/G3-16） | forge-agents 的 `Cargo.toml` 加 forge-spec/task/dispatch 依赖，`cargo test -p forge-lints` 自测红 | 无替身（静态依赖图检查）；rule-test 的 invalid 样本即反例 | 不涉（lints/ 侧） |
| 金样六格 | 解释器产出任何字节差异（路径、渲染、hooks 形状）即文件集合或字节比对红 | 替身：`CommandRunner`（既有 port）+ stub `claude` 进程外脚本；stdin 无 | 组合根 `install::run` 不收测试开关；替换 `current_exe` 只发生在测试比对侧 |
| 提示行序列（G2-8/9） | 提示文案、条数、行序、stdout/stderr 归属任一变化即红 | 既有 `run_with_reporter_at`（mod.rs:171-179）注入 `now_utc` 与 emit 收集器——时间入参已是正式签名，非测试分支 | 是：`run_with_reporter`（mod.rs:160-168）正式路径传 `chrono::Utc::now()` |
| 卸载混合夹具 | 摘条目误伤第三方、忘删空事件键、Codex 误删空 `hooks`、agy 忘删顶层键、字节级重排均红 | `CommandRunner` 替身 + tempdir | 是 |
| 信封矩阵 | 任一格模板键、必填字段、None 判定变化即红 | 无替身（纯函数 `render`，forge-agents） | 不涉 |
| 必填/容错（G2-16/17/22/23） | 必填表漏项、容错改硬错、双键回退被删即红 | 无替身（`normalize` 纯函数，forge-agents）；CLI 面经 CARGO_BIN_EXE | 不涉 |
| 专家探测（G2-25~28） | 前缀表漏前缀、目录表错路径、`None` 回退变化即红；definition() 查表产物（如 `ProbeHost::ALL[agent_index(a)]` 对位，architecture.md §3.7）出现行为漂移时，既有 `probe_host_parses_known_session_id_prefixes`（claim_tools.rs:497-515）三前缀用例作为行为级兜底可红 | 既有 `ExpertProbe` trait（claim_tools.rs:54）经构造注入：`ServerCtx::with_expert_probe`（server.rs:74）、hook `Kernel.expert_probe`（hook/mod.rs:77、87）、测试替身样例 `FixedExpertProbe`（forge-mcp/tests/support/mod.rs:183）；行为级兜底＝claim_tools.rs:497-515 既有用例 | 是：正式装配 `HostAgentDirProbe::from_env`（hook/mod.rs:87）恒真探测，无测试分支 |
| ast-grep 正向规则 | 守卫规则漏写/误豁免时，往非豁免源码种入违规样本的 rule-test 红即守卫有效 | rule-test 的触发样本即反例 | 不涉（lints/ 侧） |
| ast-grep 反向规则 | 豁免链过宽误伤合法代码时 rule-test 红 | 反向样本 = `AgentArg` 定义/匹配、`ProbeHost` 定义、`src/agents/` 应用文件与 `definition()` 查表、测试代码 | 不涉 |
| 黑盒 exit 2 / help（G2-23/24） | clap help 文案或非法值行为变化即红 | 无替身（真实子进程） | 是 |
| 独立成包判据（G4-2） | 评审对照 architecture.md：判据句缺失或与模块清单矛盾即评审不通过 | 无（评审核验） | 不涉 |

守卫 AC 的可红形态（G3-1~G3-16）：正向用例样本放在 `lints/rule-tests/` 的 invalid 段，删掉规则匹配逻辑即 `ast-grep test` 红；反向用例样本在 valid 段，规则误伤即红；G3-16 的正例样本是 forge-agents→forge-spec 的依赖声明、反例是白名单内的 forge-agents→forge-infra——双向都是机械红。G3-11（src/agents/ 禁 fn）与 G3-12/G3-13（首参规则及白名单）同为独立规则的正反机械用例，白名单清单以 architecture.md §3.9 为准。

## 7. 预算配比

| 层 | 新增用例数 | 说明 |
|---|---|---|
| 单元（内联，forge-agents 为主） | ≈13 | forge-agents 定义 pin 9（G1-1~5、G1-7~9 + G1-3 唯一性）、`Outcome::Display` pin 1（随 hooks.rs 迁 `src/hooks_config.rs`）、transcript 双键回退 1（随 normalize.rs 迁 `src/normalize.rs`）、缺非必填容错参数化 1、Codex 必填逐字段保留（既有为主）1 |
| 进程内集成 | ≈15 | 金样六格 6（forge-cli）+ 提示序列 2（含 Codex 两条，forge-cli）+ 卸载混合 3（forge-cli）+ 信封矩阵 1（48 格单测函数内循环，forge-agents）+ validate 部分 1（forge-cli，夹具驱动）+ 专家目录探测 1（forge-mcp）+ experts/skills 迁移后回归沿用既有（不计新增） |
| ast-grep rule-test | ≈14 | 11 条规则的正反用例对（变体名枚举、AgentArg/ProbeHost 定义点、路径字面量、前缀字面量、Agent:: 匹配臂、Agent:: 等值比较、AgentArg:: 反例、src/agents/ 豁免、src/agents/ 禁 fn〔G3-11〕、公开函数首参规则及白名单〔G3-12/G3-13〕、依赖白名单〔G3-16〕）+ forge-agents crate 样本面扩样 2（G3-10 正例、G3-9 反例独立样本对）；G3-14/G3-15（内联 mod tests 与 crates/*/tests/ 反向）复用上述各规则用例的 valid 段样本，不单独计数 |
| 黑盒（CARGO_BIN_EXE） | 2 | `agent_arg_cli.rs` 的退出码 2 与 help 文案 |
| 质量门/评审 | 0 | ORIGIN.md、lints/README 登记、architecture.md 两判据（forge-agents 行 + 独立成包判据）、白名单登记、版本提交、G1-12 公开 API 签名评审——均为判据核验，非测试用例 |

慢层确认：**e2e 不新增**。对外契约由既有黑盒测试零改动全绿证明（spec §4 已裁决不立 public-api 判据）；新增黑盒仅 2 条且都进提交门禁可快跑（单二进制子进程、毫秒级）。快层（单元 + rule-test）承载全部 pin 与守卫；进程内集成承载逐字节证据，全部走 tempdir，CI 提交门禁可全量跑。crate 拆分后测试命令按包分发：`cargo test -p forge-agents`（定义 pin + 信封矩阵 + 迁移用例）、`cargo test -p forge-cli`（金样 + 卸载 + 黑盒）、`cargo test -p forge-lints`（守卫与白名单自测）、`cargo test -p forge-mcp`（探测面）——分包边界即验证层归属，预算不因此增加。

## 未决事项

1. **金样捕获的执行归属**：金样须在改动前提交上产出（含 stub `claude` 脚本），本策略只定方案；捕获动作与 ORIGIN.md 填写归实现任务首个提交前的准备步骤，需在派发时明确为前置任务。
2. **「逐字节保留」的口径确认**：卸载重写文件经 `serde_json` pretty 重排（hooks.rs:208-213），第三方条目「逐字节保留」按「期望夹具整文件逐字节相等」承载（期望夹具本身由改动前实现产出）；若裁决意指第三方子树在重排后仍须原始字节序，需实现方以 `serde_json` preserve_order feature 确认可行性——建议在实现方案评审时定死。
3. **Codex `WorkerStop` 必填表与 Antigravity `validate` 恒放行的行为差异**：`validate` 仅对 claude/codex 生效（hooks.rs:136），夹具 `validate-partial.json` 按此设计；若定义化后该差异应数据化为「校验开关」，夹具随实现方案微调。
4. **`hook/mod.rs` 内联测试的最终归属**：其 `session_params` 用例属归一面，本文按「随 normalize 迁 forge-agents」处置，最终以 architect 的模块拆分为准；若 hook 子命令编排整块留 forge-cli，该内联随编排面留 forge-cli，用例内容不变。
5. **forge-agents 公开 API 面**：迁移用例（experts/skills/method_text、install_* 的渲染函数取用）依赖 forge-agents 对渲染/归一/信封函数的公开导出与具体文件名，接口清单由 architect 定；首参规则的机械白名单（G3-13）已由 architecture.md §3.9 给出，本文按「forge-agents 内联 / src/agents/<应用>.rs 内联 / forge-agents tests/」表述，不预判具体文件名。

> 原未决事项「src/agents/ 内禁止 fn 超出 spec G3 AC 清单」与「G1-12 签名面无法纯机械守卫」已关闭：主会话已把对应守卫补进 spec（G3-11、G3-12/G3-13），规则方案见 architecture.md §3.9。

## 后记

本文按验收时的边界写就，正本不改写。会话身份边界已由 session-identity-boundary 调整：agent 定义的身份只剩 `cli_name`（`crates/forge-agents/src/definition.rs` 的 `Identity`），不再含 `session_prefix`；会话前缀表移至 forge-dispatch 的 `session_identity`（`executor_of` / `executor_label` / `qualify`，`crates/forge-dispatch/src/session_identity.rs`）；forge-mcp 不再保留 `ProbeHost` 与 `from_session_prefix`/`agent_index`，专家探针经 `ExpertProbe` trait 由装配层注入（生产实现在 `crates/forge-cli/src/expert_probe.rs`）。正文相关陈述以当前代码为准。
