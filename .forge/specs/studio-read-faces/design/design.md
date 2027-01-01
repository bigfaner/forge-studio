# 设计：Studio 读面补齐：待裁决聚合、已登记项目、过程时间线与审计

```yaml
spec: studio-read-faces
status: 已成文（architect / test-master / ui-designer 产出汇总）
tiers: internal-api / ui / chore
```

> 本文是汇总入口，不含新设计：架构细节看 architecture.md，测试细节看 test-strategy.md，三处切换后的画面看 ui-usage.md；实现者按「architecture 定怎么接 → test-strategy 定怎么验」顺序读。

## 1. 范围

来自 spec.md 的 Goals；消费方为 forge-ui 的壳徽标 / 项目切换弹层 / 概览时间线审计分段，页面 AC 不因本 spec 改变。

## 2. 设计文档地图

| 文档 | 作者 | 回答 |
|---|---|---|
| design/architecture.md | architect | 模块落位、迁移、签名、纯函数、事务与索引、风险、Goal↔AC 落点 |
| design/test-strategy.md | test-master | 逐 AC 档位 → 验证层 → 断言；集成组装；夹具；前置顺序
| design/ui-usage.md | ui-designer | 三处切换后画面差异、走查场景、兜底文案（薄，布局指向消费方正本）
| design/api-usage.md | 主会话（ADR 2026-12-19） | UI 面读模型 API：每个读模型的签名、字段、装配请求数、替换对照与调用次数断言 |

## 3. 架构要点

聚合落 forge-dispatch（pending.rs 四行判定：attempt 折叠输入未送达、escalation ask-user、三实体 awaiting_acceptance、blocked + triage_over_limit；timeline.rs 三源 UNION、audit 范围 stream IN (attempt, schedule) + task_records 全 actor）；forge-spec 前置读面 list_project_transitions / list_awaiting_acceptance 最小签名（本 spec G3 AC）；list_projects 落 forge-project（projects.rs），工人计数经 worker_counts 闭包注入；迁移：dispatch 域 v2 加 idx_dispatch_events_timeline (project_key, created_at, id)，task_records 不加版本；G4 接入切换：forge-ui 三处消费点改数据源、lints 登记、grep 无过渡口径。细节与建议签名见 architecture.md（§1–§10 读面，§11 读模型：`StudioReader` trait、一次调用 SQL、缓存失效接线、lint、风险）。

## 4. 测试策略要点

- 11 条 AC 覆盖表；G4 走查三场景（壳徽标 / 弹层 / 时间线审计有数据态）+ 质量门判据；效果失败三次重试用尽走真实重试路径造数；测试顺序前置链 bug-ledger 迁移 → forge-spec 前置读面 → 三读面 → G4
- 读模型测试（§8）：`CountingReader` 装饰器、双规模夹具 `fx_scale_real()`、三条可红反例、缓存失效断言、性能预算 `#[ignore]` 取证。
- 各节：1. 按 AC 档位的验证方式表；2. function 档；3. internal-api 档；4. ui / chore 档（G4）；5. 夹具；6. 缺口与前置；7. 不测什么。

## 5. Goal ↔ AC 落点（按 AC 组归并；逐 AC 见 test-strategy §1）


| Goal | AC 组 | 落点 | 测试 |
|---|---|---|---|
| G1 待裁决聚合 | pending_decisions / counts / 三次重试造数 | `pending.rs` 四行判定（§6） | internal-api，逐 AC 见 test-strategy §1 |
| G2 已登记项目 | list_projects + 三类计数 | `projects.rs` + `BugService::bug_stats` / `task_stats` 注入 | internal-api |
| G3 时间线与审计 | list_timeline / list_audit / EQP | `timeline.rs` 三源 UNION + 范围限定 + §3 迁移 | internal-api + 集成 |
| G3 | 前置读面 list_project_transitions / list_awaiting_acceptance | architecture §2、§4 签名 | internal-api，集成 |
| G4 接入切换 | forge-ui 切换 / 边登记 / 走查 | forge-ui 三处消费点 + `lints` | chore + ui |
| G5 页面聚合读模型 | StudioReader 门面 / 十个读模型 / 装配请求数断言 / 缓存失效 | api-usage.md §0–§8；architecture §11（trait 十方法、常量条数 SQL、计数分区、缓存失效） | internal-api + ui |


## 6. 裁决与未决

- 评审矛盾的裁决结果已附在 architecture.md 末尾（list_projects 无描述；audit 索引限缩到 dispatch_events；工人计数闭包注入；forge-spec 前置读面立项），spec 文本已同步。
- 未决与风险：forge-dispatch 效果链需可控失败注入点（无注入缝则上抛架构决策）；走查基建对弹层 / 徽标区块可能需在 scenarios.rs 增场景定义；**读模型层**：`dispatch_attempts` 表不存在，`list_attempts` / `worker_detail` 从 dispatch_events attempt 流折叠投影，字段不足则升裁决（新表 = 新迁移）；`active_workers` / `worker_detail` / `list_attempts` 三个读模型靠 attempt 流折叠投影（`dispatch_attempts` 表不存在），折叠口径须复用 attempts.rs / linkage 单源，字段不足则升裁决；`xray` / `spec_detail_card` 常量 5 条查询（与行数无关，逐源 EQP 断言）；G5 实施须排在 `bug_stats`（bug-ledger）与 `list_projects`（G2）落地之后；页面构造须接受 `StudioReader` 参数（注入缝），现有页面若硬编码实例须上抛架构决策。
