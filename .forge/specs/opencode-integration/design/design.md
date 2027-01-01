# OpenCode v2 接入与原生优先 Plugin 调度集成 — 设计总览

> 本文由主会话汇总各对口子代理的设计产物而成，对应已批准 Spec `../spec.md`。详细设计正文见同目录分册：
> - 架构与模块边界：`architecture.md`（`architect`）
> - CLI / Plugin / 托管头契约：`api-usage.md`（`architect`）
> - 桌面端交互与文案：`ui-usage.md`（`ui-designer`）
> - 分层测试与取证策略：`test-strategy.md`（`test-master`）

---

## 1. 总体结构

```mermaid
flowchart LR
    subgraph Rust["Forge Studio Rust 底座"]
        Agents["forge-agents<br/>Agent::OpenCode / OpenCodeJson<br/>MarkdownRules.readonly_deny_actions<br/>复用 HooksShape::ManagedScript"]
        Disp["forge-dispatch<br/>session_identity::Agent::OpenCode (opencode:)"]
        Cli["forge-cli<br/>install / hook --agent opencode<br/>HostAgentDirProbe"]
        Ui["forge-ui<br/>catalog (第 5 位) / mcp_page (OpenCode JSON)<br/>IntegrationPage / HooksPage"]
    end

    subgraph OC["OpenCode v2.7.0+ 运行时"]
        Mcp["opencode.json(c)<br/>顶层 mcp.forge (type: local, command 数组)"]
        Ext["plugins/forge.ts<br/>export default { id, setup }"]
        Sub["原生 subagent 工具 + 父子会话树<br/>(ctx.session.get → parentID / agent)"]
    end

    Cli --> Agents
    Cli --> Disp
    Ui --> Agents
    Cli -->|落盘| Mcp
    Cli -->|落盘| Ext
    Ext -->|forge hook --agent opencode| Cli
    Ext -->|execute.before / after| Sub
    Ext -->|event.subscribe + session.prompt| OC
```

---

## 2. 分册设计要点汇总

### 2.1 架构与内核扩展（引自 `architecture.md` & `api-usage.md`）

- **`McpFormat::OpenCodeJson` 与 `.jsonc` 兼容**：
  - 读写同源路径解析 `mcpjson::resolve_opencode_path(default_file)`：同目录存在 `opencode.jsonc` 时优先就地读写 `.jsonc`，同时服务写径与读径；
  - 两阶段字符串感知状态机 `strip_jsonc` 剥离 `//`、`/* */` 与尾逗号（保留字符串字面量内 `"https://..."`，未闭合块注释 fail-closed 报 `InvalidData`），写回标准格式化 JSON 并保留 `provider` 与第三方 `mcp.*`；
  - `mcp_read.rs` 为 `OpenCodeJson` 提供独立的数组 `command`（`command[0]` 为命令、`command[1..]` 为 args）与 `environment` 读面解析，准确判别 `Registered`/`Stale`/`Absent`/`Invalid` 与 `external_mcps`。
- **`MarkdownRules` 扩展与 `permissions` 双向解析**：
  - `MarkdownRules` 新增 `pub readonly_deny_actions: &'static [&'static str]`（既有 `claude_code.rs`、`antigravity.rs`、`pi.rs` 填 `&[]`，`opencode.rs` 填 `&["edit", "write", "patch", "shell"]`、`extra_fields: &[("mode", "subagent")]`、`expert_tool_map` 置空）；
  - 正向渲染为只读专家输出 YAML `permissions:` 拒绝列表；`normalize_markdown_expert` 识别缩进子行与 `permissions:` 块并按是否含 `effect: deny` 推导只读/可写默认工具集。
- **极简原生优先 `assets/hooks/opencode-forge.ts`**：
  - 零外部运行时依赖，导出 `{ id: "forge", setup: async (ctx) => ... }`，零改动复用 `HooksShape::ManagedScript`；
  - `execute.before`：`forge_*` 映射 `mcp__forge__*` 原地写回 `updatedInput`；原生 `subagent` 映射 `subagent_type` 调 `pre-tool-use` 且**仅回写 `updatedInput.prompt`**；收到 `deny` 立即抛错跳过 `worker-start`；放行后以 `callID` 调 `worker-start`、登记 `startedWorkers` 并将 `additionalContext` 前置拼接进 `prompt`；
  - `execute.after`：按 `callID` 配对调 `worker-stop`，首次收到 `decision: "block"` 时立即二次调 `worker-stop` 完成 `exited_without_submit` 落账；
  - `ctx.event.subscribe({})`：在 `setup()` 内后台非阻塞消费 `session.execution.succeeded`，经 `ctx.session.get` 过滤 `!meta?.parentID` 后调 `stop`，收到 `block` 调 `ctx.session.prompt({ sessionID, text })` 拉回主会话。
