# bug-paydown-3 · UI 档位使用方式

```yaml
spec: bug-paydown-3
audience: 走查作者与 UI 实现者
basis: spec.md（AC 全文经 query_spec）、forge-studio/design/ui-design.md、现状代码（wire.rs / dialogs.rs / config.rs / milestone.rs / roadmap_xray.rs / evidence.rs / ledger.rs / hooks_page.rs / spec_detail/docs.rs / forge_dirs）
scope: Goal ①②③④⑤⑥⑧⑨⑩ 的 ui 类 AC——目标形态、文案定稿、走查判定口径
```

## 0. 通用判定口径（各 Goal 引用，不重复）

### 0.1 档位与命令

- ui 档 = 走查场景起真实应用（`cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run`，单场景加 `FORGE_VISUAL_ONLY=<场景名>`），断言 bounds 相对关系与快照文本；截图比对只作兜底。
- 走查编写规则与防假绿清单见 `crates/forge-ui/tests/AGENTS.md`；运行命令与截图落点见 `docs/conventions/quality-gate.md#walkthrough`。
- 每个场景至少一条会失败的断言；到达页面一律点击真实入口。

### 0.2 几何类 AC 的 bounds 断言范式

- 一律取**两个元素的 bounds**（走查落盘的 `*.bounds.json`，或 `harness` 的 bounds 读取助手），断言相对关系；不写像素坐标点击、不做整图比对。
- 基本关系词汇：`同行`（两元素 bounds 竖直区间重叠 ≥ 高度的一半）、`左 x / 右 x / top y`（bounds 对应边）、容差逐条写在各 Goal 判定口径里（未写明者默认 ±1px）。
- 断言对象必须是真实渲染元素（带 `test_support()` 的节点），不是容器估算。

### 0.3 「快照不含 uuid」的统一约定（Goal ②③⑤ 共用）

- uuid 正则（不区分大小写）：

  ```text
  [0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}
  ```

- 走查助手 `assert_no_uuid(text: &str)`（新建，落 `scenarios/support.rs`）：
  - 实现用上述正则匹配，命中即 panic 并打印命中片段（截断上下文 40 字符）。
  - 用法约定：每个涉 uuid 的场景在 `Snapshot` 步骤后对**页面快照全文本**调用一次；同场景内多个弹窗各调一次（弹窗快照单独取文本）。被两个以上场景引用即入 `support.rs`，符合 tests/AGENTS.md 共享规则。
  - 现状代码库无既有 uuid 断言（全库检索零命中），本助手为本批新增的第一个，不得各场景各写一份正则。

### 0.4 状态词汇（沿用 ui-design.md §5）

- 空态：中性灰文案，无红点、无动作按钮；读失败：红点 + 「读取失败，请重试」+ 重试按钮（milestone.rs 三态互斥范式为基准实现，`ov-failure-{face}` / `ov-retry-{face}` 为 id 范式）。
- 「装配中…」是加载态，与空态、读失败互斥。
- 只「等你」琥珀与「完成」绿染色，其余中性。

### 0.5 路径横切约束（全文档适用）

- **拼接只用 `PathBuf::join`，显示只用 `Path::display`，断言期望值用 `Path::join` 构造**——任何实现与走查断言里不得出现 `"/"` 或 `"\\"` 字面量参与路径拼装、分隔符替换或 contains 匹配；分隔符一律取 OS 实际值。
- 各 Goal 涉路径的落点已逐条写明（§1.1、§1.3、§6.2）；本文档自查过：除示意用 mermaid 节点文本与对现状代码的引用外，实现指引与断言中不再有 "/" 字面量出现在路径语境。

---

## 1. Goal ① 路径解析：按项目工作区根锚定

### 1.1 目标形态

四个落点共用同一根锚（项目工作区根），界面不变、数据变对：

**A. 产物目录两棵树**（AC f86eea02 / 88f707e1，落点 `config.rs` 现状平铺 `DIR_KEYS` 行，改为两棵树）：

