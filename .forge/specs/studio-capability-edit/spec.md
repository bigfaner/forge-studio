# Studio 能力写路径：自定义技能与专家的正本存储、新建编辑删除启用与按单项安装

```yaml
spec: studio-capability-edit
created: 2026-12
status: 待评审（四轮设计评审通过）
前置: install-kernel（单项安装入口建在其 install::run 之上）、studio-shell-skills-experts（技能页、专家团页、徽标与重扫）
参照: .forge/specs/forge-studio/design/prototype/studio-v2.html（renderSkillsPage / renderAgentsPage 的写动作与 installOne 对话框）
裁决: 用户裁决 A——自定义正本是文件，落 forge 根目录，文档可以直接写
```

## 用例图

```mermaid
flowchart LR
    U["开发者"] --> P["技能页 / 专家团页"]
    P -->|"新建 · 编辑 · 删除 · 启用"| C["forge-agents::capabilities<br/>正本（技能为目录树）+ manifest（禁用名单）"]
    P -->|"按单项安装 / 卸载"| A["forge_agents::install<br/>install_skill / expert 单项入口"]
    C -->|"正本"| A
    A --> D["各 Agent 落点"]
    P -.安装后重扫.-> P
    R2["按 Agent 渲染后的落点"] -->|"sha256"| DG["capabilities/digests.json<br/>canonical · agents.<agent>（独立于 manifest）"]
    C -->|"sha256"| DG
    DG -.状态判定.-> P
```

## 用户旅程

1. 开发者点「新建技能」，填名称，得到一份带 frontmatter 模板的源文；编辑后保存。
2. 保存后，各 Agent 徽标把已装的标成「待更新」；点「安装到 Agent」勾选目标、确认，后台执行，报告行逐条呈现，徽标刷新。
3. 关掉启用开关：条目标「待卸载」，不可再安装；一键卸载后回到「未装」；再打开开关恢复可安装。
4. 删除自定义条目：确认框列出它已装到哪些 Agent，确认后级联卸载并删除正本，不留孤儿文件。
5. 内置条目标「内置」，只能安装，不能编辑或删除。

## 方案

- **落在 forge-agents 的 `capabilities` 模块（不新增 crate，用户裁决）**：自定义技能与专家正本属于 agent 应用域；CLI 与界面都经它读写，应用是唯一权威。它不是解释器，lint 子规则 g（公开函数首参须 `Agent`）按路径豁免 `src/capabilities/`——用户已批准：改 `lints/rules/forge-agent-single-source.yml` 的路径豁免，规则本体不放宽。
- **存储布局**（用户裁决 A）：forge 根下 `capabilities/skills/<name>/SKILL.md`、`capabilities/experts/<name>.md`；启用态只在 `capabilities/manifest.json` 记**禁用名单**，名单外即启用。目录键在 forge-infra 的 `forge_dirs` 登记为 `forge.home` 的派生键，经它解析，不自拼路径。
- **写入原子**：临时文件 + rename；失败清理半态文件。
- **`forge install` 也装自定义条目**：整体安装遍历「内置清单 + 已启用的自定义条目」，CLI 与界面口径一致。
- **技能是目录树**（用户裁决）：`capabilities/skills/<name>/` 根下必须有 `SKILL.md`（唯一必需入口），其余文件与子目录任意——脚本、参考资料、配置——不解释、不校验；专家仍是单文件。
- **名称规则**：小写字母、数字、连字符；不得与内置清单（`SKILLS` / `EXPERTS`）或既有自定义条目重名；`SKILL.md` 与专家正本的 frontmatter 必填 `name`、`description`，`name` 与目录名/文件名一致。
- **安装与待更新按整树**：自定义技能整树复制到 `<skill_dir>/<name>/`，卸载整目录移除；「待更新」按摘要判定（见摘要登记），落点是渲染产物，摘要对渲染结果计算。内置技能仍按 `MANAGED_REL_PATHS` 定表（目前都是单文件）。
- **整树复制的边界**：
  - 符号链接与非常规文件：拒装并报告，沿用既有树遍历政策（防逃逸出落点）；「不解释不校验」指内容，不含文件类型。
  - 二进制文件：自定义树走字节级复制，不经 `install_dir` 的字符串管道；内置仍复用既有写入步骤。
  - 覆盖语义：已装树存在且与应落盘内容（内置为渲染结果，自定义为字节级复制结果）不一致时**整目录替换**（不是 copy-over），项目级先经 `BackupBatch` 备份；不留正本已删而落点仍有的孤儿。
  - 写入原子：整树写临时兄弟目录 + 目录级 rename，不逐文件 rename。
  - 树内新建文件与子目录：路径不得越出 `<name>/`，拒绝 `..`、绝对路径、盘符。
