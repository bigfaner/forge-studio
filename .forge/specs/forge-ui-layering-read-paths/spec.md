# forge-ui 分层与读径收口：拆模块循环、读面归内核、跨 crate 契约与缓存失效

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> A["共享层不依赖业务层<br/>common 改动不牵动 catalog / studio_read"]
  U --> K["读面归拥有方<br/>UI 不手写 SQL、不自持安装探测"]
  U --> C["跨 crate 契约显式<br/>emit 前缀由内核导出"]
  U --> F["写后读新<br/>流转 / 结算后重开同一实体看到新状态"]
```

**根本需求界定**：forge-ui 的骨架（壳层装配、组合根、页面数据模块投影）是清晰的，但有三类结构性缝：共享层与业务层互相依赖、本该在内核的读面留在 UI、UI 与内核靠字面量契约衔接。本 spec 把这些缝收口，让分层 lint 能机械守住。

**意图**：`refactor`。来源是 2026-12-26 的模块依赖体检；行为不变，只改依赖方向与读面归属。

**前置与衔接**：

- `bug-paydown-5` Goal 5 先落三条分层 lint（catalog.rs 与 common/ 禁引 crate::pages；common/ 禁引 crate::catalog 与 crate::studio_read）。本 spec 消掉这两条循环依赖后，lint 由「登记存量豁免」转为零豁免。
- `capability-page-shared-shell` 会重做 `detail.rs` 的标题头；本 spec 对 `detail.rs` 只做依赖注入改造（条目类型不再写进 common 签名），两者拆解时合并排序。

**边界**：

- 不改界面呈现。
- 不动 wire.rs 的内部拆分（单文件职责过载是关注信号，不立卡）。
- 内核只新增读面，不改安装、卸载与两级摘要语义。

## 方案

**拆循环——依赖倒置**：

- `common/widgets/detail.rs` 与 `header.rs` 现在直接 `use crate::catalog::{Entry, Origin}`，把能力域的条目类型烧进共享层签名。改为壳只认一个最小的条目视图（名称、来源、是否内置），由页面侧构造传入；动作回调以标识为参数。
- `common/bug_read.rs`、`common/widgets/task_detail.rs`、`task_detail_data.rs` 直接持有组合根的 `SharedReader` / `ReadDiagSink`。改为 common 定义所需的读接口，`studio_read` 实现它并由壳层注入。

**读面归内核**：

| 现状（forge-ui） | 归位 |
|---|---|
| `studio_read.rs` 两处直查 `project_projects`（forge_dir、worktree_dir） | forge-project 公开按 project_key 取项目落点的读面 |
| `catalog.rs` 的 `skill_installed` 自拼用户级落点路径判 `SKILL.md`，`expert_installed` 另走一份；自定义条目却走 `capabilities::status` 六态 | forge-agents 提供内置条目的状态查询，与自定义条目同一套状态语义 |
| 页面与弹窗内零散的 `std::fs` 读 | 读盘只发生在 `catalog.rs` 与 `studio_read.rs`，其余经它们取数 |

**跨 crate 契约显式化**：安装 emit 的「已备份冲突…到：」「跳过」前缀现在在 `catalog.rs` 复制了一份并与内核逐字一致。常量移到 forge-agents 导出，forge-ui 只引用。

**缓存失效补齐**：`ReadKind` 的失效只接了壳层状态链路，Bug 卡与 Spec 详情卡读一次即缓存到 LRU 驱逐。这两类实体的写径成功后 emit 对应的失效令牌。切项目时一并清里程碑面包屑标签表。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/common/widgets/detail.rs`、`header.rs` | 改 | 去掉对 `crate::catalog` 的依赖，条目视图由页面注入 |
| `crates/forge-ui/src/common/bug_read.rs`、`common/widgets/task_detail.rs`、`task_detail_data.rs` | 改 | 去掉对 `crate::studio_read` 的依赖，读接口在 common 定义 |
| `crates/forge-ui/src/studio_read.rs` | 改 | 实现读接口；两处手写 SQL 改走 forge-project 读面 |
| `crates/forge-ui/src/catalog.rs` | 改 | 删除自持的内置安装探测，改调 forge-agents；emit 前缀改引内核常量 |
| `crates/forge-ui/src/read_cache.rs`、`shell.rs`、`shell_counts.rs` | 改 | Bug / Spec 失效令牌；切项目清面包屑标签表 |
| `crates/forge-project/src/`（项目登记读面） | 改 | 新增按 project_key 取 forge_dir / worktree_dir |
| `crates/forge-agents/src/`（capabilities、install） | 改 | 新增内置条目状态查询；导出 emit 前缀常量 |
| `lints/` | 改 | 新规则：forge-ui 非测试代码禁 SQL 字面量、禁页面内 `std::fs` 直读；受保护文件，改动须用户批准 |

**验证约定**：依赖方向以 ast-grep 规则零命中为证；读面归位用集成测试（临时库）钉住返回值与原手写查询等价；缓存失效用 `TestAppContext` 起壳，写径后重开同一实体断言新状态。

## tiers 交付档位

- `internal-api`：内核新增读面、缓存失效。
- `chore`：依赖倒置、lint、常量迁移。

## Goals 与 AC

### Goal 1 拆模块循环

- `common/widgets/detail.rs` 与 `header.rs` 不再引用 `crate::catalog`。〔chore〕
- `common/bug_read.rs`、`task_detail.rs`、`task_detail_data.rs` 不再引用 `crate::studio_read`。〔chore〕
- 四页与任务详情弹窗在依赖倒置后行为不变，既有走查场景不改断言全绿。〔ui〕

### Goal 2 读面归内核

- forge-project 公开按 project_key 取 forge_dir 与 worktree_dir 的读面，`studio_read.rs` 不再手写 SQL。〔internal-api〕
- 内置技能与专家的安装状态由 forge-agents 查询，`catalog.rs` 删除 `skill_installed`、`expert_installed` 及配套路径助手。〔internal-api〕
- 内置条目与自定义条目的安装状态用同一套状态枚举。〔internal-api〕
- 新增 lint：forge-ui 非测试代码不出现 SQL 字符串字面量。〔chore〕
- 新增 lint：forge-ui 的 `std::fs` 读只出现在 `catalog.rs` 与 `studio_read.rs`。〔chore〕

### Goal 3 跨 crate 契约显式化

- 安装 emit 的备份与跳过前缀常量由 forge-agents 导出，forge-ui 只引用不定义。〔internal-api〕
- 内核改 emit 文案时 forge-ui 有测试会红。〔function〕

### Goal 4 缓存失效

- Bug 状态写径成功后重开同一 Bug 卡显示新状态。〔internal-api〕
- Spec 流转写径成功后重开同一 Spec 详情卡显示新状态。〔internal-api〕
- 切项目后里程碑面包屑标签表为空。〔chore〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`（§5 写后读新、切项目重置）；页面布局以 `.forge/specs/forge-studio/design/ui-design.md` 为正本。
