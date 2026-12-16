# 测试策略：studio-shell-skills-experts

```yaml
spec: studio-shell-skills-experts
author: test-master
created: 2026-12
依据: spec.md（两轮设计评审通过）、lints/README.md 十一项质量门、crates/forge-agents/src/install/mod.rs 装配缝、crates/forge-agents/tests/install_run.rs 替身范式
```

## 0. 总图：测试金字塔

```mermaid
flowchart TB
    subgraph e2e["e2e / 真机（internal-api 档取证 + ui 档截图走查）"]
        M1["真机：本机 Claude Code 安装→表格→卸载→表格（截图）"]
        M2["release 构建截图走查：骨架 / 技能页 / 专家团页 / 集成页"]
    end
    subgraph it["集成（灰盒，测试进程内组装真实模块）"]
        I1["install::run 组装：tempdir 作用户目录 + FakeRunner<br/>断言落盘与每条报告行"]
        I2["渲染器对接：render_skill_files / render_expert 真实产物非空结构"]
    end
    subgraph ut["单元（白盒，纯逻辑 + tempdir）"]
        U1["catalog：描述提取 / 搜索过滤 / 安装状态 / 外部自建 / exe 定位"]
        U2["pages 注册表：分组与排序"]
        U3["各页业务状态迁移函数"]
    end
    U1 --> I1 --> M1
    U2 -.呈现面.- M2
    U3 -.呈现面.- M2
```

**不写的一层：无浏览器/协议层 e2e 自动化。** 理由：GPUI 桌面应用无 DOM、无网络协议面，进程外自动化驱动工具不存在且不值得为此引入；黑盒验证由两条路径替代——UI 呈现走 release 截图走查（`ui` 档），行为真值走进程内组装集成测试（`internal-api` 档）。GPUI 实体本身不进单测/集成（依赖渲染上下文，无法进程内无头装配），其行为真值经「状态迁移函数单测 + 截图走查」双覆盖。

## 1. 分层选型

判据一律从装配位置出发：被测物在测试进程内可纯构造 → 单元；需组装真实跨模块（install::run 编排 + 落点表 + 磁盘）→ 集成；只能经真实应用窗口观察 → 截图走查/真机。

| 逻辑 | 层 | 依据 |
|---|---|---|
| catalog 描述提取（frontmatter description，缺失为空串） | 单元 | 纯字符串处理 |
| catalog 搜索过滤（名称/描述、不分大小写） | 单元 | 纯数据变换 |
| 安装状态判定（技能落点 SKILL.md、`is_expert_file_installed`） | 单元 | tempdir 造盘即可判定 |
| 外部自建判定（技能子目录名 / 专家文件形态反推 / 杂项不计入） | 单元 | tempdir 造盘，`expert_file` 是 forge-agents 公开 API |
| exe 定位（同目录命中 / PATH 命中 / 都无禁用） | 单元 | 基目录与 PATH 条目经参数注入，无环境依赖 |
| pages 注册表分组与排序 | 单元 | 纯逻辑（spec 明示） |
| 各页业务状态迁移（选中、搜索、视图切换、预览 Agent） | 单元 | 纯数据结构 + 纯函数（用户裁决） |
| install/uninstall 编排：落盘结果 + 每条报告行 + MCP 登记结果呈现 | 集成 | 必须组装真实 install::run；tempdir 作用户目录、`FakeRunner` 实现 `CommandRunner` 注入、`claude`/`now_utc`/`exe`/`eager_tool_names` 全部注入 |
| eager_tool_names 同源（= `forge_mcp::tools::TOOL_NAMES`） | 集成 | 断言 forge-ui 传给 run 的实参与 TOOL_NAMES 逐项相等 |
| 渲染预览内容正确性 | 集成 | 断言页面调用真实 `render_skill_files` / `render_expert` 的产物作为预览数据源；渲染函数本身已由 forge-agents 覆盖，此处只断言对接（页面取到的预览串 == 渲染器对同一 Agent 的产物） |
| 应用壳布局、侧栏渲染、折叠动画、表格/输入实体、确认对话框 | 截图走查（ui） | GPUI 渲染，进程外取证 |
| 真机安装→表格可见→卸载→表格清空 | 真机取证（internal-api） | 真实 Claude Code，进程内 run 会真实调用 `claude` 外部命令 |