```mermaid
flowchart TB
    subgraph T1["树一：forge 根"]
        H1["表头：forge 根<br/>= forge_home 绝对路径"]
        H1 --> C1["子行：运行数据 projects/&lt;项目目录名&gt;"]
    end
    subgraph T2["树二：工作区 .forge"]
        H2["表头：工作区 .forge<br/>= workspace_root/.forge 绝对路径"]
        H2 --> S1["文档 docs"]
        H2 --> S2["验证脚本 probes"]
        H2 --> S3["方案验证 spikes"]
        H2 --> S4["临时区 tmp"]
        H2 --> S5["Worktree worktrees"]
        H2 --> S6["规格 specs"]
    end
```

- 元素层级：产物目录卡（沿用 `ins_box` 卡头「产物目录」）→ 树一（表头行 + 子行缩进）→ 树二（表头行 + 六个子行缩进）。
- 子行文本 = 自解释名称 + 固定相对段（如「文档 docs」），**不含**「任务循环」「能力正本」字样，不含 "." 或 "./" 开头路径。
- **相对段显示文本经 `PathBuf::join` 拼接后 `display()` 取得，分隔符随 OS（Windows 显示 `\`），不手写 `/`**；现状 config.rs:248 的 `.replace('\\', "/")` 随两棵树重写一并退役。走查断言的期望片段同样用 `Path::join` 构造后再 contains。
- 每个表头与子行行尾有「打开文件夹」图标按钮（id 范式 `cfg-dir-open-{key}`），经可注入 `FolderOpener`（dialogs.rs:31 先例）发请求；目录不存在时该行显示「目录尚未生成」替代路径。
- 现状 `DIR_KEYS` 平铺行（config.rs:26-37）整体退役。

**B. Spec 右栏「文档」目录树**（AC cc9297af）：

```mermaid
flowchart TB
    B["右栏盒③ 文档（左对齐目录树）"]
    B --> R1["specs/&lt;slug&gt;/spec.md"]
    B --> R2["specs/&lt;slug&gt;/design/design/ui-usage.md"]
    B --> R3["…递归全部文件（含非 md）"]
