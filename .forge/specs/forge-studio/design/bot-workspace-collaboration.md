# Forge Studio 扩展方案：项目工作空间多 Bot 协作与轻量群聊频道

> 本文档固化 Forge Studio 从轻量级内核路线（`dsh-forge-lite`）向「项目内端到端闭环（管理项目、多 Bot 团队主动协作、轻量群聊交接、证据汇总验收）」演进的架构方案。不改动当前 `lite` 内核与 `studio-v2` 既有 UI 骨架，所有能力以增量层向上叠加。

## 1. 目标与架构约束

- **工作空间即项目**：以单个项目为单位，共享文件系统（工作区与 `.forge/`）、共享事实库（`forge.db` 按 `project_key` 隔离）与一支多角色 Bot 团队。
- **短信息交接，文件落盘材料**：Bot 之间只传递结构化短摘要与引用，具体材料（整理稿、排查报告、复现脚本、Diff、截图证据）一律持久化到项目文件树。
- **事件驱动，主动响应**：Bot 监听工作空间内外事项（待办写入、文件变更、监控告警、上游交接、定时巡检），经去重与路由后主动唤醒干活。
- **守住三条铁律**：
  - **对话是一次性的，状态在应用里**：每次唤醒 Bot 都是全新会话，只喂触发事件与相关文件路径，不依赖长对话记忆。
  - **应用是唯一权威**：状态流转、任务领取、验收与审批裁决一律落 `forge.db`，群聊只是入口与投影。
  - **零协调者**：Bot 之间不直接聊天拉扯，全部通过事件总线、短交接信封与持久化文件衔接。

---

## 2. 总体架构

```mermaid
flowchart TB
    subgraph UI["Layer 3: forge-ui (GPUI 桌面工作台，直连领域内核)"]
        Studio["studio-v2 既有视图\n总览 · 进行中(待裁决/调度/执行过程) · 过程记录"]
        Room["轻量项目协作频道 (Room View · 方案 A)\n短消息 · 事件卡 · 文件链接 · 内联待裁决"]
        Accept["AC 证据汇总与验收视图\n按 Goal/AC 聚合 Diff · 门禁 · 截图 · 欠账"]
    end

    subgraph NewCore["Layer 2: 闭环扩展层 (增量 crate)"]
        Events["forge-events (事项总线与路由)\nworkspace_events · 去重防抖 · 订阅匹配 · 循环熔断 · Handoff"]
        Runner["forge-runner (无头执行器引擎)\n统一 AgentRunner trait · 非 PTY 结构化 stdio · 事件截断头"]
        EvAgg["验收聚合服务\n按 Goal/AC 汇总 commit/diff/gate/artifacts"]
        subgraph Protocols["多 Agent 协议适配"]
            P1["专有协议 Adapter\nClaude (stream-json) · Codex (JSON-RPC)"]
            P2["通用 ACP Runner + AcpDialect\nDSH · Agy · Cursor · Gemini · OpenCode ..."]
        end
        Runner --> P1 & P2
    end

    subgraph Base["Layer 1: 现有 lite 底座 (保持不变)"]
        Agents["forge-agents\n单源 const 定义 + 能力矩阵"]
        Disp["forge-dispatch\n步进领取 · 简报合成 · 工人槽 · 编排链"]
        Task["forge-task\n任务状态机 · 结算门 · 修复链"]
        Spec["forge-spec\n路线图 · 里程碑 · 规格 · AC"]
        DB["forge-db (SQLite WAL 唯一正本)"]
        FS["工作区文件树 (.forge/inbox · incidents · specs)"]
        Disp --> Task & Spec
        Task & Spec & Agents --> DB
    end

    Room <--> Events
    Room -.点击展开细节.-> Studio
    Accept --> EvAgg
    Studio --> Disp & Task & Spec
    Events --> Disp & DB
    Runner --> Disp & Agents & FS
    EvAgg --> Task & Spec & FS
```

- 严格遵守 [architecture.md](../../../docs/architecture.md) 单向依赖：`forge-ui` 直连领域内核与扩展层，不绕 MCP；外部宿主 Agent 与无头 Bot 共享同一份 `forge.db`。

---

## 3. 四项核心后端原语

### 3.1 Bot 档案与能力矩阵（扩展 `forge-agents`）

在现有专家档案与 `forge-agents` 单源 `const` 定义基础上，补齐运行与监听属性：

- **角色与权限边界**：声明可读/可写目录、允许调用的工具集（例如研发排查 Bot 默认只读代码与日志，禁止直接改代码）。
- **运行载体与能力声明**：绑定执行器协议、模型与能力矩阵（是否支持会话续接、实时中断、结构化提问卡片、token 上报）。
- **构造期强校验**：借鉴 Orca `StructuredAgentRegistry`，声明某项能力却缺少对应实现时在编译期或启动校验阶段直接拒绝；运行时单次会话只允许收窄能力、不允许放宽。
- **监听规则（Subscriptions）**：声明订阅的事件类型、过滤条件（如告警级别 `severity >= P1`）、并发上限与冷却窗口。

