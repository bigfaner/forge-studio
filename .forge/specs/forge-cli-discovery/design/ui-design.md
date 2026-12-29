# Forge CLI 定位与随 Studio 落位：ui 面设计

```yaml
spec: forge-cli-discovery
tier: ui
事实源: .forge/specs/forge-cli-discovery/spec.md（Goal 2 / Goal 3 / Goal 4 的〔ui〕AC）
参照: .forge/specs/forge-studio/design/ui-design.md §4.16 / §4.20 / §4.21 / §5；docs/design/flow-and-interaction.md §2
基线: crates/forge-ui/src/pages/settings.rs、integration_page.rs、mcp_page.rs、hooks_page.rs、catalog.rs、common/widgets/{tag,section,states,detail,alert}.rs（2026-12 源码）
对齐: .forge/specs/forge-cli-discovery/design/architecture.md（§3.3 UI 侧数据通路、§4.5 读面消费）
```

> 本文只覆盖 spec 的〔ui〕AC：设置页的路径项与 PATH 开关、集成总览的「未找到 / 去设置 / 待更新 / 占位」、MCP 页的「待更新」、落位接线的可见性。内部 API、金样与平台写径不在此展开。状态词全部取自 `.forge/specs/forge-studio/design/ui-design.md` §5 与 `common/labels.rs`，不新造词汇；唯一入场的新记号是 `<Forge CLI 路径>` 占位符，边界见 §2.4。

---

## 0. 所辖面与现状基线

### 0.1 AC 落位

| AC（spec 原句） | 本文 |
|---|---|
| macOS 设置页有「将 Forge CLI 加入 PATH」开关，开启态由 `~/.zshrc` 标记行是否存在决定。〔ui〕 | §1.3 |
| macOS 开关旁常显该行文本供手抄。〔ui〕 | §1.3 |
| 设置页展示「Forge CLI 可执行文件路径」项并回显当前值。〔ui〕 | §1.2 |
| 设置页「Forge CLI 可执行文件路径」留空保存即恢复自动探测。〔ui〕 | §1.2 |
| 保存后集成页立即按新路径重扫。〔ui〕 | §1.2 / §2.6 |
| 输入非空且不存在的路径时即时提示。〔ui〕 | §1.2 |
| 输入非空且不存在的路径时不写入新值、保留旧值。〔ui〕 | §1.2 |
| Windows 设置页常显手抄行 `setx PATH "%PATH%;<forge 根>\bin"`。〔ui〕 | §1.4 |
| Studio 启动后在后台 Task 调用 `place_forge_cli(source=同目录 forge, forge_home=studio.forge_root)`。〔ui〕 | §4 |
| `place_forge_cli` 返回 `Ok(None)` 时 Studio 不记诊断。〔ui〕 | §4 |
| 落位失败经 `report_degraded(stderr_diag_sink(), "forge-cli-placement", …)` 进诊断。〔ui〕 | §4 |
| 落位失败不影响启动与首屏。〔ui〕 | §4 |
| 集成页 MCP 行在「已登记但内容过期」时显示「待更新」。〔ui〕 | §2.3 |
| MCP 页对「已登记但内容过期」条目显示「待更新」。〔ui〕 | §3 |
| 未找到 Forge CLI 时页头提示文案为「未找到 Forge CLI，去设置指定路径」。〔ui〕 | §2.1 |
| 该提示可点击跳转到设置页。〔ui〕 | §2.2 |
| 未找到 Forge CLI 时集成页行内命令文案以 `<Forge CLI 路径>` 占位。〔ui〕 | §2.4 |
| 集成页与 hooks 页的 forge 路径由 `locate_forge_cli(explicit=settings.forge_cli_path, forge_home=studio.forge_root, studio_dir=current_exe 同目录)` 得出；证据：forge-ui 中 `catalog::locate_forge` / `catalog::forge_exe` 定义零命中。〔ui〕 | §2.5 |
| 集成页的 forge 根由 shell 以 `studio.forge_root` 注入，`IntegrationPageEnv::system()` 不再自行发现。〔ui〕 | §2.5 |
| `IntegrationPageEnv.exe` 仍可注入，测试不依赖真实 Forge CLI。〔ui〕 | §2.5 |
| 集成页 MCP 登记与「待更新」比对使用的 forge 根同为 `IntegrationPageEnv.forge_home`（即 `studio.forge_root`）。〔ui〕 | §2.3 / §2.5 |

