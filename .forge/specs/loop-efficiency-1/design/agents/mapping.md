# AGENTS.md 旧条目 → 新结构对照表

改完后逐条核对：旧 `AGENTS.md` 每条规则在本表有且只有一个落点，语义不改写。
本表已按 6.2 及 disc-1 修订（旧文取法：`git show 056437eee3f2a4d4a2dd332fea155f8f7bd7930d^:AGENTS.md`）逐条逐子句核对完毕，结论：无丢失。

## 逐条落点（含条内子句）

| 旧位置（AGENTS.md） | 条内子句 | 新落点 |
|---|---|---|
| 开头段 | 定位、总规格、界面设计、三条架构原则、无协调者 | `AGENTS.md` 定位 |
| 开头段 | 「dsh 用自带 forge 插件、其它 agent 用 MCP 工具」收敛为「各 agent 经 MCP 工具」 | `AGENTS.md` 定位（表述统一，dsh 侧经自带 forge 插件访问同一存储，无规则损失） |
| 「项目文档」节 | lints/README、architecture.md、references.md、roadmap.md | `AGENTS.md` 场景索引 |
| 「项目文档」节 | `.forge/` 用法由插件说明、dsh-forge 功能地图、状态以管线工具为准 | `AGENTS.md` 场景索引末段 |
| 事实核查纪律 · 真实共库只读 | WAL 模式、只读打开绝不写入 | `fact-checking.md` 条 1 + 红线 1 |
| 事实核查纪律 · dsh-forge 钉住提交 | 钉住提交、带 `文件:行号`、提交号见 references.md | `fact-checking.md` 条 2 |
| 事实核查纪律 · gpui-kit 真实签名 | 不凭记忆/官网/旧版类推 | `fact-checking.md` 条 3 |
| 事实核查纪律 · 工具优先 | 目录、spec 状态、路线图先查工具 | `fact-checking.md` 条 4 |
| 编码纪律 · 非必要不添加注释 | 四种注释形态、自解释、「为什么」例外、避免过期误导、长注释先重构、禁复述 | `coding.md` 注释 + 红线 10 |
| 编码纪律 · 约束落地优先级 | 程序 > lint > 文字约定；复发评估沉淀为机械拦截 | `coding.md` 约束落地优先级 + 红线 10 |
| 编码纪律 · 数据库迁移不可变 | 只追加 N+1、ADD COLUMN 收敛式、同事务搬数脚本、禁废弃重建丢数据 | `coding.md` 迁移不可变 + 红线 2 |
| 编码纪律 · 短事务/同事务联动/锁边界 | ≤5s 无慢操作、spec_transitions 同事务、链式联动、库+文件双写回滚清半态、锁不跨 await、busy 原样上抛、迁移指纹一致 | `coding.md` 短事务…锁边界 + 红线 3 |
| 编码纪律 · 错误码契约与可观测性 | typed 分支禁 message 匹配、人专边/冻结态/外部输入 fail-closed 零落库、结构化诊断、UI 兜底 | `coding.md` 错误码契约 + 红线 4 |
| 编码纪律 · 零测试后门与真机取证 | 组合根禁替身、默认关闭 ≠ 边界正确、进程外交互真机取证、逐行核对接线、失败收敛显式报错 | `coding.md` 正式路径零测试后门 + 红线 5 |
| 编码纪律 · 跨平台与子进程 | 路径兼容、cfg 隔离、参数数组禁壳包装、CREATE_NO_WINDOW 整树回收 | `windows.md` 跨平台与子进程 + 红线 6 |
| 编码纪律 · 跨平台条末句 | run-once、禁 `--watch` | `quality-gate.md` 质量门 |
| 编码纪律 · 产品分层与界面硬约束 | 能力落程序与工具、WYSIWYG、中文字体本地化族名（含内置字体族名）；「文档与工具冲突以工具为准」 | `coding.md` 产品分层（末句落 `fact-checking.md` 条 4） |
| 提交纪律 · 走查与构建档位 | walkthrough 档位、取证加 release、debug panic 原因、FORGE_VISUAL_ONLY、FORGE_VISUAL_OUT 绝对路径 | `quality-gate.md` 构建档位 + 红线 7 |
| 提交纪律 · 质量门 | gate 全绿、任务卡 `-p` 收窄、收尾全量、迭代 check/test、禁自设 TARGET_DIR、红项只复跑失败项、`cargo gate -h`/lints 入口 | `quality-gate.md` 质量门 |
| 提交纪律 · 后台 cargo 编译 EIO | 持句柄、`ReplaceFileW EIO`、不重试等编译结束 | `quality-gate.md` 后台编译与文件锁 + `windows.md` PowerShell |
| 提交纪律 · 提交信息归属键 | 首行形式、githooks/README、hooksPath 配置、`--no-verify` 绕过须写明原因 | `git.md` 提交归属键 + 红线 8 |
| 提交纪律 · 分批提交 | 指名路径 add、禁夹带、禁 `add -f`、禁游离 HEAD（对比历史用 `git show` / `git diff`，不直接 `git checkout <提交>`）、禁擅自合并 main（列清单+diffstat+回归证据+用户批准） | `git.md` 提交与分支 + 红线 8 |
| 提交纪律 · 受保护 lint 文件 | 受保护清单、不得为红灯变绿放宽 | `git.md` 受保护文件 + 红线 8 |
| 提交纪律 · 版本号 | 语义化、workspace version、rmcp 字面量、1.0 前 MINOR/PATCH 口径、三位数、单独成提交 | `git.md` 版本号 + 红线 9 |
| 评审重点 1–4 | 范围/抽象/豁免审计（清晰自解释）；可红性+禁桩面自证、夹具生产可达（手工种入假绿）+不靠内部态直读、归因三层落位（不为凑绿擅动正式实现或删改既有断言）；隐蔽后门（不以开关形式隐藏在正式逻辑中，并发锁用临时文件库而非内存库）；并发与热查询 | `review.md` |
| AGENTS.local.md | 开发机专有路径不入 git | `windows.md` 开发机环境 + `AGENTS.md` 开头引用 |

