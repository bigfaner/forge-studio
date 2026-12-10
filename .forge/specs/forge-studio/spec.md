# Forge Studio：不依赖 agent 宿主的独立桌面应用

> 目标仓库：`Z:\project\dsh\forge-studio`。
> 参照实现：dsh-forge 的 `plugins` 分支 worktree，钉在提交 `7c010dd6`；主仓 `main` 上没有这些插件。

## 1. 用户旅程

```mermaid
flowchart LR
    human["使用者"]
    gui["Forge Studio<br/>Rust 桌面应用"]
    data[("项目 .forge/ 目录<br/>+ forge 根下的库")]
    agent["Antigravity 等 agent"]
    dsh["dsh 的 forge 插件"]
    human -->|"管理规格、任务、bug<br/>做人专流转"| gui
    agent -->|"经 MCP 查询与写入<br/>提交复核报告"| gui
    gui --> data
    dsh -.->|"分时使用同一项目"| data
```

- 使用者不安装、不运行任何 agent 宿主，也能完整管理规格、任务卡与 bug 台账。
- 需要 agent 时，agent 经 MCP 接入；没有 agent 不影响任何人工功能。
- 同一个项目可以轮流用 Forge Studio 与 dsh 的 forge 打开。

## 2. 根本需求界定

**需求**：把 Forge 的交付流水线从 dsh 插件形态中独立出来，做成一个体积轻、零 Node 依赖的本地应用。

**意图**：new-feature。现有内核是 TypeScript 且与 dsh 深度绑定，目标形态下不可装载，因此是新建而非重构。

**不做的事**：

- 不迁移派发执行：不起会话、不喂提示词、不催进度。这部分每个 agent 自己做。
- 不迁移 Web UI。
- 不迁移 worktree 与会话的绑定。
- 不改动 dsh-forge 仓库的任何代码。
- 不做命令行入口。
- 批一不支持多个执行者并行，同一时刻只有一个执行者干活。并行所需的 worktree 隔离在批三到位后再开。
- 不改动 dsh-forge 仓库的任何代码。

## 3. 方案

### 3.1 组成

```mermaid
flowchart TB
    subgraph app["Forge Studio（单个 Rust 应用）"]
        ui["界面层<br/>GPUI + GPUI Kit"]
        core["内核<br/>台账 / 状态机 / 调度规则 / 规格 / 知识库"]
        mcp["MCP 服务<br/>本机端点 + 无界面模式"]
        ui --> core
        mcp --> core
    end
    core --> db[("SQLite 库 + 目录")]
    pack["资产包生成器<br/>技能 / 专家 / 工具适配表"] --> agentdef["Antigravity 资产"]
```

- **单进程持有数据**：任何时刻只有一个进程写库。GUI 运行时内置本机 MCP 服务；GUI 未开时可用无界面模式单独提供 MCP。
- **占用靠显式机制**：库是 WAL 模式，多个连接可以同时打开，文件级排斥不足以判定占用。启动时先取得占用标记，取不到即进入只读或拒绝打开。
- **内核全部 Rust**：状态机、任务卡、规格、bug 台账按现有 TS 实现重写，不复用其代码，只复用数据格式。
- **调度决策归内核，执行归 agent**：内核回答「下一个该做什么」「能不能领」「受阻了怎么办」，agent 只负责执行。规则只写一次，接入任何 agent 行为一致。
- **数据库结构正本**：dsh-forge 的迁移链。Rust 侧实现同一版本，两侧跑同一套契约样本防漂移。

### 3.2 权限面

| 操作 | GUI | MCP |
|---|---|---|
| 查询规格、任务、bug | 可以 | 可以 |
| 建卡、改卡、合法边内的状态流转 | 可以 | 可以 |
| 提交复核报告 | 可以 | 可以 |
| 查询下一个可领取的任务，以声明的工具键领取 | 不适用 | 可以 |
| 人专流转：验收完成、废弃、恢复 | 可以 | 禁用 |
| 复核通过后的确认 | 可以 | 禁用 |

### 3.3 技能与专家资产

```mermaid
flowchart LR
    stub["装入 agent 技能目录的短桩<br/>只含触发条件与取正文方式"]
    app["应用内的技能正本<br/>随应用版本发布"]
    stub -->|"按主题读取"| app
```

