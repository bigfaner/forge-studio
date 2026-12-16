# design：Studio 能力写路径（自定义技能与专家的正本存储、新建编辑删除启用与按单项安装）

```yaml
spec: studio-capability-edit
created: 2026-12
status: 已汇总，待用户审阅
产物: design/architecture.md（architect）· design/ui-usage.md（ui-designer）· design/test-strategy.md（test-master）
依据: spec.md（已批准）、.forge/adr/2026-12-16-domain-api-self-contained.md
```

本文汇总三份专家产出，逐 Goal 对齐 AC；只引用，不另起设计。

## 1. 架构（来源：architecture.md）

### 1.1 capabilities 模块

- 目录键 `capabilities.home` 在 forge_dirs 登记（`deps: forge.home`，写法参照 `spec.dossier_dir`）。**路径由模块内解析**：公开签名只收 forge 根 `&Path` + 名字，`DirSources` 装配是私有步骤——公开面不露机制层类型，也不进 19 名清单。
- 公开 API：`list` / `create_skill` / `create_expert` / `read` / `save` / `delete` / `set_enabled` / 安装卸载包装 / 摘要与状态判定（`status` 纯函数放 capabilities）。
- `manifest.json` 只记禁用名单，删除条目同步清理；缺失视为空，非法或不可读视为空并报告。`digests.json` 独立：每条目 `canonical`（树哈希按归一路径 `/` + UTF-8 字节序）与 `agents.<agent>`（渲染产物 sha256，键用 `identity.cli_name`）。

### 1.2 树复制例程

- 落 `install/skill.rs`：新 `install_tree_dir`（`BTreeMap<PathBuf, Vec<u8>>` 字节级、符号链接与非常规文件拒装并报告、已装树与应落盘内容不一致时整目录替换、临时兄弟目录 + 目录级 rename）与 `uninstall_tree_dir`，与 `install_dir`、`BackupBatch` 共享项目级备份。
- 分界成表：内置走 `MANAGED_REL_PATHS` 定表，自定义走整树；两条路不互相污染。

### 1.3 单项入口与遍历点

- 四个单项入口 `install_skill / uninstall_skill / install_expert / uninstall_expert`，首参 `Agent`，环境用新瘦身结构 `AssetEnv`（作用域、用户级与项目级根、时钟），不复用 `InstallRequest` 字段子集（避免伪造 exe / runner）；不做 hooks 校验，不触 MCP / hooks / permissions / 托管块。
- `InstallRequest` 增 `custom_skills` / `custom_experts` 两字段：调用方经 capabilities `list` 注入，安装只含已启用、卸载含全部的过滤在调用方，`run` 不读 forge 根。
- 单项安装**返回**渲染摘要（`InstalledDigest`）而不自记摘要；capabilities 的包装层负责「落盘成功 → 记摘要」「清落盘 → 清摘要」。渲染摘要对内存字节在渲染后、写盘前算，不回读；`digests.json` / `manifest.json` 均经 `write_atomic`，崩溃窗口收敛为「未知」。

### 1.4 页面侧

- 技能页 / 专家团页状态扩展 `edit` / `install_pick` / `reports`；`EntryStatus` 六态（待装 / 已装 / 待更新 / 待卸载 / 未知 / 外部）；catalog 保持纯读合并，状态判定委托 capabilities；后台执行 + rescan + Global 广播沿用壳 spec 形态。

### 1.5 跨 spec 边界

- `domain-api-leak-paydown`：新字段全为本 crate / std 类型，不进 19 名清单；`install/mod.rs` 同文件建议在其 ignores 清理之后合入。
- `session-identity-boundary`：只迁会话前缀表，无交集。
- `InstallRequest::system` 归壳 spec；本 spec 增字段后其构造函数补默认 `&[]`。
- lint 豁免只动子规则 g 的 `files.ignores`，加 `crates/forge-agents/src/capabilities/**`。

## 2. UI 使用方式（来源：ui-usage.md，对齐原型写动作）