**不降级不越级声明**：凡能 tempdir 造盘判定的（安装状态、外部自建）不升集成；凡进程内可组装的（install 编排）不升真机；真机只收口「真实 `claude` 外部命令 + 真实用户目录」这条唯一无法替身的装配链。

**预算配比**：单元 ≈ 70%（改动面 = 执行面，进提交门禁 cargo test）；集成 ≈ 20%（改动 forge-ui 集成页或 forge-agents install 时跑，同样进 cargo test 全量但属慢层收口）；真机/走查 ≈ 10%（收口与发布验收才做，不进提交门禁）。快层全部随 `cargo gate` 第 11 项自动执行，慢层人工触发。

## 2. 可测性缝

**状态与渲染分离的收益（已定裁决兑现）**：页业务状态是纯数据结构、迁移是纯函数后，以下 AC 不经 GPUI 直接判定——

- G1 搜索过滤、选中、视图切换的状态迁移（G1 第 6 条 AC）
- G3/G4 搜索「清空即恢复全部」的状态侧
- catalog 全部纯判定（G2 全部 function AC）
- exe 定位三分支与禁用态判定（G5 的 function AC）——禁用态本身是状态的一个字段，单测断言该字段；「按钮真的禁用」归截图走查

**GPUI 渲染取证建议**：结构断言（侧栏项数、徽标有无）不做自动化——GPUI 无可进程内无头查询的视图树快照 API，强行取证的基建成本远超收益。建议双轨：

1. **可自动化的代理断言**：侧栏项数 == 注册表过滤后条目数、徽标呈现由「安装状态数据 + 徽标行组件（无状态，只收数据）」决定——两者都在单元层判死（注册表条目数、状态字段值、组件收数据发事件的回调触发），渲染只可能错排布不会错数据。
2. **截图走查收口**：骨架 / 技能页 / 专家团页 / 集成页各一张 release 截图，人工核对项数、徽标颜色、分段切换默认视图、面包屑与状态栏 Agent 显示名。走查清单（对照 AC 的观察面）见第 3 节各 `ui` 行。

**注入缝清单**（消费 code-master 接口清单；本 spec 已有缝，无需新架构决策）：

| 依赖 | 缝 | 替身位置 |
|---|---|---|
| 用户/项目目录 | `InstallRequest.home_root/project_root` | 测试进程内 tempdir |
| 外部命令（claude mcp 等） | `InstallRequest.runner: &dyn CommandRunner` | 测试进程内 FakeRunner（照 `install_run.rs` 范式） |
| claude 命令解析值 | `InstallRequest.claude: Option<&str>` | 注入 `Some("claude")` / `None` |
| 时钟 | `InstallRequest.now_utc` | 固定时刻 |
| exe | `InstallRequest.exe` | tempdir 伪造路径 |
| exe 定位搜索输入 | 基目录、PATH 条目列表经参数传入 | 注入替身序列 |
| eager 工具 | 调用方传 `TOOL_NAMES` | 集成测试直接断言实参同源，不替身 |
| 渲染器 | 已是纯函数 | 无需替身 |

正式装配组合根（forge-ui main.rs / 各页建页函数）恒不接受测试配置切换——由 ast-grep「禁测试开关后门」规则机械守卫。

## 3. 用例清单（AC → 用例）

编号格式 G{goal}.{序}，按 spec Goals 顺序。装配列：U=单元（tempdir / 纯构造）、I=集成（install_run 范式）、R=release 截图走查、M=真机。

### G1 应用骨架

