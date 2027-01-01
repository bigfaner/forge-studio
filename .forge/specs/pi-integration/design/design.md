# Pi 接入与一体化 Extension 调度集成 — 设计总览

> 本文由主会话汇总各对口子代理的设计产物而成，对应已批准 Spec `../spec.md`。详细设计正文见同目录分册：
> - 架构与模块边界：`architecture.md`（`architect`）
> - CLI / 工具 / 配置头契约：`api-usage.md`（`architect`）
> - 桌面端交互与文案：`ui-usage.md`（`ui-designer`）
> - 分层测试与取证策略：`test-strategy.md`（`test-master`）

---

## 1. 总体结构

```mermaid
flowchart LR
    subgraph Rust["Forge Studio Rust 底座"]
        Agents["forge-agents<br/>Agent::Pi / ManagedScript<br/>JsonEntryWithDirectExposure"]
        Disp["forge-dispatch<br/>session_identity::Agent::Pi (pi:)"]
        Cli["forge-cli<br/>install / hook --agent pi<br/>HostAgentDirProbe"]
        Ui["forge-ui<br/>catalog / mcp_page<br/>IntegrationPage / HooksPage"]
    end

    subgraph Pi["Pi 运行时"]
        Mcp["mcp.json<br/>exposure: direct"]
        Ext["extensions/forge.ts<br/>受管 JSON 配置头 + 4 Hook + forge_subagent"]
        Worker["子进程 pi --mode json -p<br/>--append-system-prompt / --tools / --session-dir"]
    end

    Cli --> Agents
    Cli --> Disp
    Ui --> Agents
    Cli -->|落盘| Mcp
    Cli -->|落盘| Ext
    Ext -->|forge hook --agent pi| Cli
    Ext -->|spawn| Worker
    Worker -->|FORGE_ROOT_SESSION_ID| Ext
```

---

## 2. 分册设计要点汇总

### 2.1 架构与内核扩展（引自 `architecture.md` & `api-usage.md`）

- **脚本型 Hook 统一抽象**：`HooksShape::ManagedScript { marker: &'static str, template: &'static str }`，在 `extensions/forge.ts` 顶部写入块注释托管头 `/* forge-studio:managed-hook:begin\n{ "exe": "...", "hooks": { ... } }\nforge-studio:managed-hook:end */`；未来接入 OpenCode Plugin 时零修改 `hooks_config` 与 `views` 即可复用。
- **Fail-Closed 与原子落盘**：无托管标记、标记不成对、JSON 损坏/缺字段/非布尔值一律报错（`InvalidData` / `ViewStatus::Unavailable`）且拒绝覆写或删除；原子写使用同目录点前缀临时文件 `.forge.ts.tmp-<pid>` 防止 Pi 误扫；4 条全关或整体卸载时删除托管文件；`external_entries`/`external_hooks` 返回空列表，`entry_preview` 输出单条配置头 JSON 片段。
- **MCP 直连暴露**：新增 `McpFormat::JsonEntryWithDirectExposure`，写入 `mcpServers.forge` 附带 `"exposure": "direct"`（不写 `env.FORGE_HOME`），`DuplicatePolicy::Overwrite` 覆盖自身并保留同文件所有第三方条目。
- **单源守卫与文案收口**：`normalize.rs` 缺字段报错改由 `definition.identity.display_name` 驱动（去硬编码 `"Codex"`）；`forge-agents/src/lib.rs` 守卫单测改用词边界匹配并纳入 `"Pi"`；受保护文件 `lints/rules/forge-agent-single-source.yml`（已获授权）同步纳入 `Pi` / `pi:` / `\.pi`。
- **一体化 `assets/hooks/pi-forge.ts`**：零外部运行时依赖（仅 Node 内置模块 + `import type` + 标准 JSON Schema 字面量）；Worker 子进程调 `pre-tool-use` 时 `session_id` 必取 `FORGE_ROOT_SESSION_ID`；`forge_subagent` 仅在非 worker 会话注册，按 Project 优先/User 兜底（优先 `$PI_CODING_AGENT_DIR/agents/`）读专家 `.md`，`--tools` 仅透传 Pi 内置工具子集（MCP 白名单归内核），支持 `--model`/`--thinking` 继承、>16KB `@<tmpFile>`、`--session-dir` 隔离目录与正则校验的 `resume_session_id`、流式 `onUpdate` 进度、Unix `SIGTERM → SIGKILL` 级联中止、`finally` 无条件 `worker-stop` 与临时目录清理、非零退出结构化诊断。