```

- 递归展示规格目录（`.forge/specs/{slug}/`）下全部文件，按目录层级缩进、可折叠；点击行 → 文档序列弹窗；空目录显示「暂无文档」。现状 `inspector_doc_entries`（docs.rs:58）只给 spec.md / design.md 两行的形态退役。
- **层级缩进由 `Path::components` 数决定，不按 "/" 计数；文件名与父目录的拆分用 `Path::file_name` / `parent`**——不手写分隔符、不 split 字符串。
- 弹窗路径文本指向真实文件（AC 4d3d35f9），走查用非根工作区夹具断言路径文本与文件内容片段。

**C. 项目切换弹层**（AC a1ff1742）：workdir 为空的夹具下不崩，路径行渲染空串。

### 1.2 文案定稿

| 位置 | 文案 |
|---|---|
| 树一表头 | `forge 根`（值 = forge_home 绝对路径） |
| 树二表头 | `工作区 .forge`（值 = workspace_root/.forge 绝对路径） |
| 子行自解释名称 | `文档`（docs）· `验证脚本`（probes）· `方案验证`（spikes）· `临时区`（tmp）· `Worktree`（worktrees）· `规格`（specs）· `运行数据`（projects/<目录名>） |
| 目录未生成 | `目录尚未生成` |
| 目录树空态 | `暂无文档` |

### 1.3 判定口径

- f86eea02：快照断言两表头文本 + 七个子行名称与相对段齐备（期望相对段经 `Path::join` 构造后 contains，见 §0.5）；`assert_no_uuid` 不适用，但快照**不含**「任务循环」「能力正本」及 "." 路径——用快照文本 `!contains` 断言。
- 88f707e1：夹具注入记录型 `FolderOpener`（dialogs.rs:31 / doc_dialog.rs:279 先例），点击「打开文件夹」按钮后断言收到的请求目录路径 == 预期 ResolvedDir；不真开目录。附随断言：删除目录后该行文本 == 「目录尚未生成」。
- cc9297af：新走查场景，夹具预置规格目录（含 md 与非 md、含子目录），快照断言文件清单与层级（缩进顺序）；点击一个行断言弹窗打开。
- 4d3d45a9（4d3d35f9）：非根工作区夹具，断言弹窗路径行文本 == 预期绝对路径、正文含夹具文件内容片段。
- a1ff1742：空 workdir 夹具，场景不 panic、快照含项目切换弹层且路径行为空串。

---

## 2. Goal ② 左树装配与面包屑

### 2.1 目标形态

- **台账页 / 里程碑页左树**（AC 314b2648 / 4411b87e）：挂载后左树与概览页同构——Roadmap 行（计数）→ 里程碑行（缩进）→ 独立 Spec 行（缩进），数据来自同一 `TreeRailModel`（实现：补 `load_tree_rail` + `rail.set_model`，落点 ledger.rs:1095、milestone.rs:236）。里程碑页高亮当前里程碑行。
- **读失败三态**（AC b802698c ui 侧）：左树区域三种互斥形态——空数据 = 中性空态文案；读失败 = 红点 + 失败文案 + 重试按钮；正常 = 树。
- **面包屑**（AC 96d29e59 / c69afd4d 面包屑部分）：顶级导航切页后面包屑只显示当前页名；里程碑页面包屑显示 `M{seq} {里程碑标题}`。

```mermaid
flowchart LR
    RAIL["左树 TreeRail<br/>Roadmap 行 → 里程碑行 → 独立 Spec 行"] --> MAIN["主区"]
    MAIN --> CRUMB["面包屑：项目管理 ▸ M2 · 支付通道重构"]
    MAIN --> BODY["页卡区（读失败时替换为失败行）"]
```

### 2.2 文案定稿

| 位置 | 文案 |
|---|---|
| 左树读失败 | `读取失败，请重试` + 重试按钮（`rail-retry`） |
| 左树空态 | 沿用树空态现状文案（中性灰、无动作）；不得复用失败文案 |
| 里程碑面包屑 | `M{seq} · {里程碑标题}`（seq 取树序，milestone.rs:973 `milestone_seq` 同源） |
| 顶级页面包屑 | 对应页名：`Hooks` / `MCP` / `知识库` 等（快照不含上一页 Spec 路径） |

### 2.3 判定口径

- 314b2648 / 4411b87e：走查点击真实入口进台账页 / 里程碑页，快照断言左树含 Roadmap 行、里程碑行、独立 Spec 行与计数文本；里程碑页另断言当前里程碑行有高亮态（bounds 取该行、快照取高亮样式或选中标记）。
- b802698c（ui 侧）：读失败夹具下左树快照含「读取失败，请重试」与重试按钮、**不含**任何树行；空数据夹具下快照为空态文案、不含失败文案——两快照可分辨。
- 96d29e59：点击侧栏 Hooks 后面包屑快照 == Hooks 页名，且不含 spec 路径片段——期望片段经 `Path::new(".forge").join("specs")` 构造后再 contains，**禁止 "/" 或 "\\" 字面量**（现状写法在 Windows 下恒真，判不出失败）。
- c69afd4d（面包屑部分）：里程碑页面包屑快照含 `M{seq}`，`assert_no_uuid` 全页快照。

---

## 3. Goal ③ 去 uuid：统一用序号与文本

### 3.1 目标形态

```mermaid
flowchart TB
    subgraph X["透视页（roadmap_xray.rs node_card 复制品）"]
        RC["Roadmap 卡：标题 + slug，行标识 = 序号"]
        MC["Milestone 卡：M{seq} + 标题"]
        SC["Spec 卡：标题 + 各 AC 文本"]
        TC["Task 卡：标题 + 所对齐 AC 文本（xray_data ac_index_of 解析）"]
    end
    MS["里程碑页 Roadmap AC 行：序号 + AC 文本"]
    D["里程碑弹窗「标识」行：M{seq}"]
