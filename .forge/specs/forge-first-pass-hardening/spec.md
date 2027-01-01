# Forge 一次交付加固：ast-grep 随包落位、Triage 扩 scope 与环境刹车、专家职责收敛与飞轮指标校准

## 术语

- **forge 根**：`discover_forge_home(probe)` 成功返回的 `ForgeHome.root`，其下 `<forge 根>/bin/` 为 Studio 托管可执行文件正位。
- **`expand-scope`**：`TriageAction` 与 `mcp_forge_submit_triage` 新增的阻塞处置动作，用于 `scope-mismatch` 场景在同事务内向源任务增量合并 `scope` 并恢复其为 `pending`，不派生 `fix-*` 卡。
- **7 项显性体验指标**：`ui-craftsman` 走查取证截图自审清单——对齐、裁切、可点击态辨识度、空态与溢出、异步 loading 态、冗余文案、明暗对比度。

## 用户旅程

```mermaid
flowchart LR
    U(("用户 / 维护者")) --> B["安装 Studio 正式包<br/>随包内置 forge 与 ast-grep"]
    B --> P["首启后台原子落位至 &lt;forge 根&gt;/bin/"]
    U --> D0["设计评审<br/>design-reviewer 审性能/UI 边界<br/>test-master 定性能守卫断言"]
    D0 --> T["拆解与编码<br/>to-tasks 与编码专家用 ast-grep 扫调用面提效"]
    T --> D["调度执行<br/>scope-mismatch/env-blocked 进 Triage<br/>走 expand-scope 或硬刹车 escalate"]
    D --> V["UI 走查取证<br/>ui-craftsman 读截图自审 7 项体验指标"]
    V --> R["收口复盘<br/>以真实 fixDensity 衡量一次交付率"]
```

**根本需求界定**：复盘本仓 14 个容器（282 张任务卡、30 条台账 Bug）并经三方源码核查定位到三类结构性损耗：
1. `crates/forge-task/src/submit.rs` 对所有 `blocked` 结算无条件自动派生 `fix-*` 卡，导致 `scope-mismatch` 与环境阻塞绕过 Triage 盲派修复卡（170 张原始卡派生 111 张 `fix-*` 卡，31 张作废跳过）；
2. `crates/forge-task/src/submit.rs` 与 `review.rs` 写入结算表时硬编码 `fix_root_id: None`，导致 14 个容器 `fixDensity` 全为 `0.00` 且污染 `rework_ratio`，同时双消费者存在 N+1 查表；
3. 53% 台账 Bug 属 UI 显性体验缺陷（对齐、裁切、loading、溢出等）及读面性能退化，但相关规范未按角色边界收敛进对应专家正本。

**范围边界**：
- 本 Spec **零 UI 界面改动**（不改设置页、不含 `ui` 档位）。
- `ast-grep` 仅做 6 平台发版期随包预置与 `<forge 根>/bin/ast-grep{EXE_SUFFIX}` 后台原子落位（由 Agent 经 shell 调用），不新增 `ast-grep` MCP 工具，也不保留无生产调用方的 `locate_ast_grep`。
- `submit_task(blocked)` 保留既有 `new-problem` / `same-family-recurrence` 自动派生行为，仅对新增的 `scope-mismatch` / `env-blocked` 跳过自动派生并进入 Triage。
- 内置技能与专家严格**全语言通用化**（不写死 Rust / `crate`），按既有职责收敛更新，不动 `code-reviewer`、`to-spec`、`to-design`，不新增 `perf-*` 等新专家角色（`run-tasks` 仅补充 `scope-mismatch` / `env-blocked` 由主 Agent 直办的分流说明）。

**意图**：`enhancement` + `fix`。

## 方案

### 1. `ast-grep` 发版期随包预置与后台原子落位

