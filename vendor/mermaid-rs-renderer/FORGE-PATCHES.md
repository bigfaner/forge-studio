# Forge Studio 本地补丁说明

vendor 副本基于 crates.io `mermaid-rs-renderer 0.2.2`。每条补丁按「位置 → 改动 → 为什么」记录，便于对照上游新版本逐条重放或撤销；补丁编号与 `DIAGRAMS_LIB_VERSION` 的 `+forge.N` 后缀对应。退出条件见 `crates/forge-ui/src/diagrams/README.md`。

本文件内 `DIAGRAMS_LIB_VERSION` 当前为 `0.2.2+forge.5`（见 `crates/forge-ui/src/diagrams/` 的版本引用）。

## forge.1 — CJK 文本测量

- `src/layout/text.rs`、`src/text_metrics.rs`：CJK 字宽从固定回退系数 0.568em 改为经 fontdb 真实测量，消除中文长标签溢出。
- `src/layout/sequence.rs`：随上述测量调整序列图几何。
- diff 正本：`.forge/spikes/mermaid-rendering/mermaid-rs-renderer/upstream-pr.diff`（Spike 产物，不入 git）。

## forge.2 — 连线观感与回边/标签布局

通用规则，不针对特定图例；均附单元测试。

| 位置 | 改动 | 为什么 |
|:--|:--|:--|
| `src/render.rs` `points_to_path` | 折线输出改为圆角路径：直角拐点用二次贝塞尔（半径 ≤ 8px、≤ 相邻两段各一半）；含斜段的拐点用三次贝塞尔平滑 | 原输出全部是 `L` 硬折线，斜向过渡段呈锯齿；对齐 mermaid 的圆角/平滑连线观感 |
| `src/render.rs` `arrowhead_svg` | 流程图覆盖层箭头由实心三角改为开放式燕尾（8×8，描边随线宽 0.8 倍，限 1.4–2.4px） | 实心三角尺寸随线宽放大到 14px，视觉过重；开放箭头与线同色同宽 |
| `src/render.rs` 边路径 | 流程图基础线宽 2 → 1.5 | 与 mermaid 默认线宽一致，减轻画面重量 |
| `src/render.rs` 边标签 | 流程图边标签框描边透明度 0.45 → 0 | 标签只需底色遮线，描边在虚线/回边上形成杂乱小框 |
| `src/layout/mod.rs` `bounds_with_edges` / `normalize_layout` | 画布边界计入边标签外沿（+4px） | 标签被抬到节点行之外时曾越出画布被裁切 |
| `src/layout/flowchart/route_labels.rs` `provisional_route_label_center` | 两端端口同侧（成环）的边，预留标签中心沿端口外法线抬出「标签跨轴半尺寸 + 边距」 | 原规则把标签放在两端口中点，即节点底边上，标签压住节点且路径被迫绕行 |
| `src/layout/flowchart/route_labels.rs` `initialize_route_label_plans` | 成环标签若与已预留的其它标签重叠，沿外法线步进 8px 直到不重叠 | 同侧多条环边的标签曾互相叠压 |
| `src/layout/flowchart/route_labels.rs` `detour_flowchart_path_around_label` | ① 绕行候选段若穿过节点则弃用；② 路径以轴向直线穿过标签中心的，保持不绕行 | ①原候选只比长度，绕行段从节点内部穿过；②成环边由标签底色遮线即可，绕行反而产生贴边的锯齿 |
| `src/layout/flowchart/post_route.rs` `settle_same_side_loops`（新增，`edge_pipeline.rs` 在路径清理后调用） | 两端stub均垂直于主轴、标签位于两端之外的成环边，重建为「下 → 沿通道 → 上」三段，通道取标签中心，越过通道带内的节点并避开同侧已占通道，标签中心同步落到通道上 | 路由器对成环边给出贴节点底边的浅环或反向折返，标签与路径错位 |
| `src/layout/mod.rs` 测试 `flowchart_labels_stay_attached_after_path_postprocess` | 原断言「边不得穿过自身标签框」放宽为：仅允许轴向直线段穿过且锚点在路径上 | 承载上条成环边穿标签的设计变更，其余边仍须绕行 |

### 上游已知失败（与补丁无关）

（无——原 complex.mmd B→D 标签压线基线失败已由 forge.5 修复，见下。）

## forge.5 — 带标签短边压线：斜向直连候选禁入与 settle 盒-线相交判定修正