### 3.2 事项总线与防风暴网关（新增 `forge-events`）

所有触发源统一标准化后写入 append-only 事件表 `workspace_events`，进入调度前经过三道闸门：

- **多源接入**：人的操作（写待办、群聊发消息）、文件系统监听、外部 Webhook/CLI（应用告警、CI 失败）、定时巡检（Cron）、上游 Bot 交接。
- **指纹去重与合并（Dedup / Debounce）**：按事件指纹在时间窗口内合并重复信号（例如 1 分钟内涌入 50 条同类告警合并为 1 条事项并记录频次），防止告警风暴拉起大量并发 Bot。
- **循环熔断（Loop Guard）**：每条交接链携带 `correlation_id` 与最大跳数（hop limit），超限即中止自动流转并转为「待裁决」，杜绝 Bot 间死循环。

### 3.3 轻量交接信封（Handoff Envelope）+ 文件持久化

交接严格拆分为「库内短摘要」与「盘上持久化材料」两层：

- **短交接信封（落 `forge.db`）**：仅包含 `from_bot`、`to_bot / topic`、`intent`、`summary`（一两句结论）、`artifact_refs`（相对路径 + SHA-256 校验和）、`source_event_id`、`related_task_id`。
- **材料文件（落项目工作空间）**：
  - `.forge/inbox/`：待办原文、秘书整理清单、转正草案
  - `.forge/incidents/<id>/`：告警原始负载、根因分析报告、复现脚本
  - `.forge/specs/<slug>/`：规格、设计、走查与验收取证材料
- 下游 Bot 被唤醒时只收到短交接信封与文件路径，按需读文件开展工作。

### 3.4 无头执行器层（新增 `forge-runner`）

替代「人工切去外部宿主启动任务」，由 Studio 直接托管无头 Agent 进程：

- **非 PTY 结构化通信**：直接走 `stdio` 结构化协议，不依赖终端 PTY 仿真与屏幕抓取，确保稳定解析工具调用、审批请求与错误码。
- **分层协议适配（借鉴 Orca）**：
  - 统一 `AgentRunner` trait：`spawn` / `send_turn` / `answer_prompt` / `interrupt` / `resume`。
  - **Claude / Codex** 走专有 `stdio` 协议（`stream-json` / JSON-RPC），保留原生特性。
  - **DSH（`dsh --profile acp`）/ Agy / 其他 ACP 兼容 Agent** 共用通用 ACP Runner，通过轻量声明式 `AcpDialect` 吸收模型 ID 格式、effort 枚举与报错文案差异。
- **过程事件截断头（`BoundedPayload`）**：长工具输出与大 Diff 在实时事件流中只存头部预览 + `byte_length` + `sha256` + `truncated` 标记，UI 展开时按 ID 懒加载，防止大输出拖垮 SQLite 与渲染。
- **CAS 裁决与崩溃对账**：
  - 审批/提问回答走数据库 CAS，防止重复投递或被迟到超时覆盖。
  - 进程异常退出或应用重启时，区分「明确未送达（可重试）」与「未观察到终态（标 `interrupted`）」，不猜测送达结果，也不盲目重发。

---

## 4. 轻量项目协作频道（Room View · 方案 A 裁决）

### 4.1 定位与内容边界

群聊定位为**低噪项目协作频道**，作为「进行中」旁的独立页签或右侧停靠面板接入，不破坏 `studio-v2` 信息架构：

- **频道内只展示 4 类短消息**：
  1. 人的输入（待办、指令、追问、显式 `@Bot`）
  2. 系统事件卡片（告警触发摘要、CI 失败、任务结算通知）
  3. Bot 简短汇报与交接卡片（一两句结论 + `.forge/` 文件链接 + 耗时/变更计数）
  4. 内联待裁决卡片（批准立项、确认验收、回答阻塞问题）
- **长过程不进群聊**：Bot 的思考过程、数十步工具调用、命令输出与完整 Diff 留在 `studio-v2` 既有的「执行过程」面板中，点击群聊消息气泡即可下钻展开。

### 4.2 发言路由与防失控规则

- **路由优先级**：显式 `@Bot` 最高 > 无 `@` 时按事件订阅规则精确命中 > Bot 交接按 `to_bot` 定向投递。
- **禁止自由抢答**：未命中路由的 Bot 不会被唤醒，杜绝多 Bot 无序插话。
- **按需喂上下文**：唤醒 Bot 时仅传入触发消息、最近少量相关短交接与引用文件路径，不喂全量群聊历史。
- **状态权威不变**：频道内点击任何裁决按钮均直接触发 `forge.db` 状态机与 CAS 写入，口头讨论不替代正式落库状态。

### 4.3 方案取舍

