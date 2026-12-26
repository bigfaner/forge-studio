# forge-ui 分层与读径收口：拆模块循环、读面归内核、跨 crate 契约与缓存失效

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> A["共享层不依赖业务层<br/>common 零豁免禁引 catalog / studio_read"]
  U --> K["读面归拥有方<br/>UI 不手写 SQL、不自持安装探测、只读连接取路径"]
  U --> C["跨 crate 契约显式<br/>emit 前缀由内核导出"]
  U --> F["写后读新<br/>流转 / 结算后重开同一实体看到新状态"]
```

**根本需求界定**：作为 `studio-v5-ui-overhaul` **Wave 2b（紧随 `bug-paydown-6` 之后执行）**，彻底消除 `forge-ui` 中「共享层反向依赖业务层」「本该在内核的读面散落 UI」「UI 与内核靠字面量契约衔接」三类结构缝，清零 Wave 1 登记的 `common/` 禁引 `catalog` / `studio_read` 存量豁免，并用新 ast-grep 规则机械锁死。

**意图**：`refactor`。行为与画面保持不变，只改依赖方向、读面归属与缓存失效闭环。

**前置与衔接**：

- **同波前置**：须在 **Wave 2a `bug-paydown-6`**（已清零 `pages/project/config.rs` 的 `std::fs` 直读）完成后执行，保证本批新增「`std::fs` 读只限 `catalog.rs` 与 `studio_read.rs`」lint 一次全绿。
- **Wave 1 前置**：`bug-paydown-5` Goal 5 已先落 `common/` 禁引 `crate::catalog` / `crate::studio_read` 规则（带存量豁免）；本批消除循环依赖后将该规则豁免清零。
- **Wave 4 衔接**：`capability-page-shared-shell` 将重做技能/专家详情头；本批对 `detail.rs` / `header.rs` 仅做依赖倒置解耦。

**边界**：

- 不改界面呈现（零视觉变更，不引入新走查截图负担）。
- 不动 `wire.rs` 内部拆分。
- 内核只新增读面与导出常量，不改安装、卸载与两级摘要写入语义。

## 方案

### 1. 拆循环——依赖倒置

- `common/widgets/detail.rs` 与 `header.rs` 去掉 `use crate::catalog::{Entry, Origin}`，改为只认 `common` 自持的最小借用视图（名称、来源、是否内置）与名称切片入参。
- `common/bug_read.rs`、`common/widgets/task_detail.rs`、`task_detail_data.rs` 去掉对 `crate::studio_read` 的引用，在 `common` 定义窄读 trait，由 `studio_read.rs` 实现并由壳层注入；清零 `common/` 禁引 `catalog` 与 `studio_read` 规则的全部存量豁免。

### 2. 读面归内核（遵守 `external_exclusive` 与 `forge-agent-single-source`）

- **项目落点读面**：底层 `project_paths(conn, project_key)` 归 `forge-project` 并在 `forge-project/src/lib.rs` 根导出（守 `forge-ui-no-kernel-internal-path`）；同时经 `forge-dispatch::studio_read::StudioReader` 暴露只读方法（`forge-ui` 禁引 `rusqlite`，通过 `SqliteStudioReader` 只读连接池消费，彻底消除 `studio_read.rs` 手写 SQL 与点击期 `open_forge_db` 可写连接）。
- **内置条目状态读面**：在 `forge-agents::capabilities`（或以 `Agent` 为首参的公开函数，守 `forge-agent-single-source` 子规则 g）提供内置技能与专家的两级安装状态查询，与自定义条目共用同一套状态枚举；删除 `catalog.rs` 自持的 `skill_installed`、`expert_installed` 及路径拼接助手。
- **机械门禁**：新增两条 ast-grep 规则——① `forge-ui` 非测试源码禁出现 SQL 字符串字面量；② `forge-ui` 非测试源码的 `std::fs` 读只允许出现在 `catalog.rs` 与 `studio_read.rs`。

### 3. 跨 crate 契约显式化与缓存失效补齐

- 安装 emit 的「已备份冲突…到：」「跳过」前缀常量由 `forge-agents` 根导出，`catalog.rs` 只引用不复制，并以跨 crate 集成测试钉住。
- `ReadKind` 增补 Bug 卡与 Spec 详情卡的写后失效令牌（写径成功后重开同一实体即见新状态）；切换项目时清空 `Studio.milestone_crumb_labels`（若 Wave 2a 已接 `jump_for_toast` 清理，本处统一收口到 `switch_project` 主路径并补 `TestAppContext` 断言）。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/common/widgets/{detail,header,task_detail,task_detail_data}.rs`、`common/bug_read.rs` | 改 | 依赖倒置解除对 `crate::catalog` 与 `crate::studio_read` 的全部引用 |
| `crates/forge-project/src/{projects,lib}.rs`、`crates/forge-dispatch/src/studio_read/{mod,types}.rs`、`crates/forge-ui/src/studio_read.rs` | 改 | `forge-project` 根导出 `project_paths`，`StudioReader` 暴露只读查询，`studio_read.rs` 实现 `common` 读 trait 并删除手写 SQL |
| `crates/forge-agents/src/{capabilities/mod,install/mod,lib}.rs`、`crates/forge-ui/src/catalog.rs` | 改 | 内置条目状态查询归 `forge-agents`（与自定义同枚举），导出 emit 前缀常量；`catalog.rs` 删除自持探测与重复前缀 |
| `crates/forge-ui/src/{read_cache,shell,shell_counts}.rs` | 改 | Bug / Spec 详情缓存写后失效令牌；`switch_project` 清空里程碑面包屑标签表 |
| `lints/rules/`、`lints/rule-tests/` | 改 | 清零 `common/` 禁引 `catalog`/`studio_read` 豁免；新增 `forge-ui` 禁 SQL 字面量与禁页面 `std::fs` 直读规则（用户已批准改动 `lints/`） |

