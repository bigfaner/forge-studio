# 历史提交分类审计 audit.md

> **历史不回溯改写，本审计仅作依据。** 本文件是对既有 423 条提交首行按《githooks/README.md》提交信息规范的事后分类统计，只读 git 生成，不改写任何历史提交。
>
> 数据源：`git log --format='%h %ad %s' --date=format:'%Y-%m-%d'`（2026-12-18 导出）。spec 背景写 416 条为起草时点快照；导出时 HEAD 实为 423 条（钩子交付后新增 7 条），以实际导出为准。
>
> 分类脚本：`.forge/tmp/commit-audit.ps1`（PowerShell，不入 git），owner 判定与 githooks/README.md 一致：保留字 → crate → spec → 任务卡形式 → spike 前缀，逐段独立判定。

## 一、总分类

| 类别 | 计数 | 占比 | 说明 |
|---|---:|---:|---|
| 合规（`type(owner)`） | 150 | 35.5% | type 在枚举、owner 每段命中六类判定之一（含逗号多联） |
| 合规（任务卡 `<slug>/<id>:`） | 26 | 6.1% | id 形如 `N.N` / `fix-N` / `disc-N`，slug 为存在的 spec |
| 需补 owner（`type:` / `type():`） | 32 | 7.6% | type 合法但无 owner，正文中多数可反查归属 |
| 半残形式 | 214 | 50.6% | 见第三节细分：无结构、type 用 crate/spec 名充当、owner 泛指词等 |
| 保留放行（Revert/Merge/fixup!/squash!/amend!） | 1 | 0.2% | git 自动生成的工作流信息 |
| **合计** | **423** | 100% | |

合规合计 176 条（41.6%）；不合规合计 246 条（58.4%）。

## 二、各类示例（各 5 条）

### 合规 `type(owner)`

- `513fe87` chore(hooks): add thin commit-msg hook and CRLF guard
- `062cac8` test(forge-ui): 走查增加 Settle 等待步，消除 dialog-cancel 入场/退场时序抖动
- `e5ad9d4` test(forge-agents): views 视图与读面逐字段相等测试，tempdir 夹具提成共享 common
- `aa6605e` fix(studio-shell-skills-experts/disc-8): 集成页表格磁盘落点列改弹性消除空白列
- `12a769b` docs(adr): Mermaid 渲染选用 mermaid-rs-renderer 并带本地补丁

合规提交 owner 段高频分布：`forge-cli`×53、`forge-mcp`×17、`task-dispatch`×14、`forge-dispatch`×13、`task-kernel`×10、`forge-task`/`forge-spec`×9、`capability-views`/`studio-shell-skills-experts`×7。

### 合规 任务卡简写

- `c141e8d` capability-views/disc-3: 技能页文件树列改 gpui-kit resizable
- `dc8a756` capability-views/disc-2: Markdown 预览 frontmatter 渲染为两列表格
- `d457cc8` studio-shell-skills-experts/disc-10: 侧栏图标对齐原型 NAV_ICONS
- `33f268a` capability-views/fix-1: 说明浮层回退最简 absolute 方案
- `1c432fa` capability-views/disc-1: 落盘差异说明面板改悬浮浮层

### 需补 owner

- `47602d2` build: 引入 mermaid-rs-renderer 0.2.2 本地补丁副本
- `a826d57` build: 升级 gpui-kit 0.13.0 -> 1.0.0（官方 GPUI 0.3.0 后端）
- `51c61e9` chore: Cargo.lock 随 vendor 回退重新锁定
- `12f8940` docs: add README, quick-start, user guide, and update architecture.md
- `71f6730` chore: bump workspace version to 0.2.1

按 type 分布：docs×17、specs×8、chore×3、build×2、refactor×1、test×1。

### 半残形式

- `882854d` task-kernel: 读面切片 7.2——…（crate 名充当 type，无 owner）
- `58ff8a4` task-kernel(7.6): 检查点四项指标纯函数…（crate 名当 type、括号内是任务 id 当 scope）
- `1993d5b` task-kernel 8.1: 任务工具进程内契约测试…（空格分隔旧形式）
- `2b6d6cc` docs(specs): commit-owner-key-hook 评审修订…（`specs` 泛指词不在 owner 集合）
- `1e2e157` domain-api-leak-paydown G2: 四内核门面再导出命中类型…（无 type/owner 结构）

### 保留放行

- `3c28667` Revert "build: 引入 mermaid-rs-renderer 0.2.2 本地补丁副本"

## 三、半残形式细分（214 条）

| 子类 | 计数 | 典型形态 |
|---|---:|---|
| 无 type/owner 结构 | 50 | `slug/G2:`（id 不在 `N.N`/`fix-N`/`disc-N` 词表）、`slug/api-surface:`、裸标题 |
| owner 用泛指词 `spec(s)` | 44 | `docs(specs): …` / `docs(spec): …` |
| crate/spec 名充当 type | 62 | `task-kernel: …`、`forge-task: …`、`forge-infra: …`（type 位不在枚举） |
| owner 泛指词其他 | 40 | `design`×8、`lint`×7、`mcp`/`install`×5、`worktree`/`ui`×4、`assets`×3、`task`/`git`/`domain-api`×2 等 |
| 其余零散 | 18 | `type(lints)`（lints 是工程事务保留字但被放 type 位）、`session-identity: …` 等 |

> 归并口径：子类按首要成因归并，一条提交只计一类；`spec(s)`/`design` 等「type 合法、owner 不在集合」与「crate 名当 type」同属半残，因成因不同分列。

## 四、时间分布

全部 423 条提交集中于 2026-12（无历史年度分布可言），按 ISO 周分两阶段：

| 周 | 总数 | ok-scoped | ok-taskcard | missing-owner | malformed | passthrough |
|---|---:|---:|---:|---:|---:|---:|
| 2026-W50 | 200 | 42 | 12 | 23 | 123 | 0 |
| 2026-W51 | 223 | 108 | 14 | 9 | 91 | 1 |

W51 起合规占比明显上升（25.5% → 55.2%），与规范讨论与钩子交付（`513fe87`）时间线吻合。

## 五、结论

1. 不合规合计 246 条（58.4%），其中半残 214 条——印证 spec 背景所述「三种写法混用、约 50 条无归属裸标题」（实测无结构 50 条，完全吻合）。
2. 需补 owner 32 条多为文档与工程事务类提交，正文或关联任务卡可反查归属，无需回溯改写即可在台账中补记。
3. 本审计仅作规范生效基线依据：钩子（`githooks/commit-msg` + forge-lints `commit-msg` 子命令）自 `513fe87` 起机械拦截新增提交；历史按本文件登记，不改写。
