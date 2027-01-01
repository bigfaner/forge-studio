# 任务循环效率：改进项与依据

> 来源：`studio-integration-builtin-probe` 容器复盘（2026-12-31 至 2027-01-01，pi 宿主，Windows）。
> 每项按「动作 / 为什么 / 级别 / 落点 / 状态」写；级别遵循沉淀优先级：程序实现 > lint / 脚本 > 文字约定。
> 状态以 bug 台账与管线工具为准，本文是人读概览。

## 时间去向

一个 24 张卡的容器在本会话耗约 8.5 小时，真正产代码不到 2 小时。

```mermaid
flowchart LR
    subgraph prod["产出 · 约 2h"]
        p1["功能卡收口"]
        p2["评审返工修复"]
    end
    subgraph env["宿主首次启用 · 约 1.5h"]
        e1["shell / 工具链 / 子代理派发<br/>逐个发现、逐个修"]
    end
    subgraph debt["隐性债务 · 约 3.5h"]
        d1["全量走查既有红<br/>从未有人在本机跑过"]
        d2["修一层露一层<br/>三轮修复链"]
    end
    subgraph friction["流程摩擦 · 约 1.5h"]
        f1["裁决往返"]
        f2["每环重新复验"]
        f3["工具面用法踩坑"]
        f4["--changed 从未缩范围"]
    end
    style prod fill:#d4edda,stroke:#28a745
    style env fill:#e2e3e5,stroke:#6c757d
    style debt fill:#f8d7da,stroke:#dc3545
    style friction fill:#fff3cd,stroke:#e0a800
```

「宿主首次启用」一块不列改进项：那是 pi 在本机第一次跑任务循环的一次性配置成本，shell 路径与工具链已固化进 pi 设置，不会再付。

## 改进项

### 1. 开触及 UI 的 spec 前先跑一次全量走查

- **动作**：拆解时若 tiers 含 `ui`，第一张卡开工前跑一次全量走查 run-once，既有红逐条登记为独立 bug；收口卡的「走查全绿」直接按「本 spec 新增场景全绿 + 其余失败归属清单」口径写。
- **为什么**：`cargo gate --changed` 不跑全量走查，本机 69 个既有红（DPI 类 59、Agent 下拉顺序 6、替身 CLI 3）跨三四个 spec 累积，无人知晓。本容器的收口卡是本机第一次全量走查，替前面所有 spec 还债耗约 3.5 小时，且修一层露一层——MZ 替身修完才见身份探针，身份修完才见下拉顺序。开工前若已知，这三轮修复根本不属本容器。
- **级别**：拆解约定 + 收口卡模板。
- **落点**：`to-tasks` / `run-tasks` 技能；收口卡 AC 模板。
- **状态**：待办。

### 2. `gate --changed` 只对根构建配置回退全量

- **动作**：范围判定改为白名单：根 `Cargo.toml` / `Cargo.lock` / `deny.toml` / `clippy.toml` / `rust-toolchain.toml` / `.cargo/` / `lints/` / `vendor/` / `githooks/` 命中才回退全工作区；其余落在成员目录之外的路径不计入、不触发。
- **为什么**：原实现把「不在任何 crate 目录下」等同于「根配置变更」，而所有未跟踪文件都算改动。本机 363 个未跟踪的 `.forge/specs/*.md`（其他 spec 未提交的工作）让每一次 `--changed` 都退化为全量 12 步，每次多耗 4–8 分钟，本会话至少 10 次。顺带修了同处第二个错判：`lints/` 本身是 workspace 成员，原实现会让 `lints/src/x.rs` 被收窄成单包而非全量。
- **级别**：程序实现。
- **落点**：`lints/src/gate_scope.rs::resolve_scope`。
- **状态**：已修（bug `286557db`，提交 `7ae564ae`）。

### 3. fix 卡证据直接满足源卡复结算

- **动作**：fix 卡完成时，若其 `ac_results` 已覆盖源卡被判未达的 AC（同 criterion 文本），内核自动把源卡恢复为 completed 并引用 fix 卡证据，不再派 worker 重验。
- **为什么**：修复链 `收口卡 ← fix-9 ← fix-10`，每个 fix 完成后源卡必须重新领取、重跑、重结算。fix-9 第 2 次尝试花 15 分钟只为确认「还是绿的」——fix 卡自己刚跑过同一场景。本会话三次重验（fix-9、1.8、1.4）合计约 45 分钟纯开销，且每次 worker 都要冷启动重建上下文。
- **级别**：内核流程。
- **落点**：forge-dispatch / forge-task 的修复链结算逻辑。
- **状态**：待办。

### 4. 选项可复用现成模式时直接选

- **动作**：`run-tasks` 技能补一句：处置回执给出的选项里，若有复用仓库既有模式（同文件已有同名或同形 helper）的，主 Agent 直接选并注明理由；只有改 AC 文本或跨 spec / crate 边界才问用户。
- **为什么**：fix-10 的 A / B 裁决，答案就在代码里——`write_forge_fixture()` 与 `stub_cli()` 在同一个文件，A 方案是复用它；我暂停等裁决花了一轮往返约 20 分钟。对照同会话另两次该问的：AC2 / AC8 口径（改 AC 必须批准）、MZ 弹框修不修（用户正看着弹框）。区别在于「答案在代码里」还是「答案在用户那里」。
- **级别**：技能文字。
- **落点**：`run-tasks` SKILL.md「派发指令」节。
- **状态**：待办。

### 5. 每 4–5 张卡或 tier 边界插一次聚焦复审