### 0.2 现状基线（读到的实现）

- 设置页 `pages/settings.rs`：两张 `section_block` 卡「存储与运行环境（只读）」「快捷键速查」；页 `p 24`、内容 `max_w 720`、卡间 `gap 14`；只读行用 `kv_row_w(cx, 108., …)`，值 12.5px，路径等宽。
- 集成总览 `integration_page.rs`：`page_header`（38px）→ `render_toolbar` → 主区；工具栏尾部有一句灰字「未找到 forge 可执行文件（同目录与 PATH），部分操作不可用」；格内状态由 `catalog::mcp_entry_status` 映射到 `EntryStatus`，`Stale` 已映射「待更新 / 琥珀 / 更新」。
- MCP 页 `mcp_page.rs`：卡头 `status_pill(card_status(view))`；展开后「说明」行承载原因；`McpStatus` 六态（Ready / Registered / Absent / Invalid / RegistryForm / Unavailable）。
- Hooks 页 `hooks_page.rs`：exe 未定位时预览区有琥珀胶囊「exe 未定位」+ 灰字「未在本机定位到 forge 可执行文件，片段以占位路径展示」。
- 占位符现状：`catalog::FORGE_EXE_PLACEHOLDER = "<forge 可执行文件路径>"`。

---

## 1. 设置页（Goal 3）

### 1.1 分组与落位

```mermaid
flowchart TB
    subgraph page["设置页：p 24 · 内容 max-w 720 · 卡间 gap 14"]
        direction TB
        H["设置"]
        C1["分组卡：Forge CLI（置顶）"]
        C2["分组卡：存储与运行环境（只读）· 既有不动"]
        C3["分组卡：快捷键速查 · 既有不动"]
        H --> C1 --> C2 --> C3
    end
    subgraph c1["Forge CLI 卡内：标签列 108 · 行间 gap 4"]
        direction TB
        R1["Forge CLI 可执行文件路径 ｜ 输入框 ｜ 保存"]
        R1b["当前生效：… ／ 路径不存在（同一槽位二选一）"]
        R2["将 Forge CLI 加入 PATH ｜ Switch（macOS）"]
        R2b["export PATH 命令行 ｜ 复制（macOS 常显）"]
        R3["setx PATH 命令行 ｜ 复制（Windows 常显，无开关）"]
        R1 --> R1b --> R2 --> R2b
    end
    C1 -.-> R1
```

- 「Forge CLI」是页面第一张卡；两张既有卡的内容、顺序、尺寸不变。
- 理由：集成总览横幅的「去设置」落到本页后第一屏即见路径项；只读信息让位。
- 卡内行序：路径项 → PATH 开关（macOS）/ setx 手抄行（Windows）。macOS 与 Windows 的行名相同（「将 Forge CLI 加入 PATH」），只有控件形态不同。
- **对齐判据**：卡片 = `section_block(cx, "Forge CLI", div(), body)`，与既有两卡同组件、同标题字级（12.5 semibold）；行 = `kv_row_w(cx, 108., …)`，键列宽与「存储与运行环境」同值，两卡标签左缘对齐。

### 1.2 Forge CLI 可执行文件路径

**结构**（标签列 108 + 值列）