- **发版期随包预置**：`.github/workflows/release-studio.yml` 与 6 平台打包脚本（`scripts/bundle-{macos,linux,windows}.{sh,ps1}`）下载钉死版本的 `ast-grep` 官方预编译包，校验 6 平台 SHA-256 摘要（不匹配时非零退出且不残留未校验文件），随 Studio 安装包产出：
  - Windows `Compress-Archive` 显式纳入 `$bundle/ast-grep.exe`；
  - macOS 放入 `.app/Contents/MacOS/ast-grep`（与 `forge` 同目录并设 `0755`）；
  - Linux `.deb` 放入 Studio 私有目录（如 `/usr/lib/forge-studio/ast-grep`，避免与宿主机系统 `/usr/bin/ast-grep` 发生 `dpkg` 文件冲突）。
- **后台安全原子落位**：`crates/forge-infra/src/forge_home/placement.rs` 将原子替换临时文件名从 `.forge-{pid}.tmp` 改为按目标文件名隔离的 `.{file_name}-{pid}.tmp`，杜绝与 `place_forge_cli` 同进程撞名；新增 `place_ast_grep`，在 `crates/forge-ui/src/shell.rs` 首启后台 Task 顺序落位 `forge` 与 `ast-grep` 至 `<forge 根>/bin/`，源文件缺席（如开发态 `cargo run`）返回 `Ok(None)` 不报错。

### 2. Triage 分流、`expand-scope` 原地扩域与环境硬刹车

- **按 `blocked.kind` 精准分流与主 Agent 直办**：`submit_task` 的 `blocked.kind` 枚举新增 `scope-mismatch` 与 `env-blocked`。`crates/forge-task/src/submit.rs` 在 `blocked.kind` 为 `scope-mismatch` 或 `env-blocked` 时跳过 `create_blocked_fix_card`，直接落 `blocked` 态；后续 `claim_step` 返回 `triage_required` 回执时直接提示**主 Agent 自行复核并调用 `submit_triage`**（不生成 `triage-analyst` 子代理派发指令，省去子代理冷启动）；既有 `new-problem` / `same-family-recurrence` 保持原自动派生逻辑不变。
- **`forge-task` 事务内原语**：在 `crates/forge-task` 新增 `expand_scope_and_restore_in_tx`，供 `crates/forge-dispatch/src/triage.rs` 在同一 `BEGIN IMMEDIATE` 事务内调用：
  - 校验源任务处于 `blocked` 态并走 `machines().program()` 与 `ACTION_TABLE` 双键守卫；
  - 统一校验 `scope_add`（非全空、禁绝对路径与 `..` 越界路径段、禁 `scope_add` 内部及与源任务既有 `scope` 发生跨数组重复），同数组重复路径幂等去重合并；
  - 更新 `task_tasks.scope_json` 与 `task_status = 'pending'`，写 `task_records` 审计行，不派生 `fix-*` 卡。
- **失败与计次口径（对齐既有 Triage 不变量）**：
  - 前置门卫失败（如源任务非 `blocked` 态、会话不匹配）：全库零写入；
  - `scope_add` 入参或跨数组冲突校验失败：对 `task_tasks` / `task_records` 零写入，沿用既有 Triage 契约写入 `triage.submitted(outcome=report_invalid, counted=true, cached=false)` 消耗 3 次上限，**绝不标 `cached=true`** 以防触发无意义重放与误升级。
- **MCP 契约与简报硬刹车**：`crates/forge-mcp/src/tools/triage_tools.rs` 开放五动作枚举（含 `expand-scope`）及 `scope_add` 字段（`RawTriageDecision.scope_add` 标 `#[serde(default)]` 兼容历史事件）；`crates/forge-dispatch/src/brief.rs` 同步改为五动作契约，移除零改动优先 `add-fix` 的冲突旧文案，明确 `scope-mismatch` 优先 `expand-scope`、环境阻塞或范围外模块/包测试失败禁止 `add-fix` 而转 `escalate`。

### 3. 全语言通用化与按角色边界收敛内置技能与专家规范

以下正本更新均采用**语言无关**表述（不出现 Rust / `crate` 等特定语言专属词）：

