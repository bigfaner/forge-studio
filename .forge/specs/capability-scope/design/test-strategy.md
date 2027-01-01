# 测试策略：能力作用域（capability-scope）

依据：`.forge/specs/capability-scope/spec.md`（含「验证约定」与 tiers）。现状盘点：`crates/forge-ui/tests/visual/`（harness + 30 个场景模块）、`crates/forge-ui/src/{shell.rs,catalog.rs}` 的 `#[cfg(test)]`、`crates/forge-agents/tests/`（install_single.rs 等 13 个文件）。约定依据：`docs/conventions/quality-gate.md`、`docs/conventions/coding.md#test-deps`、`coding.md#正式路径零测试后门`。

## 1. 分层选型

判据：档位先行、装配位置校验。`function` 归单元（白盒，替身全进程内）、`internal-api` 归集成（测试进程内组装真实模块 + 真实临时盘）、`ui` 归走查（真实 GPUI 窗口黑盒驱动）、`docs` 归逐条判据（质量门）。spec 的档位标注基本正确，降层与留守判定如下。

### 1.1 可降层（spec 标 ui，实际主断言可在更下层做）

| AC | 降层去向 | 理由 |
|---|---|---|
| Goal 1「查看口径切一次后，跨页三段一致」 | `shell.rs` `#[cfg(test)]`（gpui_kit::test 状态断言） | 纯壳状态机行为，与渲染无关；走查只留一条冒烟 |
| Goal 1「停在项目级切项目，口径回生效」 | 同上 | 与既有 `switch_project_clears_views_and_resets_breadcrumb` 同族，壳状态可直读 |
| Goal 7「点击 toast 后当前项目/当前页/口径」三条 | 壳状态断言（走查场景内读 `studio` 状态，不比对画面） | 断言对象是壳状态，画面只是载体；保留在走查场景里但不做像素/文本以外的断言 |
| Goal 11「主导航页面包屑只显示页名」 | `shell.rs` `shell_crumbs_tests` 单测 | `crumb_nodes` 是纯函数，已有 `main_group_current_shows_page_name_only` 需同步改写；走查只留一条在场景截图里目视 |
| Goal 11「项目内页首项概览」 | 同上（既有单测已覆盖，不动） | 纯函数判定 |

### 1.2 必须留在走查（不可降层）

- **Goal 3 全部 8 条徽标 AC：保留全走查**。理由：合并逻辑本身已被 Goal 2 单测穷尽，走查断言的对象不是合并算法而是「四个页面各自的渲染接线读了合并结果」——单测看不见页面接线，降层即假绿（合并函数写了但某一页没接入，全绿）。8 条实现为每页一个场景（生效视图 + 项目级视图各一轮断言，共 4 个场景），共享同一组两级并存夹具，成本可控。这同时是第 6 节「合并函数未接入某页」防假绿断言的落点。
- Goal 4 对话框全部、Goal 5 界面反馈、Goal 6 toast 全部、Goal 8 分组对话框、Goal 10 预览区：涉及真实渲染、点击路径与元素树，只有真窗口能红。
- Goal 1 其余（三段开关在场/默认值、小字副标签、无项目隐藏、不可点提示、固定页头）：渲染与布局属性。

### 1.3 不升层

- 合并函数（Goal 2）不补走查：单元已穷尽输入组合，走查重复断言同逻辑违反「层间不越级」。
- 内核落盘（Goal 5 后两条、Goal 8/9 的 internal-api）不进走查：文件树断言在集成测试里更精确、更快；走查只断言界面反馈。

## 2. 覆盖清单

载体约定：单元 = `src` 内 `#[cfg(test)]` 模块；集成 = `tests/` 独立文件；走查 = `tests/visual/scenarios/<模块>.rs`。一个场景覆盖多条 AC 时在「映射」列说明。

