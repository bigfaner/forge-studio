# defect-backlog-1 形式化核验：不变量抽取、状态穷举与反例检验

> 核验面：manifest 状态机（Goal #1）、frontmatter 词法状态机（Goal #1）、`<target>` 两段消歧（Goal #2）、`spawn_and_collect` 异常收尾（Goal #3）、开库与并发（Goal #4）。
> 本文只做推演与边界审计；所有代码事实带 `file:line`（以当前 HEAD 为准），不改源码。

---

## 1. Goal #1：安装/卸载轻量清单（manifest）状态机

### 1.1 状态模型

记号（按宿主 × 范围的落点子树建模，宿主间互不相交，见 `crates/forge-cli/src/install/host.rs:29-74` 的四个 `Layout` 分支）：

- `F`：落点子树内的文件集合；`D`：目录集合。
- `P ⊆ F ∪ D`：**预存集**——首次 `install` 之前盘上已存在的路径（含预存空文件、预存空目录）。manifest 落点自身若先于首次安装存在，也属于 `P`。
- `M`：manifest 记录的「本应用新建」集合。manifest 是唯一持久化状态，进程死亡后 `M` 只存在于 JSON 文件中。
- 操作：`install(policy)`、`uninstall`、外部用户修改 `E`（任意文件/目录增删改）。

当前代码形态（清单未落地前的口径来源）：

- 托管块安装：`block::install` 在既有文件上原位替换或追加托管块（`crates/forge-cli/src/install/block.rs:32-51`）；`block::uninstall` 摘块后**若剩余内容 trim 后为空则删文件**（`block.rs:67-70`）。
- 技能卸载：直接 `remove_file` 后剪枝父目录（`crates/forge-cli/src/install/skill.rs:11-24`）——这正是台账 `403683c6` 要修的「误删预存空文件/空目录」根因。
- 专家安装：无 `MARKER` 的既有文件跳过（`crates/forge-cli/src/install/expert.rs:56-64`）；卸载时含 `MARKER` 才删文件并剪枝子目录（`expert.rs:71-89`）。
- Antigravity `DuplicatePolicy::Overwrite`：JSON 与专家文件均覆盖写入（`host.rs:76-81`、`expert.rs:65-66`）。

### 1.2 manifest 状态机

```mermaid
stateDiagram-v2
    [*] --> NoManifest: 盘上无清单文件
    NoManifest --> Partial: install(部分写入后失败)
    NoManifest --> Clean: install(全部成功)
    Partial --> Partial: install 重试(逐项补记)
    Partial --> Clean: install 成功
    Clean --> Clean: install 重试(登记不回退)
    Clean --> Removed: uninstall
    Partial --> Removed: uninstall(保守摘块+只删 M∩∅ 新建)
    Removed --> NoManifest: 清单已移除
    NoManifest --> Conservative: uninstall(历史无清单)
    Conservative --> NoManifest: 保留空文件/空目录, 不报错
    Removed --> [*]
```

状态转移必须满足的机械规则（每条均可机械检验）：

- **R1（登记单向）**：`install` 只向 `M` 增加路径，从不把 `M` 中已有路径移出或改判为「预存」。这是 `install→install→uninstall` 幂等的核心：第二次 install 时上次新建路径已存在，若按「安装前存在即预存」重新扫描登记，会把自家新建物误归 `P`，卸载后残留。
- **R2（登记判据为写前快照）**：对每个即将写入/创建的路径 p，登记判据是**本次写操作发生前** `exists(p)` 的值，不是本次 install 开始时的快照（同一次 install 内，前面的步骤可能已创建父目录）。
- **R3（预存集判据）**：首次 install 时 `P = 盘上既有集合`，且 `P` 不持久化——`M` 的补集语义即可推出：卸载时「不在 M 且存在」的一律视为别人内容。
- **R4（删除守卫双条件）**：卸载只删除同时满足 `p ∈ M` 且 `p 当前为空（文件）或空目录` 的路径；不空即留并在报告中说明。此条把 I1 变成机械可判定：任何不在 `M` 的路径永远不会进入删除分支。

### 1.3 三条核心不变量的论证与反例

**I1（不碰别人的内容）**：任意 `p ∈ P`（含预存空文件、预存空目录、Antigravity `Overwrite` 覆盖写入前的既有文件）在任意 `install/uninstall` 交替序列后不被删除。

- 论证：卸载的删除入口只有三处——清单路径删除（受 R4 双条件守卫，`p ∈ M` 才进入）、托管块摘除后的空文件删除（`block.rs:68-69`）、专家文件删除（`expert.rs:77-78`，含 `MARKER` 才删）。预存文件要么不在 `M`（R3），要么因含托管块只被摘块保留为空文件（spec §2.1 明文）；预存目录不在 `M`，`prune_dir_if_empty`（`mod.rs:94-96`）只在空时 `remove_dir`，且空目录保留口径由 manifest 明确豁免。
- 反例 CF1（**当前代码已违反、manifest 修复后仍需收口的缝隙**）：用户预存了空指令文件 `CLAUDE.md`（无托管块）。历史无清单口径下 `block::uninstall` 对无块的文件 `locate` 返回 `None` 直接 `Ok(())`（`block.rs:59-60`）——保留，成立。但**预存文件里恰好只有托管块内容**（用户手动粘贴过 forge 文本但从未经 manifest 安装）：当前 `block::uninstall` 摘块后剩余为空 → `remove_file`（`block.rs:68-69`），删掉了预存文件。机械前置条件：盘上存在含完整 BEGIN/END 标记的文件且无 manifest。收口约束：无清单保守口径下，摘块后变空的文件**保留空文件**（spec 已明文），实现不得复用 `block::uninstall` 的删空分支，需带「是否允许删空」参数或返回剩余文本由上层裁决。
- 反例 CF2：跨宿主共享项目根。Claude Project 写 `PROJECT/.claude/agents/architect.md`，Antigravity Project 写 `PROJECT/.agents/agents/architect/agent.md`（`host.rs:39-46` vs `host.rs:65-72`）。两落点子树不相交，manifest 按（宿主 × 范围）分离后天然隔离。机械前置条件：无（两落点由 `host::layout` 静态决定）。收口约束：manifest 落点必须含宿主 × 范围标识，且 Antigravity 卸载剪枝 `agents/<name>/` 子目录时只能剪**登记为新建**的子目录（spec §2.1 明文），否则 Claude 与 Antigravity 共用 `PROJECT/.agents` 类第三方目录时会互删。
- 反例 CF3：同一父目录既被用户预存又是新建物的父目录。例如用户预存了 `skills/` 目录，安装在其下新建 `skills/grilling/SKILL.md` 并登记。卸载按逆序删文件后剪枝父目录——若 `skills/` 不在 `M`（R3 正确登记），剪枝无害；若实现把「install 期间 `create_dir_all` 创建的目录」一律登记为新建，而 `create_dir_all` 对已存在目录返回成功（`block.rs:95`），判据必须用 R2 的**写前 `exists`** 而非「本次调用创建」。机械前置条件：预存目录 ⊂ 新建文件的祖先链。收口约束：R2 是 I1 在该场景成立的充分条件。