| 行 | 内容 |
|---|---|
| 1 | 输入框（`Input::new(...).small().w_full()`，占位「留空则自动探测」）+ 右侧「保存」（`Button::new(...).small().primary()`） |
| 2 | 同一槽位二选一：常态「当前生效：<绝对路径｜未找到>」；校验失败「路径不存在」 |

**回显**

- 输入框值 = `<forge 根>/studio-settings.json` 的 `forge_cli_path`；读写都走 `forge-infra::forge_home::settings`，页面只消费 typed 结果。
- 「当前生效」= 已保存值经解析器命中的绝对路径；未命中时写「未找到」——与集成总览横幅是同一事实，两处同一说法。输入框里的新路径在点「保存」前不进入这一行。
- 装配：一趟后台读（`forge_cli_path`、`locate` 结果、`~/.zshrc` 标记行），返回前输入框与开关禁用且值为空，返回后回填并启用；渲染只读快照。走 `forge-ui` 的「装配走后台 Task」读径约定。
- 设置随 forge 根持久化：切根后重新装配，回显新根下的值（可能为空）。

**留空语义**

- 保存空值 = 写入 `forge_cli_path: None`，恢复自动探测；「当前生效」立即改为自动探测命中项。
- 输入框为空时占位「留空则自动探测」可见。

**路径校验**

- 判据有两条，都镜像核心规则：路径是否存在；是否绝对路径（解析器对非绝对 `explicit` 返回 `None`，`FORGE_CLI_PATH` 同一规则）。可执行性、是否目录不在此判定——那是解析器的职责，设置页不重复一套规则。
- 边界：路径存在但不可执行时校验通过，「当前生效」显示「未找到」；存在性判据不查执行位。
- 时机：每次输入变化后发起一次后台 stat，结果带递增序号、过期结果丢弃；失焦与点「保存」各强制校验一次。不用防抖定时器（`forge-ui-no-timer` 禁 `Timer` / `.timer()` / `.interval()`）。
- 存在性判定走 `forge-infra::forge_home` 的探针（`EnvProbe::path_exists` 同源），页面不直接 `std::fs`（`forge-ui-std-fs-read-allowlist` 不新增放行）。
- 呈现：值列下一行 `text_xs` + `danger` + `CircleX`（xsmall）+「路径不存在」，与 gpui-kit `form::Field::error` 同形（图标 + 文字，不靠颜色单独表意）。
- 相对路径：同一槽位、同一形，文案「请填绝对路径」；「保存」同样禁用、不落盘。
- 该行与「当前生效」互斥：校验失败时取代「当前生效」，修正后回到「当前生效」。

**不覆盖旧值**

- 校验未过：「保存」禁用。
- 即便保存被触发（快捷键 / 程序触发）：不写盘、不清输入、保留提示；旧值仍在磁盘，重进设置页回显旧值。
- 输入框保留用户输入，不清空、不回滚——用户要能接着改。

**保存**

- 写径进 `cx.spawn`；保存中输入框与按钮禁用。
- 成功：5 秒 toast「已保存 Forge CLI 路径」；留空保存成功「已恢复自动探测」。
- 失败：不自动隐藏的错误 toast，写明原因；输入保留。
- 成功后发 `ShellStatus::ForgeCliChanged`，壳层失效集成总览 / MCP / Hooks 三页缓存视图（§2.6）。

**不做**：浏览按钮、路径测试按钮、手动重扫按钮、失焦自动保存。

### 1.3 macOS「将 Forge CLI 加入 PATH」

| 行 | 内容 |
|---|---|
| 1 | 标签「将 Forge CLI 加入 PATH」+ `Switch::new(...).small()`（无可见标签，标签在键列；`accessibility_label("将 Forge CLI 加入 PATH")`） |
| 2 | 手抄行：标签列留空，值为 `export PATH="<forge 根>/bin:$PATH" # forge-studio`（等宽 12px，`zshrc::path_line` 单源）+ 复制按钮；常显，与开关状态无关 |

**开启态**

