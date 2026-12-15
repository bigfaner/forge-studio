---
name: to-tasks
description: 把共识终态（spec / 用户直接拆解）转化为任务容器内的任务批次——spec 探测分叉、逐 AC 拆解、单次 add_tasks 全批提交与提交前自查。
---

# to-tasks：拆解为任务

## 一、适用与前置

- 何时用本 skill：spec 共识终态后拆解任务；或用户直接给出口头/文字目标要求拆解（两入口同一文档、同一收尾模板）。
- 前置：
  - 容器 slug 已定（任务容器 = slug 本身；向用户确认或从上下文取用，不得臆造）。
  - spec 在场时，以其 AC 判据清单为拆解输入；add_tasks 的判据拆解面不感知 spec——判据经拆解逐字下发到任务 `acceptance_criteria`。
  - 拆解只对 `approved` 态的 spec：`awaiting_approval` 态须先经用户批准，`completed` 态冻结不可拆解（后续需求走新 spec）。

## 二、spec 在场探测分叉

1. 先调 spec 域查询工具探测 spec 是否在场（工具返回值即事实，零服务依赖）。
2. 在场 → 读其 AC 判据清单（逐条 AC 判据原文），整理为判据清单后进入第三节。
3. 缺席 → 独立拆解路径照常：判据由用户/你自己直接给出并逐条列明，继续第三节。

## 三、拆解规则

- 粒度：一任务 = agent 一次可独立收口的委派粒度；逐 AC 映射承担——每条 AC 判据原文落到恰好一个任务的 `acceptance_criteria`（一格一 AC）。
  - 粒度过大上限：验收判据 >3 条，或 `scope` 跨 ≥4 个互不相关的目录。命中上限即粒度过大信号——建议再拆，由拆解 agent 自行斟酌。
- 依赖排序：拆解产出按执行序排列；`depends_on` 用批内 `local_id` 表达（批内互引合法）。要让既有任务等待新任务：新任务建卡时写 `depends_on`，再用 update_task 调整后继任务的依赖（两步，不原子）；依赖边错误（漏边、多边、时序颠倒）经 update_task 的 `depends_on` 增删（`add` / `remove`）修正。
- 子代理指派：每任务**必填** `expert` = 子代理档案键（形制 ^[a-z][a-z0-9-]*$，如 ui-craftsman / feature-builder），工具只校验形制；可用键即 `forge install` 分发到宿主的子代理档案名，键须取自其中，派发时按名点名。
- tiers（交付档位）：每任务**必填非空**，取值限工具 schema 六档词表（`ui` `public-api` `internal-api` `function` `chore` `docs`；多个档从严）。定档规则：
  - 任务档位取自验收判据写明的验证方式；判据未写时按档位判别流程确定（判别流程图与六档含义见 spec 协作总纲：交付物非实现代码 → `docs`/`chore`；实现代码全用替身可验证 → `function`；需真实模块参与且调用方在边界外 → `ui`（用户）/`public-api`（程序或命令行）；边界内 → `internal-api`。声明类文件按实现代码处理，改变对外行为的配置按其被测面重判）。
  - 测试代码不走判别流程，直接取被测面的档位：单元测试属 `function`，集成测试属 `internal-api`，e2e 脚本属 `ui` 或 `public-api`。
  - 一任务尽量只有一个档位；`ui` 与 `public-api` 的真机取证独立成任务，不与实现任务同卡（真机取证取不到时由该任务申报欠账）。
  - spec 在场时任务档位必须是 spec tiers 的子集，越界先改 spec（add_tasks 子集门对越界档位拒写）。
  - 档位一经判别确定，不得为满足结算门而升层或降层重定档。
- 其余格填空：`brief` 写清任务目标正文（spec 缺席时它是 worker 的唯一定义源；估时、破坏性标记、覆盖率期望以普通文字写在这里）；`scope` 用结构化三键（created/modified/removed，相对项目根路径）；`context` 用 KEY=VALUE 数组（键唯一）。
- 实机取证类任务的环境前置：需要在真实宿主上取证的任务（tiers 含 `ui` 或 `public-api`，或 expert 为 test-runner / ui-craftsman 的走查），`brief` 必须在首次提交时就写全三项——
  - 被测包的版本下限，并与实现提交的时点对照：晚于打包时刻才落地的实现不在包内，版本下限随之取实现所在的版本；
  - 被测宿主入口的来源：写工具输出或日志文件的路径，不写可能失效的地址与令牌；
  - 隔离要求：宿主使用独立数据目录、只起一个、各任务复用（起法见工作区约定 §1.8）。
  缺任一项不提交。事后补写等于让 worker 先白跑一轮。

## 四、收尾模板（抄写降为填空——模板即合法入参）

1. 先列出 AC 判据清单（spec 在场时逐条判据原文；缺席时列自定判据）。
2. 列出任务与档位的对应关系（每任务一行：`local_id → 档位`，附该档位的验证方式），逐行确认档位在 spec tiers 内且真机取证已独立成卡。
3. 用**单次** `add_tasks({ slug, tasks: [ ... ] })` 提交全批，每任务格填空：