**I2（全新全删净）**：安装前 `P ∩ Target = ∅` 且无外部新增时，任意次 install 后 uninstall 清除所有新建文件、新建空目录及清单自身。

- 论证：全新安装下所有写入路径均满足写前不存在 → 全部入 `M`（R2）；uninstall 逆序删除 `M` 中每项，文件先删、目录因无外部新增必然为空可剪枝，最后 manifest 自身删除；manifest 所在目录若为新建且变空同步剪枝（spec §2.1「卸载收尾」）。
- 反例 CF4（**半态 manifest，最关键**）：install 中途失败（如 expert 第 4 份渲染报 `UnmappedTool`，`render.rs:75/83`），manifest 只登记了前 3 份 + 部分目录。此时必须保证：(a) manifest 已随每个成功写入**同步落盘**（不能等 install 全部成功才写清单，否则进程崩溃后 M 全丢）；(b) 失败后重试 install 逐项补记（R1 只增不减）；(c) 半态下 uninstall 也能按已登记子集正确收尾并报「未完全安装」诊断。机械前置条件：install 序列在第 k 步抛错，k < 总步骤数。收口约束：**manifest 写入必须是「每项写盘成功后立即追加并原子落盘」**（复用 `write_atomic`，`block.rs:93-105`），禁止内存攒批到最后一次写。
- 反例 CF5：新建目录内后来被用户放了无关文件。`M` 含目录 d，用户在 d 下放了 `notes.txt`。uninstall 遇 d 非空（R4 双条件）→ 保留 d 并报告，**不递归删除**。机械前置条件：`M ∋ d` 且 `d` 含非登记文件。收口约束：目录剪枝只允许 `remove_dir`（失败即留，`mod.rs:94-96` 的尽力而为语义），严禁 `remove_dir_all`。
- 反例 CF6：清单路径跨平台规范化漂移。manifest 记 `HOME\.claude\agents\architect.md`，卸载时重装路径以 `HOME/.claude/agents/architect.md` 形态出现（Windows 两种分隔符等价）。机械前置条件：同一逻辑路径以不同分隔符/盘符大小写两度进入比较。收口约束：manifest 内路径**以写入时 `Layout` 派生的同一 `PathBuf` 存储**，比较按 Rust `Path::components` 语义（与 spec「断言按 Path 分量比较」同口径，§2.1 最低测试矩阵），并在读取 manifest 时对每项做 `Path::new(...)` 重解析而非字符串比对；大小写折叠仅在 Windows 分支采用 `exact_path_key` 同款口径（`crates/forge-infra/src/project_key/mod.rs:192-203`）。
- 反例 CF7：清单自身被用户删除后再 uninstall。状态机回到 `NoManifest → Conservative`（无清单保守口径），托管块摘除、专家标记文件照常卸载、不报错（spec §2.1 明文）。机械前置条件：`install` 成功后用户删 `.forge-studio-manifest.json`。收口约束：uninstall 必须把「清单缺失」视为合法入口而非错误，且**不得**因缺清单跳过专家标记与 `SKILL.md` 的正常卸载。

**I3（幂等与历史保守）**：`install→install→uninstall` 与 `install→uninstall→install→uninstall` 收敛；无清单历史态 uninstall 不删空指令文件与既有空目录、不报错。

- 论证：第一条由 R1 保证——第二次 install 遇已存在路径不改登记；第二条：首次 uninstall 后 `M` 全空、清单已删，第二次 install 重新登记一轮新建（此前预存的空文件/空目录不在新 `M`），uninstall 只删新 `M`，收敛到同一终态「预存物保留、应用物删净」。历史保守口径由 CF1 的收口约束 + `skill::uninstall` 改为「清单在 → 按清单删；清单不在 → 保留空文件」（当前 `skill.rs:11-24` 无条件删文件，是 I3 的直接反例，须修）。
- 反例 CF8（**Antigravity Overwrite 的判定缝隙**）：首次 Antigravity 安装时 `agents/<name>/agent.md` 不存在（入 `M`），但父目录 `agents/<name>/` 已被用户预存。用户随后手动改写 `agent.md`。卸载时按 `M` 删文件（文件是本应用新建，删）、目录非 `M` 不剪——用户空目录残留，符合 I1 但用户可能期待删净。机械前置条件：目录预存 + 文件新建 + 用户改写。收口约束：spec §2.1 已裁决「目录仅在清单登记为新建且已空时剪枝」，本反例属**裁决范围内行为**，实现只需在卸载报告中列明「保留的预存目录」，无需改口径；但集成测试矩阵须覆盖该组合，防止实现顺手把预存目录一并登记。

### 1.4 边界穷举小结（每条 = 机械前置条件 → 期望行为）

| # | 前置条件 | 期望 |
|---|---|---|
| B1 | 预存空指令文件，无清单 | 保留空文件，不报错（spec 明文） |
| B2 | 预存文件含完整托管块，无清单 | 摘块后保留空文件（CF1 收口，**当前代码反例**） |
| B3 | 预存目录是新建文件父目录 | 目录保留（R2 + R4） |
| B4 | 新建目录被用户塞入文件 | 目录与文件全保留并报告（CF5） |
| B5 | install 第 k 步失败后半态 | 已写入项全部在 manifest，可安全卸载（CF4） |
| B6 | 双宿主共用项目根 | 落点子树不相交 + manifest 按宿主分离（CF2） |
| B7 | 分隔符/盘符大小写漂移 | Path 分量比较（CF6） |
| B8 | 清单文件被删后 uninstall | 保守口径，不报错（CF7） |

### 1.5 JSON 配置文件「新建且卸空即删」不变量（I4，裁决 2 引入）