```

- 四类卡与 AC 行的行标识一律序号（G{n} / M{seq} / AC-{g}.{a}）；悬空 AC 引用（ac_index_of 解析失败）整行不渲染，不落 uuid 兜底。
- 现状落点：roadmap_xray.rs:446 弹窗「标识」行 `DetailRow::text("标识", milestone.id)` → 改 `M{seq}`；milestone.rs Roadmap AC 行标识同改。

### 3.2 文案定稿

| 位置 | 文案 |
|---|---|
| 里程碑卡 / 弹窗标识 | `M{seq}`（如 `M2`） |
| AC 行标识 | `AC-{g}.{a}`（1 起） |
| Roadmap / Spec / Task 卡行标识 | 序号 `1`、`2`… |
| 悬空 AC 引用 | 不渲染（无兜底文案） |

### 3.3 判定口径

- 4b1ced58 / e6cefb2c / c69afd4d（AC 行部分）：每场景 `Snapshot` 后对页面快照全文本调 `assert_no_uuid`；另各断言至少一行含序号标识文本（如 `AC-1.1`、`M2`）。
- e6cefb2c：悬空引用夹具（AC index 越界的 task）——快照不含 uuid 且不含该悬空行。
- 866fede5（标识部分）：打开里程碑弹窗，「标识」行值 == `M{seq}`（与树序同源），`assert_no_uuid` 弹窗快照。

---

## 4. Goal ④ 版式：对齐、宽度、裁切、连线

### 4.1 目标形态

**任务卡两行结构**（AC 64d4ec63 / 7b3ec64b，`common/wire.rs node_card` Task 与 Dag 分支）：

```mermaid
flowchart LR
    A["第一行：local_id（等宽） + 标题（同行，标题在右）"] --> B["第二行：专家 · 档位 · 状态"]
```

- 第一行 = `local_id`（等宽字体、secondary 色）+ 标题（前景色、省略号裁切），同行排布；第二行 = 专家 · 档位 · 状态摘要。现状 Task/Dag 分支（wire.rs:1916 起）第一行是 label+pill 的 justify_between 形态，改为左对齐同行、pill 下移或并入第二行——以「首行 local_id + 标题、次行专家 · 档位 · 状态」为准。
- **AC 卡**（AC afecff36 / 0225677a，node_card Ac 分支）：

```mermaid
flowchart LR
    A["首行：AC-{g}.{a} 编号 + 正文（同行，编号左正文右）"] --> B["次行：证据摘要；无证据显示「暂无证据」"]