- **单源守卫与跨 Spec 核对**：`forge-agents/src/lib.rs` 词边界守卫与受保护文件 `lints/rules/forge-agent-single-source.yml`（含 `enum-redefine`）同步纳入 `OpenCode` / `opencode:` / `\.opencode`；与在途 Spec 零冲突。

### 2.2 桌面端交互与呈现（引自 `ui-usage.md`）

- **宿主选择器**：`catalog.rs::AGENT_PICKER_ORDER` 末尾追加 `Agent::OpenCode`（第 5 位，索引 `4`），展示名 `"OpenCode"`，`root_hint` 自动推导为 `"~/.config/opencode"`。
- **MCP 格式文案**：`mcp_page.rs::format_label` 为 `McpFormat::OpenCodeJson` 定案 `"OpenCode JSON"`，展开态展示顶层 `mcp.forge` 片段与 `.jsonc` 优先解析后的路径。
- **页面分工与异常态**：`HooksPage` 保持只读详情面（4 条 OpenCode Hook 健康静默），单条启停唯一收口于 `IntegrationPage` 双列；全关删除 `plugins/forge.ts`，托管头损坏显示 `未知` + `覆盖更新`，无标记文件 fail-closed 弹常驻错误 toast。

### 2.3 分层测试与取证（引自 `test-strategy.md`）

- **四层配比**：20 条 AC 落位于 `function`（5 条）、Rust `internal-api`（4 条）、TS `internal-api` `bun test`（5 条）、真机 `public-api`（4 条）、`ui`（1 条）、`docs`（1 条）；正式代码零测试开关。
- **TS 快层桩测试（`assets/hooks/opencode-forge.test.ts`）**：动态替换 `opencode-forge.ts` 顶部配置头注入进程外 fake `forge`（支持队列分次响应）+ `MockOpenCodeCtx` 可控异步事件队列，高确定性覆盖 G2.2–G2.6。
- **全隔离真机 E2E**：同时隔离 `HOME`、`XDG_CONFIG_HOME="$HOME/.config"`、`XDG_DATA_HOME`、`XDG_CACHE_HOME`、`FORGE_HOME` + `opencode --standalone` + 只读注入隔离 provider 凭据，以 `forge.db` 真实事件与宿主机 `~/.config/opencode/` 零变更为硬可红断言。
- **2 个慢层 UI 走查场景（`--profile walkthrough` / `--release`）**：`integration-opencode-dual-scope` 与 `hooks-opencode-single-toggle`，首尾 `clear_opencode_dirs()` 隔离并附盘面文件内容校验。

---

## 3. Goal 与 AC 设计对齐矩阵

| Goal | AC 覆盖 | 对应设计分册与章节 | 验证档位与落点 |
|---|---|---|---|
| **Goal 1**：Agent 内核、OpenCode MCP 与只读专家渲染扩展 | G1.1–G1.7 | `architecture.md`（§2–§4、§6）、`api-usage.md`（§3） | `function` / `internal-api`（`forge-agents`、`forge-dispatch`、`lints` 单测与集成测试，见 `test-strategy.md` §2） |
| **Goal 2**：极简原生优先 OpenCode v2 Plugin | G2.1–G2.6 | `architecture.md`（§5）、`api-usage.md`（§2–§3） | G2.1：`public-api` 真机加载；G2.2–G2.6：`internal-api`（`assets/hooks/opencode-forge.test.ts` `bun test`，见 `test-strategy.md` §4） |
| **Goal 3**：CLI、Forge Studio 桌面端接入、全隔离真机闭环与文档 | G3.1–G3.7 | `api-usage.md`（§1）、`ui-usage.md`（§1–§4）、`test-strategy.md`（§5–§6） | G3.1/G3.2/G3.6：`public-api` 全隔离真机；G3.3：`internal-api`（`hook_opencode.rs`）；G3.4：`function`；G3.5：`ui`（2 走查场景）；G3.7：`docs`（`.forge/docs/opencode.md`） |

---

## 4. 未决事项

无未决设计取舍；全部 20 条 AC 与既有架构/跨 Spec 规则均已核对对齐。
