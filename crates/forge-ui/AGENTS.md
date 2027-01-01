# forge-ui

改本 crate 的代码前读本文。走查场景的编写规则另见 `tests/AGENTS.md`；档位、gate 参数与结果读取见 `docs/conventions/quality-gate.md`。

## 交付顺序

1. `cargo check -p forge-ui --tests` 排编译错——不拿 gate 当编译器。
2. 状态与几何先走集成测试：`TestAppContext` 起壳、`render_frame` 一帧后断言元素在场 / 文本 / bounds / 页面状态（不起真实窗口、不走查档位，秒级）。找问题只用这一层，每轮迭代秒级；下一次本来要跑测试时不先跑 `cargo check`。
3. 走查只做出证据：集成测试绿后，按卡上 AC 跑对应单场景（`FORGE_VISUAL_ONLY`）一次，目视截图；像素与观感问题才回到走查迭代。
4. 整跑 gate 前先把秒级单项逐项跑绿：`cargo lint`、`ast-grep scan`、`cargo run -p forge-lints -- comments`、`cargo fmt --all`、定向 clippy——不要每修一个红项就整跑一次 gate 让它逐层揭下一个。
5. `cargo gate --changed` 提交前一次；红后只复跑回执列出的命令。
6. 提交。

- 迭代期只用单场景过滤跑；全量走查只在出证据时跑一次。
- 走查同一形态连红 3 次，不再改一处跑一次：切最小复现（单独一个场景、最少夹具），或先打印状态。
- 不用截图取色探像素来找问题：颜色与位置先从 bounds.json 与集成测试的 bounds 断言定位，像素探针只做最终断言。
- 后台编译占用源文件（`ReplaceFileW EIO`）的处理见 `docs/conventions/windows.md`。
- 编译报 `E0786 found invalid metadata files` / `E0463 can't find crate`：构建产物损坏，`cargo clean -p <crate>` 一次后重跑，不原样重试。

## 读与写的线程

- 读：装配走后台 Task；读失败渲染「读取失败，请重试」兜底态，不要 `.ok()` 后落空态——空数据与读失败必须可区分。
- 写：UI 线程不做落盘或数据库事务；写径进 `cx.spawn`，结果经 toast 回流，成功后只失效并重读受影响的 kind。

## 元素可查询

- 自绘 `div` 要在测试里被 `find` / `try_find` 命中，必须加 `.test_support()`；须在 `track_focus` 之前调用，否则焦点绑定观察不到。
- gpui-kit 自带组件已注册，不需要再加。
- 查不到元素时先看已注册路径：gpui-kit `registered_paths(window)`，或对目标元素打印 `try_find` / `visible()` / bounds，再改代码。

## 滚动容器内点击

`Scrollable` 等滚动容器内、折叠线以下的元素收不到点击（走查实测）。场景里先滚动到目标可见再点；产品侧不要把可点元素放在需要滚动才可见的位置而不给可见性线索。

## UI 显性体验自检（本仓高频缺陷沉淀）

- **交互辨识度与对齐**：行内操作按钮禁止使用静止态与纯文本无异的无边框样式；复选框、标签与文本基线须对齐，行高足够不裁切换行/竖向滚动条。
- **容器边界与溢出**：下拉菜单、列表与弹窗须设最大高度与滚动边界，弹窗边缘拖放改宽不得被初始 `width` / `max_w` 锁死。
- **异步反馈与信息去重**：大图、文档与远程操作期间须有显式 loading 态；同屏不重复展示相同路径/状态，未上线占位入口隐藏，不留复述页面用途的冗余副标题。
