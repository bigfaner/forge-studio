# 测试策略：Antigravity 接入（安装、资产适配与 agy 启动器）

> Spec：[agy-install/spec.md](../spec.md)（已批准，6 目标 / 89 判据，交付档位 `function` + `public-api` + `chore`）。
> 本文档只定策略：分层选型、逐字节基线钉法、既有断言改法、覆盖与预算配比；不产出测试脚本，不执行测试。
> 遵守 `AGENTS.md` 评审重点第 2 条（断言可红、夹具生产可达、三层落位）与「正式路径零测试后门」。

## 0. 被测面与既有事实（只读侦查结论）

- 三份资产（`tenets.md`、`grilling.md`、`assets/experts/*.md`）改为宿主无关正本加适配表；`render.rs`（适配表渲染 + 专家 frontmatter 生成）与 `host.rs`（落点表）是**纯函数**，不经测试缝直接进程内直调。
- 安装面沿用既有缝：HOME 根参数、项目根参数、`CommandRunner` trait（`NoopRunner` 式替身）——既有 `install_user.rs` / `experts.rs` 已示范 `#[path = "../src/install/mod.rs"]` 进程内挂载 + `tempfile` 临时根。
- 启动器与 `claude` 启动器同构：`agy.rs` 的参数构造须为纯函数，命令行契约走 `CARGO_BIN_EXE` 黑盒 + 临时目录假 `agy` 脚本，做法沿用 `cli_claude_passthrough.rs` / `cli_claude_flags_exit.rs` / `cli_claude_dir.rs` 与 [cli-aux-commands 的策略](../../cli-aux-commands/design/test-strategy.md) §4-5。
- 既有测试三处断言资产字面内容，改正本后必红：`method_text.rs:128-135`、`experts.rs:24-32`、`experts.rs:165-196`、`install_user.rs:102`——逐条改法见 §3，原则：**改观察面、不改期望值，不删不放宽**。
- lint 守卫：`lints/rules/test-no-real-environment.yml` 与 `test-unit-no-real-environment.yml` 禁真实环境变量与生产缝标识符；本策略全部替身落 tempfile 临时根 / 假脚本 / 注入的 `CommandRunner`，天然合规，不放宽。

## 1. 分层选型总览

判据从装配位置出发：渲染、frontmatter 生成、argv 构造、退出码映射是测试进程内可直接触达的纯逻辑，归 function 白盒单测；安装/卸载的跨模块写径（落点表 → 渲染 → 文件操作 → mcpjson/permissions）是进程内组装的真实模块链，归 function 进程内集成（灰盒）；`install --agent agy` 与 `forge-cli agy` 的命令行契约只在产物二进制装配后存在，归 public-api 黑盒 e2e；App 真机 9 条归真机取证。

```mermaid
flowchart LR
    A["function 单测<br/>渲染占位符 / frontmatter / argv 纯函数<br/>~40 条"] -->|"覆盖不了的：跨模块写径"| B["function 进程内集成<br/>install::run 真实模块链 + tempdir<br/>~30 条"]
    B -->|"覆盖不了的：真实 clap 解析 + spawn 链"| C["public-api 黑盒 e2e<br/>CARGO_BIN_EXE + 假 agy 脚本<br/>~13 条"]
    C -->|"进程外替身不构成证据的"| D["真机取证<br/>Antigravity App 真实 ~/.gemini<br/>9 条"]
    D -.->|"agy CLI 4 条，网络欠账"| E["欠账卡<br/>补证后归档"]
```

## 2. 逐字节回归守卫怎么钉（问题 1）

### 2.1 基线从哪来

