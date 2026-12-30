# `forge-first-pass-hardening` 测试方案

本方案为 Spec `.forge/specs/forge-first-pass-hardening/spec.md`（4 个 Goal、15 条 AC，五档 `chore` / `internal-api` / `public-api` / `function` / `docs`，零 `ui` 档位）的测试层设计正本，涵盖分层选型、覆盖声明、预算配比、替身位置与核心守卫断言清单。

```mermaid
flowchart TB
    subgraph L0["无测试层（质量门 + 逐条核对）"]
        CH["chore：AC 1.1<br/>6 平台打包脚本 + SHA-256 失败反例"]
        DC["docs：AC 3.1 – 3.5<br/>技能与专家正本逐条核对"]
    end
    subgraph L1["单元层（白盒 · 测试进程内 · 毫秒级）"]
        FN["function：AC 2.5<br/>brief.rs 五动作与硬刹车简报合成"]
    end
    subgraph L2["集成层（灰盒 · 测试进程内组装真实模块 · 亚秒级）"]
        IA1["internal-api：AC 1.2<br/>place_ast_grep 真实文件系统与临时名隔离"]
        IA2["internal-api：AC 2.1 – 2.3<br/>submit 分流 + expand-scope 事务 + 失败计次"]
        IA3["internal-api：AC 4.1 – 4.2<br/>fix_root_id 写径 + 单次 JOIN 回退与 O(1) 守卫"]
    end
    subgraph L3["e2e 层（黑盒 · 进程外驱动真实 forge mcp stdio · 秒级）"]
        PA1["public-api：AC 2.4<br/>submit_task / submit_triage 五动作黑盒契约"]
        PA2["public-api：AC 4.3<br/>query_impl_checkpoints fixDensity 黑盒契约"]
    end

    L1 --> L2 --> L3
```

---

## 1. 分层选型表（15 条 AC）

判别锚恒为**装配位置**并与六档位一一对应：能单元覆盖的不升集成，能集成覆盖的不升 e2e；每条 e2e 旅程只守卫进程外真实装配链与协议契约。

