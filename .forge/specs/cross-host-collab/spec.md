# 跨宿主回合制协作：圆桌·评审波·复盘

## 1. 用户旅程

```mermaid
flowchart LR
    U["用户（召集人）"] -->|"确认议程 / 批准加时 / 验收"| MOD["主持人 agent（pi 会话）"]
    MOD -->|"roundtable-moderator 技能"| MOD
    MOD -->|"拉起式运输"| PI["pi 宿主专家"] & CX["codex 宿主专家"]
    PI & CX -->|"stdout / -o 回执"| MOD
    MOD -->|"forge mailbox post 代落账"| MBX[("forge.db mailbox 域")]
    MBX -->|"close 派生"| MIN[".forge/roundtables/{slug}/roundtable.md"]
    MOD -->|"评审波 findings"| KER["既有内核工具<br/>review_task_ac / record_bug / checkpoint"]
```

**需求界定**：不同 agent 宿主（pi、codex，将来 claude/agy）支持的专家参加同一场圆桌与任务收尾交叉评审；复盘留在 worker 宿主内。协作过程有机械保证（互不可见、轮次硬门、必散收口），不依赖参会者自律。

**意图推断**：用户要的不是让某个宿主更强，而是把跨宿主协作做成 forge-studio 的通用原语——状态在应用、运输走宿主 CLI 公约数、人格单源、硬门复用既有工具。推理依据：设计对话中用户连续否决宿主内 subagent 级联（重叠多）、纪律承载（不可靠）、专用工具族（不通用），收敛于「exec 运输 + 信箱落账 + 既有工具收口」。

## 2. 方案

一句话：**运输在宿主 CLI，状态在 forge.db，人格在资产单源，硬门在既有工具。**

术语（首次出现固化）：

- **信箱**：forge.db `mailbox` 域事件账，承载一场协作全部事件。box = 协作实例（圆桌 `rt-{slug}`、评审波 `review-{container}-{wave}`），slot = 参会者槽位；
- **拉起式运输**：主持人以宿主 CLI 非交互模式起一次性进程产出发言，stdout 或 `-o` 文件为回执；续轮以会话续接（`pi --session` / `codex exec resume`）；
- **人格单源**：人格正本只存 `assets/experts/` 一份，按宿主事实卡选注入点（pi 走 `--append-system-prompt` 文件；codex 走 prompt 前段）；
- **读面分级**：`forge mailbox read` 在 advance 缺省时只向请求槽位返回议题与己方正文；
- **写序硬门**：advance 要求全部槽位已有 turn；close 要求结论与分歧清单齐备；
- **必散**：圆桌以「明确结论 + 分歧残留清单」收场，close 硬门兜底。

协议三份：

- **圆桌**（对齐 dsh 原版两轮程序，仅换载体）：议程先行（用户确认才拉起）→ r1 独立立场（互不可见为结构性：立场只存在于主持人回执与信箱）→ advance 放行 → r2 交叉质询（digest 入 brief）→ 加时上限 +1（用户批准才加）→ close 派生纪要。降级：合适专家不足 2 位改单聊委派；
- **评审波**：触发点不变（run-tasks 收尾交叉评审）；评审者按宿主矩阵选通道（同宿主原生 subagent / 异宿主拉起）；brief 含 AC 原文、改动范围、CONVENTIONS 引用（引用不复制正文）；findings 结构化；裁决权不动——评审者仅交发现，逐张裁决由主会话独占 `review_task_ac`；收口复用 `review-wave-N`；
- **复盘分轨**（不跨宿主）：跟 worker 宿主走（MVP = pi 原生 `forge_subagent`）；两层数据源（内核事件台账 + 宿主会话原文）；结论落 `retro-done`。

主持人 spawn 守 Windows 子进程约定（参数数组、`CREATE_NO_WINDOW`）。claude/agy 未核销，不入本 spec。

## 3. 改动范围

新 crate `crates/forge-mailbox`（workspace 经 `crates/*` 通配自动纳入，零根 Cargo.toml 改动）：

```text
crates/forge-mailbox/Cargo.toml
crates/forge-mailbox/src/lib.rs          域入口与错误类型
crates/forge-mailbox/src/migrations.rs   domain='mailbox' v1 事件表
crates/forge-mailbox/src/events.rs       turn/advance/close 追加与写序校验
crates/forge-mailbox/src/read.rs         读面投影
crates/forge-mailbox/src/minutes.rs      close 派生纪要
crates/forge-cli/src/mailbox.rs          新：post/read 子命令装配
crates/forge-cli/src/main.rs             改：注册 mailbox 子命令
crates/forge-cli/tests/mailbox_cli.rs    新：CLI e2e
assets/skills/roundtable-moderator/SKILL.md   新：主持人技能
assets/skills/run-tasks/SKILL.md              改：交叉评审段、复盘分轨段
.forge/docs/codex.md                         改：非交互调用面事实段
.forge/docs/pi.md                            新：pi 调用面事实卡
```

**复用核销**（零重造）：`forge codex/claude/agy` 逐字透传启动器（拉起直接经它）；`assets/experts/` 九份人格正本；forge-db 分域迁移机制；forge-dispatch 事件账模式；`review_task_ac` / `record_bug` / `record_impl_checkpoint` 收口族（零新增 MCP 工具）；`.forge/roundtables/{slug}/` 纪要落点。

