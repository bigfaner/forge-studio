# 测试策略：studio-ui-kit-reuse

被测面：forge-ui 展示原子层替换（pill / mini_badge / kv_row / frontmatter_table / copy_button / entry_card / section_block / file_list）、skills 与 experts 页重复渲染收敛、反馈与结构组件替换、两条机械拦截规则、防回归双层验证。
口径正本：G1-AC1（掩膜比对 + 结构断言双口径，见 spec goals #1 第一条）；G6-AC1 把它分成提交门禁快层与收口慢层。
起点：走查 harness `crates/forge-ui/tests/visual/harness.rs`、场景 `crates/forge-ui/tests/visual/scenarios.rs`；`studio-capability-edit` disc-2 的「临时 FORGE_HOME + 清理」产物（其完成状态未核实，开工时以其最新产物为起点）。

## 0. 分层判据（一句话）

装配位置定层：替身与断言全在测试进程内的归单元/进程内结构断言；需真实窗口 `render_to_image` 出图的归走查截图层；不新增进程外替身——本 spec 无进程外依赖，文件系统依赖已在 disc-2 临时 FORGE_HOME 口径下归走查装配。

## 1. 分层落位表（逐 AC）

| AC | 验证内容 | 层 | 承载位置 |
|---|---|---|---|
| G0-AC1 widgets 拆目录模块 | 三件机械证据：① 本次 diff 不含任何 `*_page.rs`（页面文件字节级零改动）；② 既有单元测试零修改全绿；③ mod.rs 结构规则（出现 `mod`/`pub use` 之外语句即报） | 改动面核查（git diff）+ 快层回归 + 质量门 | diff 核查 + `cargo test -p forge-ui`；mod.rs 规则见 §4 |
| G0-AC2 七个 Studio 预设固化 | 编译期：预设签名不接收样式参数 + 变体/文案映射纯函数各一条白盒单测；运行期最小断言：`status_tag` 一条 ProbePixel 圆角、`kv_row` 一条 `ExpectWidth` 键列宽（与 G1-AC2 共用）、其余五预设各一条元素树在场断言；视觉终值归 G1-AC1 截图掩膜口径，不另设像素比对 | 编译期（签名/单测）+ 进程内结构断言（快）+ 走查截图（慢，复用 G1 口径） | 各 widgets 子模块 `#[cfg(test)]`；ProbePixel/ExpectWidth 同 G1 承载位 |
| G0-AC3 七组件 import 面拦截规则 | 每组件一条 ast-grep 规则（页面文件直接 `use`/全限定路径取用 gpui-kit 展示组件即报），`files` 显式限定五个页面文件；正反用例随质量门执行 | ast-grep（质量门，非测试层） | 规则见 §4.2 |
| G1-AC1 pill/mini_badge→Tag | 截图配对 + 掩膜比对；含 chip 场景 ≥1 条 `ProbePixel`/`ExpectWidth` 进程内结构断言 | 进程内结构断言（快）+ 走查截图（慢） | visual_walkthrough 二进制内 `Step::ProbePixel`/`ExpectWidth`（harness.rs:474, harness.rs:492）；比对见 §2 |
| G1-AC2 kv_row/frontmatter_table→DescriptionList | 键列宽度 `ExpectWidth` + 同 G1-AC1 截图口径 | 进程内结构断言 + 走查截图 | 同上；现有 `skills-markdown-preview` 场景已截 frontmatter 表（scenarios.rs:427） |
| G1-AC3 copy_button→Clipboard | 点击 → 剪贴板内容断言 + 反馈元素在树中断言 + 截图附随 | 走查交互（慢） | 照 `mcp-copy` 场景范式（scenarios.rs:930，含 `FORGE_VISUAL_CLIPBOARD_DEGRADE` 降级口） |
| G2-AC1 四个合并自由函数回调路由 | 测试窗口构造 widget、触发回调、断言页面状态归约 | 单元（白盒，`#[cfg(test)]`） | 各页 `#[cfg(test)]`（skills_page.rs:2127 已有模块）；夹具见 §3 |
| G2-AC2 render_report/render_toolbar 行为差异分支 | 每条差异分支一条状态断言 | 单元 | 同上；工具条目标目录提示经状态归约断言钉住 |
| G2-AC3 entry_card→ListItem + ast-grep 结构规则 | 各页结构断言 + 截图配对 + 规则正反用例 | 走查截图 + ast-grep（质量门，非测试层） | 场景见 §5；规则见 §4 |
| G3-AC1 Empty / Alert | 元素树在场断言 + 文案正确 + 截图配对 | 走查截图（含 `Step::ExpectState` 内 `window.find`） | harness.rs:19 `Expect` 可触窗口元素树 |
| G4-AC1 section_block→GroupBox | 结构断言 + 截图配对 | 同上 | — |
| G4-AC2 file_list→Tree | 按键 → 选中项移动；折叠/展开状态断言；截图附随 | 走查交互 | `Step::Keystrokes`（harness.rs:410）+ `ExpectState` |
| G4-AC3 SidebarCollapsible::Icon | 拖拽 → 宽度变化；折叠/展开状态断言；既有侧栏宽度单测保留 | 走查交互 + 单元 | 现有 `sidebar-resize-drag` 场景（scenarios.rs:807）扩展，不新开场景 |
| G5-AC1 三条滚动规则 | `ast-grep test` 正反用例 + `cargo gate` | ast-grep 规则自测（质量门） | 见 §4 |
| G6-AC1 双层验证 | 快层全单元 + 结构断言；慢层截图配对与比对只跑一遍 | 门禁编排 | 见 §6 |