- 基线 = **改动前的资产字节快照**，一次性从 git 分叉点取出（`git show <base>:crates/forge-cli/assets/...`），落 `crates/forge-cli/tests/fixture/agy-baseline/`：`tenets.md`、`grilling.md`、`experts/{六名}.md`（专家基线取**改动前的 Claude Code 产物形态**，即现 assets 里渲染完成的样子）。
- 专家基线沿用既有 `tests/fixture/experts-dsh/` 的先例——fixture 目录在 git 内，是测试资产不是过程产物，不进 `.forge/tmp`。
- grilling 基线是「除 frontmatter 外逐字节相同」（定稿口径）：取两边首个 frontmatter 结束标记之后的部分逐字节比对；frontmatter 整块不比（`description` 按定稿改写并新增 `disable-model-invocation` 一行），改前的 frontmatter 不进基线比对面。description 本身另由独立断言守内容：产出落 Forge 的 spec 库、不含触发条件（见 §4.1）。

### 2.2 怎么防止基线与实现一起漂移

- **基线只读、一次落库（用户已裁决定稿）**：fixture `crates/forge-cli/tests/fixture/agy-baseline/` 进 git，在采纳本次资产改造的提交里一次落库；此后任何改动 fixture 的提交必须在 diff 里单独可见并附一句理由。机械侧补两条结构守卫把漂移变成「必红或必见」：
  1. **形态互斥守卫**：断言基线文件里含 Claude Code 真名（`mcp__forge__`、`AskUserQuestion`）且不含占位符；断言正本里含占位符（`{{tool:`、`{{ask}}`、`{{subagent}}`）且不含 Claude/Antigravity 任一宿主的专有名。两态互斥意味着「拿漂移后的实现输出回填基线」会同时撞红其中一条。
  2. **基线不可再生守卫**：比对逻辑只从 fixture 读字节，测试代码里不存在任何「从当前 assets 生成基线」的代码路径——谁把基线改成动态生成，diff 里必然出现 `include_str!("../assets/...")` 进 fixture 读取位，评审一眼可见。
- 残余风险如实声明：机械守卫拦不住「评审同意后基线与实现同 commit 有意更新」——这不是漂移而是基线迁移，走基线迁移流程（单独提交 + 逐字节 diff 陈述）。基线夹具进 git 与专家映射改调生产渲染函数（退役测试侧 `TOOL_MAP`）两条均已是用户裁决定稿口径，见 §3.2 与 §9 风险 1 的收口表述。

### 2.3 断言写在哪一层

- **function 白盒单测**（`render.rs` 的渲染纯函数）：`render_claude(正本) == 基线字节`（tenets / 六专家全等；grilling 只比正文）。逐字节是字符串相等断言，纯函数进程内直调，落单元层——不升集成、不升 e2e。
- 安装面进程内集成只**复用**这个结论：既有 `install_user.rs:77` 的 `SKILL.md == GRILLING` 改为 `== render_claude(GRILLING_CANONICAL)`，集成层不断言逐字节本身，只断言「装出去的文件等于渲染产物」——避免同一守卫双层重复维护两份期望。
- e2e 不承担逐字节守卫：黑盒经二进制驱动拿到的产物比对与进程内集成完全同判，属越级。

## 3. 既有字面断言的逐条改法（问题 2）

原则：三处都**改被观察面（正本 → Claude Code 渲染产物），期望值逐字节保留**；其中一处顺带加强（测试侧复算换成生产渲染函数）。没有任何一条被删除或放宽。

### 3.1 `method_text.rs:128-135`（`grilling_uses_real_claude_code_tool_names_only`）

- 现状：对 `include_str!("../assets/grilling.md")` 断言含 `AskUserQuestion`、`mcp__forge__create_spec`、`mcp__forge__forge_dirs`，且五个裸工具名每次出现带 `mcp__forge__` 前缀。
- 改法：被测文本换成 `render_claude(GRILLING)`（正本经 Claude 渲染产物），三处真名断言与前缀断言**原样保留、期望值不变**——渲染产物里这些名字必须仍在场。`every_occurrence_prefixed` 辅助函数不动。
- 同文件补两条对正本的新断言（对应 Spec 目标 3 前三条）：正本不含任一宿主专有名（`AskUserQuestion`、`Task`、`ask_question`、`invoke_subagent`、`mcp__forge__`、`mcp_forge_`）、正本不含未替换占位符残留之外的裸工具名。这不是放宽而是判据拆两半：宿主无关性归正本，宿主正确性归渲染产物。