- 唯一来源：`~/.zshrc` 中带 `# forge-studio` 标记的 `export PATH="<forge 根>/bin:$PATH"` 行是否存在。不另存字段、不读其它标志；探测与读写都走 `forge-infra::forge_home::zshrc`，页面不直接读该文件。
- 读取：页面装配后与「当前生效」同一趟后台读；渲染读快照；读未返回时开关禁用。
- 重复开启幂等、关闭移除标记行——写径行为，界面只反映结果。
- 边界：只对交互式 zsh 生效（spec 口径）；界面不检测 shell 类型、不写 `~/.bashrc`。

**点击**

- 不做乐观翻转：点击 → 开关禁用并保持原态 → 后台写 → 成功后重读快照 → 开关落到实际态。
- 成功 toast（5 秒）：开启「已加入 PATH（新开终端生效）」；关闭「已从 PATH 移除」。
- 失败：不自动隐藏的错误 toast；开关回到操作前的实际态。

**typed 错误 → 人读文案**

| 边界 | 文案 |
|---|---|
| `~/.zshrc` 缺失 | 无法写入 ~/.zshrc：文件不存在，未自动创建。可手工加入下面的行。 |
| 只读 | 无法写入 ~/.zshrc：文件只读。 |
| dotfiles 软链 | ~/.zshrc 由 dotfiles 软链管理，请手工加入下面的行。 |
| `$HOME` 缺席 | 未找到用户主目录，无法定位 ~/.zshrc。 |

- 读路径与写路径不对称：`~/.zshrc` 缺失时读回「关」且开关可用（只有动手开启才因缺失报错）；软链 / 只读 / `$HOME` 缺席 / 其它 IO 错误时，行下 12px `muted_foreground` 显示「无法读取 ~/.zshrc：<原因>」，开关禁用，不弹 toast。

**对齐判据**

- 开关 = `entry_toggle`（`detail.rs`）同形：small、无可见标签；本页因标签在键列，补 `accessibility_label`。
- 手抄行 = `command_row`（`section.rs`）同构：等宽 12px + `copy_button`；差异只有键列宽取 108（对齐本页）。
- toast = flow-and-interaction §2「toast」：右下、避让状态栏、普通 5 秒、错误 `autohide(false)`。

### 1.4 Windows / Linux 手抄行

- 同一分组、同一行名「将 Forge CLI 加入 PATH」，**不渲染开关**；值列为命令文本 + 复制按钮，常显：Windows `setx PATH "%PATH%;<forge 根>\bin"`，Linux `export PATH="<forge 根>/bin:$PATH"`。
- Linux 不假设 shell（默认可能是 bash），只给手抄行，不写任何 rc 文件；不做安装器状态检测（spec 边界；安装器写 PATH 归节点 12）。
- 平台分支：`#[cfg(windows)]` 渲染 setx 行；`#[cfg(target_os = "macos")]` 渲染开关 + export 行；`#[cfg(all(unix, not(target_os = "macos")))]` 渲染 export 手抄行。
- **对齐判据**：三平台同一组件、同一字号；差别只有命令文本与有无开关。

### 1.5 状态全集

| 状态 | 触发 | 呈现 |
|---|---|---|
| 初次进入 | 页面装配 | 输入框禁用、空值；「当前生效」为「正在探测…」；开关（macOS）禁用 |
| 探测返回 | 后台读完成 | 回填已保存值；「当前生效」出路径或「未找到」；开关（macOS）落实际态 |
| 输入为空 | 用户清空 | 占位「留空则自动探测」；保存可用 |
| 输入存在 | 校验通过 | 次行回「当前生效」；保存可用 |
| 输入不存在 | 校验失败 | 次行「路径不存在」；保存禁用 |
| 保存中 | 写径进行 | 输入与保存禁用 |
| 保存成功 | 写径返回 | toast；「当前生效」重算 |
| 保存失败 | 写径 `Err` | 错误 toast（不自动隐藏）；输入保留 |
| 开关写中（macOS） | 点击后 | 开关禁用、保持原态 |
| 开关写失败（macOS） | typed `Err` | 错误 toast（不自动隐藏）；开关回原态 |
| `~/.zshrc` 不可读（macOS） | 装配读失败 | 行下灰字原因；开关禁用 |
| 设置文件损坏 | 读回默认 + 警告文本 | 输入框空值、按自动探测渲染；值列下显示读回的警告（如「设置文件已损坏，已回默认」），不弹 toast |
| 切换 forge 根 | 重新装配 | 回显新根下的值（可能为空）；「当前生效」按新根重算 |