### Goal 1 五页查看口径（ui，8 条）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 三段开关、默认「生效」 | 走查 | 新 `scope_scope_bar.rs`（下称 scope 场景文件） | 元素在场（五页各一 `find`）+ 壳口径状态 == 生效 |
| 固定页头不随滚动 | 走查 | scope 场景文件 | 滚动前后段开关 bounds.y 不变（bounds 断言） |
| 项目级/生效段下方小字项目名 | 走查 | scope 场景文件 | `page_text` 含项目名 + 元素在场 |
| 无项目时不显示项目名 | 走查 | scope 场景文件 | 无选中项目状态下 `page_text` 不含项目名 |
| 未选项目时项目级不可点 + 悬停提示 | 走查 | scope 场景文件 | 派发点击后壳口径仍为生效（状态探针）；悬停文本若元素树取不到改读提示状态属性（见 §5） |
| 跨页口径一致 | 单元为主 | `shell.rs` tests 增补；走查留冒烟 | 壳口径字段切页前后相等 |
| 停项目级切项目回生效 | 单元为主 | `shell.rs` tests 增补（改写既有 switch_project 测试） | `switch_project` 后口径字段 == 生效 |

映射：一个「无项目」场景覆盖 AC4+AC5（同前置）；一个「有项目」场景覆盖 AC1+AC3。

### Goal 2 两级状态合并（function，7 条）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 项目级已装→返回项目级状态 | 单元 | `catalog.rs` `#[cfg(test)]` 新模块 `merge_tests` | 合并函数返回值直断言 |
| 项目级未装用户级装→用户级状态 | 单元 | 同上 | 同上 |
| 两级未装→未安装 | 单元 | 同上 | 同上 |
| 无项目根→用户级状态 | 单元 | 同上 | 同上 |
| 用户级口径不受项目级影响 | 单元 | 同上 | 同上 |
| 项目级口径、项目级未装→「用户级」徽标 | 单元 | 同上 | 同上 |
| 项目级口径两级未装→未安装 | 单元 | 同上 | 同上 |

映射：7 条即 7 个最小用例，无合并；扫描输入用 `rescan(temp_root, Scope, project_root)` 真实产物（经生产写径预置，见 §3），不手构 `Entry`。

### Goal 3 四页徽标（ui，8 条）——全走查

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 技能页生效视图徽标取项目级 | 走查 | `skills.rs` 增补场景 | 徽标元素 label/`page_text` |
| 技能页项目级视图徽标「用户级」 | 走查 | `skills.rs` 增补场景 | 同上 |
| 专家页两条 | 走查 | `experts.rs` 增补 | 同上 |
| MCP 页两条 | 走查 | `mcp.rs` 增补 | 同上 |
| Hook 页两条 | 走查 | `hooks.rs` 增补 | 同上 |

映射：每页一个场景覆盖该页两条 AC（生效视图 + 切项目级视图各断一次），四个场景共享同一夹具形态。

### Goal 4 安装对话框（ui，14 条）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 三页对话框有落点选择（3 条） | 走查 | `skills.rs`/`experts.rs`/`integration.rs` 增补 | 落点单选元素在场 |
| 选项目级出现项目下拉 | 走查 | `skills.rs`（代表页，下同） | 下拉元素在场 |
| 下拉默认当前项目 | 走查 | skills 场景 | 对话框状态探针（所选 project 路径字段） |
| 项目级视图打开默认项目级 | 走查 | skills 场景 | 对话框落点状态探针 |
| 生效视图徽标取项目级→默认项目级 | 走查 | skills 场景 | 同上 |
| 生效视图徽标取用户级→默认用户级 | 走查 | skills 场景 | 同上 |
| 用户级视图打开默认用户级 | 走查 | skills 场景 | 同上 |
| 列出各 Agent 落点路径 | 走查 | skills 场景 | `page_text` + `assert_path_contains` |
| 切项目下拉后路径文本更新 | 走查 | skills 场景 | 同上（断新项目根路径） |
| 项目级标题含层级与项目名 | 走查 | skills 场景 | `page_text` |
| 用户级标题含「用户级」 | 走查 | skills 场景 | 同上 |
| 无项目时项目级不可选 + 提示 | 走查 | skills 场景 | 派发选择后落点状态仍用户级 + 文本含提示 |

映射：默认值四条（AC6–9）共用一个「四视图各开一次对话框」场景；路径与标题四条（AC10–13）共用一个「项目级落点」场景；代表页策略——落点选择在场的三条各自在所属页场景断一次，其余交互细节只在技能页断，专家/集成页不复刻（同一共用件下沉后接线一致，见 §6 边界说明）。