降级原则：G1/G3/G4 的「样式没跑偏」全交给慢层截图一次收口，不在快层堆像素断言——快层只保留每条 AC 一至两条钉关键几何/颜色的结构断言（掩膜口径的正本要求的最低量）。

## 2. 掩膜比对实现方案（G1-AC1 / G6-AC1）

### 2.1 前图归档从哪来

- 开工前一次 `cargo test -p forge-ui --test visual_walkthrough -- --run`（`--release`），`FORGE_VISUAL_OUT` 指向 `.forge/tmp/walkthrough/baseline/`（默认落点 `output_dir()` 的兄弟目录；harness.rs:145 已支持环境变量改向，不动 harness）。
- 归档落 `.forge/tmp/`（不入 git）；配套 `baseline/manifest.toml` 记录：场景名 → 快照名 → git 提交号 → 截图文件名 → 掩膜清单。归档丢失时按 manifest 记录的提交号可重建——快层不依赖它，慢层收口前核对 manifest 在场即可。

### 2.2 比对在哪个测试二进制跑

- 放进 `tests/visual/` 同一二进制（visual_walkthrough），新增独立比对模块：默认（无 `FORGE_VISUAL_BASELINE` 时）空转跳过并打一行 skip 留痕——保证快层 CI 不受影响；收口轮设置 `FORGE_VISUAL_BASELINE=.forge/tmp/walkthrough/baseline` 触发。
- 触发方式二选一（实现时择一）：(a) 各场景 `Step::Snapshot` 落图后统一由收尾 pass 读 manifest 逐对比对并汇总报告；(b) 独立 `#[test]` 只读盘、不起窗口，纯文件级比对。推荐 (b)：比对与渲染解耦，冷编译成本最低，且天然满足「只在收口跑一遍」。**未核实**：`image` crate 是否已是 forge-ui 直接依赖（harness 经 `image::RgbaImage` 使用，疑似 gpui_kit 传递导出）；若非直接依赖，比对模块仅加 dev-dependency。

### 2.3 掩膜区域声明

- **手工矩形为主，元素 bounds 导出为辅助**：掩膜在 `baseline/manifest.toml` 中按 `(scenario, snapshot) → [(x, y, w, h, reason)]` 声明，reason 必填（AC 要求逐条列出区域 + 理由）。理由：掩膜对应「有意变更的区域」，即被换组件的渲染面——组件替换后元素 id 与位置都可能变，按替换前 bounds 自动导出的矩形本身会漂移；手工矩形 + reason 是可评审、可审计的声明，5% 上限的核算对象也天然落在声明清单上。
- 元素 bounds 自动导出的用法收窄为：对「替换后仍存在同名元素」的，实现一个收口期辅助步骤读 `window.find(..).bounds()` 打印建议矩形，人核对后誊进 manifest——不做运行时自动解析，避免比对代码依赖元素树。

### 2.4 三阈值判定代码形态