### 1.6 组件与令牌

| 元素 | 组件 / 令牌 | 对齐判据 |
|---|---|---|
| 分组卡 | `section_block` + `GroupBox::outline` | 与「存储与运行环境（只读）」同卡 |
| 行 | `kv_row_w(cx, 108., …)` + `DescriptionList::horizontal` | 键列宽 108 同值 |
| 输入框 | `Input::new(...).small()` | `skills_page` 编辑条 `name_input` 同形 |
| 保存按钮 | `Button::new(...).small().primary()` | `skills_page` `skill-save` 同形 |
| 校验错误行 | `text_xs` + `theme.danger` + `Icon::new(IconName::CircleX).xsmall()` | gpui-kit `form::Field::error` 同形 |
| 开关 | `Switch::new(...).small()` | `entry_toggle` 同形 |
| 手抄行 | `kv_row_w(cx, 108., "", …)` + 等宽 12px + `copy_button` | `command_row` 同构 |
| toast | `Notification::success` / `error` + `autohide` | flow-and-interaction §2 |

---

## 2. 集成总览页（Goal 4）

### 2.1 未找到 Forge CLI 的横幅

```mermaid
flowchart TB
    PH["页头 38px：集成总览 · Agent Select"]
    BN["横幅：未找到 Forge CLI，去设置指定路径 ｜ 去设置"]
    TB["工具栏：整体安装 / 整体卸载 / 批量 / 筛片 / 搜索"]
    TBL["5 列双态表"]
    PH --> BN --> TB --> TBL
```

- **位置**：页头之下、工具栏之上；全宽、`border_b_1`、`px 16 / py 8`、12px 文本 + 右侧 small 按钮——与技能页 / 专家页 `scan_failed_banner` 同一槽位、同一尺寸。
- **形态选横幅，不选 toast / 行内链接**：
  - toast 只说有证据的结果且 5 秒消失；「未找到 CLI」是持续成立的环境事实，条件消失前必须在场。
  - 行内链接承载不了「整句文案 + 动作」两件事，也拿不到表格之上的整行宽度。
  - 横幅是本应用既有的页面级提示形态（技能 / 专家页读失败 + 重试），不是新形态。
- **文案**：`未找到 Forge CLI，去设置指定路径`（AC 原句，逐字）。
- **动作**：`Button::new("integration-go-settings").small().label("去设置")`，与 `skills-scan-retry` 同形（不指定 variant）。
- **显示条件**：`!forge_found && !scanning`。扫描中不显示，避免扫描期闪烁；扫描结束仍找不到才出现。
- **同一状态只留一处**：工具栏尾部灰字「未找到 forge 可执行文件（同目录与 PATH），部分操作不可用」不再承载该状态；「整体安装」的禁用逻辑不变。
- **对齐判据**：横幅结构 = `skills_page::scan_failed_banner`（`h_flex` + `border_b` + 12px `muted_foreground` + 右侧 small Button）；文案用次级色——「未找到」是环境事实，不是错误，不染琥珀。

### 2.2 跳转到设置页

