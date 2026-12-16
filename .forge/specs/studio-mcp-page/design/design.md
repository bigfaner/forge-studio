# design：Studio MCP 页（forge 服务在各 Agent 的登记形态、条目预览与安装提示）

```yaml
spec: studio-mcp-page
created: 2026-12
status: 已汇总，待用户审阅
产物: design/architecture.md（architect）· design/ui-usage.md（ui-designer）· design/test-strategy.md（test-master）
依据: spec.md（已批准）、.forge/adr/2026-12-16-domain-api-self-contained.md、capability-views 的 ViewStatus 裁决
```

本文汇总三份专家产出，逐 Goal 对齐 AC；只引用，不另起设计。

> **归属修订（用户裁决，2026-12-17）**：本文 §1.1–1.2 描述的两个读面（`mcp_registration` / `mcp_registered`）及其复用路径、集成测试，改由 `capability-views` spec 交付（读面与 `mcp_view` 同处 forge-agents）；本 spec 只做页面（§1.3 与 ui-usage）。读面的设计与测试内容原样有效，归属移动不改细节。

## 1. 架构（来源：architecture.md）

### 1.1 两个读面

- `mcp_registration(agent, scope, root, exe, eager_tool_names) -> McpRegistration`：纯函数、无 `Result`。字段：`format: McpFormat`、`target: McpTarget::{File(PathBuf), Registry(String)}`、`duplicate`、`entry_text: Option<String>`（注册表形态为 None）、`manual: Option<McpManualCommands { register, remove }>`、`hints`（读面按 scope 过滤 `ProjectOnly`，口径同 `install/mod.rs` 的 `emit_install_hints`）。
- `mcp_registered(agent, scope, root) -> io::Result<McpRegistered>`：四态 `Registered / Absent / RegistryForm / Invalid(String)` 进枚举；`InvalidData` 之外的 IO 失败走 `Err`。读面层保持 `io::Error` 对齐 `hooks::validate`，与 capability-views 的 `ViewStatus` 分层一致（视图层把 `Err` 映射为 `Unavailable`）。
- 结构体全 owned；首参 `Agent` 命中 lint 子规则 g；散参 5 个 ≤ 7，不建请求结构体；读面不取 `exe` 作为「已登记」判据参数，使「不校验 command」成为类型约束。

### 1.2 复用路径（条目文本与安装写入同一渲染）

- 新文件 `install/mcp_read.rs`，`mod.rs` 只加 `mod` + `pub use`。
- JSON：复用 `mcpjson::{service_entry, eager_tools_entry}`，新增 `entry_text`（pretty + 换行，同 `write_root` 口径）；「已登记」复用提为 `pub(crate)` 的 `read_servers` / `read_doc`，键判定与 `uninstall` 的 `remove(SERVICE)` 同常量同层。
- TOML：`mcptoml::service_table`（已是纯函数）提 `pub(crate)`，新增 `forge_table_text`（`DocumentMut` + `to_string()`）。
- 注册表：`registry::{add_command, remove_command}` 原文复用；读面签名没有 `CommandRunner` 位——「不发起外部命令」是签名级证明。
- 顺带对齐一处口径缺口：`mcpjson.rs` 的 JSON 解析错误当前不带文件名前缀，改为经 `invalid(file, …)`，与 `validate` 一致。

### 1.3 页面侧

- `mcp_page.rs`：`McpState { selected_ix, error }` 纯数据迁移；右栏一次 `mcp_view` 取全（McpView）；exe 未定位传占位路径 `<forge 可执行文件路径>`（与 Hooks 页口径一致）。
- `pages.rs` 加一条 `PageId::Mcp` 登记，壳零改动；`catalog.rs` 加 `mcp_view` 的调用封装。

### 1.4 跨 spec 边界

- `session-identity-boundary` 收窄 forge-mcp 白名单不影响本 spec（只读 `TOOL_NAMES`）。
- `domain-api-leak-paydown` 摘 `install/mod.rs` 的 ignores 与本 spec 的一行级 mod.rs 改动零重叠。
- `capability-views` 交付 `mcp_view` 与读面，本 spec 是它的消费方；§1.1–§1.2 的读面设计内容有效、归属在 capability-views。