### 3.2 `experts.rs:24-32`（`TOOL_MAP` 常量）与 `165-196`（`tool_mapping_follows_replacement_table`）

- 现状：`TOOL_MAP` 是测试侧复算的 dsh→Claude 名映射；`tool_mapping_follows_replacement_table` 对 `expert::EXPERTS` 的 frontmatter 断言 Claude 名白名单（architect/formal-verifier 六项、design-reviewer/ui-designer 四项、security-auditor 四项、test-master 无 tools 字段）。
- 改法分三步，期望值全部保留：
  1. `expert::EXPERTS` 改正本后，`165-196` 的断言对象换成**正本 frontmatter**：期望值改为 dsh 白名单名（`read, write, edit, grep, glob, pwsh, todo_write` 的同一分组），test-master 无字段断言不变——字段集合与分组结构一字不差，只是名字域从 Claude 名换成 dsh 名，这正是 Spec 改动本身的意图，红是设计内必红。
  2. 原 Claude 名期望值不删，迁到**渲染产物断言**：`render_claude(正本)` 后按同一 match 分组断言 `Read, Write, Edit, Grep, Glob, Bash, TodoWrite` 等原字符串逐字节相同——既有白名单期望原封不动守在渲染出口。test-master 分支同样迁：`render_antigravity(正本)` 后断言省略 `tools` 字段（Spec 目标 4 的判据，原来只有 Claude 侧半边）。
  3. `TOOL_MAP` 常量退役（用户已裁决定稿，不保留测试侧映射）：它服务 `transformed_snapshot`（测试侧复算变换），改法是 `body_snapshot_byte_identical_after_transform` 改为 `render_claude(正本) == 基线字节`（§2.1）——**生产渲染函数替换测试侧复算**，消除「测试复算与生产实现平行演化、双双写错同向假绿」的结构风险。可红性同步加强：以前测试复算错了测试也绿，现在复算路径本身就是被测对象。
- 新增 Antigravity 侧映射断言（见 §4.2），覆盖 `todo_write` 丢弃、`pwsh→run_command+manage_task` 拆两条等既有断言没盖到的行。

### 3.3 `install_user.rs:102`（`content.contains(TENETS.trim_end())`）

- 现状：托管块内含 `TENETS`（正本即旧产物）全文。
- 改法：`TENETS` 常量指向正本后，断言换成 `content.contains(render_claude(TENETS_CANONICAL).trim_end())`——期望值经 §2.1 的逐字节守卫锁定与旧 `TENETS` 相同，故此断言观察面变了、**判定力不变**：渲染产物若漂移，先红在 §2.1；托管块若截断内容，红在这里。邻线 100-101 的标记计数与 END 在场断言不动。
- 同文件 13-14 行 `include_str!` 常量同步改指向正本，77 行的 `SKILL.md == GRILLING` 同 3.3 口径换渲染产物。

## 4. 单元层与集成层覆盖清单

### 4.1 渲染与适配表（function 单测，Spec 目标 3 的 12 条 + 守卫）

