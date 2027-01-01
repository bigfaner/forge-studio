# AGENTS.md

本文只放长期有效的骨架：定位、文档索引与硬红线。规则正文在 `docs/conventions/` 各分册，按场景查。开发机专有路径见 `AGENTS.local.md`。

## 定位

Forge Studio：以项目为单位管理产物、事件驱动调度的任务中心，用 Rust 实现，面向所有 agent，不依赖任何 agent 宿主。总规格 `.forge/specs/forge-studio/spec.md`，界面设计 `.forge/specs/forge-studio/design/ui-design.md`（一级导航四项，待裁决、运行与执行过程都收在「进行中」页；写界面前先读）。

三条架构原则：**对话是一次性的，状态在应用里**；**应用是唯一权威**；**项目是单位**。没有协调者，agent 之间靠数据衔接；各 agent 经 Forge Studio 的 MCP 工具读写同一份存储。

## 拆解任务

拆解（to-tasks 或人工建卡）时，按下表「触发条件」把命中的约定小节写进任务的 `context`：

```text
context: ["CONVENTIONS=docs/conventions/quality-gate.md#walkthrough,docs/conventions/coding.md#migration"]
```

- 只写引用，不复制正文（分册是唯一正本，副本会陈旧）；worker 开工按 `CONVENTIONS` 读取。
- 触发条件按任务 `tiers` 与 `scope` 判，一条任务可命中多条；无命中不写该键。
- 新增约定小节时同步补一行触发条件，否则拆解不会带到。
- 涉及修改公开结构体字段或跨 crate 公开函数/方法签名时，拆解建卡前先用 `ast-grep run -p '<Struct> { $$$ }' crates/` 与 `ast-grep run -p '<fn/method>($$$)' crates/` 扫全仓构造与调用点，把受影响文件一次纳入对应任务的 `scope`（或先保留兼容默认/过渡方法再收口），避免 worker 因全仓 `clippy --all-targets` 报错而频繁触发范围外 `blocked`。
- 验收判据写了「修复 <bug id 前缀>」的卡，简报末尾必写一句「修好提交后 resolve_bug(fixed, commit_hash) 逐条回填」；卡完成而其引用的 bug 仍 open 属台账漂移，收口前逐卡对账。

## 场景索引

同表的「要做的事 / 先读」两列也是人读文档的入口。