**管辖对象**：`.mcp.json`（Claude Project）、`.gemini/config/mcp_config.json`（Antigravity User）、`.agents/mcp_config.json`（Antigravity Project）、`.gemini/antigravity-cli/settings.json`（Antigravity User）。路径统一相对 `scope_root`（`home_root` 或 `project_root`）派生（与 `host.rs:29-74` 落点表同源），全部纳入 manifest 新建管理。

**I4（新建且卸空即删）**：manifest 记录为新建（安装前不存在）的 JSON 配置文件，卸载在成功移除本应用键值后，当且仅当满足「卸空」判据时删除该文件，并按 R4 双条件剪枝本应用新建且已空的父目录链。

**「卸空（无其它用户数据）」的形式化界定**——设 `root` 为移除本应用键值**后**的 JSON 根对象（解析为 `serde_json::Map`）：

- **mcpjson 类**（`crates/forge-cli/src/install/mcpjson.rs:74-81` 移除 `mcpServers.forge` 后）：
  - `root["mcpServers"]` 不存在、为 `null`，或为空对象（`Map::is_empty()`）；**且**
  - `root` 除 `mcpServers` 外不存在任何其它键（`root.as_object().map(|m| m.len() <= 1)`）。
  - 即 `root` 语义等价于 `{}` 或 `{"mcpServers": {}}` 或空。
- **permissions 类**（`crates/forge-cli/src/install/permissions.rs:48-61` 移除 `"mcp(forge/*)"` 后）：
  - `permissions.allow` 为空数组；**且**
  - `permissions` 对象除 `allow` 外无其它键（用户 `deny` 等键存在即非卸空，`permissions.rs:167-169` 测试锚点）；**且**
  - 顶层对象除 `permissions` 外无其它键（用户 `theme`、`nested` 等键存在即非卸空）。

任一条件不满足 → 保留文件（只保留条目移除后的状态），不删除。判据全部为对**解析后的 JSON 语义对象**的机械判定，与键序、空白无关（沿用 `permissions.rs:1-2`「JSON 语义等价」口径）。

**状态机扩展**：JSON 配置文件在 §1.2 状态机上多一个终态分支——`Clean/Partial --uninstall--> Removed(删文件+剪枝) | Kept(卸空判据不满足, 文件保留但条目已移除)`。`Kept` 态下文件虽在 manifest 中登记为新建，但**不再删除**（用户数据介入，I1 优先于 I2）。

**反例检验（逐条对照 I1 / I2）**：

- **J1（用户手工往 `.mcp.json` 新增另一个 MCP 服务或顶层键）**：manifest 中该文件登记为新建，但卸载时移除 `mcpServers.forge` 后 `mcpServers` 非空（其它服务键）或顶层有其它键 → 卸空判据不满足 → 仅删 `forge` 条目、保留文件与全部用户键。机械前置条件：安装后用户编辑该 JSON 增键。**不违背 I1**（用户内容保留）；**I2 不受影响**（I2 的前提「无外部新增」被用户编辑打破，I2 对该文件不再主张删净）。实现关键：删除判定必须发生在**移除条目并重序列化后**的语义对象上，不得依据安装时快照。
- **J2（安装前盘上已有空 `{}` 或 `{"mcpServers":{}}`）**：文件存在 → 不满足 R2 写前不存在判据 → 不入 manifest → 卸载后保留文件、不删。**I1 成立**（R3 补集语义：不在 `M` 的路径永不进入删除分支）；即便该文件卸载后语义等价于「本应用创建的空壳」，因它属于预存集 `P`，I1 优先。实现注意：`read_servers` 对空文本返回空对象（`mcpjson.rs:91-99`），判据须用「安装前 `exists()`」而非「安装前内容为空」。
- **J3（Antigravity User 全新安装连带新建 `~/.gemini/antigravity-cli/` 与 `~/.gemini/`）**：settings.json 与两级父目录均写前不存在 → 全部入 `M`（R2）。卸载：移除 `mcp(forge/*)` 后若卸空（J1/J2 条件均不成立）→ 删 settings.json → 剪枝 `antigravity-cli/`（空）→ 剪枝 `.gemini/`（若 `.gemini/config/` 下仍有 mcp_config.json 等其它内容则非空保留）。**I2 成立**（全新全删净、不留空壳）；**I1 不受侵犯**（剪枝仅对 `M` 中目录且已空，R4）。实现关键：父目录链剪枝必须逐级沿 `M` 成员判定，`~/.gemini/config/` 含 mcp_config.json（同为新建）须先于 `~/.gemini/` 处理——逆序删除（spec.md:34）天然给出「先文件、再深目录、再浅目录」次序 ✓。
- **J4（用户手工把新建的 settings.json 改坏为非法 JSON 后再卸载）**：`permissions::uninstall` → `read_allow` 解析失败 → `io::ErrorKind::InvalidData`（`permissions.rs:80-84`）→ 卸载**零删除、不吞错**（文件内容原样保留，报错上抛）。**I1 成立**（fail-closed：无法证明卸空就不删任何东西）；I2 在此前提失效下不适用。同构事实：mcpjson 侧非法 JSON 同样 fail-closed（`mcpjson.rs:100-104`，测试锚点 `mcpjson.rs:306-321`）。实现关键：解析失败路径必须**先于**任何删除动作（现状代码顺序已满足：read → modify → write，删除动作是新增的尾步，须置于全部成功之后）。

**I4 与 manifest 写入时序的交互**：JSON 配置纳入 `M` 后，CF4 的「逐项同步落盘」同样适用于 JSON 文件——`mcpjson::install` / `permissions::install` 每次写盘成功后即追加 manifest，半态下卸载仍能按已登记子集正确处理。

---

## 2. Goal #1：frontmatter 顶层闭合与块标量词法状态机

### 2.1 现状（反例来源）

当前 `split_at_closing_delimiter`（`crates/forge-cli/src/install/render.rs:159-167`）用字符串 `split_once("\n---\n")` + `strip_suffix("\n---")`，无行首锚定、无 CRLF 支持、无块标量感知。逐项核验：

