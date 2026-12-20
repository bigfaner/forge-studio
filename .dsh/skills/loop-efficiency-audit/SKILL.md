---
name: loop-efficiency-audit
description: 衡量一轮任务循环里 worker 会话的执行效率：定位并解码会话转录、逐会话提取时长/命令/走查/被拒/睡眠指标、归因浪费、出优化建议。何时用：任务循环收口后复盘、怀疑 worker 在空转时。
---

# loop-efficiency-audit：worker 执行效率审计

只读审计，不改产品代码、不跑 cargo / 走查。报告落 `.forge/tmp/loop-efficiency-<容器 slug>.md`，不入 git。

## 一、材料定位

1. 任务卡与会话 id：`query_task(slug, local_id)` 逐卡读 `sessions` 段。
2. 运行产物：`<forge_home>/projects/<project_key>/<slug>/<local_id>/`，各 `00N-*` 子目录的 `out/index.md`、`resume.md`、`report.md`；只读小文本，不读 PNG。
3. 会话转录：DSH harness 会话存储在 `<harness>/sessions/` 下按工作区分目录，文件为 zstd 压缩的 jsonl——用 zstd 解码后按会话 id 过滤；读不了就退化为产物目录时间戳重建时间线，并在报告声明口径。
4. 循环流水：`<forge_home>/projects/<project_key>/<slug>/dispatch.jsonl`。

## 二、逐会话指标

| 指标 | 取法 |
|---|---|
| 墙钟时长、结算轮次 | 首条 → 末条时间戳；`submit_task` 调用次数与结果 |
| 工具调用按类 | 文件读写 / grep·glob / shell；`cargo` 命令逐条（子命令、profile、--release、耗时） |
| 走查 | `--run` 次数，FULL vs `FORGE_VISUAL_ONLY`，release vs walkthrough |
| 被拒 | `submit_task` 错误按类型计数：ac_results 条数 / tiers 路径 / face / 缺 slug·local_id / artifacts 不存在 |
| 等待 | `Start-Sleep` 时长汇总；EIO 次数；阻塞提交 → 重排的闲置 |
| 技能加载 | `skill` 工具调用次数（按技能名） |
| token | 输入 / 输出规模（可得时） |

## 三、归因

活跃时长分四类：LLM、cargo、睡眠等锁、其它；循环跨度分活跃与闲置（闲置按等待原因再分：等裁决 / 等前置）。每条浪费写：现象、证据路径（文件 + 行或时间戳）、估计损失分钟。归因一律标「实测」或「推断」。

## 四、报告

```text
# <容器 slug> 执行效率审计（日期）
## 1. 口径与数据来源
## 2. 总览（跨度 / 活跃 / 闲置；四类去向；mermaid xychart-beta）
## 3. 逐会话表（任务、时长、轮次、cargo 次数、走查次数/范围、睡眠、被拒）
## 4. 浪费清单（W-n：现象 / 证据 / 损失）
## 5. 优化建议（O-n：做法 / 预计节省 / 落点 / 能否机械化）
## 6. 未能核实的点
```

## 五、阈值与判读

- 一次通过率、返工增量比以循环结束通知的飞轮数字为准；本审计只解释其成因
- `skill` 加载为 0 而 submit_task 被拒 > 30% → 纪律缺口，归 worker-core
- 同一命令重复跑 ≥ 3 次 → 简报缺「已验证不重复」口径
- 睡眠汇总 > 活跃 5% → 环境锁源问题，先取证再改约定
- 阻塞后闲置 > 30 分钟 → 拆解口径或裁决链问题，归 to-tasks / 复核规程

## 六、落点分工（建议归谁）

通用纪律 → `assets/prompts/worker-core.md`；工具契约 → forge-mcp；拆解 → to-tasks；平台与本仓约定 → `docs/conventions/`；能机械判定的 → `lints/`。