| 用例族 | 断言 | 可红方式（撤哪处必红） |
|---|---|---|
| 占位符全表 × Claude | 对 forge-mcp 注册表**每个工具名**（循环注册表，不硬编码，对齐裁决 18）：`{{tool:<n>}} → mcp__forge__<n>`；`{{ask}} → AskUserQuestion`；`{{subagent}} → Task` | 撤/改适配表任一行 → 该占位符输出错名或漏出 → 相等断言红；注册表新增工具而适配表漏行 → 循环里新名用例红 |
| 占位符全表 × Antigravity | 同上：`→ mcp_forge_<n>`、`ask_question`、`invoke_subagent` | 同上 |
| 残留检测 | 两个宿主的渲染输出均不含 `{{`（占位符闭包检测，比只查三种已知占位符更强：未知占位符漏替也红） | 正本新增占位符形态而适配表未增行 → 渲染漏出 → 红 |
| 逐字节基线 | §2.3 | 回退渲染逻辑任一改动 → 与基线差一字节即红 |
| grilling description 内容 | 含「落 Forge 的 spec 库」语义句、含与 `/grill-me` 分工句、含「只由用户显式输入 /grilling 触发」语义句（对渲染产物断言，两宿主共用同一句） | 改 description 任一语义句文案 → 红 |
| SKILL.md 放行控制 | 按 Claude Code 与 Antigravity 渲染出的 SKILL.md frontmatter 都含 `disable-model-invocation: true` | 正本删去该字段行、或写成 false → 两个宿主的字段断言同时红 |

### 4.2 专家 frontmatter 生成（function 单测，Spec 目标 4 的 16 条）

- **tools 映射逐行**：对六位专家逐一 `render_antigravity(正本)` 后解析 frontmatter 断言——`read/grep/glob → read_file`、`edit → edit_file`、`write → write_file`、`pwsh → [run_command, manage_task]`（一对多，断言数组恰两元素且保序）、`todo_write` 不出现于 `tools`、`test-master` 整个字段省略（不是空数组）。可红方式：撤映射表任一行 → 该专家 tools 缺项/含未映射名 → 红；撤丢弃分支 → `todo_write` 漏进数组 → 红；撤 test-master 省略分支 → 字段在场 → 红。附加守卫：**Antigravity 渲染产物里不得出现任何不在官方映射表里的工具名**（官方已知问题：未映射名让子代理挂起）——遍历 tools 数组逐项对照映射表值域，撤任何一行漏出 dsh 原名即红。
- **四个固定字段**：`subagent: true`、`mainAgent: false`、`model: inherit`、`commandExecutionPolicy: sandbox`——逐字段相等断言，撤生成器任一字段行即红。
- **正文照搬**：渲染后职责、边界、信条三节与正本逐字节相同（定位三节标题切片比对）；文件尾保留归属标记。可红方式：渲染误改正文任一字节、漏追加 MARKER 即红。
- **不写继承字段**：产物不含 `inheritMcp`、`inheritCustomizations`。
- **内置名不冲突**：六位专家 `name` 与 `self`/`browser`/`research` 不重名——集合相交为空断言。
- Claude 侧：§3.2 已把既有白名单期望迁到渲染产物，六份逐字节基线归 §2.1。

### 4.3 安装面（function 进程内集成，Spec 目标 1 的 22 条 + 目标 2 的 12 条）

沿用既有形态：`#[path]` 挂载 `install::run`、`tempfile` 临时根、`NoopRunner`（Antigravity 不经子进程，runner 断言**零调用**即「不调用 agy 命令」的可红形式：计数 runner 记录每次调用，撤直写分支改调命令 → 计数红）。

