# UI 走查测试

本目录是 Forge Studio 的进程内视觉走查：起真实 GPUI 窗口、按步骤驱动 Studio、对状态与像素断言并落截图。档位、运行命令与截图落点见 `docs/conventions/quality-gate.md#walkthrough`，本文只写本目录的结构与编写规则。

## 目录地图

| 文件 | 作用 |
|---|---|
| `visual_walkthrough.rs` | 入口。隔离子进程（临时 FORGE_HOME）→ `scenarios::all()` → 逐场景 `harness::run` |
| `visual/harness.rs` | `Scenario` / `Step` 执行器、`Anchor`、`expect_pixel`、截图与 `index.md` |
| `visual/scenarios/mod.rs` | 清单：`scenario_modules!(…)` 同时生成模块声明与 `all()`，清单顺序即执行顺序 |
| `visual/scenarios/<模块>.rs` | 一个走查面一个文件，各自导出 `scenarios()` |
| `visual/scenarios/support.rs` | 跨模块共享的步骤构造器、页面状态访问与常量 |
| `visual_compare.rs` | 截图与基线比对（快层，单测用合成图） |

## 如何运行

- 单场景：`FORGE_VISUAL_ONLY=<场景名>`，开发迭代只用它。
- 全量：不带 `FORGE_VISUAL_ONLY`，按清单顺序执行。
- 结果在 `FORGE_VISUAL_OUT` 目录：每个场景一个子目录（PNG + `*.bounds.json`），根下 `index.md` 列出全部场景；有场景失败时根下另有 `failures.md`（场景 → 失败步骤与原因），退出码为 1。
- 单场景失败不中断全量：断言 panic 在步骤内就地接住记为该场景 FAIL；`expect_pixel` 与后台任务里的断言只记失败不 panic。
- 跑在预置库上（如真实库的只读拷贝）：`FORGE_VISUAL_PRESEEDED_HOME=<绝对路径>` 指向一个已含 `db/forge/forge.db` 的 FORGE_HOME，用后保留；断言按夹具库写的场景在预置库上会红，目的是出图与看图，不是求绿。

## 如何编写

- 放置：按页面或走查面选模块；新走查面 = 新文件 + 在 `mod.rs` 清单加一个名字。
- 入口统一为 `pub(super) fn scenarios() -> Vec<Scenario>`，场景用 `scenario(name, size, steps)` 构造。
- 步骤顺序：`Act` → `Settle` → `ExpectState` / `ProbePixel` / `ExpectWidth` → `Snapshot`。
- 点击锚定元素：`click(control, id("…"))` / `nav` / `segment`，不写像素坐标；`ProbePixel` 只用于取色断言。
- 场景自起的后台任务（`cx.spawn`）里不写 `assert!` / `assert_eq!`，用 `harness::probe!` / `harness::probe_eq!`：后台任务里的 panic 会穿过窗口过程让整套走查 abort。
- 等待收敛：`settle_stable(element)` 或 `settle_when(describe, 条件)`，条件必须读真实状态；超时 2 秒即失败。
- 页面状态经 `support` 的 `skills_state` / `experts_state` / `integration_state` 等读取，断言写成模块内的 `expect_*` 函数。
- 共享辅助：被两个及以上模块引用才移入 `support.rs`，否则留在模块内。
- 需要写盘的场景（如 `preset_walk_skill`）共享同一次运行的临时根，文件会留给后续场景。

## 防假绿

| 形态 | 对策 |
|---|---|
| 入口不带 `--run` 直接返回，`cargo test` 显示通过但零场景执行 | 通过的依据是 `index.md` 出现本场景且带新截图 |
| 场景只有 `Snapshot`，没有任何断言 | 每个场景至少一条会失败的断言；截图是证据不是断言 |
| `Settle` 条件恒真 | 条件读元素 bounds 或页面状态，`describe` 写明等的是什么 |
| 复用旧截图 | 改产品代码后重跑，核对截图时间戳；基线更新走 `visual_compare` 流程 |
| 同场景两张截图字节相同（截图落在动画中间帧或画面无变化） | harness 落图即比对：同场景内字节相同截图记入 failures.md 判红；`Snapshot` 前用 `settle_when` / `settle_stable` 等到稳态 |
| 场景源文件没进清单、场景重名/空名、场景只有截图、截图目录陈旧 | `harness::health_check` 启动期（清单模块数 = 场景源文件数、场景名唯一非空、无纯截图场景）与收尾期（另核对已执行场景目录有本轮新 PNG）各跑一次，违者并入 failures.md 判红 |
| 单跑绿、全量红 | 不依赖别的场景先跑留下的磁盘状态；需要时在自己的步骤里预置 |
| debug 档位画面失真 | 只用 `--profile walkthrough` 或 `--release` |
| 导航类 AC 列了 N 个入口，场景却直开页面（`goto_page`）绕过侧栏 | 到达页面一律点击真实入口；N 个入口就要有 N 个「在场且可达」断言 |
| 结算把 AC 判 PASS 的依据只是一条相邻断言（如「有按钮 36×36」） | 每条 AC 文本逐项对应到具体断言，对不上就标 unmet 或上呈 |

## 排障

- 先看再改：元素查不到或点击无效时，先对目标元素打印 `try_find` / `visible()` / bounds，确认它在场、可见、在视口内，再改代码。
- 同类失败连续 3 次，必须换诊断手段（打印状态、看 bounds.json、查 gpui-kit 源码），不再「改一处跑一次」。
- 可查询性与滚动容器点击的规则见 `../AGENTS.md`。

## 提交前自查

1. `index.md` 列出新增场景，截图目视与预期一致。
2. 场景含至少一条断言。
3. 新增共享辅助确认被两个及以上模块引用。
4. `cargo gate --changed` 末行 `GATE RESULT: PASSED`。