```

- 多行正文时编号 chip 与正文块的竖直中点对齐（chip 顶部随首行，整块居中——bounds 判定见 0.2）。
- **command_row**（AC b56fa2f4）：改走 `kv_row_w` 定宽键列，同卡所有 kv 行的值列左缘对齐。
- **Hooks / MCP 左栏**（AC cff54976 / f0f853f9）：两页左栏宽度 285 收敛为单一常量（`LEFT_RAIL_WIDTH`），两页列表首项 top y 对齐。
- **Hooks 详情与 JSON 预览容器**（AC abcec98a）：容器宽 ≥1000px，长 command 单行不折行。
- **导航计数徽标**（AC 78c26f78）：徽标完整落在行 bounds 内，右缘留内边距。
- **图表卡间距**（AC 00e2de82）：ledger.rs 新增命名常量 `CARD_GAP` 收口间距。
- **连线箭头**（AC 69240216）：两条 stroke 路径终点收至三角底边中点——纵向 `(end.x, end.y − ARROW_LENGTH)`、横向 `(end.x − ARROW_LENGTH, end.y)`；空心三角内部无线、实心三角尖端无毛刺（截图兜底走查）。

### 4.2 文案定稿

| 位置 | 文案 |
|---|---|
| AC 卡无证据次行 | `暂无证据` |

### 4.3 判定口径（逐条 bounds）

| AC | 取哪两个 bounds | 断言 | 容差 |
|---|---|---|---|
| 64d4ec63 | 任务卡内标题 bounds 与 local_id bounds | 标题左 x > local_id 右 x，且两者同行（竖直区间重叠 ≥ 半高） | ±1px |
| 7b3ec64b | 同上（Dag 分支卡） | 同上 | ±1px |
| afecff36 | AC 卡编号 bounds 与正文 bounds | 正文左 x > 编号右 x 且同行 | ±1px |
| 0225677a | 多行正文场景：编号 chip bounds 与正文块 bounds | 两 bounds 竖直中点差 | ±2px |
| b56fa2f4 | command 值 bounds 与同卡相邻 kv 行值 bounds | 两者左 x 相等 | ±1px |
| cff54976 | Hooks 页列表首项 bounds 与 MCP 页列表首项 bounds（两场景各自落盘） | top y 相等 | ±1px |
| abcec98a | 详情 / JSON 预览容器 bounds | width ≥ 1000px；command 文本行数 == 1（按快照或行高 / 行高基线推） | — |
| 78c26f78 | 徽标 bounds 与导航行 bounds | 徽标 bounds ⊆ 行 bounds，且徽标右 x ≤ 行右 x − 内边距常量 | ±1px |
| 00e2de82 | 图表卡 bounds 与内容区 bounds | 卡 top y == 内容区 top y + CARD_GAP | ±1px |
| 69240216（几何） | —（function 档）结构单测断言 stroke 终点坐标 | 终点 == 三角底边中点 | 精确相等 |
| 69240216（ui） | 箭头衔接截图 | 截图比对兜底：空心三角内部无线、实心尖端无毛刺 | 目视 |
| f0f853f9 | —（chore）质量门 grep 无重复 `285` 字面量 | 常量单源 | — |

---

## 5. Goal ⑤ 弹窗：详情弹窗与文档弹窗

### 5.1 目标形态

**详情弹窗头部**（AC 9e2c8b56 / 3b3cf864，`common/dialogs.rs` DetailDialog / bug_dialog）：

```mermaid
flowchart LR
    H["头部：标题 …… 状态 chip …… 关闭 ×"]
```

- 状态 chip 与标题**同行**，chip 左 x ≥ 标题右 x。
- Bug 详情弹窗头部元素集合恰好 = {标题, 状态 chip, 关闭 ×}（快照头部元素集合相等断言），chip 与 × 间距 ≥ 间距常量（现状 `DIALOG_HEAD_GAP`，无则随实现定常量并在结算注明）。

**文档弹窗**（AC 1c22639e，doc_sequence_dialog 现状底部 chip 列表，dialogs.rs:428-457 退役）：

```mermaid
flowchart LR
    HEAD["头部：文档名 + N/M + ← 箭头 + → 箭头 + ×"] --> META["元信息：路径（可点开文件夹）· 类型 · 更新 · 大小 · 关联"]
    META --> BODY["正文（TextViewState，←/→ 键盘翻页保持）"]