## 核对结果

- 旧文来源：提交 `056437e`（loop-efficiency-1/6.1）前一版 `AGENTS.md`，共 55 行。
- 条目计数：定位段 1、文档节 2、事实核查 4、编码纪律 8、提交与质量门 9、评审 4（含 10 个子条）、AGENTS.local 引用 1 —— 全部在六分册 + 新 AGENTS 骨架中有唯一落点。
- 6.2 修订（补回被丢弃的条内子句，语义不改写）：
  - `quality-gate.md` 构建档位：补回 debug 拒跑原因「GPUI 在 debug 下渲染不代表真实画面」。
  - `coding.md` 注释：补回「避免过期注释误导人与 agent」。
  - `review.md`：补回「敷衍自说明要求」「骨架接入后及时清理预留项」「禁桩面自证」「不靠内部态直读短路」。
  - disc-1 修订（6.2 按条对照漏掉的子句，逐子句重核后补回，语义不改写）：
    - `review.md`×5：「是否**清晰**自解释」「（手工种入生产写不出来的行即假绿）」「不为凑绿擅动正式实现或删改既有断言」「且不得以开关形式隐藏在正式逻辑中」「（并发锁用临时文件库**而非内存库**）」。
    - `git.md`：「不直接 `git checkout <提交>`」。
    - `coding.md`：「或内置字体族名」。
  - disc-2 修订（机械脚本逐子句重核后补回，措辞沿旧文，语义不改写）：
    - `coding.md`：「写代码时默认不写注释」「`ADD COLUMN` 须收敛式书写」「不兼容结构变更须以同事务…」「外部装配真机取证」（节标题）「所见即所得（WYSIWYG）」「逐行核对装配与流接线（不止抄常量）」。
    - `windows.md`：节标题「跨平台与子进程纪律」「且退出整树回收」。
    - `quality-gate.md`：「先选对档位再跑，不要跑错再改」「gate 有红项时…」「rustc 此期间持有源文件句柄，写入会报」。
    - `git.md`：「提交信息须带归属键」「规范全文（type 枚举、六类 owner 判定、保留放行）」「每个 clone 须配置一次…启用本地 commit-msg 校验」「但绕过的提交…」「将功能分支或 worktree 分支合入 `main` 前」「经用户明示批准后才可执行合并」「修改受保护 lint 文件须经用户显式批准」「及 `lints/` 下…以及 `githooks/` 与」「版本号遵循语义化版本」「各 crate 以 `version.workspace = true` 继承」「（`forge version`）」「行为中性的事务」「不与功能改动混提」。
    - `review.md`：「核实撤掉…」「错误路径须校验」「夹具生产可达性与公开面核对」「测试夹具构造的状态」「测试失败先归因」「集成并用真实临时库」「（如 `dry_run`…」「开发期过渡临时桩」。
    - 机械核对脚本：`.forge/tmp/agents-mapping-check/check_clauses.py`（一次性，不进 git）；复核后仍不在六分册的子句均为骨架承载（AGENTS.md 定位/场景索引，约 41 条）或本表已记录的表述收敛（「工具结果与文档冲突时以工具为准」「构建档位标题」「任务卡内收窄执行（如 cargo gate -p）」）。
- 唯一表述收敛（无规则损失，见逐条表首两行）：旧开头段 dsh/其它 agent 的访问路径差异收敛为「各 agent 经 MCP 工具」。

## 新增条目（无旧对应，来自本轮效率分析）

| 新条目 | 落点 |
|---|---|
| 写文件遇 IO 锁错误不重试同一文件、不睡眠、禁 sleep > 30s；锁源不限于 cargo | `quality-gate.md`、`windows.md` |
| 禁用 shell 自动/只读变量名 | `windows.md` |
| 单点验证用 `FORGE_VISUAL_ONLY`；剪贴板不可用立即降级 | `quality-gate.md` |
| 只复跑失败项（加粗强调） | `quality-gate.md` |
| PowerShell UTF-8 读写、函数名避开别名、here-string 禁 `$(if …)` | `windows.md`（原在会话经验，未入 AGENTS） |
| `.forge/` 目录事实以 forge_dirs / forge_resolve_path 为准 | `fact-checking.md`（原 AGENTS「文档位置与存储约束」节，本仓系统提示承载；AGENTS.local 语境沿用） |
