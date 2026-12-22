# 参照与技术选型

> 本文收参照仓库的用法与技术选型，供按需查阅。长期有效的约束在仓库根 `AGENTS.md`。

## 参照仓库

内核按 dsh-forge 的 TypeScript 实现重写，界面建在 GPUI Kit 之上。参照仓库均只读、不改动代码。

| 仓库 | 分支 | 远端 |
|---|---|---|
| dsh-forge | `plugins`（同名 worktree） | `git@github.com:bigfaner/dsh-forge.git` |
| gpui-kit | `main` | `git@github.com:bigfaner/gpui-kit.git` |

### dsh-forge：数据格式与内核行为的正本

- **参照分支为 `plugins`**：五个 Forge 插件（spec、task-loop、knowledge、project、expert-squad）与 `lib/` 的 9 个包均在此分支。主检出 `main` 分支仅含 `input-history` 与 4 个 `lib/` 包，不作为参照。
- **钉住的参照提交为 `91a4736d`**：该分支持续变动且领先远端，核查事实须先确认该提交下的代码。
- **先查功能地图再读源码**：`.forge/spikes/dsh-forge-function-map/README.md` 与同目录明细按 `91a4736d` 盘点功能归簇与 `文件:行号` 依据。
- **真实共库的重点核查项**：表结构、各域 `schema_meta` 迁移链与迁移指纹、状态机合法边、台账字段与目录落点。
- **迁入本仓的 dsh 档案快照**：专家档案在 `crates/forge-cli/tests/fixture/experts-dsh/`，是能力分发做逐字节比对的基准。

### Super-agent：调度与无人值守的参照

- 调度模型借鉴 Super-agent：事件驱动加效果队列，不跑循环；看板按工单阶段表分组。梳理见 `.forge/spikes/dsh-forge-function-map/task-center-model.md` 第 6.3 节。
- 本地只读副本在 `.forge/spikes/superagent-reference/`，读法见其 `README.md`，提交号见 `SOURCE.txt`。属研究原型，非正式产品。

### gpui-kit：界面 API 的正本

- 组件在 `crates/component/src/`，行为层在 `crates/base/src/`，样例在 `examples/`。
- 官方组件指南：<https://gpui-kit.com/zh-CN/component>（按组件查用法、属性与示例；写 forge-ui 界面前先查此处，与源码冲突时以源码为准）。
- 可行性结论见 `.forge/spikes/gpui-windows/README.md`：中文渲染、十万行表格、停靠布局三项可行；字体族名用本地化名；性能只认 release 构建。
- 版本：钉 `gpui-kit = "=1.0.0"`（官方 GPUI 0.3.0 后端）；本地参照仓库 origin 为上游镜像。
- `h_flex()` 自带 `items_center()`（`crates/base/src/styled.rs`）：行容器里放列必须显式 `self_stretch`，否则列高收缩为内容高并被垂直居中。
- `deny.toml` 的许可证 allow 因其传递依赖多出 7 项（0BSD、BSD-2/3-Clause、BSL-1.0、CC0-1.0、ISC、MPL-2.0：tiny-skia、rustls、notify、dwrote 等），2026-12-17 经用户批准保留整类 allow。

## 技术选型

- **语言与工具链**：Rust，版本由仓库根 `rust-toolchain.toml` 锁定，支持 Windows、macOS、Linux。
- **内核**：全部用 Rust 重写，只复用 dsh-forge 的数据格式，不复用代码。
- **界面**：GPUI 加 GPUI Kit，版本精确锁定，升级按一次独立迁移对待。
- **存储**：SQLite，库文件与目录布局沿用 dsh 的规范，与 dsh 共用同一份库。
- **对外接口**：MCP（stdio 传输），工具名与参数同 dsh 的内置工具。
- **crate 划分**：forge-db 只有数据库；forge-infra 是跨域机制；各领域内核一个 crate（forge-spec、forge-task、forge-dispatch）；forge-mcp 是协议适配；forge-cli 是二进制入口与安装。
- **依赖方向**：forge-cli → forge-mcp → 领域内核 → forge-infra → forge-db，单向不回环。

具体依赖版本与选型理由见 `.forge/specs/spec-interview-mcp/design/architecture.md` 的「技术选型」一节。

## 各 spec 的设计文档

每个交付过的 spec 在 `.forge/specs/<slug>/design/` 下放设计文档，常见四份：`architecture.md`（架构与技术选型）、`design.md`（方案）、`api-usage.md`（所用接口的真实用法）、`test-strategy.md`（测试策略）。写相关代码前先读对应 spec 的这几份。

| spec | 设计文档 |
|---|---|
| `spec-interview-mcp` | `architecture.md`、`design.md`、`api-usage.md`、`test-strategy.md` |
| `task-kernel` | `design.md`、`api-usage.md`、`test-strategy.md` |
| `task-dispatch` | `design.md`、`api-usage.md`、`test-strategy.md` |
