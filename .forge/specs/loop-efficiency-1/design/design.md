# loop-efficiency-1 设计

Spec：[spec.md](../spec.md)（已批准，档位 function / internal-api / chore / docs）。本文件汇总设计面，逐 Goal 对齐 AC；各交付物的调整后全文在 `design/` 对应文件，实现以那些文件逐字落地，这里不复述。

## 设计面文件

| 文件 | 所控面 |
|---|---|
| [prompts/worker-core.md](prompts/worker-core.md) | worker-core 四处改动的原文 → 新文；一致性测试口径 |
| [submit-task-tool.md](submit-task-tool.md) | submit_task：preflight 参数与回执、`expected_shape` 单源、四类拒收新文案、参数 schema 双形态、测试 |
| [skills/submit-task.md](skills/submit-task.md) | submit-task 技能全文（先 preflight 取骨架，只留判断） |
| [skills/to-tasks.md](skills/to-tasks.md) | to-tasks 技能全文（术语、流程图、交付面矩阵、粒度、质量门范围、模板、复核引用、自查） |
| [experts.md](experts.md) | 四位专家各一处插入（task-reviewer 复核第六面、ui-craftsman 三层样式口径、refactor-surgeon 只复跑失败项、test-runner 复跑命令） |
| [skills/loop-efficiency-audit.md](skills/loop-efficiency-audit.md) | 本仓自用效率审计技能全文 |
| [agents/AGENTS.md](agents/AGENTS.md) | AGENTS.md 新骨架全文 |
| [agents/conventions/](agents/conventions/) | 六分册全文（fact-checking、coding、quality-gate、git、review、windows） |
| [agents/mapping.md](agents/mapping.md) | 旧 AGENTS 条目 → 新落点对照表 |

## 职责划分

```mermaid
flowchart LR
    T["submit_task 工具<br/>格式：schema 拦截 · preflight · 拒收带修法"] --> W["worker"]
    S["submit-task 技能<br/>判断"] --> W
    C["worker-core<br/>纪律：开工读约定 · 结算前读技能 · 只复跑失败项"] --> W
    K["to-tasks<br/>拆解：交付面矩阵 · 粒度 · 质量门范围"] --> B["任务卡"] --> W
    R["task-reviewer<br/>复核第六面：时序可满足性"] --> K
    A["AGENTS.md + conventions<br/>本仓约定：CONVENTIONS 触发条件 · 平台项"] --> B
```

- 格式归工具，判断归技能，纪律归 worker-core，拆解时序归 to-tasks 与 task-reviewer，本仓约定归 AGENTS 与分册。
- `assets/` 下交付物平台无关，由 G5 的 ast-grep 规则机械守住；本仓专有内容一律在 AGENTS / conventions / 项目级技能。

## 逐 Goal 对齐

### G1 worker 核心纪律
四处改动（开工读 `CONVENTIONS` 指向的小节、结算前必加载 submit-task、只复跑失败项、删「按需加载」）；task-dispatch 一致性测试口径同步为「dsh 原文 + 既有三处差异 + 本 spec 四处改动」。

### G2 submit_task 契约与技能整合
schema 双形态（success / blocked 互斥，gate 四布尔必填）→ 调用前拦；preflight 按本卡定义出骨架 → 填前给形状；拒收带修法 → 错后一次纠对。三者共用 `expected_shape`。技能改为先 preflight 再填判断。

### G3 to-tasks 交付面矩阵
术语节定义交付面 / 收口 / 可红反例；处理流程一张 mermaid，规则 / 模板 / 清单保持列表；交付面矩阵按计划态核对前序交付后判据是否仍可满足；粒度按交付单元判，禁为摊薄质量门成本合并 AC；简报四行（交付面声明三行 + 质量门范围）；复核面不再复述，引用 task-reviewer 档案。

### G4 专家通用措辞
四处插入均为对任意组件库 / 工具链成立的通用句。

### G5 交付物平台无关守卫
两条 ast-grep 规则（平台名、本项目命令与环境变量），valid 含通用词，挂质量门。

### G6 AGENTS 瘦身
骨架（定位 + 拆解任务节 + 场景索引带触发条件 + 十条红线）+ 六分册（每节锚点 id）；mapping.md 逐条对照旧 AGENTS 无丢失；AGENTS.local 不动。

### G7 效率审计技能
本仓自用，落项目级技能目录，不进 `assets/skills/`；含一次试跑。

## 落地顺序建议

G5 规则先于 G1–G4 文本落地（规则随文本上线，先有规则再改文本可即时回扫）；G2 工具与 G3 技能互不依赖；G6 与其余无文件重叠，可并行；G7 最后（试跑依赖前序）。拆解时按 to-tasks 新口径执行。

## 已裁决

- 通用纪律只进 worker-core 系统提示恒定段，不写进任务简报；本仓约定不进 `assets/`（用户裁决 2026-12-20）
- 复核第六面归 task-reviewer 档案，to-tasks 不复述
- `add_tasks` / `update_task` / forge 路径解析工具名是本产品自带工具，不视为项目专有
- 数值阈值入 AC 须附实测依据；同口径第二次不可满足改口径不调数字（知识库 `ac-8`）