- **落点正向族**：两个 scope 分别断言 mcp_config.json / AGENTS.md 托管块 / skills/grilling / agents/ 六文件的路径与内容（内容断言指到渲染产物，不重复逐字节逻辑）。
- **越界负断言族（哨兵法）**：`「不写 X」类判据全部用哨兵——安装前在 X 处预写已知字节（`~/.gemini/AGENTS.md`、`~/.gemini/skills/`、`~/.gemini/antigravity-cli/skills/`、项目 `AGENTS.md`），安装后断言字节未变且目录未被创建。没有哨兵的「不写」断言不可红（目标本不存在时断言空真），这是评审重点第 2 条的硬要求。
- **mcp_config.json 语义族**：预置含其它服务条目的文件 → 只增 `forge` 键、其余键逐字节语义不变（JSON 解析后深层相等）；已有 `forge` 键 → 覆盖且补 `tools.eager`（对齐裁决 17）；`tools` 集合取自注册表循环（同 §4.1 口径）；卸载只移 `forge` 键。夹具全部经 `install::run` 生产写径预置（先装别的 agent 或手写经公开写径可达的合法 JSON），**不手工种生产写不出来的状态**。
- **settings.json 语义族**：增一条 `mcp(forge/*)`；已有该规则重复安装不重复；其余内容 JSON 语义等价（解析后深层相等，不比键序空白，对齐 Spec 2.1 注）；非法 JSON → 报错且文件字节不变；项目级不写（哨兵：预置文件断言不变）；卸载移除那一条规则且保留空 `permissions.allow` 数组。
- **托管块语义族**：标记外内容逐字节不变、重复安装原位替换、标记不成对报错且文件不动（预置残缺标记文件为夹具——合法状态，人确实会写出这种文件）。
- **归属标记族**：同名无标记不覆盖并报出文件名、带标记覆盖、卸载只删带标记文件——既有 `experts.rs` 三条用例原样保留，加 Antigravity 落点参数化。
- **卸载族**：forge 键移除、托管块移除标记外不变、技能目录移除、专家按标记移除。

### 4.4 启动器（function 单测，Spec 目标 5 的 argv 判据）

- `agy::build_agy_argv` 纯函数：`--dir` 前置、`--` 后原序透传、**向量级不含 `--dangerously-skip-permissions`**（逐元素相等断言，非 contains）、空参数/元字符 bit 级保真。可红方式：撤构造函数任一 push/过滤分支 → 向量相等断言红。

## 5. 启动器进程外验证（问题 5）

沿用 `claude` 启动器的假脚本做法：临时目录写 `agy.cmd`（Windows，CRLF）/`agy`（Unix，0755），PATH 仅含该目录，经 `CARGO_BIN_EXE_forge-cli` 黑盒驱动，结果文件逐行记录 `cwd=` / `arg=`，退出码经环境变量注入。目标 5 的 12 条判据落位：

| 判据 | 层 | 观察方式 |
|---|---|---|
| `--help` 自身用法、退出 0、不启动 agy | e2e | 假脚本作哨兵，结果文件未创建 |
| 无 `--` 尾随透传保序 | e2e | 逐 `arg=` 行比对 |
| `--` 后透传保序 | e2e | 同上（含同名 `--dir`/`--help` 透传） |
| `--dir` 存在目录时以该目录启动 | e2e | 假脚本记录 cwd |
| 未传 `--dir` 沿用当前目录 | e2e | 测试侧显式设 `current_dir(A)`，记录 cwd == A |
| `--dir` 不存在/是文件 → stderr 报错、非零退出、不启动 | e2e ×2 | 哨兵 + 退出码 + stderr 非空（不 pin 完整文案） |
| PATH/PATHEXT 找不到 → 非零退出、不启动任何进程 | e2e | PATH 置空目录，哨兵 |
| 错误输出提示运行 `agy install` | e2e | stderr 含提示语（松匹配） |
| 退出码 0..=255 原样返回 | e2e | 假脚本退出 42（双向断言，非「非零」） |
| agy 启动失败 → 非零退出并写明原因 | e2e | PATH 含不可执行同名文件构造 |
| 构造向量不含 `--dangerously-skip-permissions` | **function** | 向量单测（§4.4） |

**物理上不可由假脚本观察、须由 function 层承担的判据**（豁免矩阵同 [cli-aux-commands §5](../../cli-aux-commands/design/test-strategy.md)，豁免的是观察物理边界不是被测代码缺陷）：

1. **参数向量的 bit 级保真**：`cmd.exe` 在 Rust std 转义后仍做二次解析，空参数被丢、`%VAR%`/`&`/`^`/`|` 形态改变——「构造出的 agy 参数向量不含注入标志」与透传保真在这些形态上经假脚本不可观察，由 `build_agy_argv` 纯函数的向量相等断言承担；凡 `cmd.exe` 能保真的形态（空格、等号、顺序、`--` 截断）e2e 必须断言。
2. **「不注入权限标志」的黑盒面**：假脚本只能观察到「记录的参数里没有该串」，无法排除参数在 Rust→OS 传递层变形后的误判——向量单测以逐元素相等给出构造层全量证据，e2e 的缺席断言只作装配面复核。
3. **退出码超范围/信号边界**（若沿用 `claude` 的 `map_exit_code` 语义）：`exit /b` 物理表达不了 0..=255 之外的可判形态，归退出码映射纯函数单测。

## 6. 真机与欠账的边界（问题 6）

### 6.1 分卡建议

| 卡 | 判据 | suite | specs 路径 |
|---|---|---|---|
| 真机取证卡（本期交付） | 目标 6 的 9 条 App 判据（spec.md L313-321）：MCP 调用、create_spec/list_specs/query_spec 链路、design-reviewer 委派、无工具不可用错误、定制列表可见、卸载还原 | 真机取证 suite（人工，挂 `forge-studio` 总纲目标 10 收口） | `.forge/specs/agy-install/spec.md` §6 目标 6 逐条引用 |
| 欠账卡（一张，对齐裁决 14：安装与启动器的 agy 真机走通合并） | 目标 6 的 4 条 agy CLI 判据（L322-325）：`agy mcp list` 列 forge、agy 对话调 create_spec、`forge-cli agy` 启动后 cwd 正确、agy 委派 design-reviewer | 欠账 suite（`forge-studio` 路线图，网络恢复触发） | `.forge/specs/agy-install/spec.md` §6 目标 6 的 agy 四条 + `.forge/specs/agy-install/design/test-strategy.md` §6.2 补证链路 |
| 自动化收口 | 目标 1-5 的 76 条（function 63 + public-api 启动器/安装 CLI 契约 12 + chore 1） | `crates/forge-cli/tests/` 各文件 | 本 spec |

欠账卡的 specs 路径**只指回本 spec 的判据原文，不复制改写**——判据是单一正本，欠账卡只挂引用与补证方式，避免两处文本漂移。

### 6.2 真机取证的证据形式

- App 取证按 Spec 3.5：`.forge/tmp/` 一次性目录开项目，真实 `~/.gemini/config` 安装前后对照。证据五件：
  1. 安装产物清单（`~/.gemini/config` 树的文件列表 + 托管块文本），留走查记录；
  2. 对话中 `mcp_forge_forge_dirs` → `mcp_forge_create_spec` → `transition_spec` 送审的工具调用与返回回执截图/文本；
  3. dsh 侧 `list_specs`/`query_spec` 读回该 spec 的阶段值（草稿 → 待评审）；
  4. design-reviewer 子代理被唤起并返回评审产出的对话记录，且无「工具不可用」类错误；
  5. 卸载后 `~/.gemini/config` 恢复原状的对照清单。
- 证据落 `.forge/` 过程文档（走查记录），不入 git；对话质量不设判据（对齐 Spec 3.5）。
- 欠账补证链路预写在欠账卡：网络恢复后按同链路在 agy CLI 取四条证据，外加 `forge-cli agy` 经假脚本已验证的契约在真 `agy.exe`（`%LOCALAPPDATA%\agy\bin`，临时加入测试 PATH）上复核一次启动 cwd 与退出码。
- 「含××」类方法文本判据（Spec 3.5 尾注）由人对照 `assets/` 与安装产物逐条核对，归真机卡的核对清单，不进自动化。

## 7. 测试预算配比（问题 7）

89 条判据的层间分配与执行面：

| 层 | 承担条数 | 构成 | 理由 |
|---|---|---|---|
| function 单测 | ~40 | 目标 3 全部 12、目标 4 全部 16、目标 5 的 argv 1、目标 2 中渲染相关（tools.eager 集合等）~4、逐字节基线守卫与结构守卫 ~7 | 渲染/映射/argv 全是纯函数，改动面 = 执行面，全部进提交门禁快层（`cargo test --lib`）；预算主力 |
| function 进程内集成 | ~23 | 目标 1 全部 22 + 目标 2 文件操作面 ~11（与目标 1 部分用例共文件） | 跨模块写径（落点表→渲染→文件操作→mcpjson/permissions）只有在进程内组装真实模块才存在；tempdir + 注入 runner 秒级，进提交门禁 |
| public-api 黑盒 e2e | ~13 | 目标 1 的 scope 契约 1、目标 5 的 11、目标 3 的「既有测试改后全通过」1 | 只有产物二进制装配后存在真实 clap 解析与 spawn 链；每个用例 spawn 假脚本秒级，全量进每次 `cargo test`，不拆 CI 轮次。不做多余的 e2e：安装文件面已被集成层全覆盖，e2e 只收口 CLI 契约面，不为安全感堆高程用例 |
| 真机取证 | 9 | 目标 6 App 判据 | 进程外替身不构成证据（AGENTS.md：fake 全绿不算交付，须真机取证）；一次性人工，不进任何自动化轮次 |
| 欠账 | 4 | 目标 6 agy CLI 判据 | 网络物理不可达，申报欠账卡，不无声豁免 |
| chore | 1 | cargo gate | 质量门验证，不设测试层 |

配比自检：慢层（e2e 13 条 + 真机 9）只收口装配链与端际联动；高频回归面（渲染、映射、argv）全落快层——预算向低层倾斜，符合精确执行/回归收口/CI 门禁三条执行策略判据。

## 8. 替身位置清单

| 外部依赖 | 替身形态 | 落点 |
|---|---|---|
| `CommandRunner`（agy/claude 子进程登记） | `NoopRunner` 式假 runner（Antigravity 侧加调用计数断言零调用） | 测试进程内，经 `install::run` 参数注入 |
| 真实文件系统 | `tempfile` 临时 HOME/项目根 | 测试进程内 |
| `agy` 可执行 | 假 `agy.cmd`/`agy` 脚本（capture + exit） | 应用进程外（PATH 指向临时目录） |
| 正式装配组合根 | **零测试痕迹**：不设测试配置开关、不读测试环境变量、`main.rs` 无任何替身分支 | — |

## 9. 风险与未决事项

1. **基线迁移纪律无机械门禁**：基线夹具进 git 与 `TOOL_MAP` 退役改调生产渲染函数两条已定稿（用户裁决，落 §2.1/§2.2/§3.2）；仍开放的是——fixture 基线与实现**有意**同更新只能靠评审纪律（单独提交 + 逐字节 diff 陈述），§2.2 的两条结构守卫只能把无意漂移变红、拦不住有意合谋漂移——需评审波把「基线 diff 可见性」列为固定核查项。
2. **注册表驱动的用例数随工具数漂移**：tools.eager 与占位符循环按 forge-mcp 注册表动态生成（裁决 18），当前 20 个工具；工具增减时用例数随之变化，属设计内行为，不是用例丢失——评审时对照注册表而非固定计数。
3. **`eager 注册是否受子代理 tools 白名单约束官方未说明**（Spec 3.2 待核销）：六位专家正文不直调 Forge 工具，本期不受影响；若真机委派出现工具不可用错误，判据「未出现工具不可用类错误」会红并上抛为架构待核销项，不是测试缺陷。
4. **`--dir ""` 与空参数透传的口径**：与 [cli-aux-commands §6](../../cli-aux-commands/design/test-strategy.md) 的未决项 2 同源——空串按非法输入设计用例，若实现侧归入缺省沿用 cwd 分支需实现方落位后回签一次。
5. **App 侧权限放行无自动化观察面**：安装输出只提示人在界面放行，App 内放行动作本身无落盘断言可依，归真机卡人工核对，不设自动化判据。
6. **欠账触发条件依赖外部网络恢复**：欠账卡需主会话指定触发人与复核方式，本岗位只定清单不执行。