- **掩膜按元素声明（收口整批口径，用户裁决 2026-12-20）**：七类预设随 G0 第二条一次落地，不逐组件配对；比对只在收口对开工前归档跑一次。每条掩膜 = `{rect, reason, element_id}`，绑定被替换预设（Tag / DescriptionList / Clipboard / ListItem / GroupBox / Empty / Alert / Tree / Sidebar）的元素，必须与其在 HEAD 图中的 bounds（随出图导出 `bounds.json` 旁表）相交，不相交即 fail——这是对「用掩膜吞掉真实差异」的闸，先于像素比对；面积上限仅留 ≤40% 全局兜底。灵敏度 = 被替换组件 bounds 之外差异 ≤2% 且无 ≥64px 连通块。单组件卡的灵敏度由结构断言 + 可红反例 + 同尺寸双跑零差异承担。
- **未掩膜差异像素占比 ≤2%**：逐像素 RGB 通道容差判定（照 harness.rs:182 `color_near` 的 ≤12 容差口径，不引入新容差语义）；掩膜内像素跳过。占比超 2% fail，报告给出差异热区概要。
- **单连通差异区 ≥64 像素即红**：对差异像素集合做 4 连通 flood fill（`Vec<bool>` 位图 + 栈式填充，纯 `image::RgbaImage` 上手写，不引图算法库）；任一连通块 ≥64 px fail，报告列出各块 bounding box 与像素数。阈值间关系：2% 拦散点噪声总量，64px 连通块拦「总量小但形状聚集」的结构性跑偏——后者正是「换回手写组件」会留下的痕迹。

### 2.5 可红性反例构造（必须对「换回手写组件」变红）

不修改正式代码、不在主分支构造反例，三道反例全部落在可红性演示层：

1. **比对器自反例（单元级，随比对模块进快层）**：用合成 `RgbaImage` 对喂比对器——基准图 + 在未掩膜区改一块 10×10（100 像素连通）的图 → 必须红（64px 连通块触发）；同样差异但整块落在掩膜内 → 必须绿。这条同时钉住 64px 与掩膜剔除两个语义，且**不依赖任何真实替换发生**。
2. **替换前自比（收口期，验证管线而非替换）**：前图归档后、替换 commit 前，对未替换代码跑一次全流程比对 → 必须全绿零差异；比对器连「同代码」都报差异即管线自身坏。
3. **换回手写组件反例（临时分支演示，一次性）**：在临时分支把 `pill`（widgets.rs:295）还原为手写渲染，对含 chip 的场景（如 `skills-default-source`，scenarios.rs:391）跑比对 → chip 区域形成 ≥64px 连通差异区且超 2% → 红。演示留 diff 报告截图进本 spec issues 证据，分支即删。

## 3. 回调路由单测夹具（G2-AC1 / G2-AC2）

### 3.1 可复用夹具写法（描述，不写代码）

- **落点**：合并后的函数进 `widgets.rs`，单测不进 widgets——夹具放在各页 `#[cfg(test)]` 模块（skills_page.rs:2127 既有模块扩展；experts_page.rs 同法）。widgets 只保证函数是纯构造（入参含页面 `Entity` 或回调闭包、`&App`/`&mut Context<Page>`），使页面侧测试可直接调用。
- **夹具形状**（每页一个共享 helper，四函数复用）：
  1. `tempfile::tempdir()` + 设 `FORGE_HOME` 指向它（照 skills_page.rs:2156、catalog.rs:429 既有测试范式；disc-2 的临时 HOME 口径落地后改用其 helper，**未核实**其最终形态）；
  2. 进程内开 gpui 测试窗口（gpui_kit `test` 模块能力，与走查 harness.rs:556 `open_studio` 同源但不开整只 Studio，只构造页面 `Entity<Page>`——若页面构造强依赖 Studio，则退为「构造整只 Studio + 定位到该页」，成本高一层但仍进程内，此时归集成灰盒而非单元，落位表中 G2-AC1 相应上调，**未核实**页面能否脱离 Studio 独立构造）；
  3. 一个 `render` 步骤：以测试态（选中某条目 / 处于安装多选态）调被测函数出 `AnyElement`，`window.draw` 一帧；
  4. 一个 `click_element` 步骤：`window.find(元素 id)` 取 bounds 中心，合成 MouseDown/MouseUp 派发（照 harness.rs:226 `click` 的最小化复刻，可下沉为两页共享的 `#[cfg(test)]` helper）；
  5. 断言步骤：读回 `Entity<Page>` 状态，逐字段断言归约结果。
