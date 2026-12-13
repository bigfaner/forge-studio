# task-kernel 设计

> 依据：[../spec.md](../spec.md)（已批准）。档位 internal-api + public-api + function。
> 配套：[api-usage.md](api-usage.md)（十一个工具的使用说明）、[test-strategy.md](test-strategy.md)（测试策略）。
> 分层与依赖方向见 [../../../docs/architecture.md](../../../docs/architecture.md)。

## 1. 结构

一个外观加三个内聚子目录，其余单文件。`TaskKernel` 持私有连接，不向 crate 外暴露数据库类型，组织方式同 `forge-spec` 的 `SpecService`。

```mermaid
flowchart TB
    mcp["forge-mcp<br/>十一个工具的薄封装"] --> k["TaskKernel<br/>service.rs"]
    k --> cards["cards/<br/>add · update"]
    k --> claim["claim.rs"]
    k --> settle["settle.rs<br/>含 ac_match"]
    k --> review["review.rs"]
    k --> trans["transition.rs"]
    k --> read["read.rs"]
    k --> cp["checkpoints.rs"]
    cards --> fix["fixchain.rs"]
    settle --> fix
    review --> fix
    cards --> mach["machines.rs<br/>八态 · 三张边表 · 动作表"]
    claim --> mach
    settle --> mach
    trans --> mach
    k --> repos["repos.rs · migrations.rs"]
    repos --> db["forge-db"]
    mach --> infra["forge-infra<br/>status_machine · tiers"]
```

| 文件 | 职责 | 可见性 |
|---|---|---|
| `lib.rs`、`service.rs` | crate 根与 `TaskKernel` 外观，公开方法在此聚合 | 公开 |
| `errors.rs` | typed 错误码 | 公开 |
| `machines.rs` | 八态、三张 `StateMachine`、动作表、装配期自检 | 公开，供契约测试逐边固化 |
| `cards/add.rs`、`cards/update.rs` | 建卡与改卡：收集制校验、局部键、环检测、链深、修复卡复用、自动阻塞、依赖调整 | 内部 |
| `claim.rs`、`settle.rs`、`review.rs`、`transition.rs`、`read.rs`、`checkpoints.rs` | 领取、结算四道门、判据复核、流转与纠偏、读面、检查点 | 公开 |
| `fixchain.rs` | 修复判别、派生、深度上限、修好即恢复 | 内部 |
| `repos.rs`、`migrations.rs` | 六表仓储与四版迁移语句 | 内部 |

测试缝全部走构造参数：时钟、检出根、前置谓词、调用者身份、规格档位集。文件系统不设缝。

## 2. 状态机与动作表

三张边表各是一个 `forge_infra::status_machine::StateMachine<TaskStatus>` 实例，逐边照 dsh `state-machine.ts`（钉住提交）。

| 来源 → 目标 | 动作键 | Studio 内的写入点 |
|---|---|---|
| 待领取 → 进行中 | claimTask | 领取 |
| 待领取 → 受阻 | auto-block | 修复链自动阻塞 |
| 进行中 → 已完成 | submitTask | 结算 |
| 进行中 → 受阻 | submitTask | 结算受阻 |
| 进行中 → 已中断 | 无 | 只有边 |
| 进行中 → 待领取 | releaseClaimedTask、reviseAndRequeue | 认领退回；`requeue_task` |
| 进行中 → 挂起 | 无 | 只有边 |
| 受阻 → 已完成 | submitTask | 结算改判 |
| 受阻 → 进行中 | claimTask | 领取 |
| 受阻 → 待领取 | unblockTask、auto-restore | 解除阻塞；修好即恢复 |
| 已中断 → 进行中 | claimTask | 领取 |
| 已中断 → 待领取 | reviseAndRequeue | `requeue_task` |
| 已中断 → 受阻 | auto-block | 修复链锁源 |
| 挂起 → 待领取 | 无 | 只有边，由工具面承载 |
| 挂起 → 受阻 | auto-block | 修复链锁源 |
| 已完成 → 已中断 | rejectLanding、reviewTaskAc | 落点核验失败，动作键归调度域；判据复核未达成 |
| 已跳过 → 已中断 | reviewTaskAc | 判据复核 |
| 已拒绝 → 已中断 | reviewTaskAc | 判据复核 |

- 工具面每条边的动作恒为 `transition_task`；人工面是八态减自身，不声明动作。
- 后三条边的内核写入按人工面校验，不经动作双键。
- 动作表是任务域自持的「来源 + 目标 → 动作集」，只含已定义的写入点；`rejectLanding` 由调度域注册。
- 装配期自检：动作表每个「来源 + 目标」必须命中程序面边表，否则构建失败。

## 3. 给调度域的接口

