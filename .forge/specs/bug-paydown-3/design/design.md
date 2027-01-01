# bug-paydown-3 设计

> 汇总自三份专家产出：结构与边界见 [architecture.md](architecture.md)，UI 形态与走查口径见 [ui-usage.md](ui-usage.md)，测试方案见 [test-strategy.md](test-strategy.md)。本文只索引结论与逐 Goal 的 AC 对齐，细节以三份产出为准。

## 0. 横切约束

| 约束 | 口径 | 来源 |
|---|---|---|
| 路径无硬编码分隔符 | 拼接只用 `PathBuf::join`，显示只用 `Path::display`，测试期望值用 `Path::join` 构造；`config.rs:248` 的 `.replace('\\', "/")` 随 f86eea02 退役；**机械拦截**：ast-grep 规则（bug 59432a9c，任务 11.10）拦 `.join` 含分隔符 / `.replace` 分隔符改写 / `.split` 分隔符三类形态 | architecture.md §6 末、ui-usage.md §0.5 |
| 外部命令 | 参数数组经 `forge_infra::ports::CommandRunner`，禁壳包装、禁绕开 ports 自建 `Command::new`（CREATE_NO_WINDOW 由 ports.rs:160/201 统一施加） | architecture.md §2 |
| UI 线程 | 不落盘、不起子进程；opener 经 `cx.background_spawn` 执行，结果 toast 回流 | architecture.md §2 |
| 几何类 AC | 走查只断 bounds 相对关系（同行 / 左右 / 中点 / 间距，容差逐条），截图比对兜底 | ui-usage.md §0.2 |
| uuid 判定 | 快照文本不匹配 `[0-9a-fA-F]{8}-…-{12}`，统一经 `support.rs::assert_no_uuid` | ui-usage.md §0.3 |
| 空态 / 失败态 | 互斥三态：空数据中性文案、读失败红点 + 「读取失败，请重试」+ 重试、装配中 | ui-usage.md §0.4 |
| 受保护文件 | `lints/` 规则与 rule-tests 提交需用户批准，G2 与 G11 同一批准队列串行 | architecture.md §6 |

## 1. Goal ① 路径解析：按项目工作区根锚定

**结构**（architecture.md §1–2）

- 取根两层落 `studio_read.rs`：纯拼装 `doc_root_of(forge_dir) -> PathBuf`（可单测）+ 解析入口 `decision_doc_root(project_key, reader) -> PathBuf`（经 `ProjectRow.forge_dir`）；`decision_doc_root()` 无参版与 `config.rs:156 project_root()` 删除，后者消费方 overview.rs:798（`parent()` 实为 forge_home，改取 `catalog::forge_home()`）与 :804 先处置。
- 穿透 8 处调用点：studio_read.rs:309 改传闭包已有 key；:376/:394 的 `spec_accept_write` / `spec_reject_write` 加 `project_key` 参数；docs.rs:90 `evidence_doc_files`、evidence.rs:34、overview.rs:1111 `open_decision_docs` 穿透签名（页面状态已持 key）。
- worktree：只取 `forge_dir`，不取 `worktree_dir`；`forge_dir` 为空返回空 PathBuf，不回退。存量证据以相对路径存储，切根后随新根重锚，物理文件不搬家（接受不迁移）。
- opener：`common/opener.rs` 提供 `system_folder_opener(Arc<dyn CommandRunner>) -> FolderOpener`，平台分支 cfg 隔离，产出 dialogs.rs:31 既有类型；走查侧注入替身的缝不变。

**UI 形态**（ui-usage.md §1）

- 产物目录两棵树：树一「forge 根」→ 运行数据 `projects/<目录名>`；树二「工作区 .forge」→ 文档 / 验证脚本 / 方案验证 / 临时区 / Worktree / 规格。平铺 `DIR_KEYS` 退役。每行行尾「打开文件夹」按钮（`cfg-dir-open-{key}`），目录不存在显示「目录尚未生成」。
- Spec 右栏文档：以规格目录为根的左对齐目录树，缩进按 `Path::components` 数，空目录「暂无文档」。