- 夹具不写像素断言、不落盘截图——纯状态归约，毫秒级。

### 3.2 六函数断言要点

| 函数（合并后 widgets 内一份） | 触发回调 | 断言要点 |
|---|---|---|
| `detail_head`（skills_page.rs:653 / experts_page.rs:458） | 点「编辑」按钮（如 `skill-edit-*`） | 页面 `edit` 进入编辑态、`is_new=false`、草稿名等于当前条目；两页各自用例 |
| `install_pick_row`（skills_page.rs:796 / experts_page.rs:602） | 勾选选项 `install-opt-N`、点确认 | `install_pick.selected` 增减正确；确认后进入 busy/报告流首态 |
| `agent_render_block`（skills_page.rs:623 / experts_page.rs:429） | 目标 Agent 下拉选择（`skills-agent-select` 回调） | `preview_agent_ix` 归约到目标序号；`selected` 不被副作用改变 |
| `entry_toggle`（skills_page.rs:782 / experts_page.rs:587） | 点启用开关 | 该条目 enabled 翻转且仅该条目变（其余条目状态逐条不变） |
| `render_toolbar`（方法态，G2-AC2） | 工具条目标目录提示分支 | 两页差异分支各一条：skills 与 experts 在同一输入态下工具条提示取值不同，各断言其提示状态来源字段 |
| `render_report`（方法态，G2-AC2） | 报告行渲染输入 | ok 报告与非 ok 报告的归约呈现各一条（报告列表长度与首条 ok 位不变式） |

注：方法态两函数的「断言」落在状态归约与渲染输入映射上，不经窗口点击——渲染方法没有独立回调，夹具只需第 1、3、5 步。

## 4. ast-grep 规则：G5 滚动三条、G0 import 面七条、G2 结构一条

### 4.1 G5：三条 method_call 规则

骨架（每轴一条，共三条文件；以 `overflow_y_scroll` 为例）：

```yaml
id: forge-ui-no-overflow-scroll-y
language: Rust
severity: error
files:
  - "crates/forge-ui/src/**/*.rs"
message: "禁止使用 gpui 原生无滚动条的滚动容器 overflow_y_scroll；改用 *_scrollbar 版本"
note: |
  修复：改为 overflow_y_scrollbar()（或带轴的 scrollbar 变体）。
  漏报边界：宏定义体内的调用不被 ast-grep 匹配（macro_rules! 展开前扫描），
  已知并接受；新增宏内滚动容器靠 review 收口。
rule:
  pattern: $OBJ.overflow_y_scroll()
```

- 关键点：`pattern: $OBJ.overflow_y_scroll()` 是**精确方法名匹配**，天然不命中 `overflow_y_scrollbar`——不写 regex 尾部排除，避免 `overflow_y_scroll` 的 regex 前缀误伤（AC 明令不用裸 regex）。
- 正反用例清单（`lints/rule-tests/forge-ui-no-overflow-scroll-y-test.yml`，照 forge-ui-no-install-mcp-test.yml 双段格式）：

| 用例 | 内容 | 期望 |
|---|---|---|
| valid | `$OBJ.overflow_y_scrollbar()` | 不报 |
| valid | 自有同尾名函数 `fn overflow_y_scroll()` 定义与直调（非 method_call 形态） | 不报 |
| valid | 注释中出现 `overflow_y_scroll`；字符串字面量含 `overflow_y_scroll` | 不报 |
| valid | 其他对象的无关方法调用（`$OBJ.overflow_hidden()`） | 不报 |
| invalid | 链中段调用：`div().overflow_y_scroll().rounded()` | 报 |
| invalid | 无链前缀（`$OBJ` 为 receiver 变量）最小例：`v.overflow_y_scroll();` | 报 |
| invalid | 无轴等价物对照（另两条规则文件覆盖 `overflow_scroll()` / `overflow_x_scroll()`，各自带链中段 invalid） | 报 |

- `x` 与无轴两条规则同构换方法名；三条的 note 均写明宏体漏报边界（AC 要求）。规则跑 `ast-grep test --skip-snapshot-tests`，随后 `cargo gate` 全量回扫（lints/AGENTS.md §二流程）。

