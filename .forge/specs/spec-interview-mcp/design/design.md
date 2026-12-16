# 设计：spec-interview-mcp

> 对应 Spec：[spec.md](../spec.md)，6 个目标、195 条判据。档位：public-api、internal-api、function、chore，无界面。
> 本文汇总三份专家产出，只引用、不另起设计：
> 结构与边界见 [architecture.md](architecture.md)，MCP 契约与命令行用法见 [api-usage.md](api-usage.md)，测试见 [test-strategy.md](test-strategy.md)。

## 1. 总体结构

```mermaid
flowchart LR
    subgraph cli["forge-cli（二进制）"]
        main["子命令装配"]
        inst["install<br/>技能 · 托管块 · 专家 · MCP 登记"]
        assets["assets/<br/>方法文本与专家档案"]
    end
    subgraph mcp["forge-mcp（库）"]
        srv["stdio 服务"]
        gate["策略门<br/>人专边 · 理由边"]
        tools["20 个工具 · 回执 · 错误映射"]
    end
    subgraph spec["forge-spec（库）"]
        svc["服务<br/>规格 · 路线图 · 里程碑 · 恢复现场"]
        mach["四台状态机边表 · 迁移语句"]
    end
    subgraph infra["forge-infra（库）"]
        keys["forge 根 · 目录键 · 项目键"]
        sm["状态机引擎 · 档位词表"]
        ports["测试缝"]
    end
    subgraph db["forge-db（库）"]
        open["开库 · 迁移 · 指纹 · 事务"]
    end
    cc["Claude Code"] <-->|stdio| srv
    main --> srv
    srv --> gate --> svc
    svc --> open
    mach --> sm
    tools --> keys
    inst --> keys
    open --> store[("forge.db 与 .forge/specs/")]
    dsh["dsh"] --- store
```

- 五个 crate，依赖单向：forge-cli → forge-mcp → forge-spec → forge-infra → forge-db，forge-spec 另直接依赖 forge-db。
- **forge-db 只有数据库**；**forge-infra 是跨域基础设施**，内部按子模块分目录，用 Cargo feature 分成 `paths` 与 `machine` 两组，测试缝 `ports` 不挂 feature 作共同底座。
- 三条边界由 Cargo 依赖闭包机械守住：forge-db 不依赖 forge-infra，forge-mcp 不依赖 forge-cli，forge-infra 的公开接口不含规格字样。
- 人专边与理由边的拦截是 MCP 协议特有的包装，放在 forge-mcp 的策略门；forge-spec 的核心服务不拦操作者，界面节点可直接复用。

细节：[architecture.md](architecture.md) 第 1 到 7 节；技术选型见本文第 6 节。

## 2. 逐目标的设计落点

### 目标 1：基座

| 判据面 | 设计落点 | 怎么验 |
|---|---|---|
| 开库、四种打开期判定、迁移与备份 | `open.rs`，每种判定一个函数 | 真实 SQLite 临时库，四分支各改写版本表后开库 |
| 迁移指纹 | `digest.rs`；语句文本在 forge-spec 的 `migrations.rs` | 三版指纹固化期望值，契约测试比对 |
| forge 根四级发现 | forge-infra 的 `forge_home`，经环境探针 | 假探针按级命中驱动 |
| 目录键九键 | forge-infra 的 `forge_dirs`，纯函数解析 | 键集合与解析顺序断言 |
| 项目键三形态与大小写变体 | forge-infra 的 `project_key`，git 调用经命令执行器 | 路径样本集表驱动，porcelain 输出固化 |
| 状态机引擎、档位词表 | forge-infra 的 `status_machine`、`tiers` | 单测，对照 dsh 词表快照 |
| 本机真实库只读核对 | 手工点名才跑的测试 | 交付前跑一次，留证 |

### 目标 2：规格内核

| 判据面 | 设计落点 | 怎么验 |
|---|---|---|
| 创建、更新、整体替换、查询、列表 | `specs.rs` 与 `repos.rs`，单事务写族 | 真实临时库，零落库断言查表计数 |
| 流转与三条隐含联动 | `specs.rs`、`objective_lifecycle.rs` | 每条隐含流转单独场景，另一连接看不到中间态 |
| 四台边表逐边一致 | `machines.rs` | 对照参照边表转写的期望边集 |

### 目标 3：MCP 服务与工具面

| 判据面 | 设计落点 | 怎么验 |
|---|---|---|
| 20 个工具的名字、参数、回执 | `tools/` 下按类分文件，一张注册表 | 进程内传输取 `tools/list`，schema 快照逐工具比对 |
| 人专边拒绝、理由边 | forge-mcp 的策略门 | 每条边断言结构化错误码 |
| 回执末尾的阶段与下一步 | forge-mcp 的 `render`，阶段取服务返回的终态快照 | 用批准连跳场景断言 |
| `restore_context` | forge-spec 的 `restore.rs` 装配，最近 10 条流转 | 先造数据再调用，断言各块 |
| stdio 真装配 | forge-mcp 的 `server` | 起真实子进程，喂 JSON-RPC |