- **动作**：`run-tasks` 在完成第 N 张卡（N ≈ 5）或跨越 tier 边界（function → ui）时，派 code-reviewer 对最近提交做 10 分钟聚焦复审，发现即修。
- **为什么**：收口评审抓出 4 个阻断——假绿断言 ×2、夹具空目录未入 git、UI 复刻内核布局——全部在 1.4 / 1.8 完成时就存在，但写代码和写测试是同一个 worker，自验天然过。等到收口卡「完成」后才发现，多两轮返工（fix-11 / fix-12 + 复验）约 1.5 小时；早期发现每项 10 分钟。
- **级别**：技能文字。
- **落点**：`run-tasks` SKILL.md「调度流程」节。
- **状态**：待办。

### 6. 三条工具面用法备注

- **动作**：`run-tasks` 技能补：
  - `triage_required` 回执打开的处置窗口只在收到回执的那一轮有效，错过需再走一次 Stop hook 才能重开。
  - `submit_triage(expand-scope)` 只并入 scope 与简报，不落 `acceptance_criteria`，需事后 `update_task`。
  - `review_task_ac.sources` 只吸收历史结算项，不能改定义文本；AC 修订要在卡 blocked 后 `update_task`。
- **为什么**：三条本会话各踩一次：triage 被拒多走一轮；fix-10 定义侧少 2 条 AC 导致复核时 criteria mismatch；1.4 的 AC8 修订第一次被拒。合计约 20 分钟，且每次都要翻工具描述才知道原因。
- **级别**：技能文字。
- **落点**：`run-tasks` SKILL.md「强制纪律」节。
- **状态**：待办。

### 7. 走查弹框判据须清位 error mode

- **动作**：走查 harness 启动时清位 error mode（Windows `SetErrorMode(0)`），硬错误框不被父进程的 `SEM_FAILCRITICALERRORS` 压制；`quality-gate.md#walkthrough` 写明弹框判据须在清位后取证并附阳性对照（如 2 字节 `MZ` 替身）。
- **为什么**：fix-9 首轮报 `dialogs=0` 是假绿——agent shell 链继承 error mode `0x8001`，`CreateProcess` 失败静默返回不弹框，而用户在桌面真看到了弹框。fix-9 第 2 次用清位包装器加 MZ 对照才拿到可信的 0。这个取决于启动进程，lint 判定不了。
- **级别**：程序实现优先（harness 清位），文字兜底。
- **落点**：`crates/forge-ui/tests/visual/` harness；`docs/conventions/quality-gate.md#walkthrough`。
- **状态**：待修（bug `471a35bd`）。

### 8. forge-ui 禁引用 `marketplace_versioned`

- **动作**：ast-grep 规则：`crates/forge-ui/src/**` 内禁止出现标识符 `marketplace_versioned`。
- **为什么**：1.8 的 `integration_page.rs` 用 `usize::from(layout.marketplace_versioned)` 反推插件名，把 forge-agents 独占的插件布局知识搬进 UI，违反 spec 划定的「forge-ui 不复刻插件解析」边界。修复删了 6 个函数、+384/−260 行。该标识符是内核布局细节，UI 一旦引用就是在复刻解析，可精确匹配。
- **级别**：lint。
- **落点**：`lints/rules/`；`lints/README.md` 加一行。
- **状态**：待办。

### 9. gate 加 fixture 空目录对账

- **动作**：gate 加一步：`find crates/*/tests/fixture -type d -empty` 与 `git ls-files` 对账，空目录未被跟踪即红。
- **为什么**：1.4 的两个 `missing/` 夹具目录是空目录，git 不跟踪，本机 `cargo gate` 绿靠磁盘残留；干净检出必红，收口卡的「gate 通过」在 CI 不可复现。fix-12 用 `.gitkeep` 修了这两处，但同类问题会再出现。
- **级别**：脚本（gate 一步）。
- **落点**：`lints/src/main.rs`。
- **状态**：待办。

### 10. 三处文字约定

- **动作**：
  - `review.md` 补假绿反模式：断言期望值不得由被测函数算出；不得断言夹具里不存在的名字不在结果中。
  - `tests/AGENTS.md` 补：替身可执行文件须真能退出，禁写魔数（`MZ`）冒充 PE。
  - `coding.md` 补：新增 helper 前查同 crate 是否已有同形函数。
- **为什么**：
  - `middle_ellipsis` 的期望值由它自己算出、`missing-agent` 断言的名字夹具里从来没有——两处断言零可红覆盖，`review.md` 的「断言可红性」只有原则没有反模式。ast-grep 判不了「期望值是否自证」，只能落文字。
  - `write_walk_bin` 在 Windows 分支写两字节 `MZ` 冒充可执行文件，被身份探针执行时弹系统硬错误框（bug `d6287ea2`）。
  - `capabilities/mod.rs` 已有 `frontmatter_field`，`bundled.rs` 又手写了一份且不认 CRLF——同 crate 第 4 份 frontmatter 读取器。
- **级别**：文字约定。
- **落点**：`docs/conventions/review.md`、`crates/forge-ui/tests/AGENTS.md`、`docs/conventions/coding.md`。
- **状态**：待办。

## 已登记但不属本文范围

- `d0f03e24`：`forge install --agent pi` 生成的扩展在 Windows 上 `spawn("pi")` 失败（无 `pi.exe`）。模板在 `assets/hooks/pi-forge.ts`，随 origin/main 的 0.6.0 发布；修复落点在谱系合并之后。
- `ec5714d6`：走查夹具未按 DPI 归一化，125% 下约 60 场景尺寸类失败。属 harness 缺陷，单独立卡。