**测试**（test-strategy.md §1–4）

- function：opener 平台无关参数表纯函数覆盖三分支，cfg 现平台走真实分支 + `CommandRunner` 记录取替身；结算附真机取证注记。
- 走查：非根工作区夹具 `fx_nonroot_workspace`（逐段 join，零分隔符字面量）；opener 经注入替身断言请求路径，不真开；新建场景 `doc-dialog-nonroot`、`product-tree`、`spec-docs-tree`、`project_switch` 空键。

| AC | 结构落点 | 判定 |
|---|---|---|
| 4d3d35f9 | 取根入口 + 8 处穿透 | 非根夹具断言弹窗路径文本与内容片段；补 `doc_root_of` 纯函数单测 |
| f86eea02 | config.rs 两棵树 | 快照含两表头七子行；不含「任务循环」「能力正本」「.」 |
| 88f707e1 ui | 行尾按钮 + FolderOpener | 注入替身断言请求目录；删目录后行文本「目录尚未生成」 |
| 88f707e1 function | common/opener.rs | 参数表单测三分支 + cfg 分支替身断言 |
| a1ff1742 | 空 forge_dir | 场景不崩、路径行空串 |
| cc9297af | 右栏目录树 | 快照断言清单与层级，点击开弹窗 |

## 2. Goal ② 左树装配与面包屑

**结构**（architecture.md §3）

- 最小修：ledger.rs:1095 与 milestone.rs:236 照抄 overview.rs:496-497 的「后台 Task load → `rail.update(set_model)`」，不抽函数、不动 wire.rs。
- 失败态：`load_tree_rail` 改返 `Result`，`TreeRailModel` 加 `read_failed` 标记；Result 不进 wire.rs，页面层折叠成标记喂 rail；4 处生产调用同一折叠式。
- lint：`lints/rules/forge-ui-tree-rail-set-model.yml`，同文件字面量判定；漏报面（非 default 字面构造）照 `forge-agent-single-source` 先例登记。

**UI 形态**（ui-usage.md §2）：左树三态互斥；顶级页面包屑显页名；里程碑页 `M{seq} · {标题}`。

**测试**（test-strategy.md §2–4、§6）：集成测试新建 `tests/tree_rail_read_failure.rs`；走查 `tree_rail.rs` 新增 ledger / milestone / read-failure 三场景、`shell.rs` 面包屑；rule-tests invalid 3 / valid 3 / 边界 3。

| AC | 落点 | 判定 |
|---|---|---|
| 314b2648 | ledger.rs:1095 | 左树含 Roadmap / 里程碑 / 独立 Spec 与计数 |
| 4411b87e | milestone.rs:236 | 同上 + 高亮当前里程碑行 |
| e4ad7315 | lints/ | rule-tests 正反 + gate 含规则 |
| b802698c internal-api | tree_source.rs:52 | 返回可区分失败，集成测试覆盖 |
| b802698c ui | 页面折叠 + rail 渲染 | 失败态与空态快照可分辨 |
| 96d29e59 | shell / crumbs | 面包屑 == 页名；期望片段 `Path::join` 构造后 contains |
| c69afd4d 面包屑 | crumbs.rs | 含 `M{seq}`，`assert_no_uuid` |

## 3. Goal ③ 去 uuid

**结构**（architecture.md §4）：全落透视页 `roadmap_xray.rs` 的 `node_card` 复制品（:1017）与 `node_dialog` Milestone 分支（:357-465，标识行 :446）；与 common/wire.rs 那份无关。

**UI 形态**（ui-usage.md §3）：行标识一律序号 `M{seq}` / `AC-{g}.{a}` / `1、2…`；悬空 AC 引用整行不渲染。

**测试**（test-strategy.md §4）：`xray.rs`、`milestone.rs`、`node_dialog.rs`（新场景 `milestone-dialog-identity`）；读面补 internal-api 回归，ui 保留代表断言。