- 控件落位：页头「+ 新建技能 / + 新建专家」、卡片右上启用开关、详情头「保存修改 / 删除 / 安装到 Agent」、技能页文件树行内「+」新建文件 / 子目录（Enter 创建、Esc 取消、失焦提交；路径越界红色提示）；内置条目按逐控件渲染矩阵隐藏或禁用（只读）。
- 新建对话框：名称输入 + 源文模板预览，名称规则即时校验与错误行。
- 编辑态：源文编辑与 Markdown 预览、保存；保存后徽标即时翻「待更新」；保存失败（专家干跑不通过）红字呈现。
- 删除确认：列出已安装 Agent 与落点、级联卸载说明、不可撤销文案。安装对话框：多选 Agent（复选，默认勾选未装 / 待更新者）+ 条目清单 + 执行；报告行区；「待卸载」一键卸载。
- 状态词汇：在壳 spec 四态上加「待更新 / 待卸载 / 未知」三态（形态与令牌出处见 ui-usage）；开关 × 状态联动矩阵与五态联动图。
- 偏离处理：壳 spec 的 D2、D3 翻「做」，「从 URL 拉取」仍不做；增量偏离 E1–E11 集中列于 ui-usage.md 第 9 节。走查核对表三张（新建 / 编辑 / 安装报告，release，1280 档）。

## 3. 测试策略（来源：test-strategy.md）

- 分层：单元（树哈希、名称与路径越界判定、页面状态判定纯逻辑）；集成（capabilities 存储用 tempdir；四个单项入口与遍历点照 `install_run.rs` 范式）；ui 走查。配比约 45 / 45 / 10。
- 崩溃窗口的合规测法：不注入失败的摘要写入（替身不得进正式代码），测试侧预置只读 `digests.json` 触发 rename 失败，断言落盘完整 + 返回错误 + 状态「未知」，另补恢复后重装收敛用例。
- 用例逐 AC 覆盖：多文件技能树读回、名单与摘要清理、各类拒绝零落盘（名称非法 / 重名 / 缺 SKILL.md / 路径越界 / 专家干跑失败）、树哈希与遍历顺序及分隔符无关、整树安装卸载与整体安装产物逐字一致、启用禁用在整体安装 / 卸载中的取舍、损坏正本拒绝整装、符号链接拒装、正本删文件后再安装无孤儿、手改后摘要不匹配、Agent 定义变更判待更新。
- 可红性六条：撤整目录替换 → 孤儿用例红；撤「落盘后才记摘要」→ 崩溃窗口用例红；撤拒符号链接 → 拒装用例红；另有 fail-closed、校验、哈希归一三组。
- 既有测试保护：无 manifest 时新增一条「golden 零变化」回归用例，golden 本体零修改；进程内装配类只改装配处。
- 落位：`crates/forge-agents/tests/{capabilities_store.rs, install_items.rs}`；forge-ui 单元内联；dev-deps 仅 tempfile。

## 4. 逐 Goal 对齐

| Goal | 架构落点 | UI 落点 | 测试落点 |
|---|---|---|---|
| G1 自定义正本存储 | 目录键、模块内解析、公开 API、manifest / digests（§1.1） | 新建对话框、编辑态、文件树行内操作（§2） | 存储集成、树哈希单元、拒绝零落盘 |
| G2 按单项安装与卸载 | 树复制例程（§1.2）、单项入口与 `AssetEnv`、`InstallRequest` 增字段、摘要返回与记序（§1.3） | 安装对话框、报告行、待卸载一键卸载（§2） | 单项入口与遍历点集成、可红性六条、golden 零变化 |
| G3 界面写路径 | 页状态扩展与六态（§1.4） | 控件落位、联动矩阵、走查三张（§2） | 页面写动作纯逻辑单元、走查 |
| G4 质量门与边界 | 不新增 crate；lint 豁免写法；跨 spec 时序（§1.5） | 走查截图 | `cargo gate` |

## 5. 裁决记录

本轮无新增取舍：architect 的三处细化（摘要由包装层记、单项入口用 `AssetEnv`、路径模块内解析）均为已定裁决的直接推论。
