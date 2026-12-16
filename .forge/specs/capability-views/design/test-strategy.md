# 测试策略：capability-views

```yaml
spec: capability-views
author: test-master
created: 2026-12
依据: spec.md（读面归属已裁决）、studio-shell-skills-experts/design/test-strategy.md 范式、install-kernel spec 子规则 g 语义、crates/forge-agents 现有测试落位（#[cfg(test)] 内联 + tests/install_run.rs）与 tempfile dev-dependency 现状
范围: 只管 forge-agents 侧（views 模块、HookDefinition 扩展、render.rs 两处 pub(crate) 提升）；消费方页面的测试归各自页面 spec
```

## 0. 总图：测试金字塔

```mermaid
flowchart TB
    subgraph pages["页面渲染与走查（归各页面 spec，本策略不覆盖）"]
        P1["技能页 / 专家团页 / Hooks 页 / MCP 页各自渲染视图结构<br/>ui 档截图走查，lint 子规则 d/e 守住页面无 Agent 分支"]
    end
    subgraph it["集成（灰盒，测试进程内组装真实模块，tests/ 落位）"]
        I1["hook_view 组合读面：tempdir 造 hooks 配置文件<br/>对同一目录同调读面（entry_preview / installed_entries）与视图，断言相等"]
        I2["mcp_view 组合读面：tempdir 造 MCP 注册/配置<br/>同调 mcp_registration / mcp_registered 与视图，断言相等"]
    end
    subgraph ut["单元（白盒，纯逻辑 + tempdir，#[cfg(test)] 内联）"]
        U1["钉表测试：HookDefinition fields ⊇ 各入口 required（含空 required 的 Agent）"]
        U2["skill_view / expert_view 纯组合：断言与 render_skill_files / render_expert 输出一致<br/>含条件派生两例（Codex openai.yaml、只读专家 sandbox_mode）"]
        U3["结构形态：四结构字段齐备、按入口标必填、purposes 覆盖每入口"]
    end
    U1 --> I1
    U2 --> I2
    U3 -.装配真值.-> I1
    it -.视图结构即页面数据源.-> P1
```

**不写的一层：无 e2e / 进程外自动化。** 理由：本 spec 被测物全部在 forge-agents 进程内——四个视图函数是纯函数或「纯函数 + 读面调用」，装配位置全部在测试进程内可达（tempdir 造盘 + 真实模块组装），无任何进程外协议面或真实应用装配链需要黑盒驱动；`ui` 档的页面渲染走查归四份页面 spec，本 spec 不设 ui 用例。层间不越级：skill_view / expert_view 能单元覆盖不升集成（它们的输入是 definition + 正本文本，读盘不在其内）；hook_view / mcp_view 必须集成（组合的读面本身读盘，tempdir 造盘是唯一真值来源，白盒单测绕开读面即违背 AC「与读面一致」的判据）。

## 1. 分层选型

判据从装配位置出发：被测物在测试进程内纯构造 → 单元；需组装真实跨模块（视图 + 读面 + 磁盘文件）→ 集成。

| 被测逻辑 | 层 | 依据 |
|---|---|---|
| 钉表：fields ⊇ 各入口 required；视图按入口标必填 | 单元 | 纯数据检查：遍历 `AGENTS` 的 `hook` 声明，无盘、无替身 |
| skill_view / expert_view（含条件派生判定复用 render.rs 两个 pub(crate) fn） | 单元 | 纯组合：输入是 `&AgentDefinition` + 正本文本，内部调 render_skill_files / render_expert（已是纯函数），全进程内 |
| 四个 `*View` 结构形态与 `purposes` 覆盖 | 单元 | 纯数据 |
| hook_view（组合 entry_preview / installed_entries） | 集成 | 读面读盘（hooks 配置/落点文件）；tempdir 造文件是唯一真值来源 |
| mcp_view（组合 mcp_registration / mcp_registered） | 集成 | 同上（MCP 配置/注册表文件） |
| render.rs 两处判定提升 pub(crate) | 单元（随 U2 条件派生用例覆盖） | 不单设用例——提升是可见性改动，行为真值由既有 render.rs 测试 + 本 spec 两例条件派生共同钉住 |
| 页面渲染视图结构 | （归各页面 spec） | spec 已裁决：消费方页面的测试归各自页面 spec |