```

- 无底部 chip 行；多文件时**左右两侧箭头图标**切换（左箭头贴正文左缘、右箭头贴右缘），单文件不显示箭头；`←`/`→` 键盘翻页保持现状（handle_keystroke，dialogs.rs:245）。

**透视页摘要弹窗**（AC 0e7b99e1）：Roadmap 卡 / Task 卡点击弹摘要 dialog（复用 node_dialog 装配），字段简要（标题 + 状态 + 关键行），带「进入详情」主按钮（现状 `进入里程碑` nav_action 同范式），快照过 `assert_no_uuid`。

**里程碑弹窗**（AC 866fede5 内容部分）：字段 = brief 段、模块 AC 列表（序号 + 文本 + 达标点）、承接产品 AC（序号 + 文本）、挂接 Spec 列表（按里程碑直接挂接展示，不只经模块 AC 推导）；空挂接显示「尚未挂接」+ 操作入口（跳转/登记按钮）。现状 roadmap_xray.rs:437-464 的四行 DetailRow 形态按此扩。

**Bug 弹窗**（AC bd6bed12 / 596ab330）：「疑似位置」从元信息表移入正文段（bug_sections）；id 与错误类型分两处展示，id 值可单独复制（复制按钮或点击复制，走查断言剪贴板或复制回调；剪贴板不可用走 `FORGE_VISUAL_CLIPBOARD_DEGRADE=1` 并在 notes 注明）。

### 5.2 文案定稿

| 位置 | 文案 |
|---|---|
| 摘要弹窗主按钮 | `进入里程碑` / `进入规格` / `进入任务`（沿用 nav_action 现有词汇） |
| 里程碑弹窗挂接空态 | `尚未挂接` + 操作入口按钮 |
| Bug 弹窗段落 | `Bug 描述` / `触发` / `期望` / `实际` / `疑似位置`（疑似位置移入正文段，标签不变） |

### 5.3 判定口径

- 9e2c8b56：取标题 bounds 与 chip bounds，断言 chip 左 x ≥ 标题右 x 且同行；对任务弹窗、Bug 弹窗、里程碑弹窗各走查一遍（三类头部同构）。
- 3b3cf864：头部快照元素集合相等（恰好三个 id：标题、状态 chip、关闭）；取 chip bounds 与 × bounds，断言水平间距 ≥ 间距常量。
- 1c22639e：多文件夹具——快照不含 `doc-chip-` id、含左右箭头图标 id；单文件夹具——不含箭头 id；按键步骤断言翻页（ExpectState index 变化、text entity id 不变）。
- 0e7b99e1 / 866fede5 / bd6bed12 / 596ab330：快照逐字段断言 + `assert_no_uuid`（0e7b99e1、866fede5）。

---

## 6. Goal ⑥ 空态与读失败可区分

### 6.1 目标形态

文档弹窗读失败按分类三态（AC 92d06cac ui 侧）；里程碑页三卡空态友好文案（AC c6dfdf2d）。失败态结构沿用三态互斥范式：红点 + 文案 + （重试按钮，仅可重试类）。

### 6.2 文案清单（全部定稿，逐条）

**文档弹窗读失败态（按 `read_doc_file` 分类，替换现状一律「（文档未找到：{rel}）」）**：

| 分类 | 文案 |
|---|---|
| 不存在 | `文档未找到：{相对路径}` |
| 编码不支持 | `文档编码不支持，无法预览：{相对路径}` |
| 读取被拒 | `文档读取被拒：{相对路径}` |

- 编码分类对应 BOM UTF-16 LE/BE（internal-api 侧解码为文本后正常显示，不落失败态）。
- **`{相对路径}` 由 `path.strip_prefix(root)` 得到后 `display()` 输出，不做任何分隔符替换**（§0.5）。
- 现状字面量「（文档未找到：…）」带全角括号包裹（docs.rs:27、overview.rs:2426 两处），改为上表三分支、不带外层括号。

**里程碑页三卡空态（AC c6dfdf2d）**：

| 卡 | 空态文案 |
|---|---|
| 承接的 Roadmap AC | `本里程碑未承接产品 AC` |
| AC ↔ Spec | `Goal AC 判据需与模块 AC 判据文本逐字对齐——尚无对齐记录`（含说明句） |
| 模块 AC | `本里程碑暂无模块 AC` |

- 相关 Bug 卡维持现状「bugs 为空不渲染」；修订记录空 note 不占位（Goal ⑦ 口径，此处不展开）。

### 6.3 判定口径

- 92d06cac（ui 侧）：三个夹具文件（不存在 / UTF-16 文本 / 无权限——无权限在 Windows 夹具用只读属性或 ACL 拒绝），各开文档弹窗，快照分别断言上表三条文案（期望相对路径经 `Path::join` 构造 + `strip_prefix` 同源取得）；UTF-16 夹具应显示正文而非失败文案（解码成功的正路径一并断言）。
- c6dfdf2d：空数据夹具下三卡快照各含对应空态文案；AC ↔ Spec 空态快照含说明句全文。

---

## 7. Goal ⑧ 选择器与首屏交互

### 7.1 目标形态

**Hooks 选择器**（AC 50b90c95，hooks_page.rs:444 现状平铺 Select 改分组 + 搜索）：

```mermaid
flowchart TB
    SEL["Select.searchable(true) menu_width 320"]
    SEL --> G1["组：PreToolUse → 选项：各 matcher 入口"]
    SEL --> G2["组：WorkerStart → 选项：…"]
    SEL --> G3["组：WorkerStop → 选项：…"]
    SEL --> G4["组：Stop → 选项：…"]
    SEL --> SRCH["搜索框：键入过滤 matcher"]