```rust
pub enum CallerKind { MainAgent, Worker }
pub type ClaimPredicate<'p> = &'p dyn Fn(&Connection) -> Result<bool, TaskError>;

pub struct ClaimRequest<'p> {
    pub project_key: &'p str,
    pub slug: &'p str,
    pub session_id: &'p str,
    pub predicate: Option<ClaimPredicate<'p>>,
}

pub type SettleHook = Arc<dyn Fn(&SettlementOutcome) -> Result<(), TaskError> + Send + Sync>;

impl TaskKernel {
    pub fn claim(&self, req: ClaimRequest<'_>) -> Result<ClaimOutcome, TaskError>;
    pub fn submit(&self, req: &SubmitRequest, hook: Option<&SettleHook>) -> Result<SettlementOutcome, TaskError>;
    pub fn last_blocked_at(&self, project_key: &str, slug: &str, local_id: &str) -> Result<Option<DateTime<Utc>>, TaskError>;
    pub fn append_checkpoint(&self, slug: &str, mark: Mark, wave_seq: Option<u32>) -> Result<Checkpoint, TaskError>;
}
```

| 接口 | 事务位置 | 失败语义 |
|---|---|---|
| `claim` 的前置谓词 | 领取写事务内、条件更新之前 | 为假或返回错误则整笔不生效，原错误上抛；谓词不做写操作 |
| `submit` 的挂点 | 结算事务提交之后，恰好一次 | 不回滚、不改变结算结果，错误折叠进 `outcome.hook_diagnostics` |
| `last_blocked_at` | 事务外只读 | 审计流水里最新一行「进入受阻」的时间，从未受阻返回空 |
| `append_checkpoint` | 写事务内 | `wave_seq` 传入用传入，未传取最大波次加一；同键幂等 |

## 4. 身份与规格档位集

- `CallerKind` 由 forge-mcp 在每次工具调用的参数里交给内核，内核不读环境、不管会话。用途两处：`review_task_ac` 拒绝 worker；审计行记操作者。
- 校验面由调用者类别导出：MCP 入口恒以工具面调流转，人专边被拒是工具面边表不含该边的结果。内核没有面参数，入参里的声明不生效。
- 规格档位集由 MCP 层作入参传入：传了就要求任务档位是其子集；没传按全词表放行。内核不读规格域。

## 5. 迁移与仓储

- 四版语句逐字节照搬 `version-{1..4}.ts`，PRAGMA 由 forge-db 承担；域锚 `task-loop`。
- 四个指纹写成测试期望常量，断言空库应用后命中、共库样本打开零结构差异、指纹不符与版本超限拒开、有迁移先备份。
- 六张表与 dsh 共表，不加版本、不改结构、不写新表；调度域用独立域锚。
- 仓储查询走容器索引，就绪集与列表不全表扫描。

## 6. 工具面

- 十一个工具在 `forge-mcp/src/tools/{task_cards,task_query,task_settle,task_transition,checkpoint}_tools.rs`，只做参数解析、项目键解析、调内核、渲染回执。
- 回执末尾的下一步指引由 forge-mcp 渲染：每工具一段模板，按结果分支补动态行。内核不渲染文本。
- 错误码沿用 dsh 全集，新增 `ERR_REVIEW_CALLER_FORBIDDEN`；人专边落 `ERR_INVALID_TRANSITION`。逐工具的错误码与对应行动见 [api-usage.md](api-usage.md)。
- `submit_task` 的 `gate` 参数只校验四项同给同缺；`blocked.recurrence_of` 等指向 bug 台账的参数照收不校验、本期不持久化。
- `task_stats` 本期只返总数、八态分布、未满足前置数。

## 7. 受保护文件改动

`lints/src/lib.rs` 三笔，须经用户批准：

1. `internal_allowed()` 登记 `forge-task` 允许 `forge-infra`、`forge-db`。
2. `internal_allowed()` 给 `forge-mcp` 追加 `forge-task`。
3. `external_exclusive()` 的 rusqlite 归属集追加 `forge-task`。

## 8. 逐目标对齐

| 目标 | 设计落点 | 验证层 |
|---|---|---|
| 1 数据与迁移 | 第 5 节 | 集成：真实临时库与共库样本 |
| 2 建卡与依赖 | `cards/`，第 4 节的档位集入参 | 校验类单元，落库类集成 |
| 3 状态机 | 第 2 节 | 边表与动作表单元；流转集成；人专边经 MCP 真机 |
| 4 领取决词 | 第 3 节 `claim` | 集成，并发用文件库双连接 |
| 5 结算 | `settle.rs`，第 3 节挂点 | 对齐类单元；门与事务集成 |
| 6 判据复核与修复链 | `review.rs`、`fixchain.rs` | 集成 |
| 7 审计、读面与检查点 | `read.rs`、`checkpoints.rs`、`last_blocked_at` | 读面集成；指标单元 |
| 8 工具面 | 第 6 节 | 注册表与名字常量进程内；参数契约真机 |
| 9 拆解与复核 | `forge-cli` 的技能与专家资产 | 文本人核；拆解链路真机 |

判据到测试层的逐条映射、可红性反例与预算见 [test-strategy.md](test-strategy.md)。