**不需要集成的 AC**：G1-AC1（钉表，纯声明遍历）、G1-AC2（视图结构与 skill_view / expert_view，纯逻辑）、G1-AC4 的 skill/expert 一致性两例。**必须集成的 AC**：G1-AC3（hook_view / mcp_view 与读面一致）及 G1-AC4 中 hook/mcp 的一致性断言。

**预算配比**：单元 ≈ 75%（改动面 = 执行面，进提交门禁 `cargo test -p forge-agents`）；集成 ≈ 25%（改动 views.rs / 读面时收口跑，同进 cargo test 全量；无真机/走查预算——ui 档预算全归四份页面 spec）。快层（单元）随提交门禁自动执行，集成同 crate 测试一并跑但属慢层收口：改读面或视图装配时必须全跑，改页面时不触发本 crate。

## 2. 可测性缝（替身位置清单）

本 spec 被测物无外部进程依赖，替身需求极少：

| 依赖 | 缝 | 替身位置 |
|---|---|---|
| 磁盘文件系统（hooks 配置、MCP 配置/注册表、落点） | 读面函数的目录参数 | 测试进程内 `tempfile::tempdir`（禁读真实 HOME/APPDATA，现有 `prod-no-test-backdoor` 类规则守住） |
| 正本技能/专家文本 | 视图函数的内容参数 | 测试常量字符串（三夹具：含/不含 `disable-model-invocation`、只读/非只读 tools） |
| 读面模块 | 无需替身 | 集成测试组装**真实**读面——替身读面会使「视图与读面一致」断言恒真（不可红），铁律禁止 |
| render.rs 判定 | pub(crate) 进程内直调 | 无替身，真实函数 |

正式装配路径零测试痕迹：`pub(crate)` 提升只改可见性，不加任何 `#[cfg(test)]` 分支进生产判定；views.rs 生产代码无测试开关。**禁替身进正式代码**——读面未交付时不 stub 生产路径，处置见第 4 节。

## 3. 用例清单（AC → 用例 → 层 → 装配 → 断言）

编号 G{goal}.{ac 序}-{用例名}。层：U=单元（内联 `#[cfg(test)]`）、I=集成（`crates/forge-agents/tests/views_read_face.rs`）。断言全部禁弱断言（禁 `is_ok/is_err/is_some/is_none/!is_empty/len()>0` 断言当终态）——一律断言具体值或逐项相等。

### G1 定义与各能力视图