- **技能用短桩加应用内正本**：装进 agent 的是很短的技能文件，正文由应用按主题提供，可按子文档单独读取。正文只存在于应用里，不随安装副本漂移。
- **专家档案生成完整文件**：它要作为系统提示词被宿主加载，无法走短桩。
- 专家的工具白名单使用抽象工具键（读写文件、执行命令、派发子代理、Forge 工具），由适配表渲染成目标 agent 的真实工具名。
- Forge 工具统一对应 MCP 工具名，对所有 agent 同名。
- 首批只适配 Antigravity。

### 3.4 交付档位

`ui`（界面走查）、`public-api`（MCP 契约）、`internal-api`（数据层）、`chore`（工具链与打包）；批二的知识检索另加 `function`。

## 4. 改动范围（事实）

### 4.1 现有代码的可搬性

五个插件 host 侧非测试 TS 行数，按是否 import 官方包划分：

| 域 | 不依赖 dsh（需重写为 Rust） | 绑定 dsh（不迁） |
|---|---|---|
| spec | domain 4404 + db 1646 | tools 3638、assembly 1817、入口 1461 |
| task-loop | domain 8627 + dispatch-core 3459 + notify 1125 + db 862 + triage 861 + events 309 | tools 4898、loop 7522、assembly 2953、spawn 1534、schedule 1406、入口 1464、progress 418 |
| knowledge | service 5516 + storage 2491 | tools 1706、assembly 537、入口 1037 |
| project | bugs 1506 + projects 1585 + dirs 1241 + db 1071 + worktrees 3252（部分） | tools 1748、assembly 2068、入口 989 |
| expert-squad | 约 500 | 约 4200 |

- 需重写的逻辑约 **3.8 万行**；绑定 dsh 不迁的约 **4 万行**；Web UI 全部不迁。
- `lib/` 九个包运行时零外部依赖。对官方包的类型导入在非测试源码里有 2 处（均在 `lib-api`）；`lib-ui` 另有 2 处从 cordis 导入类型，该包属界面、不迁。

### 4.2 数据落点

| 内容 | 位置 |
|---|---|
| 规格文档、提案、工作区临时区 | 项目根 `.forge/` 下 |
| 库文件 | forge 根下 `db/forge/forge.db` |
| 用户层专家 | forge 根下 `experts/`（按需创建，当前机器上尚不存在） |
| 运行时产物 | forge 根下 `projects/<项目名>@<哈希>/` |
| 全局知识库 | forge 根下 `knowledge/global/` |
| 项目知识库 | 项目根 `.knowledge/` |

本机 forge 根为 `Z:\dsh_desktop_data\harness\forge`。应用需同时配置项目根与 forge 根。

### 4.3 真实库的结构事实

以下取自本机真实库文件的只读查询，是数据层重写量的依据。

- **引擎与日志模式**：dsh 侧用 Node 内置的 `node:sqlite`（`DatabaseSync`），库为 WAL 模式，库旁带 `-wal`、`-shm` 文件。
- **规模**：34 张表、10 个触发器、25 个索引。源码里约 103 条建表语句含迁移用的临时表，不代表重写量。
- **版本锚**：`PRAGMA user_version` 为 0，无人使用。版本记在 `schema_meta` 表，每个域一行一版。
- **各域已应用的最高版本**（参照提交 `7c010dd6`）：

| 域 | 最高版本 |
|---|---|
| knowledge | 7 |
| spec | 3 |
| task-loop | 4 |
| project | 2 |

### 4.4 界面栈核实结论