### Goal 5 按落点安装与卸载（8 ui + 2 internal-api）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 技能页项目级安装后徽标变已装 | 走查 | skills.rs 增补 | 徽标文本 |
| 专家页同 | 走查 | experts.rs 增补 | 同上 |
| 用户级视图卸载后用户级口径变未装 | 走查 | skills.rs 增补 | 徽标文本 |
| 专家页同 | 走查 | experts.rs 增补 | 同上 |
| 项目级视图卸载后徽标「用户级」 | 走查 | skills.rs 增补 | 徽标文本 |
| 专家页同 | 走查 | experts.rs 增补 | 同上 |
| 两级都装卸载确认框含提示句（技能） | 走查 | skills.rs 增补 | `page_text` 含「卸载后，该项目将改用用户级那一份」 |
| 两级都装卸载确认框含提示句（专家） | 走查 | experts.rs 增补 | 同上 |
| 项目级安装写项目目录不写用户根 | 集成 | `crates/forge-agents/tests/install_single.rs` 增补用例 | `read_tree(project)` 含落点、`read_tree(home)` 不含 |
| 项目级卸载移项目落点留用户落点 | 集成 | 同上 | 两根文件树直断 |

映射：安装后徽标（AC1）与 Goal 6 toast 成功文案同场景；卸载三态各一场景。

### Goal 6 toast 通知（ui，13 条）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 技能/专家/集成页安装成功各一条 toast | 走查 | `integration.rs` 增补 toast 场景（代表页为集成页，三页各留一条） | settle 等在场 + `page_text` 含 Agent 名/层级/项目名 |
| 项目级安装触发备份 toast 含备份说明 | 走查 | 同上 | 文本含备份目录说明（备份走真实临时根） |
| 失败 toast 含原因 | 走查 | 同上 | 文本断言（claude 替身注失败，见 §4） |
| 失败不影响其余成功 toast | 走查 | 同上 | 两条 toast 文本同时在场 |
| 卸载成功/失败 toast | 走查 | 同上 | 文本断言 |
| 放行提示并入 toast | 走查 | 同上 | 文本断言 |
| 每 Agent 最多一条 toast | 走查 | 同上 | toast 状态探针计数（§5） |
| 多条堆叠互不遮挡 | 走查 | 同上 | 各 toast 元素 bounds 交集为空 |
| 切页后 toast 仍弹出 | 走查 | 同上 | 发起安装→切页→settle 到场再断文本（防假绿关键，见 §6） |
| 不再出现页内报告行 | 走查 | skills/experts/integration 三场景 | `page_text` 不含旧报告行标记文本（负断言） |

映射：一个「安装成功（项目级，多 Agent）」场景覆盖 AC1(集成页)+AC4+AC8+AC10+AC11+AC12；一个「含失败」场景覆盖 AC5+AC6；卸载场景覆盖 AC7+AC9。

### Goal 7 toast 跳转（ui，5 条）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 非当前项目 toast 含「点击切换到该项目」 | 走查 | integration.rs 增补跳转场景 | 文本断言 |
| 用户级/当前项目不含该句 | 走查 | 同上 | 负文本断言 |
| 点击后当前项目为所选项目 | 走查（状态断言） | 同上 | `studio.project_key()` |
| 点击后当前页为发起页 | 走查（状态断言） | 同上 | `studio.current_page()` |
| 点击后口径为项目级 | 走查（状态断言） | 同上 | 壳口径状态探针 |

映射：一个场景覆盖全部 5 条（装进非当前项目 → 断文本 → 点击 → 断三项壳状态）。

### Goal 8 删除级联（4 ui + 3 internal-api）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 删技能对话框分组列落点 + 计数 | 走查 | 新 `scope_delete_cascade.rs` | `page_text` 含「用户级」组与项目名组及计数 |
| 删专家同 | 走查 | 同上 | 同上 |
| 扫描失败不阻塞其余列出 | 走查 | 同上 | 失败项目落点缺席、其余在场 |
| 卸载失败时列出失败落点 | 走查 | 同上 | 文本含失败落点 |
| 确认删除后所有落点文件移除（技能） | 集成 | `crates/forge-ui/tests/` 增 `scope_delete_cascade.rs`（进程内组装页写径 + 真实临时根） | 用户根 + 各项目落点文件树为空、正本保留 |
| 确认删除后同（专家） | 集成 | 同上 | 同上 |
| 卸载失败其余照常卸、正本保留 | 集成 | 同上 | 失败项目落点仍在、其余移除、正本在 |