| 位置 | 改动 | 为什么 |
|:--|:--|:--|
| `src/layout/routing.rs` `route_edge_with_avoidance`（直连候选推送处） | 边带预留标签中心且两端端口直连为斜向时，若直连段与自身标签障碍相交则不提供该候选 | 斜向直连无法承载居中边标签（遮线设计只认轴向直线穿过），却以 0 折角 + via 距离 0 在候选排序中胜出，把标签盒压在斜段与竖段之下（complex.mmd B→D）；剔除后由既有的绕行/轴向候选承载标签 |
| `src/layout/flowchart/post_route.rs` `segment_rect_distance`、`settle_flowchart_label_anchor` | ① `segment_rect_distance` 把 (x,y,w,h) 盒转为角点再交 `segment_intersects_rect`（后者是角点约定，此前直喂 (x,y,w,h) 时 `x0>=x1` 恒 false，交叠永远检不出）；② 贴附分支（0 < gap ≤ 12px）放行前补验无 pad 盒不与折线相交，否则转入推出分支；③ 盒与折线相交（gap=0）的残差沿最近段法线推出（步进 8px、最多 5 次、两个法向都试），保证盒完全脱离自身折线 | settle 的盒-线相交判定失明导致压线残差以「贴附」名义放行（B→D 终局路径在 D 入口柱上 clip 标签盒缘 ~0.7px）；无 pad 盒补验对齐渲染与 layout_suite 断言口径 |
| 豁免摘除 | `tests/layout_suite.rs` `render_all_fixtures` 对 `flowchart/complex.mmd` 的基线豁免（原记于本文件 forge.2 节下）删除，用例回归守卫面 | 修复后 render_all_fixtures 全绿 |

### 主题侧

颜色映射不在 vendor 内，见 `crates/forge-ui/src/diagrams/theme.rs`：节点文字与描边取 `primary` 的淡色（0.85 / 0.55），连线取 `muted_foreground` 的淡色（0.55），边标签底取页面背景色。

## forge.3 — 折行标签整串单行占位计入画布边界

| 位置 | 改动 | 为什么 |
|:--|:--|:--|
| `src/layout/mod.rs` `expand_bounds_for_full_label_spans`（新增，`compute_layout_with_metrics` 在标签落位与序列图边界收口之后调用） | 按节点与边标签（中心/起止）锚点的「整串未折行单行占位」（锚点 + 全串宽/2，宽度按测量字体基线 max(font_size,16) 实测）向右扩宽画布；只扩右缘、不平移几何 | 多行标签渲染为同一 `<text>` 下共享锚点的多个 tspan，而画布边界只按节点盒（最长折行行宽 + 内边距）计；消费方把整串当单行、以共享锚点为中点估宽时，右端越出 viewBox（红断言定位：run-tasks「等待在途 worker…」节点，锚点 2142.19 + 估宽半 338 > 2303.7 + 容差 103.5）。扩边在标签落位之后进行，不改变落位决策 |
| `src/layout/mod.rs` 测试 `canvas_covers_full_unwrapped_label_span_of_wrapped_node_labels`、`single_line_labels_do_not_expand_canvas_beyond_node_box` | 锁定扩边行为 | 单行标签画布已由节点盒覆盖，扩边不得画蛇添足 |
| `src/layout/flowchart/post_route.rs` `settle_same_side_loops`（追加兜底分支 `clear_router_loop_channel`） | 未被同侧重建接管的成环回边（标签中心落在两端 cross 坐标之间、或路由器 stub 与主轴平行的竖排图回边），检测路由器自给出的沿主轴通道段是否纵穿非端点节点；是则在所有跨轴相邻节点的通道候选（节点近/远缘 ± 间距）里按位移从小到大取整条路径不穿任何非端点节点者平移通道，找不到则保持原路径；标签中心原贴通道时随通道平移 | 重建的门槛（标签在两端同侧、stub 垂直主轴）在竖排图上不成立，成环回边原样保留路由器通道，通道纵穿中间节点（run-tasks 调度图 edge-12 直穿「派回执指定的专家子代理」节点）。单测：`settle_same_side_loops_relocates_router_loop_channel_off_nodes`、`settle_same_side_loops_keeps_router_channel_when_no_clear_candidate` |
| `src/parser.rs` `mask_pipe_label_content`（新增）、`split_edge_chain` 管道标签分支（49506b0，缺陷 fc7271ad，附单测） | `split_edge_chain` 不再把含管道标签的行当作 bail-out：先遮蔽括号内容，再新增 `mask_pipe_label_content` 把 `|...|` 管道标签体（保留定界符）也置空后才匹配箭头 token；拆出的每段语句仍走既有 `add_flowchart_edge` / `parse_edge_line` 单边路径 | 原 `PIPE_LABEL_RE` 分支把链式续边一并捕获为单个节点 token，链式边含管道标签时内联带标签节点标签丢失（`Fix -->|"是"| Reopen["…"] --> Receipt` 只得 `Reopen["调` 片段）；不遮蔽管道标签体则未加引号标签内的连字符（如 `|a-b|`）会被误认成箭头 |

## forge.4 — 密集布线直度：相邻 rank 短边收紧、长边承担避让