| AC | 用例 | 层 | 装配 | 关键断言 |
|---|---|---|---|---|
| 启动打开主窗口、四区可见 | walk-shell | R | release 构建截图「骨架」 | 顶栏/侧栏/主区/状态栏四区齐备 |
| 注册表驱动侧栏；新增页零改动 | pages_registry_ordering | U | 纯构造注册表条目 | 分组与排序结果逐条相等；**「零改动」判定：注册表数据结构不含任何页面分支——单测断言「向注册表追加一条合成登记后，分组排序输出正确含新条目」，配合 review 核对 shell.rs 无页面名引用（无法机械判定的部分留评审重点）** |
| 只显示三页 + 收起；点击切换高亮 | walk-sidebar | R | 截图（骨架同张可核） | 侧栏恰三项 + 收起；未注册页不出现 |
| 组件化/模块化/分层组装 | review 判据（不设自动化用例） | — | — | 无状态组件不持状态不读盘由 ast-grep「禁测试开关」+ review；页面互不引用由 lint 白名单 + review |
| 跨页跳转注入选中项 | shell_pending_selection | U | 纯构造壳状态 | 「跳转到页 X 选中条目 Y」迁移后：当前页=X、待注入=Y；目标页消费后待注入清空 |
| 业务状态纯迁移有单测 | skills_state_machines / experts_state_machines | U | 纯构造 | 每条迁移：搜索词变化 → 过滤结果；选中变化 → 详情项；视图切换 → 当前视图字段；预览 Agent 切换 → 字段翻转 |
| 侧栏折叠展开 | walk-collapse | R | 截图（骨架同张） | 折叠态纯图标、展开还原、主区变宽 |
| 面包屑当前页名；状态栏各 Agent 显示名 | agents_display_names | U | 纯构造（读 `AGENTS`） | 遍历 AGENTS，逐条 `identity.display_name` 相等，条目数 == AGENTS 长度；面包屑在 walk-shell 核对 |
| 字体族名约束 | cargo gate 第 3 项（若已有规则）或 review | chore | — | 代码无 SimSun 等英文名 |

### G2 正本目录

| AC | 用例 | 层 | 装配 | 关键断言 |
|---|---|---|---|---|
| 清单直读 SKILLS/EXPERTS，条目数一致 | catalog_lists_lengths | U | 纯构造 | catalog 技能列表长度 == SKILLS.len()，专家同；条目名逐一对应 |
| 描述取 frontmatter，缺失空串不报错 | catalog_description_extraction | U | 纯字符串（含缺失/空 description 样本） | 有则提取原文，无则 `""` 且不返回错误 |
| 安装状态按用户级落点 | catalog_install_state | U | tempdir：为每个 Agent 造/删 `<skill_dir>/<name>/SKILL.md` 与专家文件 | 在盘 → 已装，不在 → 未装；对 AGENTS 全量遍历断言（不写死数量） |
| 外部自建三种形态 | catalog_external_detection | U | tempdir 三夹具：①技能目录下多一个子目录（不在 SKILLS）+ 专家目录平铺 `foo.md`；②专家 toml 形态 `bar.toml`；③嵌套 `baz/agent.md`；外加杂项 `qux.txt` | ①技能外部名正确、②③按 `expert_file` 形态反推名称判外部；`qux.txt` 不计入；在清单内的同名条目不判外部 |
| 显示名来自定义、无 Agent 变体匹配 | agents_display_names + ast-grep `forge-agent-single-source` | U + gate | — | 同 G1 行；lint 机械守卫 d/e 臂 |

### G3 技能页

| AC | 用例 | 层 | 装配 | 关键断言 |
|---|---|---|---|---|
| 左栏列表：名称/描述/徽标 | walk-skills | R | 截图「技能页」 | 每条三要素可见；徽标已装绿未装中性（数据侧由 catalog_install_state 判死） |
| 搜索过滤与清空恢复 | skills_search_filter | U | 纯构造列表 + 迁移函数 | 大小写不敏感命中名称与描述；清空恢复全量 |
| 选中显示名称/徽标/内置标签/SKILL.md | walk-skills | R | 同张截图（选中态另截或同图） | 选中后详情头与源文视图可见 |
| 三视图默认源文 | skills_view_default | U + R | U 断言初始状态字段 `视图==源文`；R 截图核对 | 两者一致 |
| Agent 渲染预览可切换、内容为 render_skill_files 产物 | skills_render_binding | I | 测试进程内对同一 Agent 调 `render_skill_files`，断言页面预览状态装载的串与之相等（页面迁移函数以渲染器输出为输入） | 切 Agent 后预览内容 == 对应 Agent 产物 |