| AC | 落点 | 判定 |
|---|---|---|
| 4b1ced58 | roadmap_xray.rs node_card + AC 行 | 标题 + AC 文本，`assert_no_uuid` |
| e6cefb2c | 同上 Task 卡（ac_index_of 解析） | 所对齐 AC 文本；悬空引用不渲染 |
| c69afd4d AC 行 | milestone.rs Roadmap AC 行 | 序号，`assert_no_uuid` |
| 866fede5 标识 | roadmap_xray.rs:446 | 「标识」值 == `M{seq}` |

## 4. Goal ④ 版式

**结构**（architecture.md §4）：连线 / DAG / AC 连线卡的 AC 落 `common/wire.rs:1806`（Task / Dag / Ac 分支）与 stroke 几何（ARROW_LENGTH 在 :843）；其余各归其位——b56fa2f4 → `command_row` 改走 `kv_row_w`，f0f853f9 → Hooks/MCP 左栏常量 `LEFT_RAIL_WIDTH`，78c26f78 → 导航徽标，00e2de82 → ledger.rs `CARD_GAP`。

**UI 形态与 bounds 判定**（ui-usage.md §4.3 逐表）：任务卡首行 local_id + 标题、次行专家 · 档位 · 状态；AC 卡首行编号 + 正文、次行证据摘要（无则「暂无证据」）；容差默认 ±1px，中点对齐 ±2px。

**测试**（test-strategy.md §1、§4）：stroke 终点 `assert_eq!` 精确坐标（含 `ARROW_LENGTH = 0` 反向用例）；走查 `wire.rs`、`hooks.rs` / `mcp.rs`、`sidebar.rs`、`ledger.rs`。

| AC | 落点 | 判定 |
|---|---|---|
| 64d4ec63 / 7b3ec64b | wire.rs Task / Dag 分支 | 标题左 x > local_id 右 x 且同行 |
| afecff36 | wire.rs Ac 分支 | 正文左 x > 编号右 x 且同行 |
| 0225677a | Ac 分支多行 | chip 与正文块竖直中点差 ≤ 2px |
| b56fa2f4 | section.rs command_row | 值左 x == kv 行值左 x |
| cff54976 | hooks_page.rs 列表 | 两页首项 top y 相等 |
| abcec98a | hooks_page.rs 容器 | width ≥ 1000px；command 行数 == 1 |
| f0f853f9 | 左栏宽度常量 | 质量门无重复字面量 |
| 78c26f78 | 导航徽标 | 徽标 ⊆ 行 bounds 且右缘留内边距 |
| 00e2de82 | ledger.rs CARD_GAP | 卡 top y == 内容区 top + CARD_GAP |
| 69240216 function | wire.rs stroke 终点 | 精确坐标 |
| 69240216 ui | 截图 | 空心三角内部无线、实心尖端无毛刺 |

## 5. Goal ⑤ 弹窗

**结构**（architecture.md §4）：结构类落 `common/dialogs.rs`（badge 归位、文档序列 chips :428-457 退役改两侧箭头）；里程碑弹窗落 roadmap_xray.rs:437-464；Bug 弹窗落 ledger.rs 装配。结算要求（不入 AC）：核实 866fede5 空数据是数据侧还是读面。

**UI 形态**（ui-usage.md §5）：头部 `标题 … 状态 chip … ×` 同行；Bug 弹窗头部集合恰为三元素；文档弹窗多文件两侧箭头、单文件无、←/→ 保持；里程碑弹窗补 brief / 模块 AC 列表 / 承接产品 AC / 直接挂接 Spec，空则「尚未挂接」+ 操作入口；Bug 弹窗「疑似位置」入正文，id 可单独复制。

**测试**（test-strategy.md §4）：`node_dialog.rs`、`doc_dialog.rs`、`ledger.rs`。