映射：走查一个场景覆盖 4 条 ui；集成一个文件覆盖 3 条（失败由替身 CommandRunner 注入，见 §4）。

### Goal 9 内核按层级（internal-api，6 条）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 两级各装后用户级状态不受影响（技能/专家） | 集成 | `forge-agents/tests/install_single.rs` + `views.rs` 增补 | `capabilities::status(…, Scope::User, …)` 直断 |
| 卸项目级后用户级仍已装（技能/专家） | 集成 | 同上 | 同上 |
| 项目级口径详情目标路径为项目目录（技能/专家） | 集成 | `views.rs` 增补 | `skill_view`/`expert_view` 返回的目标路径直断 |

映射：状态两条共用一个「装两次」夹具用例；卸载两条共用「装两次再卸项目级」用例；路径两条一用例。

### Goal 10 手工登记命令（ui，3 条）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 跳过登记时 toast 含「需手工登记」 | 走查 | mcp.rs 增补 | 文本断言（claude 替身返回跳过） |
| 预览区显示可复制登记命令 | 走查 | mcp.rs 增补 | `page_text` 含完整命令文本 |
| 两级预览区各显各的命令 | 走查 | mcp.rs 增补 | 切口径后命令文本随层级变化（路径不同） |

映射：一个场景覆盖 3 条。

### Goal 11 面包屑（ui，2 条）

| AC 片段 | 层 | 载体文件 | 断言锚 |
|---|---|---|---|
| 主导航页只显示页名 | 单元（已降层） | `shell.rs` `shell_crumbs_tests` 改写既有用例 | `crumb_nodes` 标签列表直断 |
| 项目内页首项概览 | 单元（既有覆盖） | 同上（不动） | 同上 |

### Goal 12 设计文档（docs，7 条）

| AC 片段 | 层 | 载体 | 断言锚 |
|---|---|---|---|
| §4.13–§4.16、Agent 集成页节、§5 词汇表、§2.3+裁决 11 | docs 逐条判据 | `ui-design.md` | 结算时逐条对照本表 AC 原文核对文档章节，各条一句证据（引用小节号） |

## 3. 夹具

### 3.1 两级并存（走查场景统一前置）

1. `visual_walkthrough.rs` 已提供隔离子进程与临时 `FORGE_HOME`（伪造用户根），场景不触碰真实用户目录。
2. **伪造项目**：场景首个 Act 内在临时根下建 `project-fixture/` 目录，仅作落点目标，不需要完整项目结构（安装落盘只写技能/专家/MCP 目录）。
3. **项目清单指向伪造项目**：经生产读面预置——像 `seed_commit_dialog_project` 一样经 `open_forge_db` service 在 `project_projects` 插入一行，`worktree_dir`/`forge_dir` 指向伪造项目根（不绕过 service 手写 SQL 之外的路径），随后 `reload_studio()`（既有共享步骤）让壳清单收敛。测试依赖边界（coding.md#test-deps）：经 service 写，不直接依赖 rusqlite。
4. **两级并存预置（顺序铁律：先用户级、再项目级）**：全部经生产写径 `forge_agents::install`（`InstallRequest`/`AssetEnv{scope, home_root, project_root, now}`，对齐 `install_single.rs` 的 Env 形态）——先以 `Scope::User` 装、再以 `Scope::Project` 装同一能力。不手写盘上状态（手写绕过摘要/备份/托管块逻辑，生产写不出的状态即为非法夹具）。
5. 夹具一律进场景首个 Act（`fixture_act` 懒播种纪律），避免 `FORGE_VISUAL_ONLY` 过滤前的装配期串库。

### 3.2 集成测试夹具（forge-agents / forge-ui tests）

- 两个 `TempDir`：home（伪造用户根）+ project（伪造项目根），对齐 `install_single.rs` 的 `Env`。
- forge-ui 的删除级联集成测试：进程内组装页写径 + 真实临时根；项目清单经 `Studio::with_loaders` 注入的 `load_projects` Arc 返回指向伪造项目根的 `ProjectRow`（与 `shell.rs` tests 的 `open_studio_with_projects` 同型）。