```

- 组名 = 事件类型（PreToolUse / WorkerStart / WorkerStop / Stop，沿用 ui-design.md 4.15 词汇），组内选项 = 该事件下 matcher 入口；`SearchableVec<SelectGroup>` 实现，`searchable(true)`。
- 搜索键入后选项按 matcher 文本过滤，分组标题保留。
- 走查驱动零先例：先在 `scenarios/support.rs` 验证 Select 分组/搜索的步骤构造器并落助手（spec 前置约束），再写场景。

**透视页 roadmap 切换**（AC 31cc9a44）：页顶平铺 chip 行改为 `Select` 组件，切换后四列刷新。

**启动首屏**（AC 0f0f9536）：默认选中第一个项目并加载概览，快照含首个项目名与非空 KPI。

### 7.2 文案定稿

| 位置 | 文案 |
|---|---|
| 选择器空态（无 hook 入口） | `—（无 hook 入口）`（沿用现状 placeholder） |
| 未选择 Agent | `未选择 Agent`（沿用现状） |
| Agent 无入口 | `该 Agent 未定义 hook 入口`（沿用现状） |

### 7.3 判定口径

- 50b90c95：展开选择器，快照断言四个分组标题文本与组内选项文本；键入 matcher 片段后断言列表仅剩匹配项（快照或 Select 状态）；分组标题仍在。
- 31cc9a44：切换 Select 选项后四列列头计数变化（ExpectState），页顶快照不含平铺 chip 行 id。
- 0f0f9536：启动场景（无点击导航）首屏快照含第一个项目名与 KPI 数值非空。

---

## 8. Goal ⑨ 语义标注与措辞

### 8.1 目标形态

证据行（spec_detail/evidence.rs:204 `evidence_row`）第二行四类元素各带图标或标签：

```mermaid
flowchart LR
    R["证据行 .ac-ev"] --> A["任务：pill（状态色，local_id）+「任务」标签"]
    R --> B["提交：等宽 pill（哈希前 8 位）+「提交」标签"]
    R --> C["门禁：pill（PASS 绿 / FAIL 红）+「门禁」标签"]
    R --> D["证据：chip（▣ 图片 / ⌁ 其余）+「证据」标签"]
```

- 标签文本见 8.2；tooltip 归人工走查（不进快照断言）。
- 欠账 pill（琥珀 `欠账 {debt}`）维持现状，不属四类。

### 8.2 文案定稿（四类元素标签）

| 元素 | 标签文本 |
|---|---|
| 任务 | `任务` |
| 提交 | `提交` |
| 门禁 | `门禁` |
| 证据 | `证据` |

### 8.3 判定口径

- 7d137cd2：走查快照可见四类标签文本（有对应元素时逐一出现；无提交/门禁数据的夹具只断言存在的类别）；图标不做事断言，标签文本为准。

---

## 9. Goal ⑩ Bug 台账列表：列结构与分页

### 9.1 目标形态

```mermaid
flowchart TB
    T["DataTable（去编号列与空白列）"]
    T --> C1["摘要（tooltip 全文）"]
    T --> C2["状态"]
    T --> C3["错误类型"]
    T --> C4["复发"]
    T --> C5["登记时间"]
    T --> P["分页条：每页 30 条，可调"]
