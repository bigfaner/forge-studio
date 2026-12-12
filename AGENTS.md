# AGENTS.md

本项目是 Forge Studio：以项目为单位管理产物、事件驱动调度的任务中心，用 Rust 实现，不依赖 agent 宿主。规格见 [`.forge/specs/forge-studio/spec.md`](.forge/specs/forge-studio/spec.md)，路线图见路线图 `forge-studio`（14 个节点，其中「规格 MCP 与访谈能力」是提前交付的切片，规格见 `.forge/specs/spec-interview-mcp/spec.md`），界面设计见 [`.forge/specs/forge-studio/design/ui-design.md`](.forge/specs/forge-studio/design/ui-design.md)（已裁决：一级导航四项，待人、运行与执行过程都收在「进行中」页）。写界面前先读它。

使用场景：用户在任意 agent 的对话里探索规格、拆解任务、执行任务；Forge Studio 以项目为单位管理规格、任务、worktree 等产物。由此三条原则贯穿所有实现：对话是一次性的，状态在应用里；应用是唯一权威；项目是单位。没有协调者，agent 之间靠数据衔接。dsh 用自带的 forge 插件、其它 agent 用 Forge Studio 的 MCP 工具，读写同一份存储。

## 参照仓库

本项目的内核按 dsh-forge 的 TypeScript 实现重写，界面建在 GPUI Kit 之上。两个仓库都只读，不改动它们的代码。

| 仓库 | 本地路径 | 分支 | 远端 |
|---|---|---|---|
| dsh-forge | `Z:\project\dsh\dsh-forge` | `main` | `git@github.com:bigfaner/dsh-forge.git` |
| gpui-kit | `Z:\project\github\gpui-kit` | `main` | `git@github.com:bigfaner/gpui-kit.git` |

### dsh-forge：数据格式与内核行为的正本

- **Forge 插件不在 `main` 上**。五个插件（spec、task-loop、knowledge、project、expert-squad）与 `lib/` 的 9 个包只在 `plugins` 分支的 worktree 里：`Z:\project\dsh\dsh-forge\.forge\worktrees\plugins`。主仓的 `plugins/` 只有 `input-history`，`lib/` 只有 4 个包。
- **这条分支在持续变动，且领先远端数十个未推送提交**。引用它时必须带上提交号。spec 钉住的参照提交是 `91a4736d`，查询某个事实时先确认该提交下的代码。
- **先查功能地图，再读源码**。`.forge/spikes/dsh-forge-function-map/README.md` 是总图，按领域归簇并标明去向（核心、混合、宿主绑定、资产、界面）；同目录七份明细按插件与 lib 列出每个功能点的依赖与 `文件:行号` 依据。地图按 `91a4736d` 盘点，不入 git。
- **真实库**在 forge 根 `Z:\dsh_desktop_data\harness\forge\db\forge\forge.db`，WAL 模式，被运行中的 dsh 持有。只读打开，不写入。
- 需要查的事实：表结构与迁移链（各域的 `schema_meta` 版本）、状态机的合法边、台账字段、目录落点。

### Super-agent：调度与无人值守的参照

- Forge Studio 的调度借鉴 DeepSeek Harness 团队的 Super-agent 设计：事件驱动加效果队列，不跑循环；看板按工单阶段表分组。梳理见 `.forge/spikes/dsh-forge-function-map/task-center-model.md` 的 6.3 节。
- 原型的文档、提示词、技能与文章全文有本地副本：`.forge/spikes/superagent-reference/`，读法见其中的 `README.md`，提交号见 `SOURCE.txt`。它是研究原型，不是正式产品。

### gpui-kit：界面 API 的正本

- 本地版本号与项目所用的 crate `gpui-kit 0.13.0` 一致，锁定的 GPUI 是 `gpui-pre 0.3.16`。
- **写界面代码前先在这里查真实签名**，不凭记忆、不按网页文档或旧版 GPUI 类推。官网文档与实际 crate 有出入，本地源码与 `examples/` 目录为准。
- 常用位置：组件实现在 `crates/component/src/`，行为层在 `crates/base/src/`，可运行的样例在 `examples/`（`dock`、`fps_monitor`、`markdown`、`table_in_scrollable` 等）。

## 开发环境

- Rust 工具链在 `D:\software\rust`（`RUSTUP_HOME`、`CARGO_HOME`），stable 1.100.1，`x86_64-pc-windows-msvc`。
- 链接器用本机的 VS 2022 BuildTools（MSVC 14.44）与 Windows SDK 10.0.26100。
- crates 走 rsproxy.cn 镜像（`D:\software\rust\cargo\config.toml`）；官方源在本机下载会停滞。
- 当前会话若没继承到用户环境变量，命令前先设：

  ```powershell
  $env:RUSTUP_HOME='D:\software\rust\rustup'; $env:CARGO_HOME='D:\software\rust\cargo'; $env:Path="D:\software\rust\cargo\bin;$env:Path"
  ```

## 已知约束

来自 [界面栈 spike](.forge/spikes/gpui-windows/README.md)，实现时遵守：

- **中文字体用本地化族名**。中文系统上 GPUI 只认「宋体」「黑体」等名字，`SimSun` 这类英文名解析不到。指定中文字体用 `Microsoft YaHei UI`，或内置字体并用文件内的族名。
- **性能取证与界面走查一律用 release 构建**。debug 构建的帧耗时高一个数量级，读数没有参考价值。
- `gpui-kit` 与 GPUI 的版本精确锁定，升级按一次迁移对待。

## 提交纪律

- 按逻辑单元分批提交，只 `add` 指名路径。
- `.forge/spikes/`、`.forge/probes/`、`.forge/tmp/` 与 `target/` 不入 git。

## 代码规范与 lint

改代码前跑下面四条，全绿再提交：

```text
cargo run -p forge-lints
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

规则分三层，能交给工具的不写文字，能机械判定的不靠评审：

| 规则 | 由什么守 |
|---|---|
| crate 依赖方向、外部库归属（`rmcp`、`rusqlite`、`tokio`、`clap` 各只能出现在哪些 crate）、每个 crate 都登记并继承工作区 lint | `lints/src/lib.rs` 的 `internal_allowed` 与 `external_forbidden` |
| `forge-infra` 不引用规格域、`forge-db` 只有数据库、`forge-mcp` 标准输出只有协议帧、错误码名全大写、注释不写任务号与文件行号 | `lints/src/lib.rs` 的 `source_rule_hits` |
| 编译警告、惯用写法、禁 `unsafe`、禁 `unwrap` 与 `panic` | 根 `Cargo.toml` 的 `[workspace.lints]`，由 clippy 判 |
| 格式 | `cargo fmt --check` |

lint 用 Rust 写、只依赖标准库，规则与说明见 `lints/README.md`。新增 crate 时先在 `internal_allowed` 登记它的依赖边界，没登记的 crate 会被判失败。新增规则时同时在 `lints/tests/self_test.rs` 里加「该报的能报、不该报的不报」的用例。

以下几条无法机械判定，靠评审：

- 错误按码判断，不按 message 文案判断。
- 写事务要短，事务内不做慢操作。
- 测试替身只经构造参数注入，正式路径不读任何测试配置。
