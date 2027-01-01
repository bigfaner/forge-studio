# ADR 2026-12-19：读模型分层——内核全能力 API，工具面与 UI 面各自投影

## 背景

dsh-forge 工作台（forge 0.45.2）因性能回退，交接文档 `dsh-forge/.forge/tmp/workbench-perf-handoff.md` 给出两条原则：列表渲染禁止 N+1（装配请求数必须与行数无关）；实时刷新成本按「路数 × 频率 × 每次快照成本」算。根因不在单个读面慢，而在**页面装配用逐行补读详情拼卡片**（Spec 详情 75 次 `detail`、Roadmap 列表逐条拉详情、缺陷弹窗每次点击重拉 530KB）与**列表读面回全文**（用不到 95% 字节）。

forge-studio 的七份 Studio spec（五份 UI + `bug-ledger` + `studio-read-faces`）已批准、设计成文，数据流里仍有同类形态：左树按 Roadmap → 里程碑 → Spec 三层逐级调用、透视页按里程碑逐个拉 Spec 与任务、规格详情按任务逐个取结算、Bug 分布图靠 `list_bugs` 全量拉取聚合。夹具数据量小感知不到，真实规模（上千任务、数百缺陷）必然复现。

## 决策

1. **三层读架构**：
   - **内核全能力 API**（领域 crate 的 `Service` 门面）：能力完整、入参严格（typed Input 结构体，不认识的字段报错不静默忽略）、返回领域完整对象；不做任何面向调用方的裁剪。
   - **工具面**（forge-mcp）：按 dsh 内置工具的参数投影，回执为 dsh 契约形态；内核扩展参数不进工具签名（已在 `bug-ledger` / 节点 6 裁决）。
   - **UI 面（读模型）**：面向页面的**聚合读模型**，一个页面区块一次调用返回该区块渲染所需的全部字段（含派生计数），按页裁剪返回体；落在内核读面之上（forge-dispatch / forge-spec / forge-project / forge-task），forge-ui 只读这一层。
2. **页面装配请求数与行数无关**：任何逐行渲染的面，装配期读调用次数是常量；卡片缺字段在聚合读模型加性扩面，不逐行补读详情；详情只在用户点开单条时取。
3. **读取纪律**：按需读 + 页面实体缓存；写径成功后精确失效相关读模型并 `cx.notify()` 重读，不轮询、不在每帧整块重读；后台 Task 一次拉齐区块数据。
4. **可红断言**：读面门面经 trait 注入页面（构造参数注入，测试组合根替换为计数装饰器），集成测断言「装配某页 / 某区块的读调用次数 == 常量」，并用**真实规模夹具**（≥ 1000 任务、≥ 400 缺陷、≥ 50 Spec）跑。

## 理由

- 内核不做裁剪，避免为 UI 牺牲工具面与内核语义；工具面已有 dsh 契约约束；UI 面是唯一有「装配成本」概念的面，由它承担聚合与裁剪最贴合。
- 交接文档已证明「客户端拼装」是 N+1 的温床；把聚合下沉到内核一次 SQL / 一次连接内完成，是唯一能让请求数与行数无关的结构性办法。
- 调用次数断言与真实规模夹具是把原则机械化的最小手段；trait 注入符合「替身只经构造参数注入、正式路径零测试开关」。

## 影响

- `studio-read-faces` 增补「页面聚合读模型」Goal：`project_tree`、`roadmap_xray`、`spec_detail_card`、`spec_cards`（列表加性扩面）；`studio-project-ledger` 分布图改用 `bug_stats`，不 `list_bugs` 全量。
- 五份 UI spec 的 architecture.md 数据流节改为引用读模型；各页 test-strategy 增「装配读调用次数」断言。
- `bug-ledger` 的 `list_bugs / get_bug / bug_stats` 作为内核 API 不变；`get_bug` 返回的链上下文与 revisions 保留全能力，UI 面只在点开时调用。
- 架构约束落入 `.forge/docs/architecture.md`（依赖方向新增：forge-ui → 读模型层；读模型层 → 各领域 crate）。