```mermaid
sequenceDiagram
    participant U as 用户
    participant I as 集成总览
    participant S as 应用壳
    participant P as 设置页
    U->>I: 点横幅「去设置」
    I->>S: NavEvent → NavTarget::Settings
    S->>P: 挂载设置页（Forge CLI 组置顶）
    U->>P: 填路径 / 留空 → 保存
    P->>S: toast + ShellStatus::ForgeCliChanged
    S->>I: downcast 已挂载三页调各自重扫（集成页 spawn_rescan）
    U->>S: ⌘[ 返回
    S->>I: 已按新路径重扫
```

- 导航走既有机制：页面 `cx.emit(NavEvent { target: NavTarget::Settings, selection: None })`，壳层 `navigate` 入栈；`NavTarget::Settings` 已存在，不新增导航目标、不加 seed 参数。
- 落地即见：设置页「Forge CLI」组置顶，无需滚动定位。
- 返回：`⌘[` 回集成页（导航栈既有行为）。

### 2.3 MCP 行「待更新」

| 读面状态 | 集成页格内胶囊 | 格内动作 |
|---|---|---|
| Registered（内容一致） | 已安装（绿） | 卸载 |
| Absent | 未安装（中性） | 安装 |
| **Stale（已登记但内容过期）** | **待更新（琥珀）** | **更新** |
| Invalid / 读取失败 | 未知（中性灰） | 无（只读） |
| RegistryForm | 注册表（需手工核对）（中性） | 安装 |

- 胶囊 = `pill(PillVariant::Amber, "待更新")`；词与色取自 forge-studio `ui-design.md` §5「能力集成状态词」，与技能 / 专家的待更新同形。
- 动作「更新」沿用 `inline_op_for_cell` 的 `Stale → Update` 映射；批量安装的待更新行同样纳入（既有）。
- 「更新」与含待更新行的「整体安装」以 `duplicate_override = Overwrite` 调同一写径：过期条目（含 command 指向旧 forge）重写后回到「已安装」；Skip 窄口径补齐只在 `forge install` 命令行生效。
- 与 Installed / Missing / Unknown 的关系：同一 `EntryStatus` 枚举、同一 `status_word` / `status_pill_variant` 词表；不新增状态词、不新增胶囊色。
- 注册表形态不比对内容，维持「注册表（需手工核对）」。
- 登记与「待更新」比对同用 `IntegrationPageEnv.forge_home`（即 `studio.forge_root`）。

### 2.4 行内占位 `<Forge CLI 路径>`

- 位置：MCP 行次行命令摘要，`MCP · Forge 内置 · "<Forge CLI 路径>" mcp`。
- 样式：等宽 + **斜体** + `muted_foreground`；真实路径 = 等宽 + 正体 + `muted_foreground`（次行既有口径不变）。唯一差异是斜体。
- 理由：尖括号本身已表明「不是路径」，斜体是「非字面值」的通用排版记号；不引入新形态、不加胶囊（胶囊只留给状态）。
- 悬停 tooltip：「未找到 Forge CLI，此为占位，不是真实路径」。
- 只存在于展示层：`exe=None` 时安装写径零写入（AC）；复制该行复制的是含占位的原文。

### 2.5 接线口径（ui AC 的实现约束，不产生界面）

- 集成页与 Hooks 页的 forge 路径统一由 `locate_forge_cli(explicit=settings.forge_cli_path, forge_home=studio.forge_root, studio_dir=current_exe 同目录)` 得出；`catalog::locate_forge` / `catalog::forge_exe` 定义零命中。
- forge 根由 shell 以 `studio.forge_root` 注入 `IntegrationPageEnv.forge_home`；`IntegrationPageEnv::system()` 不自行发现。
- `IntegrationPageEnv.exe` 仍可注入，走查与测试不依赖真实 Forge CLI。
- Hooks 页未找到 Forge CLI 时胶囊文案改为「未找到 Forge CLI」，说明行同口径（替换现状「exe 未定位」）。

### 2.6 保存后重扫

