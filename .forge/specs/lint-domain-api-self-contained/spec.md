# lint：领域内核公开签名不直接引用 forge-infra 类型

```yaml
spec: lint-domain-api-self-contained
created: 2026-12
status: 待评审（两轮设计评审通过）
依据: .forge/adr/2026-12-16-domain-api-self-contained.md
参照: lints/AGENTS.md、lints/rules/forge-agent-single-source*.yml（豁免链与多 id 共文件的先例）
```

## 方案

- **双规则**（ast-grep 不解析 `use` 导入，只匹配限定路径会漏掉几乎全部存量——四个内核里的机制类型全是 `use forge_infra::…` 后的短名）：
  - 规则 A（限定路径）：`scoped_type_identifier` 以 `forge_infra::` 开头，锚定在公开面节点内。
  - 规则 B（短名）：`type_identifier` 命中已知机制层类型名清单（当前源码中这些名字只在 forge-infra 定义，域内 crate 零同名）——`CommandRunner、SystemRunner、RunError、RunOutput、Clock、SystemClock、EnvProbe、SystemProbe、FsCanonicalize、PathCanonicalize、Tier、StateMachine、MachineConfig、StateEdge、StateDef、EdgeMeta、MachineError、DirParams、DirSources`。
  - 公开面范围：pub fn 的参数与返回（含 where / trait bound，约束同样迫使调用方认识机制类型，是真阳性）、pub trait 方法签名、pub struct 字段、pub enum 变体字段。
  - 不命中：`use` 声明本身（规则 B 必须排除 `use_declaration`，rule-tests 要有 valid 用例）、门面 `pub use` 再导出、`self` 参数、`#[cfg(test)]` 与 `**/tests.rs`、`crates/*/tests/`（复用既有豁免链）。
  - note 登记已知面：漏报——`use … as X` 别名后的 `X`、经 `type X = forge_infra::Y` 间接暴露；误报——域内 crate 将来定义同名类型时改按 per-crate files 拆分。
- **上线与清偿的排序**：`severity: error` 不降级；存量以 `files.ignores` 暂列进规则文件，上线当批 gate 即绿；清偿另立 spec，每清一个文件摘一条 ignores，摘除是可 review 的 diff。代价：ignores 是文件级，暂列期间这些文件内新增的泄漏同样被豁免——清偿排期要短，摘完即删列表。
- **实现期提醒**：pub trait 方法签名没有 `visibility_modifier`（可见性继承自 `pub trait`），规则 A/B 对它的 `inside` 锚要与 pub fn 分支写，rule-tests 各补一条；`ignores` 必须保留 `**/tests.rs`（如 `crates/forge-spec/src/machines/tests.rs` 在 src 内），不能只豁免 `crates/*/tests/`。
- **与既有规则的关系**：子规则 g（forge-agents pub fn 首参须 `Agent`/`&AgentDefinition`）只管首参，本规则管其余参数、返回与字段，判据不同，无冲突；`forge-infra-no-spec-domain` 方向相反，无交集。

## 改动范围

| 触点 | 动作 |
|---|---|
| `lints/rules/forge-domain-api-no-infra-leak.yml`（新增） | 规则 A、B 共文件；files 限四个内核的 `src/**/*.rs`；ignores 列 tests 与存量文件；note 登记已知面 |
| `lints/rule-tests/forge-domain-api-no-infra-leak-test.yml`（新增） | 每个边界的 valid / invalid 用例 |
| `.forge/specs/lint-domain-api-self-contained/inventory.md`（新增） | 存量盘点：文件:行、规则 A/B、类型名、建议改法，按内核分组 |
| `lints/README.md` | 第 3 项门禁清单补一行 |

## tiers 交付档位

- `chore`：lint 规则、盘点与门禁状态，验证方式为质量门与逐条判据。

## Goals

1. G1 领域内核公开签名不露机制层类型
   - AC: 新增 ast-grep 规则（可两 id 共文件）守住 ADR：规则 A 匹配 forge-agents、forge-spec、forge-task、forge-dispatch 的 pub fn（含 where / trait bound）、pub trait 方法签名、pub struct 字段、pub enum 变体字段中直接以 forge_infra:: 限定路径出现的类型；规则 B 匹配同一范围内经 use 导入后以短名出现的已知机制层类型名清单（CommandRunner、SystemRunner、RunError、RunOutput、Clock、SystemClock、EnvProbe、SystemProbe、FsCanonicalize、PathCanonicalize、Tier、StateMachine、MachineConfig、StateEdge、StateDef、EdgeMeta、MachineError、DirParams、DirSources）；use 声明本身、门面再导出、self 参数、cfg(test) 与 tests/ 不命中；带 rule-tests 正反用例覆盖以上每个边界；note 登记已知漏报面（别名导入、type 别名间接暴露）与误报面（域内未来同名类型）（chore）
   - AC: 存量盘点落盘到 .forge/specs/lint-domain-api-self-contained/inventory.md：逐条列文件:行、规则 A/B、类型名、建议改法，按内核分组；盘点结果同时以 files.ignores 暂列到规则文件（severity 保持 error），保证上线当批 gate 全绿；清偿由另立 spec 承载，每清一个文件摘一条 ignores（chore）
   - AC: cargo gate 全绿；新规则不影响既有规则的通过状态；ast-grep test 正反用例全过（chore）