| 要做的事 | 先读 | 触发条件 |
|---|---|---|
| 引用参照仓库、真实库、gpui-kit，或工具结果与文档冲突 | `docs/conventions/fact-checking.md` | scope 含 `tests/real_db_*`、引用 dsh-forge |
| 写代码、改 crate 结构、迁移、事务、错误码 | `docs/conventions/coding.md#migration` | scope 含 `migrations.rs` |
| | `docs/conventions/coding.md#comments` | 其余任何代码改动 |
| 改 crate 依赖或 feature | `docs/conventions/coding.md#deps` | scope 含 `Cargo.toml` |
| 写测试、夹具、走查数据 | `docs/conventions/coding.md#test-deps` | scope 含 `tests/` |
| 跑质量门、走查、出截图、性能取证 | `docs/conventions/quality-gate.md#walkthrough` | tiers 含 ui |
| | `docs/conventions/quality-gate.md#gate` | scope 含 `lints/` |
| 提交、分支、合并、改受保护文件 | `docs/conventions/git.md#protected` | scope 含根 `Cargo.toml`、`clippy.toml`、`lints/`、`githooks/` |
| 升版本、打发布 tag | `docs/conventions/git.md#version` | scope 含 `Cargo.toml` version、`scripts/release-tag.*` |
| 写 shell 命令、起子进程、处理路径 | `docs/conventions/windows.md` | scope 含 `build.rs`、子进程装配、`.ps1`/`.sh` |
| 评审他人改动 | `docs/conventions/review.md` | 评审类任务 |
| 改 forge-ui 源码 | `crates/forge-ui/AGENTS.md` | scope 含 `crates/forge-ui/src/` |
| 设计或改动能力页、集成页、弹窗与 toast 的交互流程 | `docs/design/flow-and-interaction.md`（流程与横切约定；页面布局仍看 ui-design.md） | scope 含 `crates/forge-ui/src/{skills,experts,hooks,mcp,integration}_page.rs`、`common/dialogs.rs`、`common/widgets/` |
| 写 forge-ui 页面或跨页共用 item | `lints/README.md`（`forge-ui-page-no-cross-import`：页面互不 import，共用下沉 common/ 或 pages/project/ 数据模块） | scope 含 `crates/forge-ui/src/pages/` |
| forge-ui 消费内核读面类型 | `lints/README.md`（`forge-ui-no-kernel-internal-path`：只走 crate 根 re-export） | scope 含 `crates/forge-ui/src/` |
| 写 forge-ui 状态胶囊 / chip | `lints/README.md`（`forge-ui-tag-only-in-widgets-tag`：禁在 widgets/tag.rs 之外裸取 `*Preset::tag()`，chip 经 `widgets::chip` / `pill` 产出，任何父布局下收缩到内容） | scope 含 `crates/forge-ui/src/` |
| 写内核读面 SQL 的 ORDER BY | `lints/README.md`（`read-sql-no-uuid-id-tiebreak`：UUID id 列禁 tiebreak，改 rowid/seq/业务键） | scope 含内核 `src/` 且涉及 repos / 读面 SQL |
| 写读面（筛选 / 分页 / 聚合） | `docs/conventions/coding.md#memory-filter`（非必要不内存筛选：SQL 侧完成，禁全表取回再 filter） | scope 含内核 `src/` 且涉及 repos / 读面 SQL |
| 写读面批量聚合、事件流折叠、页面挂载或异步弹窗 | `docs/conventions/coding.md#read-perf`（只读连接、零 N+1、$O(E)$ 折叠、SQL 分页、挂载并行与弹窗秒开防重入） | scope 含 `studio_read/`、`timeline.rs`、`common/dialogs.rs` 或 `crates/forge-ui/src/pages/` 挂载装配 |
| 编写或修改 UI 走查场景 | `crates/forge-ui/tests/AGENTS.md` | scope 含 `crates/forge-ui/tests/` |
| 质量门十一项明细 | `lints/README.md` | — |
| 架构原则与 crate 边界 | `.forge/docs/architecture.md` | scope 跨 crate |
| 参照仓库用法、技术选型、各 spec 设计文档索引 | `.forge/docs/references.md` | — |

`.forge/` 下规格、探针、Spike、ADR、知识库的用法由 Forge 插件说明；dsh-forge 功能地图在 `.forge/spikes/dsh-forge-function-map/`，读 dsh 源码前先查。

## 硬红线（每条一行，正文见分册）

1. **真实共库只读不写**：与运行中 dsh 共享的 `forge.db` 只读打开（fact-checking）。
2. **数据库迁移不可变**：已发布迁移不改语句，只能追加；搬数走同事务脚本，禁废弃重建丢数据（coding）。
3. **短事务与锁边界**：写事务 ≤ 5 秒、事务内无慢操作；同事务联动；同步连接锁不跨 `spawn_blocking` / `.await`；busy 错误原样上抛（coding）。
4. **错误按 typed 错误码分支**；人专边、冻结态、外部输入 fail-closed 且零落库；关键失败输出结构化诊断（coding）。
5. **正式路径零测试后门**；进程外交互的装配须真机取证，fake 全绿不算交付（coding）。
6. **外部命令传参数数组**，禁壳包装；平台专有逻辑隔离在 `#[cfg(windows)]` / `#[cfg(unix)]`；桌面父进程起子进程 `CREATE_NO_WINDOW`（windows）。
7. **走查与构建档位**：走查用 `--profile walkthrough`，取证加 `--release`，禁默认 debug 跑 `--run`，质量门一律 run-once（quality-gate）。
8. **提交信息带归属键**；分批提交、指名路径 add、禁 `git add -f`；禁游离 HEAD 提交；**禁擅自合并到 `main`**；受保护 lint 文件改动须用户批准（git）。
9. **版本语义化**：全工作区取根 `Cargo.toml`，递增单独成提交（git）。
10. **非必要不写注释**；约束落地优先级：程序实现 > lint > 文字约定（coding）。