### 4.2 G0 组件级规则（import 面）+ G2 结构规则（补充）

目标：页面对有预设的七个 gpui-kit 展示组件（Tag、Alert、Empty、Clipboard、DescriptionList、ListItem、GroupBox）的一切直接取用经 widgets；条目卡片同构手写构造只许在 widgets。

**主体：G0 import 面规则组（每组件一条，共七条）**——匹配页面文件对 gpui-kit 展示组件的直接 `use` 语句与全限定路径（`gpui_kit::component::ListItem::…` 等形态），特征选 import/限定路径而非构造调用：覆盖 `ListItem::new`、链式方法乃至关联类型取用的全部直接取用面（漏报更少），且只在页面文件命中、无误伤（误伤更小）。`files` 显式列出五个页面文件或 `crates/forge-ui/src/*_page.rs`——widgets 拆目录后 `*` 单层 glob 不入 `widgets/`，天然排除 widgets，无需反向豁免。规则 note 写明：文件树行（G4）的 `render_item` 落在 widgets/file_list 内，页面不存在合法直用场景；后续出现合法直用走「显式豁免清单 + 评审」，不放宽特征；宏体漏报边界照旧写明。

正反用例（每组件一份，原候选 B 的 valid 用例转归本规则组）：

| 用例 | 内容 | 期望 |
|---|---|---|
| valid | widgets 子模块内的合法构造与 import | 不报（借另一文件路径的规则自测验证 files 生效——**未核实** ast-grep 单条规则能否在 rule-tests 中跨 files 证伪 valid，若不能，改以 `cargo gate` 全仓回扫零命中作 valid 证据并写进规则 note） |
| valid | 页面文件内经 widgets 预设函数的间接调用（`widgets::status_tag(...)` 等） | 不报 |
| invalid | 页面文件直接 `use gpui_kit::…Tag`（各组件同构） | 报 |
| invalid | 页面文件内全限定路径直用（`gpui_kit::component::ListItem::new(...)`） | 报 |

**补充一：G2 结构规则（原规则 A，保留）**——import 面抓不到「不用 ListItem 名字但复制同构」的旁路：页面文件中出现一条 `v_flex()` 链同时携带 `.when($cond, …bg(…))` 选中态底色、`.on_click($h)`、`.border_b_1()` 三特征即报（只命中其一不报，避免误伤页面自有布局）。已知漏报面（链拆中间变量、页面内间接 fn）写进规则 note，靠评审兜。

**补充二：黑名单（原候选 D，保留）**——另拦页面文件内登记的自建同构 struct/函数名（发现一起登记一起，黑名单非穷尽，note 声明）。

历史裁决撤销：原候选 B（「页面文件内 `ListItem::new` 即报」的独立构造面规则）撤销独立地位——其为 G0 import 规则的真子集，保留会双规则双报；§7 守卫断言清单相应行引用本节 G0 规则。

## 5. 替换前基线：场景清单

原则：每页至少一张「被换原子全部在场」的默认态 + 一张「有意变更将被掩膜」的交互态；复用现有场景的既有 `Step::Snapshot` 名，不新增场景。清单（快照名见 scenarios.rs）：

| 场景 | 快照 | 覆盖的替换物 |
|---|---|---|
| skills-default-source（scenarios.rs:392） | default-source | pill、mini_badge、entry_card、kv_row |
| skills-markdown-preview（scenarios.rs:419） | markdown-preview-frontmatter-table | frontmatter_table、kv_row |
| experts-markdown-preview（scenarios.rs:675） | markdown-preview-frontmatter-table | frontmatter_table、entry_card |
| experts-install-dialog-builtin（scenarios.rs:580） | install-dialog | 对话框内 kv_row/错误行（G1「对话框」场景要求） |
| hooks-default（scenarios.rs:1043） | hooks-default | hooks 手写条目卡片 |
| mcp-default（scenarios.rs:904） | mcp-default | mcp 手写条目卡片、copy_button |
| integration-table-narrow（scenarios.rs:757） | table-narrow | integration 条目卡片、Alert/Empty 面 |
| sidebar-collapse-expand（scenarios.rs:793） | sidebar-expanded / sidebar-collapsed | section_block、侧栏折叠（G4-AC3） |

