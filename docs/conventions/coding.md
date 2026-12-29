# 编码与架构纪律

<a id="comments"></a>
## 注释

- **非必要不添加注释**：写代码时默认不写注释（含 `///`、`//!`、`//`、`/* */`）：靠命名、类型签名与函数拆分自洽自解释；仅在代码本身无法表达「为什么」（外部协议约定、并发/事务不变量、非显而易见的取舍）时写极短说明，避免过期注释误导人与 agent。严禁复述代码、字段/签名或修改历史；要靠长注释才讲得清的先重构代码。
- 任务简报带上这两条，评审与裁决以它为准：以注释代替自说明、或新增非必要注释的改动不通过。

## 约束落地优先级

能用类型系统、编译期断言或运行期校验表达的优先程序实现，其次落 lint，最后才是文字约定；评审或 bug 台账中同类错误复发时，收口须评估能否按 `lints/AGENTS.md` 沉淀为机械拦截。

<a id="migration"></a>
## 数据库迁移不可变

已发布（可能已被活库应用）的 `Migration` 严禁修改任何语句（含注释与重排），只能追加 `N+1` 版本；`ADD COLUMN` 须收敛式书写；不兼容结构变更须以同事务 DDL+DML 搬数脚本承载（append-only 表先撤触发器 → 回填 → 按原文复建），禁止废弃重建丢历史数据。

<a id="deps"></a>
## 改 crate 依赖

改任何 `Cargo.toml` 的 `[dependencies]` / `[dev-dependencies]` / feature 后，先跑 `cargo lint`（秒级、不编译）——架构边界、受控外部库、测试专用库归位都在这里判，不要等 `cargo gate` 才发现。

<a id="test-deps"></a>
## 测试与夹具的依赖边界

测试、夹具、走查数据只经各域的 service 写入，不直接依赖 `forge-db` / `rusqlite`（`[dev-dependencies]` 同样受架构边界 lint 约束）。需要连接或事务时经泛型服务参数拿，不命名底层类型；取不到所需写径就给 service 加方法，不在测试侧绕过。

## 短事务、同事务联动与锁边界

- 写事务 ≤ 5 秒且事务内不做慢操作（网络、外部命令、重 IO）。
- 状态现值更新、`spec_transitions` append-only 台账与链式隐含联动（废弃摘链、批准连跳、里程碑链式开工）须同事务落盘。
- 库+文件双写路径（如 `create_spec`）失败须回滚并清理半态文件。
- 同步连接锁不跨 `spawn_blocking` / `.await` 边界；SQLite busy 错误原样上抛，不静默重试掩盖争用。
- 与 dsh 共库时迁移指纹与 `schema_meta` 语义保持严格一致。

## 错误码契约与可观测性

- 错误一律按 typed 错误码分支与判断，禁止按 `message` 文案子串或格式匹配。
- 人专边（`human_only`）、必填理由边（`note_required`）、冻结态写拒绝与外部输入（路径、slug、相对路径、AC 结构）须 fail-closed 拒收且零落库。
- 关键失败与降级路径必须输出结构化诊断，不静默吞错；UI 面对未映射错误码须有通用兜底，不向终端用户裸露内部错误码。

## 正式路径零测试后门与外部装配真机取证

- 正式装配路径（`main` / 注册表 / 工厂）禁止任何测试替身、测试开关或测试环境变量（默认关闭 ≠ 边界正确），替身只经构造参数或 trait 在测试组合根注入。
- 凡与进程外世界交互的装配代码（`git`/`claude` 等子进程、真实文件系统布局、stdio MCP 传输、网络与 OS 特性），fake 契约测试全绿不算交付，须补同成因真机端到端取证，对齐上游时逐行核对装配与流接线（不止抄常量），并确认失败路径收敛至显式报错。

<a id="memory-filter"></a>
## 非必要不内存筛选数据

- 读面的筛选、分页、聚合（WHERE / LIMIT·OFFSET / GROUP BY / COUNT）一律在 SQL 侧完成；禁止「全表取回再 Rust 侧 filter / sort / 聚合」——单次读成本随表规模线性增长，调用次数达标也掩盖不了（判例 b9195026）。
- 允许进内存的只有：单条记录按需取、主键点查后的少量行（≤ 一页规模）、无 SQL 等价物的纯计算。
- 排序在 SQL 侧表达并禁 UUID 字典序 tiebreak（规则 `read-sql-no-uuid-id-tiebreak`）。
- 跨函数边界的「取全表再筛」AST 判不准，不落 lint，靠评审与本条。

<a id="read-perf"></a>
## 读面性能与并发边界

- **纯读走只读连接，禁走读写建库入口**：纯查询路径一律走 `open_forge_db_readonly` 或 `SqliteStudioReader` 只读连接池，禁止调 `open_forge_db`——后者会执行 `PRAGMA journal_mode = WAL`、建表与全量迁移摘要校验，与活进程争用 SQLite 写锁；UI 线程禁止同步开库。与 `dsh` 共库时，不因纯索引优化单方面升迁移版本，以免旧版宿主触发 `VersionAhead`。
- **批量读取零 N+1 与单次对齐**：多规格/多容器聚合须批量一次拉齐（`goals_with_acs` + `load_tasks_for_slugs` + `spec_ac_totals_batch` / `spec_ac_state_from_tasks` / `ac_evidence_projection`），禁止拿到批量数据后再循环逐条查库，也禁止对同一批 `(task, criterion)` 重复执行对齐计算。
- **事件流折叠保持 $O(E)$ 且先分页后解析**：从 `dispatch_events` 折叠多行列表时，单次遍历建信号索引（如 `AttemptSignals::index`），禁止在外层循环里线性回扫事件流（$O(A \times E)$）；先排序并切片出当前页，再只对当前页条目解析 JSON 载荷。
- **多源流水分页下推 SQL**：审计与时间线等合并列表优先在 SQL 侧执行 `COUNT(*)`、`ORDER BY ... LIMIT/OFFSET` 或各源 `LIMIT (offset + limit)` 有界窗口，禁止无界全表拉回 Rust 内存排序切片。
- **挂载并行派发与读池复用**：页面挂载时互不依赖的区块（KPI / 待裁决 / 规格 / Bug / 配置等）须并行 `background_spawn`，禁止串行瀑布等待；复用页面已持有的 `SharedReader` 连接池，不在单次装配中重复构造 `production_reader`。
- **弹窗点击秒开、重解析离主线程与防重入**：弹窗点击即开窗进入 Loading 态，将路径解析、git 子进程与大文本/Diff 解析（如 `DiffFile::parse_with`）全部放入后台任务，不阻塞 UI 线程；可重复触发的表单弹窗须设单实例守卫并在 `on_close` 复位，防止连点叠出多窗。
- 跨函数边界的 N+1、$O(A \times E)$ 回扫与挂载瀑布无法静态 AST 判准，不落 lint，靠本条、单次调用计数测试与真实库 `--release` 计时取证守门。

## 产品分层与界面硬约束

- 换一个宿主项目仍成立的能力（目录解析、项目键算法、状态边表等）必须落进程序与工具。
- 界面遵守**所见即所得（WYSIWYG）**：显示态 = 生效态，动作显式传参，不依赖不可见隐式记忆或「先落别处再纠正」中间态。
- 中文系统指定中文字体须用本地化族名（如 `Microsoft YaHei UI` 或内置字体族名），不用 `SimSun` 等英文名。