- `rest.split_once("\n---\n")` 会命中**任意位置**的 `\n---\n`，包括缩进行（`\n  ---\n`？——不会，`"  ---"` 前是空格，子串 `\n---\n` 不匹配 `\n  ---\n`；但 `\n----\n` 中含 `\n---`，`split_once("\n---\n")` 要求第四字符为 `\n`，`----` 第四字符是 `-`，不命中 ✓）。
- **CRLF 反例**：`"---\r\nname: a\r\n---\r\nbody"`——`strip_prefix("---\n")` 失败（render.rs:124），直接 `MalformedFrontmatter`。spec 要求兼容 CRLF（spec.md:25）。
- **EOF 无尾换行**：`"---\nname: a\n---"`（无尾 `\n`）——`split_once("\n---\n")` 未命中，`strip_suffix("\n---")` 命中，body 为空 ✓（现行为正确）。
- **块标量未感知（核心缺陷）**：`description: |` 的值里独立成行的 `---` 会被 `split_once("\n---\n")` 误判为闭合定界符——`split_once` 找**第一个**命中处，把块标量值中间截断。spec 要求值内容吸收（spec.md:27）。

### 2.2 最小行状态机定义

输入按行扫描（行 = 以 `\n` 结尾的段，容许 `\r\n`，先做行级 `strip_suffix('\r')` 归一，**不改字节内容只改判定**）：

```
状态 ∈ { Start, InHeader, InBlockScalar(min_indent: usize), Closed, Malformed }

Start:
  line == "---"            → InHeader          // 顶格，已含 CRLF 归一
  line != "---" (含 "----") → Malformed        // spec：首行须顶格 ---

InHeader:
  line == "---"            → Closed            // 顶格独立成行闭合
  line 匹配 ^(\s*)(|)[-+0-9]? 后继块标量头   → InBlockScalar(该行后续内容的最小缩进)
  其他                     → 留在 InHeader     // 字段行 / "  - " 列表行

InBlockScalar(min_indent):
  line == "---" 且当前行缩进 < min_indent    → Closed   // 只有**缩进低于块标量最小缩进**的顶格 --- 才是闭合
  line 缩进 ≥ min_indent 或为空行            → 留在 InBlockScalar
  缩进 < min_indent 的非空非"---"行          → Malformed（YAML 语法错误，fail-closed）

Closed: 吸收。此后正文任意 `---` 一律原样保留（render.rs:188-193 的 body 透传已保证）。
Malformed: 返回 RenderError::MalformedFrontmatter（render.rs:33/165）。
```

块标量头识别仅限显式块指示符 `|`、`>` 及其 chomping/缩进修饰 `|-` `|+` `>-` `>+` `|2` `|+2`。**明确界定**：引号跨行标量（`"..."` / `'...'` 内的 `---`）不在本 spec 支持范围——`render.rs:134-153` 的逐行 `split_once(':')` 解析器本身不支持多行引号值，正本资产（`expert.rs:11-40` 的 7 份 `include_str!`）也全部使用块标量或单行值。此取舍须在 spec/文档中显式标注为「语法支持范围」而非缺陷。

### 2.3 反例穷举与裁决

| # | 输入形态 | 期望 | 属不变量还是支持范围 |
|---|---|---|---|
| L1 | 首行 `---\r\n` | 进入 InHeader | **不变量**（spec.md:25 明文兼容 CRLF） |
| L2 | 闭合 `---` 后接 EOF、无尾换行 | Closed，body 空 | **不变量**（spec.md:26「或 EOF」） |
| L3 | 缩进 `  ---` | 非闭合，留在 InHeader → 最终 Malformed | **不变量**（spec.md:26 明文） |
| L4 | 四横线 `----` 顶格 | 非闭合；若作首行则 Malformed | **不变量**（spec.md:26 明文） |
| L5 | 块标量值中空行后紧跟顶格 `---` | 空行结束块标量（空块标量值），顶格 `---` 是闭合定界符 | **不变量**（YAML 语义：空行后缩进归零即块结束） |
| L6 | 块标量值内缩进行中独立成行的 `---` | 值内容，吸收 | **不变量**（spec.md:27 核心诉求） |
| L7 | chomping 指示符 `\|-` `\|+` `>-` `>+`（含 `+` 保留全部尾换行） | 正确解析 | **不变量**（正本资产在用的块头形态） |
| L7b | 显式缩进指示符 `\|2`、`\|+2` | **不支持**：按无块标量头处理，落入 `MalformedFrontmatter`（fail-closed） | **支持范围**（显式标注，与 architecture.md §1.1 一致） |
| L8 | 双/单引号跨行标量内的 `---` | **不要求支持**（解析器单行值），遇之按普通字段行处理 | **支持范围**（显式标注，见 2.2） |
| L9 | 正文内 Markdown `---` 分割线 | 原样保留 | **不变量**（spec.md:27 末句） |
| L10 | 首行 `--- `（尾随空格）或 `---x` | Malformed | **不变量**（顶格独立成行严格判定） |

**必须封闭的不变量归纳**：闭合定界符判定 = 「行级、CRLF 归一后、顶格、恰为三个 `-`、后接 `\n`/`\r\n`/EOF」；块标量状态使 L5/L6 不提前截断；其余形态 fail-closed 到 `MalformedFrontmatter`。注意 L5 与 L3 的差别即「行内缩进上下文」——纯字符串匹配（现状）无法区分，这是必须引入行状态机的形式化理由。

---

## 3. Goal #2：`<target>` 两段消歧不变量

### 3.1 现状消歧链

CLI 层 `normalize_target`（`crates/forge-cli/src/worktree/mod.rs:40-47`）：名称形态 → 原样透传；否则按 cwd 拼绝对路径。infra 层 `resolve_target`（`crates/forge-infra/src/worktree/paths.rs:42-63`）：名称形态且注册表按 `worktrees_root/target` 命中 → 返回；否则按**原始字符串**精确匹配注册表（第二次 `find_exact_worktree_entry`）；未命中 → `ERR_TARGET_NOT_REGISTERED`。再兜底 `resolve_target_entry` 的 `canonicalize_existing_ancestor` 归一匹配（`shared.rs:69-80`）。

### 3.2 不变量与反例

**D1（确定性/无歧义）**：消歧函数对同一（entries, root, cwd, target）输入恒返回同一 entry 或同一错误码。当前实现是纯函数链（`paths.rs:47-62` 无环境读取），成立 ✓。

**D2（优先级）**：名称形态命中注册表优先于 cwd 归一路径匹配。反例碰撞：`worktrees_root/sub/dir` 与 `cwd/sub/dir` 同时已登记，target=`sub/dir` 满足名称形态 → 走注册表命中 `worktrees_root/sub/dir`（`paths.rs:49-58` 先于 `paths.rs:59`）。机械前置条件：两个已登记 entry 的 path 分别等于两处拼接结果。裁决：spec 流程图（spec.md:52-61）明确「注册表优先」，行为正确；但**测试矩阵必须包含该双登记碰撞用例**，否则优先级属未钉死实现细节。