```

- 去掉编号列与纯空白列；字段拆列，被截断字段 tooltip 显示全文。
- 分页：每页默认 30 条、页大小可调；页下不留大片空白（表体高度随行数收敛，现状 `table_wrap_height` 范式）。
- 空态维持现状两分：「没有登记过缺陷——登记第一笔」（整页空态）与「无匹配 Bug」（筛选无命中，DataTable 空态）——不在本 Goal 改动范围，走查不回归即可。

### 9.2 文案定稿

| 位置 | 文案 |
|---|---|
| 表头列 | `摘要` · `状态` · `错误类型` · `复发` · `登记时间` |
| 分页 | 页大小选项含 `30`（默认）；沿用 pager_bar 现有词汇 |

### 9.3 判定口径

- 0f291d70：表头快照列集合相等断言（恰好上表五列，无编号列）；截断夹具 tooltip 人工走查兜底。
- ce3b3d9c：预置 >30 条夹具，首屏快照行数 == 30；切换页大小后行数随之；末页表体 bounds 高度不出现大面积空白（表体高 ≤ 行数 × 行高 + 表头 + 常量余量，取 bounds 断言）。

---

## 10. 与 ui-design.md 的一致性：需同步修订的位置清单

本批改动触碰既有设计条款的，实现落定后同步修订 `forge-studio/design/ui-design.md`：

| # | ui-design.md 位置 | 触碰点 | 修订内容 |
|---|---|---|---|
| 1 | §4.6 规格详情页「概况：规格文档入口」 | AC cc9297af（Spec 右栏文档目录树） | 「概况」分页的文档入口改为右栏盒③左对齐递归目录树（含非 md、可折叠、空态「暂无文档」），替换 spec.md/design.md 两行现状 |
| 2 | §4.6 / 4.10 详情一律浮层的弹窗描述 | AC 1c22639e（文档弹窗去底部 chip 行、两侧箭头） | 文档序列弹窗翻页形态补记：多文件两侧箭头 + N/M，单文件无箭头，无底部 chip 列表 |
| 3 | §4.6 归属链（项目 ▸ 路线图 ▸ 里程碑 ▸ 规格） | AC 96d29e59 / c69afd4d（面包屑页名与 M{seq}） | 面包屑词汇补两级：顶级导航页直接显页名；里程碑级显 `M{seq} · 标题` |
| 4 | §4.10 bug 台账页左侧列表列序 | AC 0f291d70 / ce3b3d9c（去编号列、分页 30） | 列结构改为「摘要/状态/错误类型/复发/登记时间」+ 每页 30 可调；编号列退役 |
| 5 | §4.15 Hooks 页中栏 Select 描述 | AC 50b90c95（分组 + 搜索选择器） | hook 入口选择器改为按事件类型分组、searchable 的 Select；左栏 285 与列表首项对齐随 Goal ④ 落定补记 |
| 6 | §2 左栏（项目上下文栏）共享一根 | AC 314b2648 / 4411b87e / b802698c（台账/里程碑页左树装配与失败态） | 「项目内页面共享一根左栏」条款补实现口径：台账页与里程碑页同树装配 + 读失败态「读取失败，请重试」可区分 |
| 7 | §5 状态词汇表（无产物目录相关词条） | AC f86eea02 / 88f707e1（产物目录两棵树、目录尚未生成） | 若认为目录树属新形态，补一行形态词条（树组件组合，非新造组件）；「目录尚未生成」「暂无文档」两个空态文案入 §5 空态词汇 |

不触碰的条款：一级导航、进行中页、待裁决染色规则、宽度策略、组件清单（本批全部用既有组件组合，无新造形态）。
