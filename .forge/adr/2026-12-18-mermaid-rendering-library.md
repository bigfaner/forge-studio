# Mermaid 图渲染选用 mermaid-rs-renderer 并带本地补丁

```yaml
date: 2026-12-18
status: 已裁决
scope: forge-ui 的 Markdown 预览 mermaid 块（spec studio-markdown-diagrams）
证据: .forge/spikes/mermaid-rendering/（不入 git）
```

## 背景

GPUI 无浏览器，预览里的 mermaid 块需要一个 Rust 库把源文渲染成 SVG，再经 GPUI 位图化显示。两个候选库各做了一轮 Windows release Spike，逐类出图、经 GPUI 显示到窗口截图、长中文标签矩阵：

| | Merman 0.12.5 | mermaid-rs-renderer 0.2.2 |
|---|---|---|
| 流程图族文字 | `<foreignObject>` 内嵌 HTML，GPUI（usvg 0.49）不渲染，节点文字全部缺失 | `<text>`，中文正常出字 |
| 中文布局测量 | 有 CJK 测量回调 | fontdb 0.23 不索引 `.ttc`，汉字按 0.568em 估宽，约为真实一半，6–12 字起溢出 |
| 许可证 | 默认特性带进 EPL-2.0，需改 `deny.toml` | MIT |
| 单图耗时（中位） | 21µs–1.7ms | 0.02–0.47ms；带边标签的流程图 15ms |

流程图是仓库正本全部在用的类型，Merman 在 GPUI 端不可用。mermaid-rs-renderer 的中文测量缺陷根因在库内逐字符宽度表只校准了 ASCII、汉字落到 0.568em，应用侧没有注入点，只能改库。

## 决策

1. **渲染库**：mermaid-rs-renderer，crates.io 0.2.2，`default-features = false`。
2. **本地补丁**：仓库内放一份以已发布 0.2.2 为底的副本 `vendor/mermaid-rs-renderer/`，经根 `Cargo.toml` 的 `[patch.crates-io]` 引入。补丁改三处，不改公开 API：
   - `text_metrics.rs`：缺字形时的回退宽度，CJK 按 1.0em 而非 0.56em（主路径）。
   - `layout/text.rs`：逐字符宽度表加 CJK 统一表意文字、假名、谚文、全角形与 CJK 标点区间，因子 1.0；补单测。
   - `layout/sequence.rs`：参与者框宽取「标签宽 + 两侧内边距」与最小宽的较大者（上游 0.2.2 忽略标签宽度，长参与者名溢出，与 CJK 无关）。

   补丁文件数口径：三处指 0.2.2 底的重打补丁（`upstream-pr.diff` 为准）；首轮补丁打在 GitHub 主干上仅 2 处（`patched-report.md` §2），sequence.rs 是重打轮发现 0.2.2 参与者框回归后追加的。
3. **补丁的退出**：向上游提交同一补丁；上游发版包含修复后，删除 `vendor/` 与 `[patch.crates-io]`，改回 registry 依赖。
4. **库版本标识**：`markdown/diagrams/render.rs` 维护常量 `DIAGRAMS_LIB_VERSION`，值为「上游版本 + 本地补丁序号」（当前 `0.2.2+forge.1`），进缓存键；改 `vendor/` 内任何文件必须递增序号。
5. **类型支持清单**：静态表放在 `markdown/diagrams/parse.rs`，内容即 Spike 实测矩阵。库不提供运行时清单，按源文首行图类型关键字判定。
   - 库本身不支持：`radar-beta`（输出空白画布），按「不支持」回退。
   - 支持但有已知瑕疵：`architecture-beta`（服务图标位渲染为 `?`，标签正常），照常渲染。
