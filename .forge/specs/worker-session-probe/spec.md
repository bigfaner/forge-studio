# 基于宿主会话探测「输入未送达」Worker 真实运行状态

## 1. 用户旅程

```mermaid
flowchart LR
    U["用户看到「输入未送达」待裁决"] --> P["Studio 按驱动 session_id 探测宿主子代理会话"]
    P -->|"命中活跃子代理"| A["展示「子代理活跃（最近活动时间）」"]
    A --> I["用户确认后点「忽略」"]
    P -->|"子代理已结束且无结算"| E["展示「子代理已结束（未结算）」"]
    E --> R["用户点「转待处理」或「转中断」"]
    P -->|"未找到或宿主不支持"| N["展示「未探测到子代理（需人工核实）」"]
```

### 根本需求界定

当前当 `claim_task` 已将任务置为 `in_progress`，但宿主的 `SubagentStart` Hook 未能送达 `AttemptWorkerStarted` 信号时，UI 仅能提示「请核实外部会话是否正在执行」，需要用户手动切回宿主会话排查。既然驱动会话在领取时已写入带宿主前缀的 `session_id`（`agy:` / `claude-code:` / `codex:` 等），Studio 应提供**只读宿主会话探测能力**，在「输入未送达」待裁决行上直接给出客观事实（子代理是否已创建、最近活动时间、是否已结束），辅助用户决定「忽略」「转待处理」或「转中断」。

---

## 2. 方案

1. **宿主会话探针接口（`forge-dispatch` / `forge-infra`）**
   - 定义统一的只读探针 `probe_worker_session(session_id: &str, task_local_id: &str) -> WorkerSessionProbe`，复用 `forge_dispatch::session_identity` 识别宿主类型（`Agy` / `ClaudeCode` / `Codex` / 其余返回 `Unsupported`）。
   - 探测结果枚举：`Active { subagent_id, last_activity_at }`、`Finished { subagent_id, finished_at }`、`NotFound`、`Unsupported`。
   - **各宿主只读数据源**（均不修改宿主文件，不调用破坏性 API）：
     - **Antigravity (`agy:<id>`)**：只读扫描 `~/.gemini/antigravity/brain/<id>/.system_generated/logs/transcript.jsonl` 中的 `invoke_subagent` 记录，关联子会话目录的 `transcript.jsonl` 修改时间与终态标记。
     - **Claude Code (`claude-code:<id>`)**：只读扫描 `~/.claude/projects/*/<id>/subagents/agent-*.jsonl`（或会话目录）的最新记录时间与结束标记。
     - **Codex (`codex:<id>`)**：只读扫描 `~/.codex/sessions/**/rollout-*-<id>.jsonl` 中的子代理/任务活动时间。
2. **「输入未送达」读面与 UI 展示**
   - 概览页「输入未送达」行按需触发只读探测（不阻塞首屏渲染，可复用后台读面与「重新探测」按钮），在原因行旁以轻量状态胶囊/副文案展示探测结论，供用户据此点选「忽略」「转待处理」或「转中断」。

---

## 3. 改动范围

### 预期改动文件清单

- `crates/forge-dispatch/src/session_probe.rs`（新增：宿主会话只读探针与结果模型）
- `crates/forge-dispatch/src/lib.rs`（导出 `session_probe`）
- `crates/forge-dispatch/src/pending.rs`（关联 `AttemptClaimed.session_id` 供探测使用）
- `crates/forge-ui/src/studio_read.rs`（暴露只读探测读缝）
- `crates/forge-ui/src/pages/project/overview.rs`（待裁决 `dispatch` 行展示探测结论与刷新触发）

### 复用核销与方案不确定面

- 复用 `forge_dispatch::session_identity` 做宿主前缀识别，不另写前缀解析。
- **待核销方案不确定面**（进入实现前须先落 `.forge/probes/` 实测取证）：
  - Windows 与 macOS 下 Claude Code / Codex / Antigravity 子代理会话文件的精确目录结构、编码规则与「仍在运行 vs 已结束」的判别字段。
  - 活跃判定时间窗阈值与文件 mtime 精度在多平台下的一致性。

---

## 4. 交付档位（tiers）

- `function`：宿主会话日志解析与 `WorkerSessionProbe` 状态推导纯函数单测。
- `internal-api`：跨本地隔离目录读取真实布局夹具的集成探测测试。
- `ui`：概览页「输入未送达」行展示探测状态与操作按钮的界面交互与走查。