| AC | 档位 | 验证层 | 装配位置判据 | 为何落该层（低层为何不可替代 / 为何不越级） |
|---|---|---|---|---|
| **AC 1.1** | `chore` | 质量门 + 逐条判据 | 构建期 CI 与 6 平台打包脚本，无运行期代码接口 | 属构建打包配置；以脚本静态检查、SHA-256 篡改失败反例实跑及产物路径清单核对验证，不设自动化测试层 |
| **AC 1.2** | `internal-api` | 集成（灰盒） | `forge-infra::forge_home::placement` 与真实文件系统 + 并发/连续文件替换 | 涉及真实磁盘 I/O、SHA-256 摘要比对、权限保留与同进程临时文件名防撞；纯单测 mock FS 无法证明真实原子重命名不冲突；`shell.rs` 仅薄转发，不越级到 UI/e2e |
| **AC 2.1** | `internal-api` | 集成（灰盒） | `forge-task::submit` + SQLite 事务（`task_tasks` / `task_settlements` / `task_edges`） | 验证 `blocked.kind` 四枚举分流与自动派生开关的跨表事务行为；需真实 SQLite 约束与触发链路，无需拉起外部进程 |
| **AC 2.2** | `internal-api` | 集成（灰盒） | `forge-task::expand_scope_and_restore_in_tx` + `forge-dispatch::triage` 同事务组合 | 验证状态机与 `ACTION_TABLE` 双键守卫、`scope_json` 合并去重、`task_records` 审计与零 `fix-*` 派生的跨 crate 事务一致性 |
| **AC 2.3** | `internal-api` | 集成（灰盒） | `forge-dispatch::triage::submit_decision` + `dispatch_events` + `task_tasks` | 验证两类拒绝的分层落库语义（前置门卫全库零落库 vs 入参/跨数组冲突任务表零写入且 `triage.submitted` 计次不缓存），须组装真实事件流与任务表 |
| **AC 2.4** | `public-api` | e2e（黑盒） | 进程外真实 `forge mcp` 二进制（stdio JSON-RPC） | 低层进程内调用无法覆盖 `rmcp` JSON Schema 序列化、MCP 工具路由注册、hook/参数解包与 tool error 协议封包，必须进程外黑盒取证 |
| **AC 2.5** | `function` | 单元（白盒） | `crates/forge-dispatch/src/brief.rs` 纯内存字符串合成函数 | 零数据库、零外部进程，纯输入到确定性简报文本映射，白盒单测毫秒级覆盖所有动作枚举与硬刹车段落 |
| **AC 3.1** | `docs` | 逐条判据 | `assets/skills/to-tasks/SKILL.md` 静态正本 | 纯规范文档，逐条核对语言无关表述、`ast-grep` 自查必过项与缺席降级口径 |
| **AC 3.2** | `docs` | 逐条判据 | `assets/experts/{feature-builder,refactor-surgeon,bug-hunter}.md` | 纯规范文档，逐条核对 `ast-grep` 提效口径及零特定语言专属词 |
| **AC 3.3** | `docs` | 逐条判据 | `assets/experts/triage-analyst.md` | 纯规范文档，逐条核对五动作枚举、硬刹车规则及语言无关口径 |
| **AC 3.4** | `docs` | 逐条判据 | `assets/experts/ui-craftsman.md` | 纯规范文档，逐条核对 7 项显性体验指标逐项在场 |
| **AC 3.5** | `docs` | 逐条判据 | `assets/experts/{design-reviewer,test-master}.md` | 纯规范文档，逐条核对性能红线、UI 状态边界与性能守卫断言职责边界 |
| **AC 4.1** | `internal-api` | 集成（灰盒） | `forge-task::{submit,review}` + `task_tasks.fix_of_task_id` 链 + `task_settlements` | 验证多级修复链上溯根任务 id 与 `fix_root_id` 落库（及非修复链写 `NULL`），依赖真实多表关联与递归/循环上溯 |
| **AC 4.2** | `internal-api` | 集成（灰盒） | `forge-task::checkpoints` 单次 JOIN 查询 + `forge-dispatch::progress` / `forge-mcp` 复用 | 验证单次 JOIN SQL 正确性、历史 `fix_root_id IS NULL` 回退推导、与 `rework_ratio` 联动及消除 N+1 查表（附专项 $O(1)$ 查询次数守卫） |
| **AC 4.3** | `public-api` | e2e（黑盒） | 进程外真实 `forge mcp` 二进制（stdio JSON-RPC） | 验证真实 MCP 链路从任务受阻、修复卡结算到 `query_impl_checkpoints` 文本输出 `fixDensity` 的端到端数值契约（含历史 `NULL` 行回退），低层无法覆盖 MCP 文本渲染与装配 |

---

## 2. 覆盖声明

### 各层覆盖范围与放过项

- **单元层（`function`）**
  - **验证**：`brief.rs` 阻塞处置简报五动作列表、`scope-mismatch` 优先 `expand-scope`、环境/范围外失败禁 `add-fix` 转 `escalate`、旧版「零改动优先 `add-fix`」文案彻底清除；以及纯路径校验辅助逻辑（如 `..` 路径段解析、绝对路径、跨数组重复判定，作为 AC 2.3 的快速前置单测补充）。
  - **放过**：不在此层验证数据库事务、事件流计次或 MCP JSON Schema（已由集成层与 e2e 层承接）。
