# forge-domain-api-no-infra-leak 存量盘点

规则：`lints/rules/forge-domain-api-no-infra-leak.yml`（规则 A = `...-leak-path` 限定路径，规则 B = `...-leak-short` 机制层类型短名）。
扫描基线：工作区根 `ast-grep scan --json=pretty`，命中共 **71 条，全部为规则 B**，规则 A 零命中；涉及 **25 个文件**，已全部以 `files.ignores` 暂列进规则文件（`severity` 保持 error）。

清偿方式（另立 spec 承载，每清一个文件从规则 ignores 摘除一条）：机制能力确需暴露的经本 crate 门面 `pub use` 再导出；构造类公开签名提供自洽构造函数；不再需要的类型下沉。

## forge-agents（1 条 / 1 文件）

| 位置 | 规则 | 类型名 | 建议改法 |
|---|---|---|---|
| crates/forge-agents/src/install/mod.rs:80 | B | CommandRunner | 经门面再导出或自洽构造函数 |

## forge-spec（1 条 / 1 文件）

| 位置 | 规则 | 类型名 | 建议改法 |
|---|---|---|---|
| crates/forge-spec/src/service.rs:61 | B | Clock | 经门面再导出或自洽构造函数 |

## forge-task（27 条 / 10 文件）

| 位置 | 规则 | 类型名 | 建议改法 |
|---|---|---|---|
| crates/forge-task/src/add.rs:78 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/add.rs:92 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/add.rs:463 | B | Tier | 经门面再导出或下沉类型 |
| crates/forge-task/src/add.rs:478 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/audit.rs:67 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/audit.rs:78 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/checkpoints.rs:97 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/claim.rs:51 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/claim.rs:173 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/fixchain.rs:33 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/fixchain.rs:69 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/fixchain.rs:147 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/machines.rs:351 | B | MachineError | 经门面再导出或下沉类型 |
| crates/forge-task/src/machines.rs:357 | B | StateMachine | 经门面再导出或下沉类型 |
| crates/forge-task/src/machines.rs:358 | B | StateMachine | 经门面再导出或下沉类型 |
| crates/forge-task/src/machines.rs:359 | B | StateMachine | 经门面再导出或下沉类型 |
| crates/forge-task/src/machines.rs:382 | B | StateMachine | 经门面再导出或下沉类型 |
| crates/forge-task/src/machines.rs:387 | B | StateMachine | 经门面再导出或下沉类型 |
| crates/forge-task/src/machines.rs:392 | B | StateMachine | 经门面再导出或下沉类型 |
| crates/forge-task/src/review.rs:101 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/submit.rs:650 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/submit.rs:659 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/transition.rs:46 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/transition.rs:63 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/transition.rs:72 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/transition.rs:167 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-task/src/update.rs:66 | B | Clock | 经门面再导出或自洽构造函数 |

## forge-dispatch（42 条 / 13 文件）

| 位置 | 规则 | 类型名 | 建议改法 |
|---|---|---|---|
| crates/forge-dispatch/src/attempts.rs:156 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/claim.rs:141 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:100 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:116 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:149 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:165 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:199 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/escalations.rs:226 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/events.rs:297 | B | Clock | 经门面再导出（pub struct 私有字段） |
| crates/forge-dispatch/src/events.rs:308 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:47 | B | DirSources | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:149 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:760 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:1016 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:1258 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/hooks.rs:1305 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/lib.rs:30 | B | Clock | 经门面再导出（pub struct 私有字段） |
| crates/forge-dispatch/src/lib.rs:41 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/lib.rs:52 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/linkage.rs:154 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/linkage.rs:236 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/linkage.rs:347 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:36 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:52 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:109 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:238 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/progress.rs:278 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/runs.rs:139 | B | Clock | 经门面再导出（pub struct 私有字段） |
| crates/forge-dispatch/src/runs.rs:150 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/runs.rs:330 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/runs.rs:375 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/runs.rs:428 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/schedule.rs:215 | B | Clock | 经门面再导出（pub struct 私有字段） |
| crates/forge-dispatch/src/schedule.rs:226 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/settle.rs:101 | B | Clock | 经门面再导出（pub struct pub 字段） |
| crates/forge-dispatch/src/settle.rs:102 | B | CommandRunner | 经门面再导出（pub struct pub 字段） |
| crates/forge-dispatch/src/settle.rs:461 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/settle.rs:496 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/settle.rs:497 | B | CommandRunner | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/stop.rs:63 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/triage.rs:180 | B | Clock | 经门面再导出或自洽构造函数 |
| crates/forge-dispatch/src/triage.rs:433 | B | Clock | 经门面再导出或自洽构造函数 |

## 汇总

| 内核 | 命中数 | 文件数 |
|---|---|---|
| forge-agents | 1 | 1 |
| forge-spec | 1 | 1 |
| forge-task | 27 | 10 |
| forge-dispatch | 42 | 13 |
| 合计 | 71 | 25 |