**D3（`./sub/dir` 与 `sub/./dir` 的词法形态——关键）**：谓词 `is_name_form`（`mod.rs:49-55`）只检查「非空、非绝对、无 `..` 段」——**`.` 段不在否定清单里**：

- `./sub/dir`：非空、非绝对（不以 `/` `\` 或 `C:` 开头）、无 `..` 段 → **满足名称形态谓词** → 走注册表分支：`join_relative_segments(root, "./sub/dir")` 得 `root/./sub/dir`（`paths.rs:28-30` 只替换分隔符，不归一 `.`）→ `exact_path_key` 只归一分隔符/尾斜杠/大小写（`project_key/mod.rs:192-203`），**不消 `.`** → 与注册表里的 `root/sub/dir` 键不相等 → 未命中 → 落到第二次按原始串匹配（`paths.rs:59`，target=`./sub/dir` 也对不上）→ 交给 `canonicalize_existing_ancestor` 兜底（`shared.rs:77`，`fs::canonicalize` 会消 `.`）→ **命中，但走的是第三层兜底而非 spec 流程图的 R2 分支**。
- `sub/./dir`：同理满足形态谓词 → 注册表分支拼出 `root/sub/./dir` → 键不匹配 → 同上经 canonicalize 兜底命中。

结论：两者**最终行为正确但消歧路径与 spec 流程图不符**（「未命中按 cwd 归一」应该是 CLI 层 `absolute()` 拼接，实际是 infra 层 canonicalize 兜底救回；且若 entry 只登记在 cwd 下而 canonicalize 恰好也消得对，行为仍对）。**已裁决（裁决 3）**：谓词同步否定 `.` 段（`segment == "."`），使 `./sub/dir`、`sub/./dir` 直接落入 cwd 归一分支（`mod.rs:44` 的 `cwd.join("./sub/dir")` 经 `Path` 组件语义等价 `cwd/sub/dir`，与 `exact_path_key` 对齐），与流程图严格一致；第三层 canonicalize 兜底降级为防御层。

**D4（`--worktrees-root` 覆写）**：CLI 层 `worktrees_root` 先 `absolute(cwd, root)`（`mod.rs:84-87`），infra 层 `effective_worktrees_root` 直接采用覆写值（`paths.rs:7-12`）。不变量：覆写根只影响注册表分支的拼接基（`paths.rs:50-55`），不影响 cwd 归一分支。反例：`--worktrees-root D:\custom` + target=`sub/dir` 且 worktree 登记在 `cwd/sub/dir`——名称形态命中注册表用 `D:\custom\sub/dir` 键未命中 → 原始串匹配 `sub/dir` 未命中 → canonicalize 兜底按 target 字符串归一 → `cwd/sub/dir` 命中 ✓（兜底无 root 参与，`shared.rs:77-78`）。成立。

**D5（Windows 盘符相对路径 `C:foo`）**：`is_windows_drive_absolute`（`paths.rs:15-18`、`mod.rs:57-60`）把 `C:foo` 判为绝对 → 不满足形态 → 走 cwd 归一：`absolute(cwd, Path::new("C:foo"))`——`Path::is_absolute()` 在 Windows 对 `C:foo` 返回 **false**（有盘符无根）→ `cwd.join("C:foo")` 在 Windows 语义下**替换盘符**得 `C:foo`（join 遇带盘符的相对路径会丢弃前缀），归一结果非预期且非确定于 cwd。机械前置条件：Windows + target 形如 `<盘符>:<相对段>`。**已裁决（裁决 3）**：归一入口对「带盘符但非绝对」的输入显式拒绝报错，绝不进入 `cwd.join`。

**D6（大小写/符号链接归一）**：`exact_path_key` Windows 折叠大小写、Unix 保留（`project_key/mod.rs:189-203`）；符号链接不在此层消解，由 `canonicalize_existing_ancestor` 兜底（`shared.rs:77`）。不变量：注册表键比较与最终 canonicalize 比较的**大小写口径必须一致**——现状一致（同一 `find_exact_worktree_entry`），成立。

### 3.3 结论

两段消歧的确定性与优先级由 `paths.rs:47-62` 的顺序结构机械保证；须收口的是 D3（`.` 段谓词缺口，行为对但路径与 spec 流程图不符）与 D5（盘符相对路径进入 `join` 的未定义行为），两者已列入文末「需确认」节。

---

## 4. Goal #3：`spawn_and_collect` 异常收尾活性与安全性

### 4.1 现状代码事实（`crates/forge-infra/src/ports.rs`）

- 读线程：`thread::spawn(read_pipe_to_string)` × 2（ports.rs:71-72），线程体 `read_to_end` 直到 EOF（ports.rs:110-117）。
- `try_wait` 错误路径：`kill → wait → join ×2`（**无界 join**，ports.rs:84-92）。
- 超时路径：`kill → wait → join stderr（无界）→ 只带 stderr 摘要`（ports.rs:94-101）——**stdout 完全丢弃**，且与 spec「两条异常路径均携带 stdout 与 stderr 摘要、两者可明确区分」（spec.md:78）不符。
- 成功路径：`join ×2`（ports.rs:77-81，也无界）。

### 4.2 四类异常交错下的统一收尾论证

设统一收尾函数 `finalize(child, stdout_reader, stderr_reader, budget: Duration) -> (Option<i32>, String, String, Vec<诊断>)`：

**① 超时**：`kill` 后直接子进程必死（Unix SIGKILL / Windows TerminateProcess），`wait` 有限期返回。活性风险全在读线程（见③）。收尾必须在 `budget` 内 join 两个读线程，超限放弃 join 并诊断「读线程未在时限内退出」（spec.md:77）。**线程泄漏是可接受的**：放弃 join 的读线程随进程退出回收（进程生命周期 = CLI 命令生命周期），不产生跨请求累积。

**② `try_wait` I/O 错误**：Windows 上 `try_wait` 失败通常意味着子进程句柄已失效（如 GetExitCodeProcess 失败）——子进程已不可信，视同超时路径走同一 finalize（kill 尽力而为，错误吞掉记诊断）。反例：现状 ports.rs:84-92 的无界 join 在此路径同样可被③击穿——**统一化后此路径与超时共用同一段有界代码，正是 spec 的动机**。

**③ 孙进程继承管道写端（核心活性反例）**：直接子进程 spawn 了孙进程并退出，孙进程持有 stdout/stderr 写端句柄。`kill(child)` 只杀直接子进程；POSIX 管道写端在孙进程存活期间不关闭 → `read_to_end` 永不 EOF → 无界 join **永久死锁**。Windows 同理（继承句柄）。机械前置条件：子进程 `spawn` 孙进程且孙进程存活超过 join 预算。这是现状代码 ports.rs:78-79/87-88/97 的实打实死锁路径。收尾函数必须在预算到期后放弃 join，**已收字节不丢失**：`read_pipe_to_string` 线程体内的 `buffer` 无法从外部取回（线程返回值卡在未 join 的 `JoinHandle`）——**收口约束（实现关键）**：读线程须改为把「当前已收字节」写入 `Arc<Mutex<Vec<u8>>>`（或 `Arc<Mutex<String>>`）共享缓冲，主线程放弃 join 前从共享缓冲摘取快照；否则「已收字节不丢失」不变量在放弃 join 分支**结构性不可满足**。

**④ `kill()` 返回错误**：两种成因——进程刚好自行退出（Windows 上 kill 对已退出但未 wait 的句柄仍成功；Unix 上 ESRCH 可能出现）与权限/句柄异常。不变量：kill 失败**不得中断收尾序列**——后续 `wait` 仍会回收僵尸/句柄（Unix）或 reap（Windows），读线程 join 照常执行。现状 `let _ = child.kill(); let _ = child.wait();`（ports.rs:85-86/95-96）已符合；统一收尾须保留「尽力而为 + 诊断记录」口径，不得因 kill 错误提前 return。

### 4.3 双线程排空顺序：串联等待 vs 共享截止时间

两种设计对比：

- **A（串联 join，各给固定预算 B）**：先 join stdout 至多 B，再 join stderr 至多 B。若两个读线程同时卡死（孙进程继承了两条管道写端——常态是同时继承），总延迟 **2B**；若只给总预算 B 串行分配，第二个线程实际只拿到剩余时间。缺点：延迟翻倍或预算不均。
- **B（共享 `Instant` 截止时间）**：收尾入口捕获一次 `deadline = Instant::now() + budget`，两次 join 各自等待 `deadline - now()`。两线程并行阻塞在各自管道上，join 只是等它们**各自**退出；总延迟上界 = budget（任一线程先退出立即回收，另一线程最多等到 deadline）。**结论：采用 B**。spec 「有界等待上限」语义要求总延迟常数上界，只有共享截止时间能给出「总延迟 ≤ budget」的单点上界；串行固定预算给出 2B。实现形态：`join_timeout(handle, deadline.saturating_duration_since(Instant::now()))`（channel + recv_timeout 或平台 join_timeout 均可），两次调用共用同一 `deadline` 变量。

### 4.4 不变量清单

- **V1 活性**：任意异常路径总延迟 ≤ timeout + kill/wait 上界 + budget（常数），永不死锁。反例（现状）：ports.rs:97 无界 join 可无限阻塞（③）。
- **V2 已收字节不丢失**：错误携带的 stdout/stderr 摘要包含收尾时刻已到达的全部字节（③收口约束的共享缓冲）。
- **V3 严格可区分**：stdout 与 stderr 摘要在 `RunError` 中分列（如 `stdout_excerpt` / `stderr_excerpt` 字段），现状仅 stderr 摘要混入 message（ports.rs:98-100），须改结构化字段。集成测试断言「stdout 标记出现在错误的 stdout 字段」（spec.md:79）。
- **V4 kill 尽力而为**：kill/wait 失败记诊断不中断（④）。
- **V5 成功路径同险（已裁决：本次不扩范围）**：ports.rs:77-81 成功路径的无界 join 同样受③威胁——孙进程继承管道时成功路径仍可能阻塞。用户裁决维持成功路径现语义，**保留为已知前提**（残留风险明示接受），统一收尾函数仅覆盖超时与 `try_wait` 错误两条异常路径。

---

## 5. Goal #4：开库与并发不变量

### 5.1 `BlockingDb` 去外层锁审计

**闭包逐处审计**：`BlockingDb::call` 的全部调用点（`milestone_tools.rs:112/145/182/219/264/324`、`restore.rs:59`、`roadmap_tools.rs:89/113/134/175/229`、`spec_tools.rs:184/215/239/262/291/339`、`task_cards_tools.rs:209`）——每个闭包体调用**恰好一个** `SpecService` 方法（多行格式化下的 `service.xxx(...)` 单调用，逐文件核验无 `service.a(); service.b()` 双调用形态；`restore.rs:59-70` 与 `task_cards_tools.rs:209` 的后续逻辑均为对单个返回值的纯变换）。因此**①结论：不存在任何依赖外层锁的两步读写原子性**——外层 `Arc<Mutex<SpecService>>`（`crates/forge-mcp/src/db.rs:13,22,40-48`）只起到「把每个闭包的单一方法调用串行化」的作用，而该方法内部本就持有 `conn.lock()` 全程（`crates/forge-spec/src/service.rs:79-86` 的 `lock_conn` + 每个方法 `core(&*self.lock_conn()?, ...)`，service.rs:94-103 等），连接互斥已由 `SharedConn` 的 `Mutex<Connection>` 提供（`crates/forge-db/src/open.rs:18`）。去外层锁后原子域从「闭包」缩为「单方法」，与全部现存闭包的实际需求重合 ✓。

**② TOCTOU 竞态与错误码收敛（关键推演）**：

设 spec 实现为：入口无锁 `shared.is_poisoned()`（`db.rs` 将改为对 `SharedConn = Arc<Mutex<Connection>>` 检查，`open.rs:18`），通过后进 `spawn_blocking` 执行 `f(&service)`。

- 时序：T1 入口检查时未中毒；T0 在 T1 检查后、`f` 执行前于持锁状态 panic → 连接 Mutex 中毒。
- T1 的 `f` 内部走 `SpecService::lock_conn` → `self.conn.lock()` 返回 `Err(PoisonError)` → 映射为 `SpecError::DbWrite`，code = **`ERR_SPEC_DB_WRITE`**（`service.rs:79-86` + `crates/forge-spec/src/errors.rs:22,46`）。
- 经 `ForgeMcpError::from_spec` 透传后，客户端看到的是 `ERR_SPEC_DB_WRITE` 而非 `ERR_MCP_LOCK_POISONED`。

**推演结论**：仅做入口 `is_poisoned()` 检查**不构成真正 fail-closed 到统一错误码**——TOCTOU 窗口内的中毒会以错误码漂移的形式漏出。三种收口方案：

- (a) 闭包内 `lock_conn` 的 PoisonError 在 forge-mcp 边界**二次判别**：`f` 返回 `Err` 时补查 `shared.is_poisoned()`，为真则改写为 `ForgeMcpError::poisoned_lock`（`crates/forge-mcp/src/errors.rs:128-129`）；
- (b) 在 `SpecService::lock_conn` 层把中毒映射为专门错误码——但那会改动 forge-spec 公共错误面，超出本 spec 范围；
- (c) 接受 TOCTOU 窗口内错误码为 `ERR_SPEC_DB_WRITE`，修改 spec 措辞为「正常入口检查 fail-closed + 中毒后不执行闭包」。

现有同构先例支持 (a)：任务工具骨架 `task_db_call` 宏已在闭包内对 `shared.lock()` 的 PoisonError 直接映射 `poisoned_lock` → `ERR_MCP_LOCK_POISONED`（`crates/forge-mcp/src/tools/mod.rs:31-48`），与 spec 的测试用例更新方向一致（`mcp_contract.rs:417-434` 现测的是外层服务锁中毒，迁移后须改为中毒底层 `SharedConn`）。**已裁决：采用 (a)**——入口无锁 `is_poisoned()` 检查 + 闭包返回 `Err` 后二次判别归一 `ERR_MCP_LOCK_POISONED`，TOCTOU 窗口内错误码漂移消除。

**附**：`is_poisoned()` 与 `lock()` 的语义一致性——`Mutex::is_poisoned()` 在持锁线程 panic 的瞬间即置位（poison 在 unwind 时标记），故「检查时未中毒、闭包内 lock 时中毒」是唯一窗口方向，反向（先中毒后检查通过）不可能；方案 (a) 的二次判别在窗口方向上完备。

### 5.2 `backup_before_migrations` 并发原子落位

现状代码（`crates/forge-db/src/open.rs:179-211`）：`VACUUM INTO '<tmp>'` → `exists(backup)` ? 删 tmp : `rename(tmp, backup)`；失败清理 tmp。

**T1（tmp 文件名唯一性——已满足，论证如下）**：tmp 名 = `backup_file + "." + pid + "." + BACKUP_SEQ`（open.rs:185-192），`BACKUP_SEQ: AtomicU64`（open.rs:185）按调用序单调递增。同进程多线程并发：`fetch_add` 原子，两线程必得不同序号 → tmp 名必不同 ✓。跨进程：PID 不同 ✓。**注意**：同一进程内「PID 相同 + 序号相同」只在 `fetch_add` 竞争失败时可能，而原子性排除之。**残余风险**：同 PID 的前次运行残留 tmp（进程崩溃未清理）会被本次 `VACUUM INTO` 直接覆盖——无害（tmp 是私有的、无并发读者）。`file_existed && max_target > 0` 的执行时机在 `Connection::open` 与迁移事务**之前**（`open_steps` 先 `configure/ensure_mechanism_tables/版本读取`，open.rs:76-93，备份在 `apply_migration` 前）——即备份时该连接尚未写库，主库文件处于旧版本稳态 ✓。

**T2（先落位者赢 & 目标绝不半写）**：`VACUUM INTO` 产出完整快照（含 WAL 内容合流，open.rs:178 注释），tmp→backup 的发布原子性是关键。现状 `rename` 在同目录同卷上原子 ✓；spec 改为 `hard_link(&tmp, &backup)`（spec.md:97）：`hard_link` 同样原子——目标要么出现（完整 inode 引用，**绝不半写**，因为 tmp 在 link 前已由 `VACUUM INTO` 完整写毕并隐式 fsync 语义由 SQLite 保证）、要么 `AlreadyExists`。两方案都满足 T2；hard_link 的额外优点是 Windows 上对已存在目标直接报 `AlreadyExists` 而 `rename` 在部分平台会静默覆盖——`std::fs::rename` 在 Windows 对已存在文件实际会覆盖（`MoveFileEx` 语义），**这正是改 hard_link 的正确性动机**：现状 `exists()` 检查与 `rename` 之间存在 TOCTOU 窗口，两线程同时 `exists()==false` → 两次 rename，后到者覆盖先到者的备份 → 违反「先落位者赢」。hard_link 把「存在性检查 + 建立引用」合并为单个原子操作，窗口消除 ✓。

**T3（并发迁移写库 vs 并发拷贝备份的一致性边界）**：场景——线程 A 已越过备份段进入 `apply_migration` 写库，线程 B 此时执行 `VACUUM INTO`。WAL 模式下（open.rs:104，`journal_mode=WAL` 持久于库文件）：

- `VACUUM INTO` 在自己的读事务内执行，读到的是**当时点的一致性快照**（WAL 提供快照隔离）；A 的已提交写对 B 要么全见要么全不见。故 B 产出的备份是「旧版本或新版本某个已提交稳态」，**不是撕裂态**。
- 目标不变量 T2 只要求「备份文件完整且不覆盖既有落位」——B 的快照内容版本略新不影响不变量成立。
- 结论：**只需主库不覆写已落位备份（hard_link 的 AlreadyExists 保证）即可**；无需额外前提。唯一被削弱的是「备份=迁移前状态」的语义纯度（B 可能备份到 A 已部分迁移后的版本），但多线程/多进程并发首次迁移本身是罕见路径，且备份日期/目标版本号命名（open.rs:186）已隐含同日可覆盖差异——**已裁决（裁决 5）**：并发备份集成测试 (b)（spec.md:98）只断言完好性（备份可被 `PRAGMA integrity_check` 打开）与唯一性（仅一份、无 `.tmp` 残留），不断言备份内容版本。

**T4（失败收敛与残余）**：

- `hard_link` 成功或 `AlreadyExists` → 按成功；随后 `remove_file(&tmp)` **失败**（Windows 上 tmp 仍被 SQLite 句柄占用、AV 扫描锁定）：残留 `.tmp` 不影响正确性（下一次同 PID+序号的运行会覆盖它），但违反「无残留 `.tmp`」测试判据。收口约束：remove 失败须记入返回诊断或 `OpenError::Backup` 附注，不得静默；集成测试 (a) 的「无残留 `.tmp`」断言只在 remove 成功路径成立，实现应尽办重试一次。
- `hard_link` 非 `AlreadyExists` 错误（FAT32/exFAT 不支持硬链、网络盘）：映射 `OpenError::Backup`（open.rs:206-210 已有统一映射骨架）并清理 tmp。**已裁决（裁决 5）：严守 fail-closed，不提供 rename 降级**——这类文件系统上备份与迁移整体不可用（开库失败），属明示接受的取舍；实现与测试不得引入 exists+rename 回退路径。
- `VACUUM INTO` 失败：清理 tmp（open.rs:203-205 现状 ✓），不产生 backup。

---

## 6. 边界隐患裁决记录（已全部拍板，闭环）

以下 6 项隐患经用户裁决，全部收敛为确定口径，实现与测试按此为准：

0. **`SpecService::open` 去留（Goal #4，裁决 1）**：直接删除 `SpecService::open`（`crates/forge-spec/src/service.rs:61-68`，含本地硬编码 `forge_root/db/forge/forge.db` 拼接），全仓统一经 `open_forge_db`（`crates/forge-mcp/src/db.rs:58-77`，路径派生迁至 `forge_home::DB_SUBDIR/DB_FILE`）开 `SharedConn`，再以 `SpecService::from_shared`（`service.rs:70-72`）装配。单域入口在非测试编译下彻底不可见，编译期杜绝生产误用；本节其余裁决的代码行号以当前 HEAD 为准，实现迁移后以新位置为准。

1. **`./sub/dir` 与 `sub/./dir` 的谓词缺口（原 D3，Goal #2）——已裁决（裁决 3）**：`is_name_form` 同步否定 `.` 段（`segment == "."`），`./sub/dir` / `sub/./dir` 不再满足名称形态谓词，直接走 `cwd` 归一分支（`mod.rs:40-47` 的 `absolute()` 拼接，`Path` 组件语义消 `.`），与 spec 流程图（spec.md:52-61）严格一致；infra 层 `resolve_target` 谓词同步（`paths.rs:47-48`）。原第三层 canonicalize 兜底保留为防御层，不再承担正常路径。
2. **Windows 盘符相对路径 `C:foo`（原 D5，Goal #2）——已裁决（裁决 3）**：`C:foo` 判为绝对（`paths.rs:15-18`）后不再进入 `cwd.join`，归一入口显式拒绝报错，杜绝 `join` 丢弃 cwd 前缀的未定义行为。
3. **`is_poisoned()` TOCTOU 错误码漂移（原 5.1-②，Goal #4）——已裁决（裁决 5，方案 (a)）**：`BlockingDb::call` 入口无锁 `is_poisoned()` 检查 + 闭包返回 `Err` 后**二次判别** `shared.is_poisoned()`，为真统一归一为 `ERR_MCP_LOCK_POISONED`（先例 `tools/mod.rs:31-48`）。TOCTOU 窗口内错误码漂移消除；spec.md:93 口径按此修订，`mcp_contract.rs:417-434` 用例迁移为中毒底层 `SharedConn`。
4. **读线程已收字节的结构性可取回性 + 成功路径无界 join（原 4.2-③ / 4.4-V5，Goal #3）——已裁决（裁决 4）**：`RunError` 增结构化字段 `stdout_summary` / `stderr_summary: Option<String>`（V3 落地）；读线程改共享缓冲 `Arc<Mutex<Vec<u8>>>`，放弃 join 前摘取快照（V2 可满足）；两条异常路径共用单一共享 `Instant` deadline 的有界 join（V1，4.3 方案 B）。**成功路径本次不扩范围**：维持现语义（无界 join），V5 处标注为已知前提——成功路径若遇孙进程继承管道写端仍可能阻塞，属用户明示接受的残留风险，不在本 spec 修复。
5. **不支持硬链的文件系统上迁移被整体阻塞（原 5.2-T4，Goal #4）——已裁决（裁决 5）**：`hard_link` 严守 fail-closed，仅 `Ok` / `AlreadyExists` 按成功，其它 I/O 错误（含 FAT32/网络盘）映射 `OpenError::Backup` 并清理 tmp，**不提供 rename 降级**；并发备份测试只验完好性与唯一性，不断言备份内容版本（原 T3 口径同时定案）。

另两条原始发现随裁决一并闭环：

6. **无清单口径下「预存文件仅含托管块」的删除缝隙（1.3-CF1，Goal #1）**：实现须给 block 卸载引入「是否允许删空」参数，保守口径（无清单）下摘块后保留空文件，不复用 `block.rs:68-69` 的删空分支（spec.md:33 已明文，实现不得走样）。
7. **manifest 管辖范围扩展（裁决 2）**：`.mcp.json` / `mcp_config.json` / `settings.json` 等 JSON 配置纳入 manifest 新建管理，路径统一相对 `scope_root`（`home_root` 或 `project_root`）派生；安装前不存在、卸载移除条目后无其它用户键值（I4「卸空」判据）时删除文件并剪枝新建父目录。由此新增 **I4 不变量**及其反例检验，见 §1.5。

---

## 7. 不变量汇总表

| 编号 | 不变量 | 论证/反例依据 | 状态 |
|---|---|---|---|
| I1 | 预存路径任意序列后不被删除 | R1-R4 + CF1/CF2/CF3 + J1/J2/J4 | 已裁决闭环（CF1 需引入「允许删空」参数） |
| I2 | 全新安装卸载全删净 | R2 + CF4/CF5/CF6/CF7 + J3 | 需 manifest 逐项同步落盘（CF4） |
| I3 | 幂等收敛 + 历史保守不报错 | R1 + CF1/CF7/CF8 + `skill.rs:11-24` 反例 | 需修 skill 卸载口径 |
| I4 | JSON 配置新建且卸空即删 | §1.5 + J1-J4（mcpjson.rs:60-124、permissions.rs:36-95） | 已裁决（裁决 2），判据机械可检验 |
| L* | frontmatter 行状态机闭合判据 | render.rs:159-167 反例 L1-L10 | L8 为显式支持范围 |
| D1-D6 | target 消歧确定性/优先级 | paths.rs:42-63、mod.rs:40-60 | D3/D5 已裁决（裁决 3） |
| V1-V5 | spawn 收尾活性/字节保全/可区分 | ports.rs:71-108 | 已裁决（裁决 4）：共享缓冲 + 共享 deadline；V5 成功路径不扩范围、保留已知前提 |
| T1-T4 | 备份原子落位并发不变量 | open.rs:179-211 | 已裁决（裁决 5）：hard_link fail-closed 不降级；测试只验完好性/唯一性 |