- **`assets/skills/to-tasks/SKILL.md`**：将「修改公开数据结构/类型定义或跨模块公开接口签名时，先通过 shell 调 `ast-grep` 扫全仓构造与调用点并纳入 `scope`」固化为拆解自查必过项，并注明 `ast-grep` 缺席环境的降级检索方式。
- **`assets/experts/{feature-builder,refactor-surgeon,bug-hunter}.md`**：补充在日常编码、结构重构与调用链排查中优先使用 `ast-grep` 进行语法树级检索与批量替换提效。
- **`assets/skills/run-tasks/SKILL.md` 与 `assets/experts/triage-analyst.md`**：`run-tasks` 在阻塞处置处明确 `scope-mismatch` 与 `env-blocked` 由主 Agent 直接复核并调 `submit_triage`（不派 `triage-analyst`），其余复杂阻塞再派 `triage-analyst`；`triage-analyst.md` 同步为五动作枚举（含 `expand-scope`）及语言无关硬刹车规则。
- **`assets/experts/ui-craftsman.md`**：在其「走查取证」职责内固化读取真机截图自审 7 项显性体验指标（对齐、裁切、可点击态辨识度、空态与溢出、loading 态、冗余文案、明暗对比度）的口径。
- **`assets/experts/design-reviewer.md`**：在其「边界周密性」职责内增补性能红线（防 N+1 查库、重 IO/解码不阻塞主线程）与 UI 状态边界（溢出/滚动、loading/防重入）核查条目。
- **`assets/experts/test-master.md`**：在其专项选型职责内明确高频读面聚合、大列表或异步加载方案须纳入性能守卫断言清单（保持方案层边界，不越界写具体测试脚本）。

### 4. 飞轮 `fixDensity` 写径修复、历史回退推导与单次查询收口

- **修复写入根因**：`crates/forge-task/src/submit.rs` 与 `crates/forge-task/src/review.rs` 在落库 `task_settlements` 时沿 `task_tasks.fix_of_task_id` 上溯修复链根任务 id 并写入 `fix_root_id`（非修复链任务写 `None`），同步消除对 `rework_ratio` 的误计入。
- **单次查询收口与历史免迁移兼容**：在 `crates/forge-task/src/checkpoints.rs` 提供按容器单次 JOIN 查询结算流水并计算 `ContainerMetrics` 的统一入口；对历史 `task_settlements.fix_root_id IS NULL` 行按 `task_tasks.fix_of_task_id` 链回退推导根任务 id（无需 DB 迁移）。`crates/forge-mcp/src/tools/checkpoint_tools.rs` 与 `crates/forge-dispatch/src/progress.rs` 共同复用该入口，消除两处 N+1 查表与口径漂移。

## 改动范围

| 路径 | 动作 | 说明 |
|---|---|---|
| `.github/workflows/release-studio.yml`、`scripts/bundle-{macos,linux,windows}.{sh,ps1}` | 改 | 6 平台打包期下载钉死版本 `ast-grep`、SHA-256 校验（失败非零退出）并随包预置 |
| `crates/forge-infra/src/forge_home/{mod,placement}.rs` | 改 | 临时文件名按目标名隔离；新增 `place_ast_grep`（含 Linux 私有目录源定位） |
| `crates/forge-ui/src/shell.rs` | 改 | 首启同一后台 Task 顺序落位 `forge` 与 `ast-grep`（无界面改动） |
| `crates/forge-task/src/{submit.rs,review.rs,update.rs,checkpoints.rs}` | 改 / 新 | `blocked.kind` 新增两枚举跳过自动派生；新增 `expand_scope_and_restore_in_tx` 与 `..` 路径校验；落库写 `fix_root_id`；单次 JOIN + 历史回退推导统一入口 |
| `crates/forge-dispatch/src/{triage.rs,brief.rs,events.rs,errors.rs,progress.rs}` | 改 | 接入 `TriageAction::ExpandScope` 与 `ProgressScenario`、简报五动作与硬刹车、复用 `checkpoints` 统一入口 |
| `crates/forge-mcp/src/tools/{task_settle_tools.rs,triage_tools.rs,checkpoint_tools.rs}` | 改 | 暴露新 `blocked.kind` 与 `expand-scope`/`scope_add` 契约；复用 `checkpoints` 统一入口 |
| `assets/skills/{to-tasks,run-tasks}/SKILL.md`、`assets/experts/{feature-builder,refactor-surgeon,bug-hunter,triage-analyst,ui-craftsman,design-reviewer,test-master}.md` | 改 | 全语言通用化与按角色边界收敛正本 |
| `crates/{forge-infra,forge-task,forge-dispatch,forge-mcp}/tests/` | 改 / 新 | 单测、集成测试与真实 `forge mcp` stdio 黑盒契约测试 |