## tiers 交付档位

- `internal-api`：内核与 `StudioReader` 新增读面、内置状态查询归核、跨 crate 常量契约、写后缓存失效与切项目清态。
- `chore`：`common/` 依赖倒置去循环、清零豁免与新增两条 ast-grep 守卫。

## Goals 与 AC

### Goal 1 拆模块循环并清零豁免

- `common/widgets/detail.rs` 与 `header.rs` 不再引用 `crate::catalog`。〔chore〕
- `common/bug_read.rs`、`task_detail.rs`、`task_detail_data.rs` 不再引用 `crate::studio_read`，`common/` 禁引 `catalog` 与 `studio_read` 规则存量豁免清零。〔chore〕
- 依赖倒置后既有页面与任务详情弹窗集成测试全绿且零行为退化。〔chore〕

### Goal 2 读面归内核与读写门禁

- `forge-project` 根导出按 `project_key` 取 `forge_dir` / `worktree_dir` 的读面并经 `StudioReader` 只读暴露，`studio_read.rs` 不再手写 SQL。〔internal-api〕
- 内置技能与专家的安装状态由 `forge-agents` 查询并与自定义条目共用同一套状态枚举，`catalog.rs` 删除 `skill_installed`、`expert_installed` 及配套路径助手。〔internal-api〕
- 新增 ast-grep：`forge-ui` 非测试源码不出现 SQL 字符串字面量（正反例测试覆盖）。〔chore〕
- 新增 ast-grep：`forge-ui` 非测试源码的 `std::fs` 读只出现在 `catalog.rs` 与 `studio_read.rs`（正反例测试覆盖）。〔chore〕

### Goal 3 跨 crate 契约显式化

- 安装 emit 的备份与跳过前缀常量由 `forge-agents` 根导出，`forge-ui` 只引用不重复定义。〔internal-api〕
- 跨 crate 集成测试钉住 `forge-agents` emit 输出与 `catalog` 解析契约一致。〔internal-api〕

### Goal 4 写后缓存失效

- Bug 状态写径成功后重开同一 Bug 详情显示新状态。〔internal-api〕
- Spec 流转写径成功后重开同一 Spec 详情显示新状态。〔internal-api〕
- `TestAppContext` 验证切换项目后 `Studio` 里程碑面包屑标签表已清空。〔internal-api〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`（§5 写后读新、切项目重置）。