- **集成层（`internal-api`）**
  - **验证**：
    - `place_ast_grep` 四态（`Placed` / `UpToDate` / `Refreshed` / 源缺席 `Ok(None)`）、按目标名隔离的临时文件清理、与 `place_forge_cli` 同目录并发/连续落位不撞名、Linux 私有目录源解析逻辑；
    - `submit_task(blocked)` 四种 `blocked.kind` 分流（两新值不派生、两旧值维持派生）；
    - `expand_scope_and_restore_in_tx` 事务原子性、双键守卫、去重合并、历史 `RawTriageDecision` 无 `scope_add` 字段反序列化兼容性；
    - `submit_decision` 前置拒绝（全库零写入）与入参/冲突拒绝（`task_tasks`/`task_records` 零写入 + `triage.submitted(report_invalid, counted=true, cached=false)` + 不触发缓存重放）；
    - `submit`/`review` 写入 1 层与多层修复链的 `fix_root_id`（含非修复链为 `None`）、`checkpoints` 单次 JOIN 查询对新旧混合数据（显式 `fix_root_id` + 历史 `NULL`）及 `source=review` 过滤的精确指标计算、消除 N+1 的 $O(1)$ 查询次数守卫。
  - **放过**：
    - `crates/forge-ui/src/shell.rs` 的桌面窗口启动流程不做 UI 走查测试——理由：Spec 明确零 UI 改动，`shell.rs` 仅在既有后台 Task 中顺序追加一次 `place_ast_grep` 薄调用，逻辑完全在 `forge-infra` 集成层覆盖；
    - 操作系统磁盘满/只读挂载等极端内核 IO 错误仅做最小必要覆盖，不构造虚拟故障注入框架——理由：`PlaceError` 路径复用既有 `place_forge_cli` 骨架，风险低。
- **e2e 层（`public-api`）**
  - **验证**：两条端到端黑盒旅程（AC 2.4 与 AC 4.3），覆盖真实 `forge mcp` stdio 进程的 `tools/list` schema、`submit_task` 新枚举、`submit_triage(expand-scope)` 正/负例、`query_task`/`list_tasks` 状态回读、`query_impl_checkpoints` 在真实修复链与历史 `NULL` 数据下的精确 `fixDensity`。
  - **放过**：
    - 不在 e2e 层重复穷举 `scope_add` 所有非法路径组合（绝对路径、嵌套 `..`、跨数组 6 种两两组合等）——理由：穷举矩阵已在 `internal-api` 集成层全覆盖，e2e 层仅保留 1–2 个代表性负例验证协议错误封包与零状态变更；
    - 不在 e2e 层测 3 次超限升级与缓存重放边界——理由：属既有 `forge-dispatch` 内部状态机，已在集成层锁定 `cached=false`。
- **无测试层（`chore` / `docs`）**
  - **验证**：AC 1.1 按脚本语法检查 + SHA-256 篡改失败反例 + 本机产物路径实测（及 CI 6 平台矩阵）；AC 3.1–3.5 逐文件对照 AC 与「全语言通用化（无 Rust/`crate` 专属词）」做机械检索 + 人工核对。
  - **放过**：本机开发机不模拟异构 OS 的打包器（如在 macOS 上伪造 `dpkg` 或 Windows `Compress-Archive`）——理由：假工具链无法证明真实打包产物合法，异构平台交由 `release-studio.yml` 原生 runner 矩阵验收。

### 专项选型说明

- **性能专项（SQL 查表复杂度守卫）**：命中 AC 4.2（高频读面聚合消除 N+1 查表）。在 `internal-api` 集成层对 `forge-task::checkpoints` 统一入口纳入 $O(1)$ 查询次数断言（容器内 1 张任务与 20 张任务时，单次入口调用的 SQL 执行次数恒定且不随任务数增长），不另起压测基准。
- **视觉回归 / a11y / UI 走查**：本 Spec 零 UI 改动，不选型。

---

## 3. 预算配比

按三条执行策略判据评估预算配比，测试重心向低层倾斜：