## 4. 替身位置

| 外部依赖 | 替身位置 | 形态 |
|---|---|---|
| `claude` 命令（MCP 登记） | 测试组合根注入 `forge_infra::ports::CommandRunner`（既有缝，`install_single.rs` 已在用） | 单元/集成/走查均注入 stub：成功 / 失败 / 跳过登记三档；**正式装配路径零测试开关**（coding.md 铁律） |
| forge 可执行文件定位 | 无需替身：手工登记命令是**文本**，走查只断言命令字符串；真机执行仅在 `forge-mcp/tests/real_stdio_evidence.rs` 取证线，经 `FORGE_EVIDENCE_FORGE_EXE` 环境指定，不在本 spec 面 | — |
| 外部命令执行器（安装管线内的其它子进程调用） | 同 `CommandRunner` 注入缝 | 集成测试注入计数 stub 以构造「卸载失败」分支（Goal 8） |
| 备份写盘 | **不走替身**：真实临时根落盘，断言备份目录文件树 | 走真实写径才能红（备份路径拼错、旧版本未拷） |
| 文件落盘 / 摘要存储 | **不走替身**：真实临时根 + 真实存储 | 内核三处按层级处理的被测对象就是落盘结果 |

替身清单与 code-master 接口清单一一对应：缝只有 `CommandRunner` 一处 + `Studio::with_loaders` 既有 loader 缝；若实现方案新增进程外依赖而未留缝，按可测试性评审上抛，不在正式路径加开关。

## 5. 走查断言锚

| 对象 | 断言方式 |
|---|---|
| **toast 在场** | `settle_when` 读 toast 管理状态/窗口通知元素直到在场，再 `page_text` 断文案；**不等固定延时**（spec 验证约定）。切页场景在目标页 settle 到场后断 |
| 徽标文字 | 徽标元素 `label()`（`assert_preset_label` 同型）或 `page_text` 含目标文案 |
| 段开关状态 | 壳口径状态直读（`ExpectState` 读 Studio 的查看口径字段）——spec 验证约定「壳状态读状态断言」 |
| 对话框路径文本 | `page_text` + `assert_path_contains`（OS 分隔符经 `Path::display`，ui-usage §0.5） |
| 壳状态（当前页/项目/口径） | `studio.current_page()` / `studio.project_key()` / 口径 getter，走查内状态断言 |
| toast 跳转点击 | 点击整条 toast 元素后断三项壳状态（§2 Goal 7） |

**改用状态探针（文本/元素不可稳定判定）的 AC**：

- Goal 1「项目级段不可点」：tooltip 文本与「不可点」在元素树上不稳定 → 点击派发后断壳口径仍为「生效」，提示文本以快照目视 + 状态属性探针双保险。
- Goal 1「悬停显示提示」（两处悬停提示、Goal 2 徽标悬停提示）：tooltip 是否进元素树依赖悬停时序 → 改读提示内容的状态/属性探针，或降为截图目视并在结算注明。
- Goal 6「每 Agent 最多一条 toast」：toast 自动 5 秒消失，靠截屏数 toast 会漏 → 读 toast 管理状态的记录计数探针。
- Goal 6「堆叠互不遮挡」：用各 toast bounds 交集断言（bounds 断言，非像素比对）。
- Goal 4「下拉默认当前项目」/落点默认值：读对话框状态字段，不读画面焦点。

## 6. 防假绿边界

