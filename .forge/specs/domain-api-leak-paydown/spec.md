# 领域内核公开签名清偿：按 inventory 摘除存量豁免并补齐规则覆盖

```yaml
spec: domain-api-leak-paydown
created: 2026-12
status: 待评审（两轮设计评审通过）
前置: lint-domain-api-self-contained（规则与 inventory 已交付）
交叉: studio-shell-skills-experts（InstallRequest::system 的实现方）
依据: .forge/adr/2026-12-16-domain-api-self-contained.md
台账: 1291f827（规则覆盖缺口）、c40672d6（豁免窗口）
参照: .forge/specs/lint-domain-api-self-contained/inventory.md、lints/rules/forge-domain-api-no-infra-leak.yml
```

## 用例图

```mermaid
flowchart LR
    R["规则 B 按内核配置<br/>清单 = 机制层全集 − 门面已再导出"] --> B["重扫新基线 inventory"]
    B --> F["四内核门面再导出<br/>Clock · CommandRunner · Tier · StateMachine · MachineError · DirSources"]
    B --> C["SettleContext 建造者<br/>InstallRequest::system（壳 spec 实现）"]
    F --> Z["ignores 全摘<br/>scan 零命中 · gate 全绿"]
    C --> Z
```

## 方案

- **先改规则再清偿（评审 B1）**：规则 B 是短名纯匹配，不解析类型来源；内核加了 `pub use forge_infra::Clock` 后，签名里的 `Clock` 仍会命中。所以规则 B 改为**按内核分别配置**：每个内核一份清单 = 机制层类型全集 − 该 crate 门面已 `pub use` 再导出的名字；再导出即豁免；某内核清单为空时删除该内核的规则 B id（合法终态：短名规则退化为 forge-infra 新类型的同步网）；全集指 forge-infra 全部 pub 机制层类型（当前 19 名）。同时收窄（对规则 A 同步生效）：struct/enum 分支只看 pub 字段（四处私有字段的命中由收窄消掉，不改代码）；pub fn 分支只看签名（参数、返回、where），不看函数体；inside 补 `pub type` 别名声明与 `impl Trait`。
- **machines.rs:351 的限定路径**：`Machine(#[from] forge_infra::status_machine::MachineError)` 是规则 A 命中，再导出对它无效——`machines.rs:8` 的 use 补入 `MachineError`、:351 去掉 `forge_infra::` 限定改走本 crate 名字（一行级改动，随 G2）。
- **新基线（评审 B4）**：规则改动落地后重扫，更新 `inventory.md`；旧计数（71 条）作废，后续一切判据锚定新基线与 diff 证据。`machines.rs:351` 的规则 A 命中（`#[from] forge_infra::status_machine::MachineError`）入账。
- **清偿分两类**：
  - 注入缝（约 87%）：四个内核门面一次性再导出**封闭清单** 6 个类型（Clock、CommandRunner、Tier、StateMachine、MachineError、DirSources），签名不动；`machines.rs` 的 `program()/tool()/human()` 访问器随再导出不再计入。
  - 公开字段直露：`SettleContext`（settle.rs:101-102）由本 spec 提侧建造者；`InstallRequest` 的构造函数 `InstallRequest::system` **由 `studio-shell-skills-experts` 实现**（ADR 指定），install/mod.rs 的 ignores 条目也由该 spec 在构造函数落地后摘除（用户裁决：移交）——消歧双写。
- **与在途 spec 的交叉**：`session-identity-boundary` 在 forge-cli 装配 `agents_dir`/`is_expert_file_installed`，forge-cli 不在规则范围、两者签名不含机制层类型，无冲突；`capability-views` 给 `HookDefinition` 加的 `FieldSpec` 是 forge-agents 本地类型，不在清单，无冲突。
- **收口判据**：ignores 中除 `install/mod.rs`（归 studio-shell-skills-experts）外的内核 src 文件条目全摘，**测试豁免保留**（`**/tests.rs`、`crates/*/tests/**/*.rs`）；scan 零命中；gate 全绿；收尾一次性 diff forge-infra 的 pub 类型清单与规则 B 全集（清单同步义务已由规则 note 承载）。
- **评审勘误（不改 AC 文字）**：封闭清单里的 `DirSources` 在 inventory 无命中，实际再导出 5 个类型；「机制层类型全集（19 名）」指内核公开面实际引用的机制层类型闭包，不是 forge-infra 全部 pub 类型（约 40 个）。
- **顺序**：G1（规则）→ 重扫 → G2（清偿）→ G3（收口）。G3 的零命中只能在 G1、G2 落地后验收。