| AC | 用例 | 层 | 装配 | 关键断言 |
|---|---|---|---|---|
| AC1 钉表：fields ⊇ required，FieldSpec 不含必填 | G1.1-pin_table_required_in_fields | U | 纯遍历 `AGENTS`，不写死 Agent 数量 | 对每个 Agent 的每个 hook 入口：`entry.required` 中每个字段名都出现在该定义 `fields` 的字段名集合里（逐项断言，报出缺失字段名）；反向钉死：`FieldSpec` 结构体无 required 字段（编译期即真值，测试补一条「视图按入口把 required 字段标必填、非 required 字段不标」的逐字段相等断言） |
| AC1 required 为空的 Agent | G1.2-pin_table_empty_required | U | 纯遍历 | required 为空的入口：钉表断言平凡通过（不因空集 panic），且视图产物中该入口的必填字段列表 == 空集（逐项相等，非 !is_empty 的反面弱断言） |
| AC1 purposes 覆盖每入口 | G1.3-purposes_cover_entries | U | 纯遍历 | 每个 Agent 每个 hook 入口在 `purposes` 中恰有一条非空说明（逐入口查找，缺失报入口名） |
| AC2 四结构 + 视图函数纯逻辑 | G1.4-view_struct_shapes | U | 纯构造 definition + 正本文本常量 | 四个视图函数输出各自结构、不共用信封：SkillView 断言文件清单逐文件（名 + 文本 + 落点目录 + 状态字段值）；ExpertView 断言产物文本 == render_expert 产物、落点文件路径逐段相等；HookView/McpView 形态字段在 I 层判死。分臂纪律（只按形状枚举分臂）由 lint 子规则 d/e 机械守卫 + review，不设自动化用例 |
| AC2 skill_view 与 render_skill_files 一致 | G1.5-skill_view_matches_render | U | 纯构造 | 对 AGENTS 全量遍历：skill_view 输出的每个文件名、文本、落点目录与 `render_skill_files(def, content)` 产物逐项相等 |
| AC2 expert_view 与 render_expert 一致 + extra_fields 常量 | G1.6-expert_view_matches_render | U | 纯构造 | expert_view 产物文本/种类/落点与 `render_expert` 逐项相等；`extra_fields` 断言 == 定义常量逐字段相等（三 Agent 各验） |
| AC2/AC4 条件派生例一：Codex 技能 disable-model-invocation → openai.yaml | G1.7-codex_skill_conditional_yaml | U | 两个正本夹具：含 `disable-model-invocation` frontmatter / 仅正文提及 | 含 → SkillView 文件清单含 `agents/openai.yaml` 且内容 == render_skill_files 产物中同名文件；仅提及 → 清单不含该文件（清单逐项列出全集，非 Excludes 弱断言）；对非 Codex Agent 同夹具断言恒不产生该文件 |
| AC2/AC4 条件派生例二：只读专家 → sandbox_mode | G1.8-readonly_expert_sandbox_mode | U | 两个 tools 夹具：只读工具集 / 含写工具 | 只读 → ExpertView 含 `sandbox_mode` 字段且值 == render_expert 落盘值；含写工具 → 不含该字段（逐字段枚举断言）；复用路径：测试内联断言 pub(crate) 的 `is_readonly_expert` 与视图判定对同一 tools 输入一致 |
| AC3 hook_view 与读面一致 | G1.9-hook_view_matches_read_face | I | tempdir 造 hooks 配置与落点文件（按各 Agent 声明的 install.entries 装盘）；**同一临时目录**同调读面（entry_preview / installed_entries）与 hook_view | 对每入口逐字段断言：HookView 的事件名/匹配器/命令/文件落点/状态 == 读面同入口输出；字段说明列表 == 定义 `fields` 逐项（显示名、种类）；必填标注 == `input.required`；purposes == 定义对应条目 |
| AC3 mcp_view 与读面一致 | G1.10-mcp_view_matches_read_face | I | tempdir 造 MCP 配置/注册表；同调 mcp_registration / mcp_registered 与 mcp_view | McpView 的形态/落点或注册表说明/重复策略/条目文本/手工命令/状态 == 读面输出逐项相等；提示字段 == 声明侧常量 |
| AC4 hook/mcp 视图断言与声明及读面一致 | 由 G1.9 / G1.10 承载 | I | 同上 | 不另设用例——AC4 的 hook/mcp 半边即 AC3 的一致性断言，AC4 的 skill/expert 半边即 G1.5–G1.8 |

**三个 Agent 定义下同一入口的一致性（重点钉法）**：G1.9 中不写死单 Agent——对 `AGENTS` 全量遍历，每个 Agent 的 WorkerStart（及全部入口）在**该 Agent 自己的 tempdir 装盘**下取产物与落点，断言：① 产物/落点/说明与该 Agent 定义逐字段相等（三 Agent 之间互不相同即证明「来自定义」）；② 与读面同目录输出相等（证明「与声明一致」且不重写读面）。任何一处写死 Agent 名的断言都会被 lint 子规则 d/e 拦截——断言本身走 `AGENTS` 遍历 + `definition()` 字段。

### G2 页面接入