- 触发：设置页保存成功 → `ShellStatus::ForgeCliChanged`。
- 壳层：按 `invalidate_bug_views` 先例 downcast 已挂载的三页并调各自重扫（集成页 `spawn_rescan`、Hooks / MCP 页 `reload`）；未挂载的页下次进入按新值装配。重扫内重新 `locate_forge_cli`，新路径即时生效。
- 横幅在扫描中隐藏，扫描结束后按新结果重新判定（§2.1）。

---

## 3. MCP 页（Goal 4）

### 3.1 「待更新」

| 读面状态 | 卡头胶囊 | 说明行 |
|---|---|---|
| Ready / Registered | 已登记（绿） | — |
| Absent | 未登记（中性） | — |
| **Stale** | **待更新（琥珀）** | **已登记但内容过期：command 或 FORGE_HOME 与当前不一致** |
| RegistryForm | 注册表登记（中性） | — |
| Invalid | 配置无效（红） | 文件名 + 解析原因 |
| Unavailable | 不可用（琥珀） | 文件名 + 读取原因 |

- 胶囊：`McpStatus::Stale → status_pill = (PillVariant::Amber, "待更新")`；与集成页同一词、同一色。
- 说明行复用既有「说明」kv 行（`detail_reason` 的槽位），用读面带回的登记事实写差异：登记的 command 是什么、当前是什么，或 `FORGE_HOME` 与 forge 根不一致。
- 本页无写入口（§4.16 口径）：不加「更新」按钮、不加跨页指引；动作在集成总览。
- 注册表形态不比对内容，维持「注册表登记」。

### 3.2 未找到 Forge CLI 时的展开态

- 读面在 `exe = None` 时不给配置片段与手工命令（`entry_text` / `manual` 为 `None`），页面不落到注册表分支。
- 展开态在片段位渲染一行 12px `muted_foreground`：「未找到 Forge CLI，无法生成配置片段」。
- 卡头状态仍按读面给：未定位时已登记条目显示「已登记」，内容过期显示「待更新」；展开态的「说明」行展示读面带回的登记事实（登记的 command 与 `FORGE_HOME`），让用户看到现在登记的是什么。
- `<Forge CLI 路径>` 只出现在集成页行内摘要（§2.4），MCP 页不渲染占位命令。

---

## 4. 落位接线（Goal 2）：无界面

**结论：Goal 2 四条〔ui〕AC 全部无用户可见面。**

| AC | 界面 |
|---|---|
| Studio 启动后在后台 Task 调用 `place_forge_cli(...)` | 无 |
| `Ok(None)` 时不记诊断 | 无（常态静默） |
| 失败经 `report_degraded(stderr_diag_sink(), "forge-cli-placement", …)` 进诊断 | 无（诊断进 stderr，不进界面） |
| 失败不影响启动与首屏 | 无（首屏零改动） |

理由：

- spec 把失败明确路由到 stderr 诊断，不进 toast。
- 落位是启动期后台任务，没有用户动作在等结果；成功是常态，按「健康真静默」不提示。
- 失败的唯一用户可感后果是「未找到 Forge CLI」，已由集成总览横幅承载并给出「去设置」动作——那里才是可行动的地方。
- Windows 目标被宿主占用导致的 `Replace` 失败，下次启动自动重试，无需用户介入。

界面义务只有一条：不因落位状态改变任何渲染（不加载、不置灰、不提示）。

---

## 5. 对 ui-design.md 的增补文案

### 5.1 §4.20 设置页（整节替换）