工具层全在 forge-mcp 的 `tools/` 下，按类分文件，一张注册表。参数与 dsh 的一致有一处例外：`transition_spec` 不暴露 `user_granted`。逐工具契约见 [api-usage.md](api-usage.md) 第 2、3 节。

### 目标 4：安装与卸载

`install/` 在 forge-cli 下，按写入对象分文件：托管块、专家、`.mcp.json`、MCP 登记。文件归属靠标记判断——托管块首尾标记带版本号 `v0`，专家文件尾标记；无标记的同名文件不覆盖，标记之外的内容不动。

MCP 服务以 `forge` 为名登记，用户级经 `claude mcp add`，项目级写 `.mcp.json` 的本服务键。用法、退出码、写到哪些文件见 [api-usage.md](api-usage.md) 第 5 节。

验证：以临时目录为 HOME 根做进程内测试，覆盖首次、重复、标记不成对、手工改动、合并与同名跳过、卸载复原；真机只留安装闭环三条。

### 目标 5：专家分发

六份专家的工具白名单按 Spec 3.8 的表映射，正文照搬，比对基准是随仓库固化的 dsh 档案快照经同一变换后的文本。验证全部在单元层，真机只验按名委派 `design-reviewer` 一次。

### 目标 6：方法文本与真机走通

`assets/grilling.md` 与 `assets/tenets.md` 经编译内嵌。内容判据分两类：机械可判的（含不含某行、工具名）用测试断言；结构性的由人对照正本核对。真机链路与证据留存见 [test-strategy.md](test-strategy.md) 第 8 节。

## 3. 测试分层

| 层 | 判据数 | 在哪跑 |
|---|---|---|
| function | 70 | `cargo test`，全用替身 |
| internal-api | 106 | `cargo test`，真实 SQLite 加替身 |
| public-api | 15 | 手工真机取证；其中本机真实库两条做成默认跳过的测试 |
| chore | 4 | 质量门 `cargo gate`：含 `cargo build` 与 `cargo test`，外加格式、lint、文档、依赖与结构契约各道 |

逐条落位、fixture 清单、替身装配见 [test-strategy.md](test-strategy.md) 第 2 到 7 节；fixture 按使用方放在各自 crate 的 `tests/fixture/`。先要把 dsh 侧的测试转写为契约测试再写实现，优先级清单在其第 9 节。

## 4. 设计期裁决

Spec 没写到、设计时补定的 15 项，全部经用户裁定：

| 事项 | 结论 |
|---|---|
| spec 域迁移语句放哪 | forge-spec |
| 人专边拒绝的错误码 | 新码 `ERR_SPEC_HUMAN_ONLY_EDGE` |
| `transition_spec` 的 `user_granted` | 不暴露，Spec 判据已写明例外 |
| forge 根在 `forge_dirs` 回执里怎么给 | 不加字段，由 `forge.home` 那一行给出 |
| 备份文件日期口径 | UTC |
| 入参结构错误的错误码 | `ERR_TOOL_ARGS_INVALID` |
| crate 划分 | 五个：forge-db 只有数据库，forge-infra 是跨域基础设施，forge-mcp 是协议适配 |
| `restore_context` 流转条数 | 最近 10 条 |
| `claude mcp add` 的命令形态 | `<exe 绝对路径> mcp`，带空格路径以真机为准 |
| MCP 服务注册名 | `forge` |
| 真机安装改动真实 `~/.claude` | 接受，先备份后比对复原 |
| 模型依赖判据的证据 | 会话导出加人工确认 |
| 本机真实库核对怎么跑 | 默认跳过、手工点名的测试 |
| 真机测试多久跑 | 不进 CI、不定时，交付前一次 |
| 格式与 lint | 加进质量门 |

## 5. 与后续节点的接缝

预留三样：服务层按操作者参数化，界面可直接调；工具注册表与目录键注册表按键追加；托管块标记带版本号。不预留任务、bug 的表结构与工具，也不预留能力包的版本与对账。逐项见 [architecture.md](architecture.md) 第 9 节。

## 6. 技术选型

| 项 | 选择 |
|---|---|
| 工具链 | Rust stable 1.100.1，edition 2024，`rust-toolchain.toml` 钉住；只做 Windows |
| 数据库 | `rusqlite` 0.44，只开 `bundled` |
| MCP | `rmcp` 3.13，默认特性加 `transport-io`；拉起子进程的特性只进开发依赖 |
| 异步接同步 | 进程内单连接放互斥锁，每次调用交给 Tokio 的阻塞线程池 |
| 命令行 | `clap` 4.6 |
| 时间 | `chrono` 0.4 |
| 错误 | `thiserror` 2，不引 `anyhow` |
| 日志 | 不引框架，标准错误每事件一行 |
| 测试 | 自带 `#[test]`，`tempfile` 3 |
| 版本策略 | 提交 `Cargo.lock`；`rmcp` 与 `rusqlite` 的升级各按一次迁移对待 |

连接共享的形态、一次调用的路径、工具定义与 schema 一致性的保证、各 crate 的依赖清单见 [architecture.md](architecture.md) 第 8 节。