| AC | 用例 | 层 | 装配 | 断言 |
|---|---|---|---|---|
| AC5 页面渲染视图结构、无按应用分支 | — | （归各页面 spec） | — | 本 spec 不设用例；边界表述见第 4 节 |
| AC6 cargo gate 全绿、forge-ui 依赖面 | 质量门判据 | chore | `cargo gate` | 见第 5 节 |

## 4. 与消费方 spec 测试的边界 & 读面未交付时的顺序

### 边界表述（写进四份页面 spec 的对接约束）

- **本 spec（capability-views）**：钉死「视图函数输出 == 声明 + 读面」这一层——视图对同一输入的输出是确定真值，由 G1.5–G1.10 判死。
- **页面 spec**：只测一条对接断言——「页面取到的预览/数据 == 对同一 Agent 调视图函数的输出」；**不重复测视图内部**（不重验字段说明内容、条件派生、与读面的一致性——那些在本 spec 已判死，页面侧重复断言会形成双份维护且口径漂移）。页面侧的其余测试（渲染、交互、走查）与视图内部完全解耦：视图结构是纯数据，页面侧以固定结构字面量构造即可测渲染，不必真调视图函数（除那条对接断言外）。

### 读面尚未交付时的测试顺序

**裁决：不 stub。** 替身进正式代码违反铁律（替身只落测试进程且经组合根注入；给读面做可切换 stub 即在生产装配路径留测试痕迹），且替身读面会让 G1.9/G1.10 的「与读面一致」断言不可红。建议排序：

1. **第一波（不依赖读面，可先行）**：HookDefinition 扩展 + 全部单元用例（G1.1–G1.8）+ render.rs 两处 pub(crate) 提升。这一波独立可交付、独立可红。
2. **第二波（排在 studio-hooks-page / studio-mcp-page 的读面交付之后）**：hook_view / mcp_view 装配 + 集成用例 G1.9/G1.10。若读面晚于本 spec 落地，本 spec 就先交第一波，第二波挂起等读面——**不改为「先对替身读面测」的降级方案**；等待期内 views.rs 中 hook_view / mcp_view 可先落纯装配骨架但不合入其集成测试声称的「已完成」，避免假绿。
3. 页面 spec 的对接断言天然排在本 spec 第二波之后（页面消费视图结构）。

## 5. 质量门要点

- **lint 子规则 g**（forge-agents 公开函数首参须 `Agent`/`&AgentDefinition`）：views.rs 四个视图函数为新增 `pub fn`，首参一律 `&AgentDefinition`（或 `Agent`），经门面 `lib.rs` 公开；无路径豁免——本 spec 不新增豁免项，规则本体不放宽。四个 `*View` 结构是数据类型非函数，不在 g 命中面；render.rs 两处提升为 `pub(crate)` 不受 g 管（非 pub）。
- **lint 子规则 d/e**（`Agent::` 变体匹配臂/等值比较）：views.rs 与其测试同受控——测试断言走 `AGENTS` 遍历，不写 `Agent::Codex == ...` 类比较；条件派生用例用正本内容夹具区分，不用变体比较。
- **测试落位**：单元用例放 `#[cfg(test)] mod tests` 内联（views.rs、definition.rs 各自模块旁，对齐 hooks_config.rs / probe.rs 现状）；集成用例（G1.9/G1.10）落 `crates/forge-agents/tests/views_read_face.rs`（对齐 tests/install_run.rs 范式——跨模块真实组装 + tempdir，须走公开门面，不宜内联）。
- **dev-dependency**：`tempfile.workspace = true` 已在 crates/forge-agents `[dev-dependencies]`，集成测试直接用，**不新增 dev-dependency**；若集成测试需要构造正本夹具的现成工具，优先复用仓库既有测试常量，缺了再上会裁决，不无声引包。
- **禁弱断言**：全部用例断言具体值/逐项相等；「清单不含 X」类负断言一律写成「清单逐项 == 预期全集」，不用 `!contains` 当终态。
- **cargo gate**：G1-AC6 口径沿用「失败集 ⊆ 容器基线」，禁写「全绿」；forge-ui 不新增对 forge-agents 以外内部 crate 的依赖由依赖白名单审查判据守住。