| 位置 | 改动 | 为什么 |
|:--|:--|:--|
| `src/layout/routing.rs` `route_edge_with_avoidance`（候选选择前，新增过滤） | 相邻 rank 的边（两端节点盒沿主轴分离 ≤ `rank_spacing * 1.2`）把候选按长度过滤：manhattan × 1.6 以内存在候选时丢弃超限候选；无候选可保时不过滤（兜底不空选） | 相邻 rank 短边本无需绕行，但占用网格评分只看命中与占用、长度仅在平票时参与，短边被挤出数倍长度换零交集（dense 图 B→E path/manhattan 2.9）；把避让代价交还给本就需通道的跨层长边 |
| `src/layout/flowchart/path_cleanup.rs` `reduce_crossing_sweep`（既有 `MAX_LEN_RATIO_HARD` 处） | 经 `compute_ranks_subset` 判定 rank 差 = 1 的边，候选长度硬上限从 2.8 收紧为 1.6 | 事后清理 sweep 同样不得把相邻 rank 短边弯到远超 manhattan；与路由器过滤同一口径，双测（避让 + 直度）同绿 |
| 测试 `dense_flowchart_keeps_mid_span_edge_reasonably_direct`（`src/layout/mod.rs`，既有） | 无断言改动——修复后由红转绿 | 阈值 2.5 不放宽；B→E 不与 D→H 相交的避让断言保持绿 |
| diff 正本 | `.forge/spikes/mermaid-rendering/mermaid-rs-renderer/forge.4-dense-directness.diff`（Spike 产物，不入 git） | 对照上游新版本逐条重放 |

| `src/layout/flowchart/post_route.rs` `settle_flowchart_label_anchor`（新增，`build_edge_layouts` 落位前调用） | 布线/清理完成后，对标签盒与自身折线距离超过贴附阈值（12px）的边，把盒沿最近段法线拉回贴附位置（间距收至 6px，盒仍不与自身路径相交）；盒本就贴附或以底色遮线的不动 | 预留间隙的标签中心按布线前几何计算，路径经 detour/清理后中心漂离最终折线（to-tasks 图 F→G 盒-线距 75px、J→M 84px，「取舍」等标签压节点角或悬空）；不做标签避让重排（那是 plan 路径职责），只回收漂移。单测（`tests/flowchart_geometry.rs`）：`labeled_flowchart_edges_get_anchors_that_follow_the_routed_path` |
| `src/layout/flowchart/post_route.rs` `clear_router_loop_channel`（谓词推广）、`clear_paths_through_nodes`（新增独立 pass，`edge_pipeline.rs` 在 `apply_edge_path_cleanup` 之后挂接） | 通道平移避节点的触发谓词从「成环回边」推广为「任意路径主体段穿非端点节点 rect」（入口以 `path_enters_node` 判定），迭代上限放宽到路径点数；新 pass 对全部 flowchart 边执行 | 非成环路径穿节点仅由 path_cleanup 的 tiny-cycle 用例把关，常规布线候选允许穿节点；平移机械复用 forge.3 既有实现，不新建平行机制。单测：`clear_paths_through_nodes_moves_forward_path_off_nodes` |
| `src/layout_dump.rs` `NodeDump.rank`、`EdgeDump.label_anchor`（新增字段）；`flowchart_node_ranks`（新增） | NodeDump 补布线 rank（flowchart 图按去回边 DAG 最长路径重算）、EdgeDump 补 `label_anchor` | 几何断言的分组与锚点消费需要导出既有中间量；rank 与 `compute_ranks_subset` 在 DAG/简单环图上同构，层次/subgraph 移位场景可能偏移 |
| `tests/flowchart_geometry.rs`（新增集成测试，夹具为 bug 5b1ebe07 的 to-tasks 流程图） | 四条几何断言：①带中心标签的边锚点在场且标签盒贴附自身折线（盒-线距 ≤16px）；②标签盒与自身折线相交段必须轴向（遮线例外）；③同 rank 节点 rank 轴基线差 ≤2px；④边折线主体段不得穿非端点节点 rect | 以几何断言守卫标签漂移与穿节点，禁 SVG 字符串子串断言；同 rank 基线与穿节点断言在当前布线下为守卫（绿），防回归 |
| diff 正本 | `.forge/spikes/mermaid-rendering/mermaid-rs-renderer/forge.4-label-anchor-node-clearance.diff`（Spike 产物，不入 git） | 对照上游新版本逐条重放 |

注 1：设计输入曾指向 `clear_router_loop_channel`（post_route.rs）触发谓词推广——实测 B→E 的绕行诞生于路由器候选选择（越顶通道），D→H 布线本就未与 B→E 相交，dense 直度面无需扩展 post_route 通道平移机械；该机械的推广最终服务于 5b1ebe07 的回边/路径穿节点面（本表第 2 行）。
注 2：设计输入的「label_anchor 为 None 兜底补填」实测不可达——`resolve_all_label_positions` 的 movable 路径已为全部带中心标签的边落锚点，且直接吸附到路径中点会违反 layout_suite「自身路径不压自身标签盒」不变式（flowchart/basic.mmd 红）；改为对漂移盒做贴附回拉（本表第 1 行）。
