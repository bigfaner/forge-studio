# 质量门与走查

<a id="walkthrough"></a>
## 构建档位（先选对档位再跑，不要跑错再改）

- 日常开发走查：`cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run`（继承 release、opt-level 1，热态 2s，画面像素等价）。
- 最终取证截图与性能取证：加 `--release`。
- **不要**用默认 debug 跑 `--run`：入口会 panic 拒绝（GPUI 在 debug 下渲染不代表真实画面）。
- 只跑一个场景：`FORGE_VISUAL_ONLY=<场景名>`——单点验证一律用它，全量只在任务要求整批时跑。
- 弹框类判据（如「无系统弹框」）只在 harness 清位 error mode 后的运行里取证，并附一条阳性对照（如 2 字节 MZ 替身）证明监视器当时能看见弹框。
- 走查是出证据的手段，不是找问题的调试器：元素在场、文本、bounds、页面状态这类断言先写成 `TestAppContext` 集成测试（秒级）迭代到绿，再跑一次单场景走查出图；像素与观感问题才回到走查迭代。
- 截图落点 `FORGE_VISUAL_OUT` 必须是绝对路径；剪贴板不可用时设 `FORGE_VISUAL_CLIPBOARD_DEGRADE=1` 降级并在结算 notes 注明，不在剪贴板上反复重试。
- **MCP stdio 真机取证不手写脚本**：用 `crates/forge-mcp/tests/real_stdio_evidence.rs` 的 `StdioEvidenceHost`（预建隔离 FORGE_HOME 与零字节空库、git 沙箱项目、启动后核对 forge 根来源、负例探针取 project_key 后预置 project 行、按 PID 定点回收）。新增取证链在该文件加 `#[ignore]` 测试复用宿主；运行 `cargo test -p forge-mcp --release --test real_stdio_evidence -- --ignored --nocapture`，产物目录由 `FORGE_EVIDENCE_OUT` 指定（绝对路径），forge 可执行由 `FORGE_EVIDENCE_FORGE_EXE` 指定（缺省 `target/release/forge`）。

<a id="gate"></a>
## 质量门

- 质量门的执行单位是改动面，不是任务数：任务内用 `cargo gate --changed`（反向依赖闭包，含消费本改动的下游 crate 的 golden 与快照）；手点 `-p <crate>` 只在确知无下游消费时用。全量门禁只在整批收口或合并点跑一次。
- 提交前跑 `cargo gate` 全绿；任务循环收尾跑一次不带参数的全量。
- **结果只看末行标记** `GATE RESULT: PASSED|FAILED`，不读管道后的退出码（回执格式与跳步说明见 `lints/README.md`「结果读取协议」）。
- **gate 有红项时只复跑汇总列出的失败项**：先修并复跑廉价项（`forge-lints` / `ast-grep` / `comment-density` / `fmt`），再复跑其余失败项，修一组跑一组；禁止不读回执直接整套重跑。
- 质量门与任务一律 run-once，禁用 `--watch`。
- 迭代中只用 `cargo check -p` 与 `cargo test -p <crate> <过滤>`，不跑全量；不自设 `CARGO_TARGET_DIR`。
- 参数见 `cargo gate -h`，明细见 `lints/README.md`，新增流程见 `lints/AGENTS.md`。

- 后台编译占用源文件（`ReplaceFileW EIO`）的处理方式见 `docs/conventions/windows.md`。