| 方案 | 形态 | 结论 |
|---|---|---|
| **方案 A（已采纳）** | 轻量协作频道：只放短交接、事件卡、文件链接与裁决按钮，长过程下钻到现有「执行过程」面板 | **采纳**：贴合「短交接 + 文件落盘」与「单色安静」原则；UI 复杂度约为完整 Chat IDE 的 1/5；与 `studio-v2` 零冲突 |
| 方案 B | 完整 Orca 式多 Agent Chat-View：群聊流内直接流式展开所有工具调用与 Diff | **放弃**：多 Bot 并发极易刷屏失焦，GPUI 渲染与状态同步成本过高 |
| 方案 C | 纯看板卡片，不做群聊 | **放弃**：人随手记录待办、连续与多个 Bot 对齐交接时交互不够自然 |

---

## 5. AC 维度证据汇总与验收闭环

验收不要求人翻看长对话或零散日志，而是以 **Spec Goal → 逐条 AC** 为索引自动聚合：

- **代码变更面**：按关联任务 `task_settlements.commit_hash` 聚合真实 `git diff` 与变更文件统计。
- **门禁与测试面**：汇总 `gate`（compile / fmt / lint / test / coverage）结果，高亮未清偿的 `evidence_debt`。
- **真机取证面**：内嵌预览 `evidence.artifacts` 指向的磁盘截图、走查记录与回放摘要。
- **人专边闭环**：在 Studio 内一键执行人专流转——通过则 `awaiting_acceptance → completed`；不通过则填写理由打回 `→ in_progress` 并自动派生修复卡进入下一轮调度。

---

## 6. 典型场景端到端流程

### 场景 A：写下待办 → 工作秘书 Bot 主动整理

```mermaid
sequenceDiagram
    actor User as 你
    participant Room as 协作频道 / 工作区
    participant Bus as forge-events
    participant Runner as forge-runner
    participant Sec as 工作秘书 Bot
    participant FS as .forge/inbox/
    participant DB as forge.db

    User->>Room: 写下待办事项
    Room->>FS: 写入待办原文
    Room->>Bus: 发布 todo.created
    Bus->>Runner: 匹配订阅 -> 唤醒工作秘书 Bot
    Runner->>Sec: 传入事件 + 待办路径
    Sec->>FS: 读取待办与项目现状 -> 写出 organized.md
    Sec->>DB: 提交短交接 + 生成「待裁决：是否转 Spec/任务」
    DB-->>Room: 推送秘书汇报卡 + 文件链接 + 批准按钮
    User->>Room: 点击「批准转任务」
    Room->>DB: CAS 写入正式任务，进入就绪队列
```

### 场景 B：收到应用告警 → 研发 Bot 主动排查

```mermaid
sequenceDiagram
    participant Mon as 监控/告警源
    participant Bus as forge-events
    participant FS as .forge/incidents/
    participant Runner as forge-runner
    participant Dev as 研发排查 Bot (只读)
    participant DB as forge.db
    participant Room as 协作频道 / 进行中页

    Mon->>Bus: 推送应用告警 Webhook
    Bus->>FS: 落盘 alert.json
    Bus->>Bus: 按告警指纹去重合并 -> alert.fired
    Bus->>Runner: 匹配订阅 -> 在隔离只读 worktree 拉起研发 Bot
    Runner->>Dev: 传入告警摘要 + alert.json 路径
    Dev->>FS: 检索代码/日志/近期提交 -> 写出 root-cause.md
    Dev->>DB: 登记 Bug (关联报告) + 生成「待裁决：是否派发修复」
    DB-->>Room: 推送根因摘要卡 + 报告链接 + [批准立项修复]
```

---

## 7. 演进节奏与明确边界

### 分阶段落地（不打断 lite 路线图）

1. **阶段 1（完成 lite 内核）**：收口 `task-kernel`、`task-dispatch` 与 `forge-agents` 能力矩阵；数据权威层全部落稳。
2. **阶段 2（接入 `studio-v2` 管理与验收闭环）**：将另一台机器实现的 `forge-ui` 直连 `forge.db`，交付项目管理、过程观测与 **AC 证据汇总验收页**。
3. **阶段 3（引入 `forge-events` + `forge-runner` + 轻量 Room View）**：先接通 1 条专有执行器（Claude `stream-json`）+ 1 条通用 ACP 执行器（覆盖 DSH / Agy），打通事件监听、Bot 主动唤醒与轻量群聊频道。

### 明确不做的事项

- **不做 PTY 终端仿真与重型 Chat IDE**：执行器走非 PTY 结构化 `stdio` 协议，需要交互终端时交由原生宿主。
- **不引入远端 `orcad` 多端同步守护进程**：聚焦本地单机 Rust 应用与共享 SQLite WAL。
- **不引入松散 JSONL 重放日志替代数据库**：状态机、事件与交接正本统一由 `forge-db` 不可变迁移链守护。
