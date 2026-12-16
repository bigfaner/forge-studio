# forge-domain-api-no-infra-leak 存量盘点

- **基线：规则收窄后（任务 1.1），旧计数 71 作废**。规则 B 已按内核分别配置（每内核清单 = 机制层类型全集 − 门面已再导出名），struct/enum 收窄到 pub 字段、pub fn 收窄到签名，规则 A 同步收窄。
- **后续任务 3.1 可能删除清单已清空的规则 B id，对应命中以门面再导出的 diff 证据结清，不以重跑 scan 复验**。

规则：`lints/rules/forge-domain-api-no-infra-leak.yml`（规则 A = `...-leak-path` 限定路径，规则 B = `...-leak-short-<内核>` 短名）。
扫描基线：工作区根 `ast-grep scan --json=pretty`，临时摘除规则文件中的存量 per-file ignores（保留测试豁免）后重扫，命中共 **62 条，全部为规则 B**，规则 A 零命中；涉及 **25 个文件**，对应存量 ignores 暂列在规则文件各内核 id 下（`severity` 保持 error）。

收窄带来的基线变化（相对旧 71 条）：

- 私有字段命中被收窄消掉：`events.rs:297`、`lib.rs:30`、`runs.rs:139`、`schedule.rs:215` 等不再报。
- pub fn 函数体内命中被收窄消掉：`machines.rs:357/358/359`、`audit.rs:67` 等不再报。
- `machines.rs:351` 的 `Machine(#[from] forge_infra::status_machine::MachineError)` 入账：嵌套限定路径（`forge_infra::status_machine`）不满足规则 A 的单段 `^forge_infra$` path，实测由规则 B short-task 在尾部 `MachineError` 短名处命中。

清偿方式（另立 spec 承载，每清一个文件从规则 ignores 摘除一条）：机制能力确需暴露的经本 crate 门面 `pub use` 再导出；构造类公开签名提供自洽构造函数；不再需要的类型下沉。

## forge-agents（1 条 / 1 文件）

| 位置 | 规则 | 类型名 | 建议改法 |
|---|---|---|---|
| crates/forge-agents/src/install/mod.rs:80 | B short-agents | CommandRunner | 经门面再导出或自洽构造函数 |

## forge-spec（1 条 / 1 文件）

| 位置 | 规则 | 类型名 | 建议改法 |
|---|---|---|---|
| crates/forge-spec/src/service.rs:61 | B short-spec | Clock | 经门面再导出或自洽构造函数 |

## forge-task（23 条 / 10 文件）

| 位置 | 规则 | 类型名 | 建议改法 |
|---|---|---|---|
| crates/forge-task/src/add.rs:78 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/add.rs:92 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/add.rs:463 | B short-task | Tier | 经门面再导出或下沉类型 |
| crates/forge-task/src/add.rs:478 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/audit.rs:78 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/checkpoints.rs:97 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/claim.rs:51 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/claim.rs:173 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/fixchain.rs:33 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/fixchain.rs:69 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/fixchain.rs:147 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/machines.rs:351 | B short-task | MachineError | use 补入 MachineError 后去 forge_infra:: 限定，随门面再导出 |
| crates/forge-task/src/machines.rs:382 | B short-task | StateMachine | 经门面再导出 |
| crates/forge-task/src/machines.rs:387 | B short-task | StateMachine | 经门面再导出 |
| crates/forge-task/src/machines.rs:392 | B short-task | StateMachine | 经门面再导出 |
| crates/forge-task/src/review.rs:101 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/submit.rs:650 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/submit.rs:659 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/transition.rs:46 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/transition.rs:63 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/transition.rs:72 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/transition.rs:167 | B short-task | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/update.rs:66 | B short-task | Clock | 经门面再导出或自洽构造函数 |

## forge-dispatch（37 条 / 13 文件）

| 位置 | 规则 | 类型名 | 建议改法 |
|---|---|---|---|
| crates/forge-dispatch/src/attempts.rs:156 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/claim.rs:141 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:100 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:116 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:149 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:165 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:199 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:226 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/events.rs:308 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:149 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:760 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:1016 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:1258 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:1305 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/lib.rs:41 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/lib.rs:52 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/linkage.rs:154 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/linkage.rs:236 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/linkage.rs:347 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:36 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:52 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:109 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:238 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:278 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/runs.rs:150 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/runs.rs:330 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/runs.rs:375 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/runs.rs:428 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/schedule.rs:226 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/settle.rs:101 | B short-dispatch | Clock | 经门面再导出（pub struct pub 字段），随建造者改自洽构造 |
| crates/forge-dispatch/src/settle.rs:102 | B short-dispatch | CommandRunner | 经门面再导出（pub struct pub 字段），随建造者改自洽构造 |
| crates/forge-dispatch/src/settle.rs:461 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/settle.rs:496 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/settle.rs:497 | B short-dispatch | CommandRunner | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/stop.rs:63 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/triage.rs:180 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/triage.rs:433 | B short-dispatch | Clock | 经门面再导出或自洽构造函数 |

## 汇总

| 内核 | 命中数 | 文件数 |
|---|---|---|
| forge-agents | 1 | 1 |
| forge-spec | 1 | 1 |
| forge-task | 23 | 10 |
| forge-dispatch | 37 | 13 |
| 合计 | 62 | 25 |