## 改动范围

| 触点 | 动作 |
|---|---|
| `lints/rules/forge-domain-api-no-infra-leak.yml`、`lints/rule-tests/…-test.yml` | 规则 B 按内核分四份清单；struct/enum 收窄到 pub 字段；pub fn 收窄到签名；补 pub type 与 impl Trait 锚；正反用例；note |
| `.forge/specs/lint-domain-api-self-contained/inventory.md` | 规则改动后重扫为新基线 |
| `crates/{forge-agents,forge-spec,forge-task,forge-dispatch}/src/lib.rs` | 门面 `pub use forge_infra::…` 再导出封闭清单 6 类型 |
| `crates/forge-dispatch/src/settle.rs` | `SettleContext` 建造者，字段不再 pub 直露 |
| `crates/forge-task/src/machines.rs` | :8 use 补入 MachineError；:351 去掉 forge_infra:: 限定 |
| `lints/rules/...yml` ignores | 按文件逐条摘除内核 src 条目（install/mod.rs 除外，归 studio-shell-skills-experts） |

## tiers 交付档位

- `internal-api`：`SettleContext` 建造者，进程内组装验证。
- `chore`：规则改动、再导出、ignores 摘除、盘点与门禁，质量门与逐条判据。

## Goals

1. G1 规则收窄与再导出豁免机制
   - AC: 规则 B 改为按内核分别配置：每个内核的短名清单 = 机制层类型全集（当前为规则 B 现有 19 名）减去该 crate 门面已 pub use 再导出的名字，再导出的名字在该 crate 的签名里不报；某内核清单为空时删除该内核的规则 B id，不留空正则，这是合法终态；struct/enum 分支收窄到 pub 字段；pub fn 分支收窄到签名（参数、返回、where）；inside 补 pub type 别名声明与 impl Trait；以上收窄与补锚对规则 A 同步生效；rule-tests 覆盖每个改动的正反用例；note 同步（chore）
   - AC: 规则改动落地后重扫并更新 inventory.md 为新基线（含 machines.rs:351 的规则 A 命中入账），后续计数与零命中判据一律锚定新基线与 diff 证据，不锚定旧计数（chore）
2. G2 清偿
   - AC: 四个内核门面一次性再导出 inventory 全部命中的机制层类型（封闭清单：Clock、CommandRunner、Tier、StateMachine、MachineError、DirSources），签名不动；machines.rs 的 program/tool/human 访问器随再导出不再计入泄漏，machines.rs:351 去掉 forge_infra:: 限定路径改走本 crate 名字；各内核规则 B 清单相应移除该内核已再导出的名字；对应 ignores 条目摘除（chore）
   - AC: InstallRequest 与 SettleContext 提供自洽构造函数、公开字段不再直露机制层类型：SettleContext 提供建造者、公开字段不再直露机制层类型（settle.rs:101-102），对应 ignores 摘除；InstallRequest 的构造函数 InstallRequest::system 与 install/mod.rs:80 的 ignores 摘除均归 studio-shell-skills-experts，本 spec 不动该文件（internal-api）
3. G3 收口
   - AC: G1 与 G2 落地后：规则 B ignores 中除 crates/forge-agents/src/install/mod.rs（归 studio-shell-skills-experts）外的内核 src 文件条目全部摘除，测试豁免（**/tests.rs 与 crates/*/tests/**/*.rs）保留；ast-grep scan 零命中；cargo gate 全绿；清偿收尾时一次性 diff forge-infra 的 pub 机制层类型全集（19 名）与规则 B 全集，不一致即补（chore）
