# 任务循环执行效率优化一：结算契约、拆解时序与 AGENTS 瘦身

## 背景

studio-ui-kit-reuse 一轮循环实测（18 个 worker 会话转录全量解码）：`submit_task` 62 次被拒 44 次，18 个会话加载 submit-task 技能 0 次；拆解时未核对前序卡已落地的交付面，1.1 阻塞后闲置 254 分钟；AGENTS.md 70 行混合平台细节、流程纪律与评审清单。分析见 `.forge/tmp/loop-efficiency-ui-kit-reuse.md`，方案见 `.forge/tmp/loop-efficiency-local.md`。

## 定位约束

forge-studio 面向所有 agent。`assets/` 下的技能、专家与 forge-mcp 工具是平台无关交付物，不含 Windows / macOS 专属项；平台与本项目环境事项归 AGENTS.md、`docs/conventions/` 与 `lints/`。

## 职责划分

- **格式归工具**：`submit_task` 的 preflight 与拒收修法
- **判断归技能**：submit-task 只讲字段判断，不复述格式
- **纪律归 worker-core**：结算前读技能、只复跑失败项
- **时序归 to-tasks 与 task-reviewer**：交付面矩阵在 to-tasks，复核第六面在 task-reviewer 档案

## 范围

- worker-core.md 两条纪律
- submit_task 工具 preflight 与拒收文案；submit-task 技能改写
- to-tasks 技能交付面矩阵、复核引用化、交付面声明与质量门范围、自查条；task-reviewer 档案复核第六面
- 四位专家各一句通用措辞（含 task-reviewer）
- lint：`assets/skills` 与 `assets/experts` 禁平台/本项目专有名
- AGENTS.md 瘦身为骨架 + `docs/conventions/` 六分册

## 不在范围

- EIO 处理、shell 变量名、走查档位：作为约定条目随 AGENTS 瘦身落分册，不改对外交付物
- 走查渲染确定性、EIO 锁源取证、`cargo gate` 复跑行：另立
- dsh-forge 插件侧改动：见 `.forge/tmp/dsh-forge-handoff-loop-efficiency.md`

## 依赖

- W1 改 worker-core 牵动 task-dispatch「与 dsh 原文逐字一致仅三处差异」测试，须同步更新；该测试口径在本 spec 内裁决为「dsh 原文 + 既有三处差异 + 本 spec 四处改动」。

## 改动全文（实现以这些文件为准，逐字落地）

| 对象 | 文件 | 形态 |
|---|---|---|
| submit-task 技能 | [design/skills/submit-task.md](design/skills/submit-task.md) | 调整后全文 |
| to-tasks 技能 | [design/skills/to-tasks.md](design/skills/to-tasks.md) | 调整后全文（交付面矩阵、第六面、交付面声明、自查 11） |
| worker-core | [design/prompts/worker-core.md](design/prompts/worker-core.md) | 四处改动的原文 → 新文 |
| 专家四位 | [design/experts.md](design/experts.md) | 各一处插入的原文与位置（含 task-reviewer 复核第六面） |
| submit_task 工具 | [design/submit-task-tool.md](design/submit-task-tool.md) | preflight 参数、回执、`expected_shape` 单源、四类拒收新文案、参数 schema 单层必填化与描述示例（§4）、测试 |
| 效率审计技能（本仓自用） | [design/skills/loop-efficiency-audit.md](design/skills/loop-efficiency-audit.md) | 全文 |
| AGENTS.md | [design/agents/AGENTS.md](design/agents/AGENTS.md) | 新骨架全文 |
| 六分册 | [design/agents/conventions/](design/agents/conventions/) | 各分册全文 |
| 旧条目对照 | [design/agents/mapping.md](design/agents/mapping.md) | 旧条目 → 新落点，含新增条目 |
| G5 lint 规则 | 见下 | 规则与用例 |

### G5 ast-grep 规则

两条规则，均随 `cargo gate`：

1. `assets/skills/**/*.md` 与 `assets/experts/*.md` 内出现 `PowerShell`、`pwsh`、`cmd /c`、`Windows`、`macOS`、`CREATE_NO_WINDOW`、`ReplaceFileW` 即报（YAML `pattern` 逐词正则一条一规则，或单条 regex 规则，实现择一并在 note 写明）。
2. 同范围出现 `cargo gate`、`FORGE_VISUAL_`、盘符路径（`[A-Za-z]:\\`）即报。

正反用例：invalid 各一；valid 含 `shell`、`git`、`run-once` 等平台无关词。全仓回扫本 spec 改动后的 assets 零命中。