- **复用核销**：`place_ast_grep` 复用 `forge-infra::forge_home::placement` 既有摘要比对与原子替换骨架；`expand_scope_and_restore_in_tx` 复用 `forge-task` 既有状态机与 `ACTION_TABLE` 双键守卫；飞轮指标由 `forge-task::checkpoints` 单一收口供 `forge-mcp` 与 `forge-dispatch` 共用。
- **黑盒隔离口径**：所有 `public-api` MCP 黑盒测试均进程外拉起真实 `forge mcp` 二进制，使用独立临时 `FORGE_HOME` 与临时 Git 工作区隔离，正式路径零测试开关。

## 交付档位（tiers）

- `chore`：6 平台打包脚本与 `release-studio.yml` 随包预置 `ast-grep` 及 SHA-256 校验。
- `internal-api`：`place_ast_grep`、`submit_task` 分流、`expand_scope_and_restore_in_tx`、Triage 失败计次、`submit/review` 写 `fix_root_id` 与单次 JOIN 回退推导。
- `public-api`：`mcp_forge_submit_task` / `mcp_forge_submit_triage` / `mcp_forge_query_impl_checkpoints` 真实 stdio 进程黑盒契约验证。
- `function`：`crates/forge-dispatch/src/brief.rs` 五动作与硬刹车简报生成逻辑。
- `docs`：内置 `assets/skills/` 与 `assets/experts/` 正本更新。

## Goals 与 AC 全集

### Goal 1：`ast-grep` 发版期随包预置与后台原子落位
- AC 1.1：6 平台打包脚本与 `release-studio.yml` 下载钉死版本的 `ast-grep` 并经 SHA-256 校验（摘要不匹配时非零退出且不残留未校验文件），最终安装包均携带 `ast-grep{EXE_SUFFIX}`（Windows zip 含 `ast-grep.exe`，Linux deb 放 Studio 私有目录避开 `/usr/bin/ast-grep` 包冲突）。〔`chore`〕
- AC 1.2：`place_ast_grep` 复用隔离临时文件名（`.{file_name}-{pid}.tmp`）的原子替换逻辑，在 Studio 首启后台将随包 `ast-grep` 落位至 `<forge 根>/bin/ast-grep{EXE_SUFFIX}`；源文件缺席时返回 `Ok(None)` 且不报错，且与 `place_forge_cli` 并发或连续落位无临时文件撞名。〔`internal-api`〕

### Goal 2：Triage 分流、`expand-scope` 原地扩域与环境硬刹车
- AC 2.1：`submit_task` 的 `blocked.kind` 新增 `scope-mismatch` 与 `env-blocked`；当 `blocked.kind` 命中这两类时跳过自动派生 `fix-*` 卡并落 `blocked` 态，后续 `claim_step` 返回主 Agent 直接复核的 `triage_required` 回执（不生成 `triage-analyst` 子代理派发指令），其余既有类型（`new-problem` / `same-family-recurrence`）维持既有自动派生行为不变。〔`internal-api`〕
- AC 2.2：`forge-task` 新增事务内原语 `expand_scope_and_restore_in_tx`，走状态机与 `ACTION_TABLE` 双键守卫，同事务将增量 `scope_add` 去重合并进源任务 `scope`、写审计记录并将源任务从 `blocked` 恢复为 `pending`，不派生 `fix-*` 卡。〔`internal-api`〕
- AC 2.3：`expand-scope` 在源任务非 `blocked` 态时全库零落库；在 `scope_add` 全空、含绝对路径或 `..` 越界路径、或与自身/源任务既有 `scope` 发生跨数组重复时，对 `task_tasks` 与 `task_records` 零写入并按既有 Triage 契约落 `triage.submitted(report_invalid, counted=true, cached=false)` 不触发缓存重放。〔`internal-api`〕
- AC 2.4：经真实 `forge mcp` stdio 进程黑盒验证：`tools/list` 的 `submit_task` 含 `scope-mismatch`/`env-blocked` 且 `submit_triage` 含 `expand-scope`/`scope_add`；正向调用 `expand-scope` 后 `query_task` 见源任务恢复 `pending`、`scope` 含新增路径且无 `fix-*` 卡；负向传非法 `scope_add` 返回 tool error 且源任务状态与 `scope` 不变。〔`public-api`〕
- AC 2.5：`crates/forge-dispatch/src/brief.rs` 生成的阻塞处置简报支持五动作枚举（含 `expand-scope`），清理零改动优先 `add-fix` 的旧措辞，并明确输出 `scope-mismatch` 优先 `expand-scope`、环境阻塞或范围外模块/包测试失败禁止 `add-fix` 而转 `escalate` 的硬刹车指令。〔`function`〕