```text
add_tasks({
  slug: "<容器 slug>",
  tasks: [
    {
      local_id: "<批内唯一 id>",
      title: "<任务标题>",
      expert: "<子代理键>",
      tiers: ["<交付档位>"],             // 必填非空，六档词表见工具 schema；spec tiers 子集
      brief: "<任务目标正文>",
      acceptance_criteria: ["<对应 AC 判据原文——逐字一致>"],
      priority: "P1",                    // 可选
      complexity: "medium",              // 可选
      scope: { created: [], modified: [], removed: [] },  // 可选，相对路径
      context: ["KEY=VALUE"],            // 可选，附加上下文（键唯一）
      depends_on: ["<批内 local_id>"],   // 可选，批内互引或同容器既有任务
      fix_of: { slug: "<源任务 slug>", local_id: "<源任务 local_id>" },  // 可选，修复链
    },
  ],
})
```

- **铁律 1（禁散调）**：一次 `add_tasks` 调用提交全批（单项 = 长度 1 的数组）——禁止散调拼批。
- **铁律 2（判据逐字一致）**：`acceptance_criteria` 每条 = 对应 AC 判据原文逐字复制——禁转述、缩写、改写（下游投影按判据文本逐字对齐，转述即断链）。
- **修复链格**：`fix_of` 的 slug + local_id 成对指向同容器既有任务；block_source 缺省即 true（源已 blocked 时必为 true）。带 fix_of 的任务项 `local_id` 形制：block_source 为 true 时 `fix-<n>`，否则 `disc-<n>`——循环按该形制识别修复任务。

## 五、收尾复核（建卡后、派发前）

全批建卡、自查清单过完后，收尾固定委派拆解复核子代理 `task-reviewer` 对整批任务卡做一轮复核。委派由**主会话**执行（该档案主会话可见，worker 子会话不可见）。

- 输入来源：主会话委派前经 forge_resolve_path（spec.dir，入参 spec slug）解析出 spec.md 绝对路径，连同容器 slug 一并写入委派指令；子代理不自行解析目录，读 spec.md 与任务卡复核。
- 无 spec 的拆解径：委派指令不带 spec.md 路径，复核跳过「对 spec 的忠实度」面，其余四面照常。
- 复核的五个面：
  1. 对 spec 的忠实度——每条判据落到恰好一个任务且逐字一致；spec 方案的承诺都有任务承载；任务不夹带 spec 没要求的内容。
  2. 判据自身矛盾——同一任务的判据两两不互斥，合并起来可满足。
  3. 任务间冲突——对同一文件的改动相反、`scope` 重叠冲突、依赖成环或时序颠倒、内容互为前提。
  4. 可执行性——判据要求的动作 worker 做得到；取证欠账只对 `ui` 与 `public-api` 开放（由该档的真机取证任务申报），`internal-api` 取不到环境属环境问题，修环境、不记欠账。
  5. 档位——任务档位在 spec tiers 内；一任务尽量一档；`ui` 与 `public-api` 的真机取证独立成卡，不与实现任务同卡。
- 结论分两级：
  - **阻断级**（穷举）：漏判据、判据改写、判据互斥、任务冲突、不可执行、任务夹带 spec 没要求的内容、spec 方案的承诺无任务承载。阻断级问题必须修订后才进入派发。
  - **建议级**：除阻断级枚举项外的其余意见，由拆解 agent 自行斟酌；粒度过大（命中第三节上限）属建议级。
- 修订：只经 update_task 改写任务卡；依赖边错误经 update_task 的 `depends_on` 增删（`add` / `remove`）修正；现有工具不能删任务，无法改写的多余任务呈给用户。
- 复审：修订后交同一子代理复审一轮；仍有阻断级问题则停下呈给用户。
- 问题出在 spec 自身（如判据互斥）时不改 spec，停下呈给用户。

## 六、自查清单（提交前逐条对照）

1. `local_id`：批内唯一（重复拒全批）；带 `fix_of` 时形制 `fix-<n>`（block_source true）或 `disc-<n>`。
2. `title` 非空；`expert` 为合法子代理键（见拆解规则·子代理指派）；`tiers` 非空且属六档词表；spec 在场时逐任务档位都在 spec tiers 内（与收尾模板第 2 步的对应关系清单一致）。
3. `brief` 正文格已填（spec 缺席任务的定义源）。
4. `scope`：结构化三键 created/modified/removed；元素为相对项目根路径；同一路径不得跨数组重复；未知键即错。
5. `context`：KEY=VALUE 数组，键唯一。
6. `acceptance_criteria`：与 AC 判据逐字一致（禁转述/缩写/改写）。
7. `depends_on`：批内 local_id 或同容器既有任务；无悬空引用、无环。
8. fix 链：`fix_of` 的 slug + local_id 成对；源任务已 blocked 时 block_source 必为 true；修复链深有上限（沿修复关系列计算）。
9. 粒度：对照第三节上限逐任务检查——验收判据 ≤3 条且 `scope` 不跨 ≥4 个互不相关的目录；命中即建议再拆。
10. 实机取证类任务的环境前置：逐任务检查 `brief` 是否写全被测版本下限（含与实现提交的时点对照）、宿主入口来源、隔离要求；缺一不提交。