| AC | 落点 | 判定 |
|---|---|---|
| 9e2c8b56 | dialogs.rs badge | chip 左 x ≥ 标题右 x 且同行 |
| 3b3cf864 | Bug 弹窗头部 | 元素集合 = {标题, chip, ×}，间距 ≥ 常量 |
| 1c22639e | dialogs.rs 文档序列 | 无 `doc-chip-`；多文件含箭头、单文件无；键翻页 |
| 0e7b99e1 | roadmap_xray.rs CardDialog | Roadmap / Task 卡点击弹摘要，`assert_no_uuid` |
| 866fede5 内容 | roadmap_xray.rs:437-464 | 字段齐备，空则「尚未挂接」+ 入口 |
| bd6bed12 | ledger.rs Bug 弹窗 | 「疑似位置」在正文段 |
| 596ab330 | ledger.rs Bug 弹窗 | id 与错误类型分开，id 可复制 |

## 6. Goal ⑥ 空态与读失败

**结构**：`read_doc_file` 解码 UTF-16 BOM 并分类失败（internal-api）；文案渲染在文档弹窗。

**文案定稿**（ui-usage.md §6.2）：`文档未找到：{相对路径}` / `文档编码不支持，无法预览：{相对路径}` / `文档读取被拒：{相对路径}`；里程碑三卡 `本里程碑未承接产品 AC` / `Goal AC 判据需与模块 AC 判据文本逐字对齐——尚无对齐记录` / `本里程碑暂无模块 AC`。`{相对路径}` 经 `strip_prefix` + `display()`。

**测试**（test-strategy.md §2、§4）：新建 `tests/read_doc_file_decode.rs`；走查 `doc_dialog.rs` 三夹具、`milestone.rs` 空态。

| AC | 落点 | 判定 |
|---|---|---|
| 92d06cac internal-api | read_doc_file | UTF-16 解码 + 三分类单测 |
| 92d06cac ui | 文档弹窗 | 三文案快照 |
| c6dfdf2d | milestone.rs 三卡 | 空态文案快照 |

## 7. Goal ⑦ 修订记录

**结构**（architecture.md §5）：`HistoryRow` 是 `forge_spec::service::ProjectTransitionRow` 别名，加 `note` 字段；**4 条 SQL** 加列——forge-dispatch 三条（mod.rs:448-499）+ forge-spec `PROJECT_TRANSITIONS_SQL`（service.rs:271）；`roadmap_history` / `milestone_history` WHERE 收窄到本级，多余 LEFT JOIN 去除；生产构造仅 service.rs:313 与 mod.rs:509 两处。

**测试**（test-strategy.md §2、§4）：扩 `forge-dispatch/tests/studio_read.rs`（三级范围 + note 列共夹具）；走查 `spec_detail.rs`（`fx-history`）与 task_dialog 场景。

| AC | 落点 | 判定 |
|---|---|---|
| 1a6b20f0 | 三条 history SQL | 集成测试断言三级范围 |
| a2f3f7e7 internal-api | ProjectTransitionRow + 4 条 SQL | note 字段集成断言 |
| a2f3f7e7 ui | history_card / task_dialog | 每行展示 note，空不占位 |

## 8. Goal ⑧ 选择器与首屏

**结构**：Hooks 选择器 `SelectState<SearchableVec<SelectGroup<..>>>` + `searchable(true)`（gpui-component 1.0.0 已含，台账页 Combobox 有 SearchableVec 先例）；透视页 roadmap 切换换 `Select`。

**UI 形态**（ui-usage.md §7）：组名 = 事件类型，组内 = matcher 入口；搜索按 matcher 过滤、组标题保留。

**测试**（test-strategy.md §3.2、§4）：**前置**——`support.rs` 先以最小探针验证 gpui-kit 1.0.0 Select 在 TestAppContext 下弹出 / 键入 / 选中三步事件路径，任一步不通上抛裁决；通过后 `xray.rs`、`hooks.rs` 新场景；`overview.rs` 首屏 `first-paint-default`。