**官方核销**（本机真机）：codex-cli 0.180.0——`exec`/`exec resume`/`fork`、`--json`、`-o`、`--output-schema`、`-s read-only`、`--ephemeral`，无系统提示词旗标（指令层 = AGENTS.md 层级）；pi——`-p`、`--session-id`（预指派）、`--session`、`--append-system-prompt`（可多次可携文件）。

**DB 对齐**：全新追加域，不动既有域语句（迁移不可变红线合规）；读面 SQL 守 rowid/seq 排序约定（UUID 列不作 tiebreak）。

**真机取证**：本机 Windows，pi 与 codex 在 PATH（已核）；e2e 一律起真实进程驱动，禁桩（正式路径零测试后门）。

**方案不确定面**（AC 真机核销时收口）：codex `--json` 会话号字段的确切格式；`pi -p --session-id` 续接行为；`--output-schema` 实际约束力。

## 4. 交付档位

| 交付物 | 档位 |
|---|---|
| `forge mailbox` CLI | public-api |
| 信箱域内核 | internal-api |
| 主持人技能、run-tasks 修订 | function |
| 宿主调用面事实卡 | docs |

tiers = [public-api, internal-api, function, docs]

## 5. Goals 与 AC

### G1 信箱原语：mailbox 域与 `forge mailbox` CLI 正门

- 1.1 turn 事件可追加：`forge mailbox post <box> turn --slot <专家> --file <文件>` 以短事务落一行事件（box、slot、kind、正文、created_at），退出码 0。【验证：public-api e2e——真实 CLI 调用后读库断言行】
- 1.2 advance 前读面不泄他方槽：`forge mailbox read <box> --as <专家>` 在 advance 事件未落时只返回议题与己方槽正文。【验证：public-api e2e】
- 1.3 advance 写序硬门：任一参会槽无 turn 行时 `forge mailbox post <box> advance` 退出非零且零落库。【验证：public-api e2e】
- 1.4 close 载荷硬门：结论或缺分歧清单时 `forge mailbox post <box> close` 退出非零且零落库。【验证：public-api e2e】
- 1.5 close 派生纪要：close 成功即生成 `.forge/roundtables/{slug}/roundtable.md`，含议题共识、参会专家与分工、各方立场、交锋点、结论与分歧残留五节。【验证：public-api e2e——文件与五节标题】
- 1.6 事件只追加：追加后续事件不改动既有行原文。【验证：internal-api 集成——真实库两次写后旧行逐字节不变】

### G2 跨宿主圆桌：主持人技能与拉起式运输

- 2.1 主持人技能成文：`assets/skills/roundtable-moderator/SKILL.md` 含议程先行、两轮程序、加时上限 +1、降级规则、必散兜底各段。【验证：function——文档存在且各段标题在】
- 2.2 人格单源复用：技能按专家键从 `assets/experts/` 读人格正本，按宿主事实卡选注入点（pi 系统层 / codex prompt 前段）。【验证：function——技能文本引用与注入点表】
- 2.3 pi 参会通道真机可用：`pi -p --session-id <会话号> --append-system-prompt <人格文件> <brief>` 首轮可起，`pi -p --session <会话号> <追问>` 续轮可续。【验证：public-api e2e 真机——真实进程回复非空】
- 2.4 codex 参会通道真机可用：`codex exec <persona+brief>` 首轮可起，`codex exec resume <会话号> <追问>` 续轮可续，会话号经 `--json` 事件流捕获。【验证：public-api e2e 真机】
- 2.5 r1 互不可见为结构性：第一轮各参会进程的输入面（argv 与 stdin）不含他方立场正文。【验证：public-api e2e 真机——回放 r1 进程输入记录取证】
- 2.6 双宿主圆桌全流程真机跑通：≥2 位专家分属 pi 与 codex，走完 r1 立场→digest→r2 质询→close，纪要落 `.forge/roundtables/{slug}/roundtable.md` 且含两位专家立场段。【验证：public-api e2e 真机】
- 2.7 宿主调用面事实卡：`.forge/docs/codex.md` 增补非交互调用面段、`.forge/docs/pi.md` 新建同构。【验证：docs——文件存在且含已核旗标表】

### G3 评审波跨宿主化：结构化发现与裁决权不动

- 3.1 run-tasks 交叉评审段改写：评审者按宿主矩阵选通道（同宿主原生 subagent / 异宿主拉起），brief 含任务卡 AC 原文、改动范围与 CONVENTIONS 引用。【验证：function——技能段存在】
- 3.2 codex 评审回合结构化输出：`codex exec --output-schema <schema 文件>` 约束 findings 形状（逐 AC 结论数组），形状不合即该回合判失败。【验证：public-api e2e 真机】
- 3.3 findings 落信箱：评审发现作为评审 box 的 turn 事件行经 `forge mailbox post` 落库，行含专家 slot 与时间戳。【验证：public-api e2e】
- 3.4 裁决权不动：跨宿主评审回合不调用 `review_task_ac`，逐张裁决仍由主会话执行。【验证：function——技能文本显式约定】
- 3.5 评审波收口复用既有工具：findings 处置完毕后主会话调 `mcp__forge__record_impl_checkpoint(mark=review-wave-N)`。【验证：function——技能文本约定】

### G4 复盘分轨：跟 worker 宿主走

- 4.1 分轨规则成文：run-tasks 复盘段写明复盘跟 worker 宿主走、MVP 用 pi 原生 `forge_subagent`、数据取内核事件台账与宿主会话原文两层。【验证：function——技能段存在】
- 4.2 复盘结论落账：复盘产出后调 `mcp__forge__record_impl_checkpoint(mark='retro-done')`。【验证：function——技能文本约定】