| 高风险场景 | 夹具对策 | 可红方式 |
|---|---|---|
| toast 挂在页面视图上，切页重建后丢失 | 「发起安装→立即切页→settle 到场」场景（Goal 6 AC12） | toast 未到场则 settle 超时红 |
| 合并函数写好但某页未接入（仍读单一根） | 每页徽标场景夹具两级状态**不同**（用户级已装、项目级装成不同状态） | 徽标文本不是合并结果即红；Goal 3 全走查正是为这条 |
| 项目级写入污染真实仓库 | 全部根落临时根：走查用隔离 `FORGE_HOME` + 伪造项目在临时根内；集成用双 TempDir | 夹具断言可加守卫：场景结束核对真实仓库路径零新增（一次性哨兵用例，不必每场景） |
| 夹具手写盘上状态绕过生产写径 | §3.1 顺序铁律：只经 `install` API 先用户后项目 | 生产写径改布局时夹具构建失败即红（好失败） |
| claude 替身恒成功掩盖失败/跳过分支 | stub 三档：成功/失败/跳过，失败档注入 Goal 6/Goal 8 用例 | 每档各有对应文案断言，缺一即红 |
| 共用件只在技能页接入，专家/集成页漏改 | 落点选择在场断言在**三页各自场景**各断一次（Goal 4 AC1–3 不共享代表页） | 缺页即元素不在场红 |
| 旧页内报告行移除不彻底 | `page_text` 负断言旧报告行标记（Goal 6 AC13） | 残留文本即红 |
| 场景单跑绿全量红 | 夹具全进本场景首个 Act，不依赖他场景盘上残留（AGENTS.md 既有纪律） | 全量批跑验证 |
| toast 断言等固定延时假绿/慢红 | 一律 `settle_when` 在场条件（§5） | 条件恒真被 harness 纪律拦截 |

## 7. 既有测试的回归面

| 既有资产 | 处置 | 说明 |
|---|---|---|
| `shell.rs` `switch_project_clears_views_and_resets_breadcrumb` | **改** | 增断言「口径回生效」；或拆出专测 + 本测试加一行口径断言。toast 跳转新入口（不经 `switch_project`）另起新测试，不改本测试语义 |
| `shell.rs` `shell_crumbs_tests::main_group_current_shows_page_name_only` | **改** | 期望从 `["概览","Hooks"]` 改为 `["Hooks"]`（Goal 11 语义反转，本测试当前锁的是旧行为） |
| `shell.rs` 其余（导航、sidebar、计数重读） | **不动** | 本 spec 不触这些行为；`cargo gate --changed` 会覆盖回归 |
| `catalog.rs` 既有 `rescan`/内置条目测试（`Scope::User` 装配） | **不动** | 用户级语义不变；新增 `merge_tests` 独立模块，不混入既有模块 |
| `tests/visual` `skills`/`experts` | **改** | 页头新增三段开关改变布局 → 既有截图基线与断言锚更新；新增徽标/对话框/toast 场景 |
| `tests/visual` `mcp`/`hooks` | **改** | 同上（页头开关 + 徽标口径） |
| `tests/visual` `integration` | **改** | `render_report` 区块移除 → 既有断言删改；新增 toast 场景 |
| `tests/visual` `project_switch` | **改** | 增「切项目后口径回生效」断言 |
| `forge-agents/tests/install_single.rs`、`views.rs`、`capabilities_store.rs` | **改（增补）** | 增两级并存、按层摘要、详情取径用例；既有用例语义不变、不删 |
| `forge-agents/tests/` 其余 | **不动** | — |

## 8. 预算

| 层 | 新增用例估计 | 理由 |
|---|---|---|
| 单元（`#[cfg(test)]`） | 合并函数 7 + 面包屑改写 1 + 壳口径状态机 4 ≈ **12** | 纯函数穷举输入组合最便宜；壳状态机用 gpui_kit::test 直读状态，秒级 |
| 集成（forge-agents） | 安装/卸载落盘 4 + 摘要按层 2 + 详情取径 2 ≈ **8** | 真实临时盘文件树断言，覆盖全部 internal-api AC |
| 集成（forge-ui） | 删除级联落盘 **3** | 页写径 + 真实临时根，只收口走查到不了的文件树判定 |
| 走查场景 | 新增 ≈ **12** 个场景、更新 6 个既有场景：口径条 1、徽标 4、对话框 4、安装卸载反馈 2、toast 3、跳转 1、删除级联 1（多 AC 共场景，覆盖约 50 条 ui AC） | 执行成本最高，只收真实装配链与端际联动；多 AC 共场景 + 共享夹具形态压预算；快层（单测/集成）已收口逻辑正确性，走查只验接线与反馈 |
| docs 判据 | **7** 条逐条核对 | 零执行成本 |

配比符合金字塔：快层 23 个用例承担全部逻辑判定，慢层 12 个场景只守「页面接线、toast 生命周期、真实窗口交互」三类低层覆盖不了的面；高频回归面（合并函数、面包屑、壳状态机）全在快层，进提交门禁；走查场景按 quality-gate 纪律单场景迭代、收口或发布轮跑全量。