| AC | 落点 | 判定 |
|---|---|---|
| 31cc9a44 | roadmap_xray.rs 顶部 | Select 切换后四列刷新，无平铺 chip |
| 50b90c95 | hooks_page.rs:19/284/444 | 分组标题与选项快照；键入过滤 |
| 0f0f9536 | 启动装配 | 首屏含首个项目名与非空 KPI |

## 9. Goal ⑨ 语义标注与措辞

**UI 形态**（ui-usage.md §8）：证据行四元素标签 `任务` / `提交` / `门禁` / `证据`；tooltip 归人工走查。

| AC | 落点 | 判定 |
|---|---|---|
| 7d137cd2 | spec_detail/evidence.rs | 快照含存在类别的标签文本 |
| 13a48f6b | dsh-forge 仓库 | 本仓 close_reason 记录对方提交引用 |

## 10. Goal ⑩ Bug 台账列表

**UI 形态**（ui-usage.md §9）：表头 `摘要 / 状态 / 错误类型 / 复发 / 登记时间`，编号列与空白列退役；每页 30 可调。

| AC | 落点 | 判定 |
|---|---|---|
| 0f291d70 | ledger.rs 表格 | 表头列集合相等 |
| ce3b3d9c | ledger.rs 分页 | 首屏行数 == 30；页大小切换；末页无大片空白 |

## 11. Goal ⑪ 工程质量与 lint 清偿

**测试**（test-strategy.md §1、§5）：86f32d06 inflight 槽计数状态机、5f138191 复合键、355cf9cc 渲染期零重扫（探测替身）、866f4073 NotFound 前置（CommandRunner 记录替身，真机取证注记）；a8cce72c 排序集成测试扩 `studio_read.rs` 与 `ledger_kernel.rs`。14 条 AC 落点与档位不变。

## 12. 依赖与并行

```mermaid
flowchart LR
  subgraph A[组 A：串行链]
    G1[① 路径解析] --> G5[⑤ 弹窗] --> G6[⑥ 空态与读失败]
  end
  subgraph B[组 B：wire.rs 错峰]
    G2[② 左树] --> G4[④ 版式]
  end
  subgraph C[组 C：任意并行]
    G3[③ 去 uuid] ; G7[⑦ 修订记录] ; G8[⑧ 选择器] ; G9[⑨ 语义] ; G10[⑩ 台账列表] ; G11[⑪ 工程质量]
  end
  G3 -.同文件错峰.- G5
```

- 硬前置：G1 → G5（G5 未落地前改文档弹窗会把旧无参根固化）。G1 内 opener 先于产物目录按钮。
- 同文件错峰：wire.rs（G2 先于 G4）、roadmap_xray.rs（G3 与 G5 的 0e7b99e1）、milestone.rs（G3 与 G6）、lints/（G2 规则与 G11 同批准队列，串行）。
- 前置探针：G8 的 Select 驱动验证先于 31cc9a44 / 50b90c95 场景任务。

## 13. 与 forge-studio/design/ui-design.md 的同步

ui-usage.md §10 列出 7 处需随本批同步修订：规格详情文档入口（§4.6）、文档弹窗翻页形态（§4.6/4.10）、面包屑词汇（§4.6）、Bug 台账列结构（§4.10）、Hooks 选择器（§4.15）、左栏共享口径（§2）、空态词条（§5）。一级导航、进行中页、宽度策略不触碰。

## 14. 已裁决事项

| # | 事项 | 裁决 |
|---|---|---|
| 1 | ui-design.md 7 处同步 | 随本批：bug `fa7e40ed` 挂 G11（docs），实现落定后同步 |
| 2 | 低层覆盖补齐 | 已加进 spec：4d3d35f9 function、4b1ced58 / e6cefb2c internal-api、ce3b3d9c internal-api |
| 3 | Select 走查驱动探针若不通 | 届时裁决：状态断言 `downcast` 或给 Select 补 test_support |