## 2. UI 使用方式（来源：ui-usage.md，对齐原型 `renderMcpPage`）

- 布局：`.split-page`（左 285px 可拖）沿用；左栏改为各 Agent 的 `.item-card` 三行卡（显示名 / 落点形态 / 登记 pill），与 Agent 集成页左栏的区分：第二行是落点形态非根目录、第三行是单枚状态 pill 非计数徽标行；右栏 = `.editor-head` + 三个 `.blk`，`max-width 660px` 收窄对齐原型。
- 登记描述：`.blk` + `.ovl-kv` 四键值行（形态 / 落点 / 重复策略 / 状态）；文件不可解析 = 琥珀 pill + 带文件名前缀的原因；状态词汇四态（已登记绿 / 未登记中性 / 注册表中性 / 不可解析琥珀）。
- 条目预览：块头「条目预览」+ Agent 下拉 + 落点路径；JSON 五色着色与 TOML 表段着色只描述目标形态，落地方式由主题映射 Spike 裁定，等宽纯块为回退；Agent 切换三块联动。
- 注册表形态：中性「注册表」pill + 「注册表登记，需在 Claude Code 内查看」；手工登记 / 移除命令用 `.json-pre` 等宽块承载（纯 mono 不着色）+ gpui-kit `clipboard` 复制按钮（「已复制」<2 秒档反馈）。
- 安装提示：`.blk` 内 `.ovl-sec .st` 分节列表；HintScope 过滤只留用户级；0 条时整块不渲染。
- 偏离项 M1–M7（新增钮、服务清单 + 开关、删除、安装入口、单块→三块、计数语义、整配置→单条目）沿用壳 spec 的 D1–D11 不重开；走查核对表见 ui-usage.md 第 6 节（release 截图 1 帧，1280 档）。

## 3. 测试策略（来源：test-strategy.md）

- 读面（读盘）与注册表形态归集成（`crates/forge-agents/tests/mcp_read.rs`：tempdir 经 `install::run` 写后读回，`RefuseRunner` 经 `InstallRequest.runner` 注入）；页面纯逻辑归 forge-ui 内联单元；ui 档归 release 截图走查。不写条目文本独立快照（会成第二正本，弱化「同一渲染」）、不写浏览器 e2e。
- 21 例逐 AC：三形态 roundtrip（JSON 条目 / eager JSON / TOML 表段，读面文本解析后 == 文件内 forge 条目）；注册表手工命令 == `registry` 纯文本函数输出、形态 Registry、`RefuseRunner` 调用计数 == 0；卸载后未登记；三类非法文件 → `InvalidData` 带文件名前缀且文件逐字节未变；重复策略取自定义；`registered_ignores_stale_command` 反向证明「服务键存在」口径；HintScope 过滤。
- 「同一渲染」的机械证明：同一 tempdir 先 `install::run` 再读面，断言解析后相等；任一侧自写序列化即全红（可红链对称）；取解析相等而非字节相等以免键序假红。
- 落位只用既有 dev-deps；替身只走 `InstallRequest.runner` 注入缝，读面签名不引入测试开关。
- 质量门：G3「不新增依赖」判定化为 `cargo tree -p forge-ui --edges normal` 与 Cargo.toml diff 基线比对。

## 4. 逐 Goal 对齐

| Goal | 架构落点 | UI 落点 | 测试落点 |
|---|---|---|---|
| G1 MCP 读面 | 两读面签名与四态枚举（§1.1）；复用路径与可见性提升（§1.2） | — | roundtrip、注册表签名级证明、非法文件、可红链 |
| G2 MCP 页 | 页状态与登记（§1.3） | 三块布局、键值行、预览、注册表形态、提示（§2） | 页面纯逻辑单元、HintScope、走查 |
| G3 质量门 | 不新增依赖；首参合规 | 走查截图 | `cargo gate`、依赖树基线比对 |

## 5. 裁决记录

本轮无新增取舍：读面层 `io::Error` 与视图层 `ViewStatus` 的分层由 architect 对照 capability-views 的裁决核对一致。