### Goal 3：全语言通用化与按角色边界收敛内置技能与专家规范
- AC 3.1：`assets/skills/to-tasks/SKILL.md` 将修改公开数据结构/类型定义或跨模块公开接口签名时先通过 shell 调 `ast-grep` 扫全仓构造与调用点纳入 `scope` 固化为语言无关的自查必过项，并说明缺席环境降级检索口径。〔`docs`〕
- AC 3.2：`assets/experts/feature-builder.md`、`refactor-surgeon.md` 与 `bug-hunter.md` 补充在编码、重构与调用链排查中优先使用 `ast-grep` 进行结构化检索与替换提效（语言无关，不含特定语言专属词）。〔`docs`〕
- AC 3.3：`assets/skills/run-tasks/SKILL.md` 明确 `scope-mismatch` 与 `env-blocked` 由主 Agent 直接复核并调用 `submit_triage`（不派 `triage-analyst`），`assets/experts/triage-analyst.md` 同步更新为五动作枚举与语言无关硬刹车规则。〔`docs`〕
- AC 3.4：`assets/experts/ui-craftsman.md` 在走查取证中固化读取真机截图自审 7 项显性体验指标（对齐、裁切、可点击态辨识度、空态与溢出、loading 态、冗余文案、明暗对比度）的口径。〔`docs`〕
- AC 3.5：`assets/experts/design-reviewer.md` 在边界周密性中增补性能红线（防 N+1 查库、重 IO/解码不阻塞主线程）与 UI 状态边界（溢出/滚动、loading/防重入）核查条目；`assets/experts/test-master.md` 在专项选型中明确高频读面聚合、大列表或异步加载方案须纳入性能守卫断言清单。〔`docs`〕

### Goal 4：飞轮 `fixDensity` 写径修复、历史回退推导与单次查询收口
- AC 4.1：`crates/forge-task/src/submit.rs` 与 `review.rs` 在落库 `task_settlements` 时沿 `task_tasks.fix_of_task_id` 上溯修复链根任务并写入 `fix_root_id`（非修复链任务写 `None`）。〔`internal-api`〕
- AC 4.2：`forge-task::checkpoints` 提供按容器单次 JOIN 查询结算流水并计算 `ContainerMetrics` 的统一入口，对历史 `fix_root_id IS NULL` 行按 `task_tasks.fix_of_task_id` 回退推导，并由 `forge-mcp` 与 `forge-dispatch` 共同复用以消除 N+1 查表。〔`internal-api`〕
- AC 4.3：经真实 `forge mcp` stdio 进程黑盒验证：容器内经历任务受阻、派生 `fix-*` 卡并带 `commit_hash` 成功结算后，调用 `mcp_forge_query_impl_checkpoints(slug=...)` 输出的 `fixDensity` 精确等于去重修复链最新 `success` 提交数除以已结算任务数（且对历史 `NULL` 行回退推导同样返回精确值）。〔`public-api`〕