### G4 专家团页（与 G3 同构，从简）

| AC | 用例 | 层 | 装配 | 关键断言 |
|---|---|---|---|---|
| 左栏列表 | walk-experts | R | 截图「专家团页」 | 同 G3 首行 |
| 搜索过滤 | experts_search_filter | U | 纯构造 | 同 skills_search_filter 判据 |
| 两视图默认 Markdown | experts_view_default | U + R | U 断言初始字段；R 核对 | 一致 |
| 产物预览 + 安装路径 | experts_render_binding | I + R | 同 skills_render_binding（`render_expert`）；路径在截图核对 | 预览内容 == `render_expert` 产物；安装路径 == `layout(Scope::User)` 解析的用户级路径 |

### G5 Agent 集成页

| AC | 用例 | 层 | 装配 | 关键断言 |
|---|---|---|---|---|
| 左栏各 Agent：显示名/根目录/未装计数 | agents_left_pane | U + R | U 断言计数与根目录为 `layout(Scope::User)` 解析值；R 截图核对 | 计数 == 未装项数（数据侧判死） |
| 表格列正本已装/未装/外部只读 | integration_table_rows | U | tempdir 造盘 + catalog 判定 + 行构造（纯数据） | 已装行含落点路径与「已装」；未装行「未装」；外部行标「外部」且操作列空 |
| 安装/卸载进程内 run + 确认 + 完成重扫刷新 | install_run_integration（下表拆解） | I + R + M | 见下 | 落盘 + 报告行 + 重扫 |
| 每条报告行与失败呈现、执行期按钮禁用 | install_report_lines / install_failure_presented | I | report 收集器（照 install_run.rs `Vec<(bool, String)>`） | **逐行断言**：报告行序列（含 stdout 标志）与期望序列逐条相等，无静默吞行；失败用例：注入 `claude=None`（registry 报错不发起调用）或 runner 返回 `RunError`，断言 `run` 返回 `Err(InstallError::…)` 且报告收集中含失败行；按钮禁用是状态字段（U 断言 `执行中==true` 时动作被拒）+ R 截图核对 |
| exe 三分支 | exe_locator_branches | U | 注入基目录与 PATH 序列 | ①同目录有 `forge` → 返回该路径；②同目录无、PATH 条目含 → 返回 PATH 命中；③都无 → 返回禁用态（绝不等于 `forge-studio` 自身路径，显式断言不回退） |
| 「正本 ↗」跳转 | goto_catalog_entry | U | 纯构造壳状态 | 同 shell_pending_selection 判据 |
| 集成测试落盘 | install_run_integration | I | tempdir + FakeRunner（完整范式照 `crates/forge-agents/tests/install_run.rs`） | 落盘断言引用 forge-agents 既有断言集：托管块、技能目录、专家档案、hooks、MCP JSON/TOML 逐文件核对 |
| 真机取证 | real_claude_install_uninstall（`#[ignore]`，tests/real_*.rs） | M | 本机 | 见第 4 节 |
| eager 同源 TOOL_NAMES | eager_tools_same_source | I | 组装 forge-ui 侧调用实参 | 传入 `install::run` 的 `eager_tool_names` 逐项相等 `forge_mcp::tools::TOOL_NAMES` |

### G6 质量门与边界

G6 各 AC 不设独立测试用例，由 `cargo gate` 整体承担：依赖白名单（第 1 项）、弱断言禁令与真实环境禁令（第 3 项）、release 截图走查为人工产物。eager 同源已并入上表。

## 4. 真机取证方案（AC G5 真机）