- 共 8 场景 9 张快照，六页全覆盖（skills/experts/hooks/mcp/integration + 对话框），shell/titlebar/mermaid 等与本 spec 被测面无关的场景不进基线——不过量。
- 清单核对动作：归档前 grep 每张快照对应视口内是否真实渲染目标组件（替换前即手写形态），缺一换场景；该核对是一次性人工/走查确认，不留产物代码。

## 6. 预算

| 层 | 内容 | 预计耗时 | 触发时机 |
|---|---|---|---|
| 快层（提交门禁，随 `cargo gate` / `cargo test -p forge-ui`） | 六函数路由单测（~10 例）、比对器自反例单元（2 例）、既有页面单测回归、ast-grep 规则自测 | 增量 < 30 秒（冷编译另计，随 crate 已有测试一并编） | 每次提交；rules 进 `cargo gate` 编排 |
| 慢层（收口轮，一次性） | `--release` 编译 visual_walkthrough（冷编译约数分钟，**未核实**精确值）+ 8 场景走查出图 + `FORGE_VISUAL_BASELINE` 比对 | 走查运行约 3–5 分钟，比对秒级（9 对图） | 仅收口：替换全部落地、掩膜 manifest 定稿后跑一遍；中期里程碑可自选跑一次但口径不进验收 |
| 中间留痕 | 临时分支「换回手写组件」反例演示 | 一次性 < 5 分钟 | 快层上线时做一次，报告截图进 issues 证据 |

- 配比判据自核：改动面 = 执行面（替换只影响 forge-ui 渲染，快层全量即可守）；全量慢跑仅属回归面收口（本 spec 收口轮一次）；CI 分层——快层进提交门禁，慢层不进门禁、只进收口。符合三条执行策略判据。

## 7. 核心守卫断言清单（评审抽样母体）

| 守卫断言 | 层 | 可红方式 |
|---|---|---|
| 未掩膜区差异占比 ≤2% 且无 ≥64px 连通块（G1-AC1） | 慢层比对 | 换回手写组件临时分支演示（§2.5-3）必红 |
| 掩膜面积 ≤5% 且每块带 reason | 慢层比对前置 | manifest 塞入超 5% 掩膜 → 前置闸 fail |
| 比对器自反例：未掩膜 10×10 改动必红、掩膜内必绿 | 快层单元 | 反例即用例，撤语义即红 |
| 键列宽度 `ExpectWidth` 区间（G1-AC2） | 快层结构断言 | DescriptionList label_width 漏设 → 宽度出区间 |
| 含 chip 场景 `ProbePixel` ≥1 条（G1-AC1） | 快层结构断言 | Tag 变体配色错 → 颜色超容差 |
| 六函数回调路由状态归约逐字段断言（G2-AC1/2） | 快层单元 | 回调漏接线 / 归约错字段 → 状态断言红 |
| 页面文件直接 import/限定路径取用七组件即报（G0-AC3 import 面规则组，§4.2） | 质量门 | 页面文件直 import 或全限定路径直用 → 规则红 |
| 页面文件出现 `overflow_*_scroll()` 即报（G5） | 质量门 | 链中段调用 invalid 用例红 |
| 剪贴板内容 + 反馈元素在场（G1-AC3） | 慢层走查 | Clipboard 换实现丢 `on_copied` → 反馈元素 find 落空 |
| 树按键导航移动选中项（G4-AC2） | 慢层走查 | TreeState 键位未接 → settle 超时红 |
| 条目可超视口的列表经虚拟列表承载（architecture.md 第 4 节） | 评审项（无机械门：ast-grep 无法判定「条目数是否会超过视口」） | 列表改动评审时核：`v_flex` + 循环 `ListItem` 堆全量条目即打回 |

## 8. 未核实事项汇总

- `image` crate 是否为 forge-ui 直接依赖（§2.2）；不是则比对模块加 dev-dependency。
- 页面 `Entity<Page>` 能否脱离 Studio 在测试窗口独立构造（§3.1）；不能则 G2-AC1 上调为集成灰盒。
- disc-2（studio-capability-edit）临时 FORGE_HOME + 清理的最终 helper 形态（§3.1）；以其落地产物为准。
- ast-grep rule-tests 内能否对 files 范围做跨文件 valid 证伪（§4.2）；不能则以全仓回扫零命中作 valid 证据。
- release 冷编译精确耗时（§6）。