### 2.2 桌面端交互与呈现（引自 `ui-usage.md`）

- **宿主选择器**：`catalog.rs::AGENT_PICKER_ORDER` 末尾追加 `Agent::Pi`（第 4 位，索引 `3`），展示名 `"Pi"`，`root_hint` 自动推导为 `"~/.pi/agent"`。
- **MCP 格式文案**：`mcp_page.rs::format_label` 为 `McpFormat::JsonEntryWithDirectExposure` 补齐 `"JSON 条目（直连暴露）"`，与既有 `JsonEntryWithEagerTools` 严格同构。
- **页面分工与异常态**：`HooksPage` 保持只读详情/预览面（4 条 Pi Hook 健康静默无「不支持」胶囊）；单条 Hook 启停统一收口在 `IntegrationPage` 双列；托管头损坏（`Unavailable`）映射为 `EntryStatus::Unknown`（灰描边胶囊 `未知` + `覆盖更新` 确认框），无托管标记同名文件由内核 fail-closed 拦截并弹常驻错误 toast；项目信任 `hints` 复用现有 `安装提示` 块与项目级安装 toast 尾句。

### 2.3 分层测试与真机取证（引自 `test-strategy.md`）

- **四层配比**：29 条 AC 落位于 `function`（5 条）、`internal-api` Rust 集成（6 条）、`internal-api` TS 协议集成 `bun test`（12 条）、`public-api` 全隔离真机 E2E（4 条）、`ui` 慢层走查（1 条）、`docs` 核验（1 条）；正式代码零测试开关。
- **TS 快层桩测试（`assets/hooks/pi-forge.test.ts`）**：动态替换 `pi-forge.ts` 顶部配置头注入进程外 fake `forge`，通过隔离 `PATH` 注入 4 模式进程外 fake `pi`（`normal` / `multi-turn-stream` / `nonzero-exit` / `ignore-sigterm`），高确定性覆盖 G2.2–G2.13 及边界反例。
- **全隔离真机 E2E**：同时隔离 `HOME`、`PI_CODING_AGENT_DIR`、`FORGE_HOME` 与独立沙箱 git 项目，验证 CLI 双作用域安装/卸载、真实 Pi 加载与 MCP 直连、调度闭环及基于记忆哨兵的真实 `--session-dir` + `resume_session_id` 续跑。
- **2 个慢层 UI 走查场景（`--profile walkthrough` / `--release`）**：`integration-pi-dual-scope` 与 `hooks-pi-single-toggle`，遵循真实侧栏导航、非恒真 `settle_when` 与零重复帧守卫。

---

## 3. Goal 与 AC 设计对齐矩阵

| Goal | AC 覆盖 | 对应设计分册与章节 | 验证档位与落点 |
|---|---|---|---|
| **Goal 1**：Agent 内核与脚本型 Hook 底座扩展 | G1.1–G1.9 | `architecture.md`（§2–§4、§7）、`api-usage.md`（§3） | `function` / `internal-api`（`forge-agents`、`forge-dispatch`、`lints` 单测与集成测试，见 `test-strategy.md` §2） |
| **Goal 2**：一体化 Forge Pi Extension 与 `forge_subagent` 白盒工具 | G2.1–G2.13 | `architecture.md`（§5–§6）、`api-usage.md`（§2–§3） | G2.1：`public-api` 真机加载；G2.2–G2.13：`internal-api`（`assets/hooks/pi-forge.test.ts` `bun test`，见 `test-strategy.md` §4） |
| **Goal 3**：CLI、Forge Studio 桌面端接入、真机验证与文档 | G3.1–G3.7 | `api-usage.md`（§1）、`ui-usage.md`（§1–§5）、`test-strategy.md`（§5–§6） | G3.1/G3.2/G3.6：`public-api` 全隔离真机；G3.3：`internal-api`（`hook_pi.rs`）；G3.4：`function`；G3.5：`ui`（2 走查场景）；G3.7：`docs`（`.forge/docs/pi.md`） |

---

## 4. 未决事项

无未决设计取舍；全部 29 条 AC 与跨 Spec 规则（`forge-first-pass-hardening`）均已核对对齐。
