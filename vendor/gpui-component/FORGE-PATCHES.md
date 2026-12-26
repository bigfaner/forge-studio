# Forge Studio 本地补丁说明 — gpui-component

vendor 副本基于 crates.io `gpui-component 1.0.0`（经 gpui-kit =1.0.0 门面 re-export 消费），
工作区经根 `Cargo.toml` 的 `[patch.crates-io] gpui-component` 指向本目录。
探针结论（为何要补丁、builder 每帧重跑等机制事实）见 `.forge/probes/gpui-kit-dialog-drag/findings.md`。

## forge.1 — 对话框表面拖动与边缘改宽（裁决 20 / AC 31457423）

| 位置 | 改动 | 为什么 |
|:--|:--|:--|
| `src/dialog/surface.rs`（新增） | 全局开关 `enable_dialog_surfaces(cx, min_width)` + 每 DialogId 的 offset/width 手势状态（origin/start_offset/start_width 基线在拖动开始时落条目，跨帧稳定） | 上游 Dialog 是 RenderOnce、状态无处安放；开关关闭时零行为变化，其它消费者不受影响 |
| `src/dialog/dialog.rs` `RenderOnce::render` | 开关开启时：① 表面位置加 offset（x 恒居中、y 仅 margin_top 是上游无水平偏移钩子的缺口）；② 宽度取条目覆盖值并钳 `min_width`；③ 标题槽挂 `on_drag(DialogSurfaceDrag)`；④ 表面挂 `on_drag_move`（标题平移 / 边缘改宽，左右缘拖动时 offset 同步移动保持对边固定）；⑤ 追加左右缘无边缘 `resize_handle`（straddle 命中区 9 逻辑像素 ≥ 6 规格下限，悬停/拖动形态走既有 resizable 视觉词汇） | 产品层零逐框接线即可让所有对话框自动继承（共用壳一处实现） |
| `src/dialog/mod.rs` | `mod surface` + re-export `enable_dialog_surfaces` | — |
| `src/root.rs` `schedule_dialog_removal` | 移除对话框时顺带清状态条目 | 防全局 map 随开关次数增长 |

产品侧胶水：`crates/forge-ui/src/common/widgets/dialog.rs`（`enable_shell_dialogs` + 常量 480，
`Studio::new` 装配点调用）；dialogs.rs 三个构造与任务浮层经同一开启面继承。

## forge.2 — 对话框标题栏抓手光标与上下调高

| 位置 | 改动 | 为什么 |
|:--|:--|:--|
| `src/dialog/surface.rs` | `SurfaceEntry` 增 `height` / `start_height` / `measured_height`，`DragKind::ResizeHeight(VerticalEdge)`，以及 `record_measured_height` / `begin_vertical_edge_drag` / `move_vertical_edge` | 上下边缘改高与左右改宽同机制；首次拖动基线取 `canvas` 测得高度避免跳变 |
| `src/dialog/dialog.rs` `RenderOnce::render` | ① `dialog-title-drag` 设 `.cursor_grab()`；② 开关开启时追加上下缘 `resize_handle`（`Axis::Vertical`，`dialog-edge-top` / `dialog-edge-bottom`）与 `on_drag_move`；③ 表面按 `height` 覆写并钳 `max_height`，经 `canvas` 记录实测高度 | 所有 `shell_dialog` 自动继承抓手光标与上下调高 |

## forge.3 — 错误通知默认常驻

| 位置 | 改动 | 为什么 |
|:--|:--|:--|
| `src/notification.rs` `Notification::error` | 构造时追加 `.autohide(false)` | 全应用错误提示统一常驻待用户关闭，避免报错瞬闪丢失 |

## 与上游的文件差异清单

对照 crates.io `gpui-component 1.0.0` 解包内容，仅以下文件有差异，其余逐字一致：

| 文件 | 对应补丁 |
|:--|:--|
| `src/dialog/surface.rs`（新增） | forge.1 / forge.2 |
| `src/dialog/dialog.rs` | forge.1 / forge.2 |
| `src/dialog/mod.rs` | forge.1 |
| `src/root.rs` | forge.1 |
| `src/notification.rs` | forge.3 |

上游发布包自带的 `Cargo.lock`、`Cargo.toml.orig`、`.cargo-ok`、`.cargo_vcs_info.json` 已从 vendor 移除：路径依赖不读自身锁文件，依赖解析一律走工作区根 `Cargo.lock`。