- **整体安装与卸载的遍历点**：`install::run` 改为「内置清单 + 自定义条目」——安装只含已启用的，卸载含全部（已装的禁用项正是待卸载）；自定义条目由调用方经 capabilities 模块列出后注入 `InstallRequest`，run 不自己读 forge 根；无 manifest 即无自定义，既有 golden 不变；自定义正本损坏时**拒绝整装并报出损坏条目**（fail-closed，与现有单条渲染失败即中止一致）。
- **单项入口的环境**：瘦身结构（作用域、用户级与项目级根、时钟），不含 exe / 执行器 / eager 清单；不做 hooks 校验；不触 MCP 登记、hooks、permissions、托管块。
- **摘要登记（用户裁决）**：`capabilities/digests.json` 与 manifest 分开，每条目记两类 sha256——`canonical`（正本摘要；技能树按相对路径排序逐文件哈希再合并）与 `agents.<agent>`（该 Agent 上次安装时渲染产物的摘要）。写入时机：保存正本更新 canonical；单项或整体安装记录该 Agent 的渲染摘要；卸载清除该 Agent 条目。状态判定走摘要，不逐字读盘比对：待更新 = 按当前正本重渲染后的摘要 ≠ 记录的渲染摘要（渲染确定性保证等价，且天然覆盖「Agent 定义升级即待更新」；canonical 只用于正本变更的肉眼核对与差异列表，不参与待更新判定）；被手改 = 落点现算 ≠ 记录的渲染摘要；跨 Agent 差异核对 = 比各 Agent 的渲染摘要。摘要只承担状态判定，不承担写入决策——安装/替换仍按应落盘内容实际比对。
  - 写入顺序：落盘成功 → 记摘要；落盘失败 → 不记。卸载反向：清落盘 → 清摘要。digests.json 自身经临时文件 + rename。
  - 容错：某 Agent 条目缺失（崩溃窗口）→ 状态记「未知」，不误报待更新也不误报已装；digests.json 非法或不可读 → 视为空摘要表并报告，全部已装项标「未知」。
  - 树哈希跨平台：相对路径分隔符归一为 `/`，按归一路径的 UTF-8 字节序排序后逐文件哈希再合并；页面展示摘要前 8 位便于肉眼核对。