**GPUI**（[官方 README](https://raw.githubusercontent.com/zed-industries/gpui/main/README.md)）

- 原生支持 Windows，渲染走 DirectX 11，Apache-2.0。
- 1.0 之前，发布可能带破坏性 API 变更。
- 不承诺最低 Rust 版本，始终跟最新稳定版。

**GPUI Kit**（[官方 README](https://raw.githubusercontent.com/longbridge/gpui-component/main/README.md)，Longbridge，[v0.13.0](https://github.com/longbridge/gpui-kit/releases/tag/v0.13.0)）

- 建在 GPUI 之上的应用框架：数据表格（虚拟滚动、排序、冻结行）、停靠布局、侧边栏、表单、Markdown 渲染、对话框。
- 单依赖 `gpui-kit`，锁定匹配的 GPUI 版本。
- 已用于商业桌面产品；发布包含 Windows 产物。
- 自带无头窗口的界面集成测试。
- 最低 Rust 1.100；小版本间存在破坏性变更。

**约束**：两库版本精确锁定，升级按一次迁移对待。

### 4.5 界面栈 spike 结论

2026-12-11 在本机实测，`gpui-kit 0.13.0` + `gpui-fps 0.13.0`，Windows 2560×1440、125% 缩放、60 Hz。三项全部可行。

| 事项 | 结果 | 读数 |
|---|---|---|
| 中文渲染 | 可行 | 12 到 28 px 各档清晰，生僻字、标点、Emoji 无缺字；输入框与 Markdown 正常 |
| 10 万行 × 6 列表格 | 可行 | release 构建自动滚动 3 万行：帧耗时均值 7.2 ms，P95 9.1 ms，掉帧 0%，内存 52 MB |
| 停靠布局 | 可行 | 左右边缘 dock、标签页组、纵向分割按声明渲染 |

由 spike 得出的实现约束：

- **字体族名用本地化名**：中文系统上 GPUI 枚举到的是「宋体」「黑体」等本地化族名，`SimSun` 这类英文名解析不到。指定中文字体用 `Microsoft YaHei UI`，或内置字体并用文件内的族名。
- **性能只认 release 构建**：同一负载下 debug 构建帧耗时 44 ms、掉帧 100%，走查与性能取证一律用 release。

spike 没有覆盖：停靠的拖拽交互、输入法的组词输入、底部边缘 dock、表格单元格的截断样式。这些在批一实现时按走查补验。

### 4.6 开发环境

| 项 | 值 |
|---|---|
| Rust | stable 1.100.1，`x86_64-pc-windows-msvc` |
| 链接器 | 本机已有的 VS 2022 BuildTools（MSVC 14.44）与 Windows SDK 10.0.26100 |
| 安装位置 | `D:\software\rust`（C 盘余量不足） |
| crates 源 | rsproxy.cn 镜像，官方源在本机下载会停滞 |
| 依赖规模 | 808 个包；首次全量编译约 97 秒，release 全量约 4 分钟，release 产物 29 MB |
| 参照源码 | `Z:\project\github\gpui-kit`（main），查 API 以它为准 |

### 4.7 待验证面

| 事项 | 方式 | 时点 |
|---|---|---|
| 知识库检索与评分的重写量 | spike，先读懂现有检索实现 | 批二开工前 |
| dsh 侧的占用机制 | 读 `lib/db` 的 `open-concurrency` 测试 | 批一数据层开工前 |
| Antigravity 加载技能短桩后，能否经命令行从应用取到正文 | 在 Antigravity 中实测 | 目标 7 开工前 |

## 5. 路线图

```mermaid
flowchart LR
    m0["M0 前置<br/>工具链 + 文档研读 + spike"]
    b1["批一<br/>规格 / 路线图 / 任务卡 / bug<br/>+ MCP + Antigravity 资产包"]
    b2["批二<br/>知识库"]
    b3["批三<br/>项目管理 / worktree git 操作 / 目录解析"]
    m0 --> b1 --> b2 --> b3
```

| 批次 | 交付 | 档位 |
|---|---|---|
| M0 | Rust 工具链、GPUI 与 GPUI Kit 文档研读结论、spike 报告 | chore |
| 批一 | 规格、路线图与目标、任务卡、bug 台账的界面与内核；MCP 服务；Antigravity 资产包；Windows 打包 | ui + public-api + internal-api + chore |
| 批二 | 知识库浏览、检索、写入、归并 | ui + public-api + function |
| 批三 | 项目管理、worktree 创建与封存、目录解析 | ui + public-api |

批二、批三的 spec 等轮到时再写。

## 6. 批一：目标与验收判据

各判据所属档位见方括号。

### 目标 1：开发环境与可行性前置

- 开发机上 `cargo build` 通过。〔chore〕
- spike 报告落在新仓 spike 目录，逐项回答中文渲染、大数据量表格、停靠布局三项可行与否。〔chore〕

### 目标 2：数据层与 dsh forge 兼容

- 能打开一个由 dsh forge 创建的真实项目，读取其库文件与目录。〔internal-api〕
- 打开过程不修改库结构与目录布局。〔internal-api〕
- 对同一份契约样本，Rust 侧的读取结果与 dsh 侧一致。〔internal-api〕
- 库结构版本与 dsh-forge 迁移链不一致时，拒绝打开并提示版本差。〔internal-api〕
- 项目已被另一进程占用时，打开操作给出占用提示且不写入。〔internal-api〕

### 目标 3：规格、路线图与目标的管理界面

- 规格列表可显示。〔ui〕
- 规格详情可显示其目标与验收判据。〔ui〕
- 人可在界面执行规格的状态流转。〔ui〕
- 人可在界面创建路线图与里程碑。〔ui〕
- 人可在界面执行路线图与里程碑的状态流转。〔ui〕
- 人可在界面执行目标的确认与驳回。〔ui〕

### 目标 4：任务卡管理

- 任务卡列表可按容器显示。〔ui〕
- 人可在界面创建带验收判据的任务卡。〔ui〕
- 人可在界面修改任务卡的定义字段。〔ui〕
- 人可在界面调整任务卡的依赖。〔ui〕
- 人可在界面执行任务卡的挂起、阻塞、跳过与拒绝。〔ui〕
- 任务卡的结算记录与判据复核记录可显示。〔ui〕
- 疑似失联的任务在列表中可辨，人可一键将其转为已中断。〔ui〕

### 目标 5：任务调度

调度决策在内核，规则按 dsh-forge 的任务管线规则重写。失联处置只用内核自己能观察到的信号，不依赖执行者配合。

- 内核按固定顺序选出下一个可领取的任务：挂接修复的任务优先，其次分支延续，再按优先级，最后按创建顺序。〔internal-api〕
- 前置任务未全部到达终态时，领取被拒绝并返回未满足清单。〔internal-api〕
- 同一任务不能被两个执行者同时领取。〔internal-api〕
- 执行者领取时声明支持的工具键，与任务所属专家的工具白名单不符即拒绝。〔internal-api〕
- 领取绑定到执行者的连接，连接断开时任务转为已中断，可被重新领取。〔internal-api〕
- 领取后超过设定时长没有任何调用，任务被标记为疑似失联，归属不变。〔internal-api〕
- 疑似失联的任务收到原执行者的提交时照常结算。〔internal-api〕
- 任务受阻时，内核自动建修复任务、挂依赖边并阻塞原任务，三者同成同败。〔internal-api〕
- 修复任务完成后，内核自动把原任务恢复为待领取。〔internal-api〕
- 修复链深度超过 6 时拒绝建卡并提示人工介入。〔internal-api〕
- 每个调度动作写入一行只追加的审计记录。〔internal-api〕

### 目标 6：bug 台账

- 人可在界面登记 bug。〔ui〕
- 人可在界面修订未关闭的 bug。〔ui〕
- bug 列表可按状态与关键词筛选。〔ui〕
- 人可在界面回填 bug 的终态。〔ui〕

### 目标 7：MCP 服务

- 无界面模式可启动并对外提供 MCP 服务。〔public-api〕
- 界面运行时内置的 MCP 服务可被外部客户端连接。〔public-api〕
- MCP 工具覆盖规格、路线图、任务卡、bug 的查询操作。〔public-api〕
- MCP 工具覆盖建卡、改卡与合法边内的状态流转。〔public-api〕
- MCP 工具支持提交复核报告。〔public-api〕
- MCP 工具支持查询下一个可领取的任务，并以声明的工具键领取。〔public-api〕
- 经 MCP 调用人专流转被拒绝并返回明确错误。〔public-api〕
- 任意时刻至多一个进程写库。〔public-api〕

### 目标 8：Antigravity 资产包

- 技能以短桩形式装入 Antigravity 的技能目录。〔chore〕
- 技能短桩只包含触发条件与取正文的方式。〔chore〕
- 应用提供按主题读取技能正文的接口。〔public-api〕
- 技能正文可按子文档单独读取。〔public-api〕
- 技能正文只存在于应用内，不随安装副本变化。〔public-api〕
- 可从专家源生成 Antigravity 子代理定义。〔chore〕
- 专家工具白名单经适配表渲染为 Antigravity 工具名。〔function〕
- Forge 工具在生成物中映射为 MCP 工具名。〔function〕
- 在 Antigravity 中经 MCP 走通「查规格 → 建任务卡 → 提交复核报告」一条链路。〔public-api〕

### 目标 9：Windows 交付

- 产出可在 Windows 直接运行的程序包。〔chore〕
- 运行不依赖 Node 运行时。〔chore〕
- 运行不依赖 dsh 安装。〔chore〕

## 7. 裁决记录

| # | 事项 | 结论 |
|---|---|---|
| 1 | 形态 | 独立 GUI + MCP |
| 2 | 内核 | 全部 Rust 重写 |
| 3 | 与 dsh forge | 两份实现并存，契约测试防漂移 |
| 4 | 并发 | 分时使用同一项目 |
| 5 | 平台 | 先 Windows |
| 6 | 界面 | GPUI + GPUI Kit，版本精确锁定 |
| 7 | 组织 | 路线图 + 多 spec，分三批 |
| 8 | MCP 权限 | 读写开放；人专流转禁用；agent 提交复核报告，人确认 |
| 9 | MCP 拓扑 | 单进程持有数据 |
| 10 | project 插件 | 迁 bug 台账、目录解析、项目管理；worktree 只留创建与封存等 git 操作 |
| 11 | 资产包 | 技能用短桩加应用内正本；专家生成完整文件；抽象工具键 + 适配表；首批只适配 Antigravity |
| 12 | 任务循环 | 派发执行不保留；状态机与调度规则保留，调度决策在内核 |
| 13 | 仓库 | `Z:\project\dsh\forge-studio` |
| 14 | 设计参照 | 只借鉴 Orca 的设计，不基于它构建 |
| 15 | 能力匹配 | 执行者领取时声明工具键，与专家工具白名单求交，不符即拒 |
| 16 | 失联处置 | 连接断开自动转已中断；超时只标记、由人收回；迟到提交照收。不依赖执行者续约，不自动重试 |
| 17 | 并行 | 批一串行；隔离工作区到位后再开并行 |

## 8. 设计参照：Orca

[Orca](https://github.com/stablyai/orca) 是 MIT 许可的开源 Agent 开发环境，TypeScript + Electron。它与本项目技术栈不同，只借鉴设计。

### 8.1 采纳的设计

| 来源 | 设计 | 用在哪 |
|---|---|---|
| [技能注册与分发](https://orca.dev/docs/cli/skills) | 技能装短桩，正文由应用按主题提供，可只取子文档 | 方案 3.3、目标 7 |
| [界面样式规范](https://raw.githubusercontent.com/stablyai/orca/main/docs/STYLEGUIDE.md) | 单色安静，颜色只留给状态；文案不夸大；反馈按时长分级；退出路径安静；缺数据时给出获取操作 | 全部界面 |
| [Agents & sessions](https://orca.dev/docs/model/agents-sessions) | 统一状态字形：转圈工作中、琥珀问号等你、绿勾完成、红点失败、灰点空闲 | 规格、任务卡、bug 的状态呈现 |
| 同上 | 只有「等你」与「完成」两种状态染色，其余中性 | 同上 |
| [Worktrees](https://orca.dev/docs/model/worktrees) | 每仓库一个基准引用，每个 worktree 一个起始引用；创建在后台进行并可取消，失败给重试 | 批三 |
| 同上 | 被忽略的依赖目录按链接共享，被忽略的本地配置按文件复制 | 批三 |
| [AGENTS.md](https://raw.githubusercontent.com/stablyai/orca/main/AGENTS.md) | 测试是例外，只为静默回归代价高的逻辑写：编解码、安全边界、持久化与迁移、状态机不变量 | 内核的测试策略 |

### 8.2 界面交互规则

- 文案在没有真实结果数据时不用结果动词，进行中用中性表述。
- 进行中的反馈按时长分级：1 秒内无反馈；1 到 3 秒转圈；3 秒以上给阶段或进度。
- 取消、关闭、放弃不做彩色、不加强调。
- 缺数据时直接给出获取它的操作。

### 8.3 不采纳的部分

- Electron 与 TypeScript 技术栈。
- 终端、浏览器、移动端、远程主机等与 Forge 流水线无关的能力。

## 9. 成文时默认的前提

- 界面语言中文优先，主题用 GPUI Kit 默认。
- 数据库结构对齐到参照提交 `7c010dd6`；其后 dsh 侧的表变更靠对齐机制跟进。