6. **同步渲染**：单图亚毫秒，走同步路径；后台渲染、占位态与完成通知整体不做。首次渲染有约 415ms 的系统字体扫描，应用启动时在后台线程预渲染一张最小图预热。
7. **资源上限**：只保留源长度上限 32 KiB（仓库正本的单图均小于 2 KiB），超出按「超源长度」回退。超时与超并发在同步路径下无法判定，不设。
8. **缓存**：进程内 LRU，键 =（源文本 hash、`DIAGRAMS_LIB_VERSION`、主题 token hash），容量 64 条，不持久化。
9. **文本形态与主题**：输出全为 `<text>`，库不公开测量回调，`DiagramTheme` 不带字体字段；样式经库的 `Theme` 公开字段设置（节点填充、边框、连线、文字、subgraph 背景），映射到 `cx.theme()`；`%%{init}%%` 指令在库路径下不生效，不使用。
10. **SVG 尺寸**：读库直给的 `width` / `height`，缺失或为百分比时回退解析 `viewBox`。GPUI 按自然尺寸 2 倍光栅化，图只缩小不放大。
11. **截图取证选用的非流程图类型**：sequence。
12. **不做熔断**：没有后台队列，无连续超限场景。

## 理由

- 唯一在 GPUI 端全类型可用的候选是 mermaid-rs-renderer；Merman 的流程图族文字依赖 HTML 排版，GPUI 的 SVG 位图化没有这个能力。
- 中文测量缺陷的应用侧补救（补空格、改字号、字体栈、`%%{init}%%`）逐一实测全部无效；补丁是最小改动（三文件），补丁后长标签矩阵零溢出（口径：「80 行」为重打补丁矩阵 `longlabel/metrics.jsonl` 全矩阵行数；`patched-report.md` §4 的「12 例溢出 → 0 例」为同源对照子集，两者不矛盾。首轮补丁复测耗时无变化；0.2.2 底未复测耗时）。
- 副本必须以已发布版为底：GitHub 主干与 0.2.2 相差 28 个文件，Spike 首轮补丁打在主干上，已作废重打。
- 同步渲染省掉后台任务、占位与通知三套机制；实测耗时留有两个数量级余量。
- MIT 许可证、crates.io 来源，不动受保护的 `deny.toml`。

## 影响

- 仓库多一份第三方源码副本（94 个文件，约 1.6 MB），不加入工作区成员，不受 workspace lints 与 ast-grep 扫描；升级上游版本时重打补丁并递增 `DIAGRAMS_LIB_VERSION`。
- vendor 引入操作：
  1. 副本从 spike 的 `vendor-0.2.2-patched/`（`.forge/spikes/mermaid-rendering/`，不入 git）整体复制到 `vendor/mermaid-rs-renderer/`。
  2. 根 `Cargo.toml` 加 `[patch.crates-io]` `mermaid-rs-renderer = { path = "vendor/mermaid-rs-renderer" }`。
  3. `.gitattributes` 对 `vendor/**` 设 `-lint`（等效：ast-grep `files` 排除 `vendor/`；workspace lints 不继承，副本本就是非成员）。
  4. **cargo-machete 规避（上一轮引入的回滚原因）**：47602d2 引入后 `cargo machete` 红于 vendored 副本自身的 `thiserror`——该 crate `Cargo.toml` 声明了 `thiserror` 而 `src/` 无引用（已在本机对 spike 副本复现，3c28667 回滚），遂回滚。规避：在 `vendor/mermaid-rs-renderer/Cargo.toml` 加 `[package.metadata.cargo-machete] ignored = ["thiserror"]`（第三方声明依赖，不改其源码；machete 官方豁免机制）。
- 上游 crate 自带测试有 1 条在未打补丁的 0.2.2 上即失败（`dense_flowchart_keeps_mid_span_edge_reasonably_direct`，其夹具取自主干而非发布包），与补丁无关。
- 设计随之调整：后台渲染、占位态、`Timeout` 与 `TooManyJobs` 两个回退原因、`DiagramTheme.mono_font` 均不做。spec G2-3 的错误行原因清单与 G2-4 的后台阈值与占位条款需要同步收窄，待用户裁决后修订。
- 残留风险：非 CJK 的非 ASCII 文字（希腊、西里尔）仍按 0.568em 估宽；`<br/>` 多行中文与 pie / gantt 的另一处宽度回退未验证，由 fixture 守住。
- 上游补丁文件：`.forge/spikes/mermaid-rendering/mermaid-rs-renderer/upstream-pr.diff`（对纯 0.2.2 可干净套用）。