- **manifest 边界**：删除条目时同步从禁用名单清理；manifest 缺失视为空自定义集，非法或不可读时视为空名单并报告，不阻断列出内置。
- **保存即校验**：保存自定义专家时对三个 Agent 定义 `render_expert` 干跑，失败则拒绝保存并报出原因，不把错误拖到安装时。
- **lint 豁免写法**：加在子规则 g 自身的 `files.ignores`，模式精确到 `crates/forge-agents/src/capabilities/**`；不动主规则与其余子规则的 ignores（capabilities 代码仍禁 `Agent::` 变体字面量）。rule-tests 片段不带真实路径，表达不了路径豁免——只能写规则本体的正反用例，路径豁免靠 ast-grep 全仓回扫核实。
- **单项安装**：forge-agents 的 `install::run` 编排不动，把其中技能与专家的单个步骤公开为 `install_skill / uninstall_skill / install_expert / uninstall_expert`，首参 `Agent`，环境见下方「单项入口的环境」；内置条目复用既有写入步骤，自定义整树走新写的字节级 copy 例程；capabilities 模块读正本后调用它们，界面不自己拼落点。
- **启用开关只对自定义条目**：内置条目是随包发布的常量，禁用它要改 `install::run` 的整体安装语义（需注入禁用名单），不在本 spec；后续若要做，另立 spec。
- **所见即所得**：保存即生效、禁用即不可安装、删除即级联卸载——不留「先落别处再纠正」的中间态；所有写动作带确认或可撤销的明确反馈（报告行）。
- **状态词汇**沿用：已装 / 未装 / 待更新（已装但正本比盘上新）/ 待卸载（已装但已禁用）/ 外部自建。
- **不做**：项目级覆盖（`studio-project-config`）、Hook 与 MCP 的管理（各自 spec）、内置条目的启用。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-agents/src/capabilities/`（新增模块） | 正本文件读写、manifest、digests.json、名称校验、列出；调用同 crate 的单项入口；forge-agents 新增 sha2 依赖 |
| `crates/forge-infra/src/forge_dirs/mod.rs` | 登记能力目录键 |
| `crates/forge-agents/src/install/` | 公开四个单项入口；内置复用既有 skill / expert 写入步骤，自定义整树新写字节级 copy 例程 |
| `lints/rules/forge-agent-single-source.yml`、`lints/rule-tests/*-test.yml` | 子规则 g 的 `files.ignores` 加 `crates/forge-agents/src/capabilities/**`（用户已批准）；rule-tests 只写规则本体正反用例；白名单不变 |
| `crates/forge-ui/src/skills_page.rs`、`experts_page.rs` | 新建、编辑、删除、启用开关、安装对话框与报告 |
| `crates/forge-ui/src/catalog.rs` | 列表合并内置与自定义，带来源与启用态；待更新 / 待卸载判定 |

## tiers 交付档位

- `function`：capabilities 模块的存储与校验，集成测试用临时目录。
- `internal-api`：forge-agents 单项入口，进程内组装验证。
- `ui`：写路径交互，release 截图走查。
- `chore`：lint 路径豁免与白名单不变。

## Goals

1. G1 自定义正本存储
   - AC: forge-agents 新增 capabilities 模块承载自定义正本（不新增 crate）：forge 根下 capabilities/skills/<name>/ 与 capabilities/experts/<name>.md；技能以目录为单位，根下必须有 SKILL.md，其余文件与子目录任意、不解释不校验；启用态记在 capabilities/manifest.json 的禁用名单，删除条目时同步从名单清理；每条目的 sha256（canonical 与各 Agent 上次安装的渲染摘要）记在独立的 capabilities/digests.json；manifest 缺失视为空自定义集，非法或不可读时视为空名单并报告、不阻断列出内置；目录键经 forge-infra 的 forge_dirs 登记并解析，不自拼路径（function）
   - AC: capabilities 模块公开读写 API：列出（含来源内置/自定义、启用态与摘要）、新建（名称限小写字母数字与连字符，不得与内置清单或既有条目重名）、读取、保存（单文件与整树）、删除、启用/禁用；写入原子（单文件临时文件加 rename，整树写临时兄弟目录加目录级 rename），失败不留半态；树内新建文件与子目录的路径不得越出 <name>/；保存时更新 canonical 摘要，保存自定义专家时对三个 Agent 定义 render_expert 干跑，失败则拒绝保存并报出原因；lint 子规则 g 的 files.ignores 加 crates/forge-agents/src/capabilities/**，规则本体与其余子规则不放宽（function）
   - AC: 存储有集成测试：临时目录下新建→读回一致（含多文件技能树）、禁用→列出为禁用、删除→不存在且名单与摘要已清理；名称非法、重名、缺 SKILL.md、树内路径越界、专家渲染失败被拒且零落盘；技能树摘要与文件遍历顺序、路径分隔符形态无关（按归一路径的 UTF-8 字节序排序）（function）
2. G2 按单项安装与卸载
   - AC: forge_agents::install 公开按单项安装/卸载入口：install_skill、uninstall_skill、install_expert、uninstall_expert，首参 Agent，环境用瘦身结构（作用域、用户级与项目级根、时钟），不含 exe / 执行器 / eager 清单，不做 hooks 校验，不触 MCP 登记、hooks、permissions、托管块；自定义技能整树字节级复制到 <skill_dir>/<name>/，符号链接与非常规文件拒装并报告，已装树与渲染结果不一致时整目录替换，卸载整目录移除，内置技能仍按 MANAGED_REL_PATHS；含项目级冲突备份；安装记录该 Agent 的渲染摘要、卸载清除（internal-api）
   - AC: 整体安装与卸载的遍历点改为「内置清单 + 自定义条目」：安装只含已启用的，卸载含全部（不论启用）；自定义条目由调用方经 capabilities 模块列出后注入 InstallRequest，run 不自己读 forge 根；自定义正本损坏时拒绝整装并报出损坏条目；无 manifest 即无自定义，既有 golden 不变；forge install 与界面口径一致（internal-api）
   - AC: 单项入口与遍历点有集成测试：临时目录安装→整树在且 digests.json 记下该 Agent 的渲染摘要、卸载→整目录清场且摘要条目清除，落盘内容与整体安装的对应产物逐字一致；手改落点后摘要不匹配；启用与禁用的自定义条目在整体安装/卸载中的取舍各一例；损坏正本拒绝整装且零落盘；含符号链接的树拒装且零落盘；正本删文件后再安装落点无孤儿；手改落点后摘要不匹配（internal-api）
3. G3 界面写路径
   - AC: 技能页与专家团页可新建自定义条目（名称 + 源文模板）、编辑源文与 Markdown 预览、保存；技能页的文件清单是文件树，可在树内新建文件与子目录；「待更新」的判定：按当前正本重渲染后的 sha256 不等于记录的渲染摘要；「被手改」的判定：落点现算的 sha256 不等于记录的渲染摘要；摘要记录缺失或不可读时状态为「未知」；页面展示摘要前 8 位（ui）
   - AC: 删除自定义条目带确认对话框；已安装到某 Agent 的，对话框列出落点并级联卸载（只卸技能/专家资产，不动 MCP、hooks、托管块），不留孤儿文件（ui）
   - AC: 启用开关只对自定义条目：禁用后该条目不可安装、已装的标「待卸载」并可一键卸载；启用恢复可安装；内置条目的启用不在本 spec（ui）
   - AC: 按单项安装/卸载：选一个或多个 Agent → 确认 → 后台执行 → 每条报告行与失败呈现 → 自动重扫并刷新徽标（ui）
   - AC: 内置条目在页面上标「内置」，只读不可编辑或删除（ui）
4. G4 质量门
   - AC: cargo gate 全绿；不新增 crate，forge-ui 的内部依赖仍只有 forge-agents 与 forge-mcp（chore）
   - AC: 界面走查使用 release 构建截图取证：新建、编辑、安装报告各一张（ui）