| 层级 | 对应 AC | 目标用例规模占比 | 单次耗时量级 | 精确执行策略（改动面 = 执行面） | CI 门禁分层 |
|---|---|---|---|---|---|
| **单元层（`function`）** | AC 2.5（及路径校验纯函数） | ~20% | < 0.1s | 改 `brief.rs` / `update.rs` 时仅跑对应单测模块 | 提交门禁（必跑） |
| **集成层（`internal-api`）** | AC 1.2、2.1–2.3、4.1–4.2 | ~60% | 0.5s – 3s | 按改动 crate 精确跑 `forge-infra` / `forge-task` / `forge-dispatch` 对应测试目标 | 提交门禁（必跑） |
| **e2e 层（`public-api`）** | AC 2.4、4.3 | ~20%（仅 2 条主旅程 + 代表性负例） | 3s – 10s（含起真实 `forge mcp` 进程） | 仅改 `forge-mcp` 或跨层契约改动时精确跑对应黑盒集成测试目标 | 收口门禁 / 改动 `forge-mcp` 时触发 |
| **无测试层（`chore` / `docs`）** | AC 1.1、3.1–3.5 | 逐条核对清单 | 秒级（本机脚本/检索）+ 分钟级（CI 6 平台矩阵） | 改打包脚本跑本机校验反例；改 `assets/` 跑关键词与全语言通用性核对 | 全量 6 平台矩阵仅归发布/收口 `workflow_dispatch` |

- **全量仅属回归面**：全仓测试与 6 平台打包矩阵仅在三处执行——容器收口任务、跨 crate 契约重构收口、发布验收；日常单卡开发严禁为安全感跑全仓慢层。

---

## 4. 替身位置清单

遵循**替身位置铁律**：单元/集成替身仅落测试进程内并经测试侧组合根注入；e2e 仅走应用进程外标准环境/目录隔离；正式装配路径零测试配置开关。

| 外部依赖面 | 所属层 | 注入缝 / 隔离通道 | 替身位置与形态 | 正式路径零后门检查 |
|---|---|---|---|---|
| **文件系统（`place_ast_grep` 源/目标路径）** | 集成（`internal-api`） | 函数入参 `source: &Path, forge_home: &Path` | **测试进程内**：真实 `TempDir` 临时目录，放入受控伪二进制内容（不同字节产生不同 SHA-256），直接驱动真实文件拷贝与原子重命名 | 正式 `placement.rs` 无任何测试分支，仅按目标文件名生成 `.{file_name}-{pid}.tmp` |
| **系统时钟（`Clock`）** | 集成（`internal-api`） | `forge_infra::ports::Clock` trait 注入缝 | **测试进程内**：测试侧组合根注入固定/可步进的 `FakeClock`（用于稳定 `created_at` 排序与 `triage` 锚定时间） | 生产侧恒注入 `SystemClock`，不读测试环境变量 |
| **SQLite 持久化存储** | 集成（`internal-api`） | `rusqlite::Connection` 入参注入缝 | **测试进程内**：独立内存库或临时文件库，执行正式全量迁移初始化表结构（AC 4.2 历史 `NULL` 场景通过测试进程内直接 `INSERT`/`UPDATE` 构造遗留 `fix_root_id = NULL` 行） | 不修改正式迁移脚本，不绕过约束 |
| **MCP 运行环境（`FORGE_HOME`、项目 Git 仓库、SQLite DB、stdio 通道）** | e2e（`public-api`） | 应用进程外标准通道：`Command::new(forge_bin).arg("mcp")` + 标准环境变量 `FORGE_HOME` + 临时目录 `project_path` + stdin/stdout JSON-RPC | **应用进程外**：为每条黑盒用例创建独立 `TempDir` 作为 `FORGE_HOME` 与 `git init` 临时仓库；正向状态优先经真实 MCP 工具链（`add_tasks` → `claim_task` → `submit_task`）铺态；AC 4.3 历史 `NULL` 场景在拉起 `forge mcp` 前或两次进程调用间隙直接对临时 `FORGE_HOME` 下 SQLite 执行 `UPDATE task_settlements SET fix_root_id = NULL` 模拟遗留库 | 正式 `forge mcp` 二进制零测试 flag、零跳过 `session_id`/事务校验的旁路 |
| **远程下载与 SHA-256 校验（6 平台打包脚本）** | `chore`（逐条判据） | 打包脚本内独立的校验函数 / 期望 SHA-256 常量表 | **脚本外受控反例**：测试验证时在临时副本中篡改期望 SHA-256（或指向本地伪文件）执行校验逻辑，确认非零退出且清理残留临时文件；不修改正式脚本的校验开关（严禁加 `--skip-checksum` 类后门） | 正式打包脚本无跳过校验开关 |