> ### 4.20 设置页
>
> - **目的**：低频配置。
> - **布局**：表单分组，自上而下：Forge CLI（可执行文件路径、加入 PATH）/ forge 根路径 / 库文件位置（只读展示）/ MCP 服务开关与端口 / 主题 / 快捷键（进行中页的固定快捷键在此登记）。
> - **Forge CLI 可执行文件路径**：输入框回显已保存的显式路径，占位「留空则自动探测」；下一行常显「当前生效」= 解析器命中的路径或「未找到」。输入非空且路径不存在时，下一行改为「路径不存在」并禁用「保存」，旧值不覆盖；留空保存即清除显式路径、恢复自动探测。保存成功后集成总览、MCP、Hooks 三页按新路径重扫。
> - **将 Forge CLI 加入 PATH（macOS）**：开关，开启态由 `~/.zshrc` 中带 `# forge-studio` 标记的 `export PATH` 行是否存在决定；开关下方常显该行文本（等宽 + 复制）供手抄。开启 / 关闭失败以不自动隐藏的错误 toast 报原因，开关回到实际状态。
> - **Windows**：同一分组常显手抄行 `setx PATH "%PATH%;<forge 根>\bin"`（等宽 + 复制），不提供开关。
> - **关键组件**：表单、开关、输入框、描述列表、通知。
> - **空/加载/错误**：常规表单四态；开关读写中禁用并保持当前态。
> - **待裁决突出方式**：无。

### 5.2 §4.21 / §4.16 同步句（建议，非 AC 要求）

- §4.21 末尾加一句：「未找到 Forge CLI 时，页头下方横幅显示「未找到 Forge CLI，去设置指定路径」与「去设置」按钮；MCP 与 Hook 行的命令摘要以 `<Forge CLI 路径>` 占位。」
- §4.16 末尾加一句：「已登记条目的 command 或 `env.FORGE_HOME` 与当前不一致时，状态胶囊显示「待更新」，说明行给出过期字段。」

---

## 6. 对齐判据汇总

| 界面元素 | 对照的既有形态 | 逐位一致点 |
|---|---|---|
| 设置页分组卡 | 「存储与运行环境（只读）」卡 | `section_block` + GroupBox outline + 12.5 semibold 标题 |
| 设置页行 | 既有 `kv_row_w` 行 | 键列 108、值 12.5px |
| 路径输入框 | `skills_page` 编辑条 `name_input` | `Input::new(...).small()` |
| 保存按钮 | `skills_page` `skill-save` | small + primary + 「保存」 |
| 校验错误行 | gpui-kit `form::Field::error` | text_xs + danger + CircleX |
| PATH 开关 | `entry_toggle`（`detail.rs`） | small、无可见标签 |
| 手抄行 | `command_row`（`section.rs`） | 等宽 12px + copy_button |
| 集成页横幅 | `skills_page` / `experts_page` `scan_failed_banner` | h_flex + border_b + 12px muted + 右侧 small Button |
| 「去设置」按钮 | `skills-scan-retry` | `Button::new(...).small().label(...)` |
| MCP 行待更新 | 技能 / 专家待更新胶囊 | `PillVariant::Amber` + 「待更新」 |
| MCP 页待更新 | 同上 | 同词同色 |
| 占位符 | MCP 页「落点」行的真实路径 | 等宽 + 斜体（唯一差异） |
| toast | flow-and-interaction §2 | 右下、5 秒 / 错误不自动隐藏 |

---

## 7. 裁决结论

| 事项 | 结论 | 本文落点 |
|---|---|---|
| 「待更新」× Skip 写径 | 规则进核心：`duplicate_override` 参数；显式「更新」与含待更新行的整体安装传 `Overwrite`，CLI 传宿主默认 | §2.3 |
| 设置页路径须绝对 | 规则进核心（非绝对 `explicit → None`），设置页镜像提示「请填绝对路径」 | §1.2 |
| Linux PATH 项 | 常显 `export PATH` 手抄行，无开关 | §1.4 |
| Hooks 页「exe 未定位」文案 | 改「未找到 Forge CLI」 | §2.5 |
| 横幅范围 | 只挂集成总览；MCP / Hooks 页用说明行承载 | §2.1、§3.2 |