- **落位**：`crates/forge-ui/tests/real_claude_install_uninstall.rs`，整测试 `#[ignore]`（lint 例外仅限 `real_*.rs` 且必须 ignore）。
- **前置**：
  1. 备份并记录 `~/.claude` 相关文件现状：`CLAUDE.md`、`settings.json`、`.claude.json`（MCP registry）、`skills/`、`agents/` 目录清单——逐文件 copy 到会话临时区留档，**经用户明确同意后才执行安装**。
  2. 以 release 构建 `forge-studio` 并确认与 `forge` 同目录（或 PATH 命中），走真实 exe 定位。
- **步骤**：启动 forge-studio → Agent 集成页选 Claude Code → 安装 → 截图表格 → 卸载 → 截图表格。
- **断言范围**（进程内仍可用集成断言面，真机差异只在真实 `claude` 外部命令与真实用户目录）：
  - 只针对 forge 正本条目：安装后 `~/.claude/skills/` 出现且仅出现 SKILLS 清单条目、专家目录出现 EXPERTS 条目、`.claude.json` 含 forge 服务登记；
  - 卸载后核对托管块之外未被波及：`CLAUDE.md` 无 forge 托管块且**非托管内容与前置备份逐字一致**；`settings.json`、`.claude.json` 中用户自有条目（MCP 服务、权限）与备份一致；skills/agents 目录不残留 forge 条目，用户自有技能/专家保留。
- **截图清单**：①安装前集成页（空表基线）②安装后表格可见 ③卸载后表格清空。另附 `~/.claude` 前后目录对比留档（不进 git，临时区）。
- **失败判据**：任一——安装后 forge 条目缺失/多余；卸载后 forge 条目残留；用户自有内容与备份不一致（即波及面超标）；报告行出现未呈现的错误。任一命中即取证失败，截图与差异留档上抛。

## 5. 质量门与边界

- **十一项对 forge-ui 的要求**：
  1. `forge-lints`：`internal_allowed()` 登记 `forge-ui → [forge-agents, forge-mcp]`（用户已批准）；`[lints] workspace = true` 必须在 forge-ui 的 Cargo.toml；正式依赖禁测试专用库。
  3. ast-grep：forge-ui 源码禁 `Agent::$V` 匹配臂/比较（`forge-agent-single-source` 子规则 d/e 自动覆盖，无需新规则）；禁测试开关后门；测试禁弱断言（is_ok/is_err/is_some/!is_empty/len()>0）与禁读真实 HOME/APPDATA——`FORGE_HOME`/`DSH_HOME`/`HOME` 直读禁令按现有规则命中；注释禁任务号。
  4. 注释密度：每个 `.rs` ≤ max(1 行, 非空行 5%)。
  6. clippy：上帝函数阈值（行 ≤100/复杂度 ≤20/嵌套 ≤5/参数 ≤7）对页面 layout 函数是现实风险——页 layout 拆区块函数；禁 unwrap/expect/panic（测试代码经 `allow-*-in-tests` 豁免，集成测试顶层辅助标 `#[cfg(test)]`）。
  5/7/8/9/10：fmt、doc、hack（forge-ui 若有 feature 需 powerset 编译）、deny、machete（gpui-kit 等依赖须真实使用）。
  11. cargo test 全量含本 spec 新增单元/集成。
- **测试文件落位与命名**：
  - 单元：`crates/forge-ui/src/{catalog,pages,skills_page,experts_page,integration_page}.rs` 内 `#[cfg(test)] mod tests`（沿 forge-agents 现行内联范式）。
  - 集成：`crates/forge-ui/tests/install_run_integration.rs`（FakeRunner + tempdir 装配真实 run）；真机：`crates/forge-ui/tests/real_claude_install_uninstall.rs`（`#[ignore]`）。
  - 走查截图：`.forge/tmp/` 或交付时归档，不入 git 源码树。
- **dev-dependency**：`tempfile`（workspace 已有，forge-ui dev-dependencies 引 `tempfile.workspace = true`）；FakeRunner 自写实现 `forge_infra::ports::CommandRunner`，无需新增依赖；toml/serde_json 断言按需引 dev-dependencies（workspace 复用，cargo deny 第 9 项会核对）。
- **无法机械判定、留评审重点**：shell.rs「新增页零改动」的分支审查、组件化分层是否符合「只排布不写内容」、截图走查的视觉核对。