---

## 5. 核心守卫断言清单（评审波抽样权威母体）

评审波对交付物做可红性留痕抽样检查时，按以下清单逐项核对守卫断言在场，不另行重选对象。

| 编号 | 关联 AC | 所在层 | 核心守卫断言 | 可红方式（破坏哪条实现逻辑必红） |
|---|---|---|---|---|
| **G1** | AC 1.1 | `chore` | 6 平台打包脚本校验下载包 SHA-256，不匹配时返回非零退出码且目标目录无残留 `ast-grep` 文件；Windows `Compress-Archive`、macOS `.app/Contents/MacOS/`、Linux `.deb` 私有目录清单均含 `ast-grep{EXE_SUFFIX}` | 篡改期望 SHA-256 摘要后执行校验步骤，若脚本继续执行或产出文件即红；核对 `release-studio.yml` 若 `Compress-Archive` 漏列 `ast-grep.exe` 即红 |
| **G2** | AC 1.2 | 集成 | 同进程内连续及并发执行 `place_forge_cli` 与 `place_ast_grep`，均落位至 `<forge 根>/bin/` 且内容与各自源文件 SHA-256 一致、无 `.tmp` 残留；源文件缺席时返回 `Ok(None)` 且不报错 | 退回共用 `.forge-{pid}.tmp` 命名，并发落位产生内容串写或重命名失败即红；去掉缺席短路返回 `Err` 即红 |
| **G3** | AC 2.1 | 集成 | `submit_task(blocked, kind="scope-mismatch" \| "env-blocked")` 落 `blocked` 态且**不派生** `fix-*` 卡、下一次 `claim_step` 返回 `TriageRequired`；`kind="new-problem" \| "same-family-recurrence"` 仍自动派生 `fix-*` 卡 | 若 `submit.rs` 仍对所有 `blocked` 无条件调 `create_blocked_fix_card`，新两类出现 `fix-*` 卡即红；若误删既有分支，旧两类不派生即红 |
| **G4** | AC 2.2 | 集成 | `expand_scope_and_restore_in_tx` 同事务将 `scope_add` 幂等去重合并进 `task_tasks.scope_json`、状态由 `blocked` 转为 `pending`、新增 `task_records` 审计行且容器内零新增 `fix-*` 卡 | 若只改状态不写审计、或覆盖而非合并原 `scope`、或产生重复路径项即红 |
| **G5** | AC 2.3 | 集成 | ① 源任务非 `blocked` 态提交 `expand-scope`：`task_tasks`、`task_records`、`dispatch_events` 全库行数零变化；② `scope_add` 全空 / 含绝对路径 / 含 `..` / 与自身或源任务既有 `scope` 跨数组重复：`task_tasks` 与 `task_records` 零变更，且 `dispatch_events` 仅新增一条 `triage.submitted(outcome="report_invalid", counted=true, cached=false)`，后续 `claim_step` 不触发缓存重放 | 若入参校验失败错标 `cached=true`，断言 `cached == false` 及后续 `claim_step` 无 `triage.cache_replayed` 即红；若漏检与源任务既有 `scope` 的跨数组重复，合并成功即红 |
| **G6** | AC 2.4 | e2e（黑盒） | 进程外驱动真实 `forge mcp` stdio：① `tools/list` 含 `scope-mismatch`/`env-blocked` 与 `expand-scope`/`scope_add`；② 正向 `submit_triage(expand-scope)` 后 `query_task` 见 `pending` + 合并后 `scope` 且 `list_tasks` 无 `fix-*` 卡；③ 负向传 `../escape` 或全空 `scope_add` 返回 MCP tool error 且源任务仍为 `blocked`、`scope` 未变 | 若 MCP schema 漏注册字段、或 `TriageDecisionArgs` 漏透传 `scope_add`、或错误未映射为 MCP error，对应黑盒断言必红 |
| **G7** | AC 2.5 | 单元 | `brief.rs` 生成的阻塞处置简报包含五动作枚举（含 `expand-scope`）、包含 `scope-mismatch` 优先 `expand-scope` 与环境/范围外测试失败禁 `add-fix` 转 `escalate` 指令，且**不再包含**「零改动优先 `add-fix`」旧措辞 | 若未清理旧冲突文案或漏写 `expand-scope` 枚举，正/负向字符串断言必红 |
| **G8** | AC 4.1 | 集成 | 1 层与多层修复链卡经 `submit` / `review` 结算后，`task_settlements.fix_root_id` 等于该修复链最顶层原始任务 `id`；非修复链原始卡结算时 `fix_root_id` 为 `None` | 若仍硬编码 `fix_root_id: None` 或只取直接父任务 `fix_of_task_id` 而未上溯根任务，多层链断言必红 |
| **G9** | AC 4.2 | 集成（含性能专项） | ① 单次 JOIN 入口对含显式 `fix_root_id` 与历史 `fix_root_id IS NULL` 的混合容器均返回精确 `fix_density` 与 `rework_ratio`（剔除 `source=review` 行）；② `forge-dispatch::progress` 与 `forge-mcp` 复用同一入口结果一致；③ 性能守卫：容器任务数从 $N=1$ 增至 $N=20$ 时，该入口执行的 SQL 查询次数恒定（$O(1)$，不随 $N$ 增长） | 若漏写历史 `NULL` 回退推导，历史行测试输出 `0.00` 即红；若退回按任务循环查 `SettlementRepo::list_by_task`，$N=20$ 时查询次数暴增即红 |
| **G10** | AC 4.3 | e2e（黑盒） | 进程外驱动真实 `forge mcp` stdio：容器完成「原始卡受阻 → 派生 `fix-*` 卡带 `commit_hash` 成功结算」后，调 `query_impl_checkpoints(slug=...)` 输出的 `fixDensity` 精确等于 `round2(去重修复链最新 success commit 数 / 已结算任务数)`；将临时库中 `fix_root_id` 置 `NULL` 模拟历史库再调同工具，输出仍精确相等 | 若 `checkpoint_tools.rs` 未接入新统一入口、或格式渲染丢失 `fixDensity`、或历史 `NULL` 回退断链，输出 `fixDensity=0.00` 即红 |

---

## 6. 未决取舍

1. **AC 1.1 跨平台打包验证收口边界**
   - **选项 A（推荐）**：本机开发机验证当前宿主 OS 脚本静态检查 + SHA-256 篡改失败反例 + 产物路径，推送分支后在 GitHub Actions 手动触发一次 `workflow_dispatch(target=all)` 实跑 6 平台矩阵作为最终收口证据。
   - **选项 B**：本机仅做脚本静态检查与当前 OS 实测，6 平台矩阵留待正式打发布 tag 时验证（风险：Linux `.deb` 私有目录布局或 Windows `Compress-Archive` 打包问题会延迟到发版日才暴露）。

2. **AC 4.2 消除 N+1 的性能守卫实现机制**
   - **选项 A（推荐）**：在 `forge-task` 集成测试中经 `rusqlite::Connection::trace_v2`（或同类只读回调）统计单次统一入口调用的 `SELECT` 语句数，断言 $N=1$ 与 $N=20$ 任务下查询次数恒定（$O(1)$），毫秒级执行且直接可红。
   - **选项 B**：仅通过代码评审与 `EXPLAIN QUERY PLAN` 核对，不做运行时查询次数计数断言（风险：后续维护若无意在循环内新增查库调用，回归测试无法自动拦截）。
