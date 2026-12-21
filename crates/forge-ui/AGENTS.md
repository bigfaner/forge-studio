# forge-ui

改本 crate 的代码前读本文。走查场景的编写规则另见 `tests/AGENTS.md`；档位、gate 参数与结果读取见 `docs/conventions/quality-gate.md`。

## 交付顺序

1. `cargo check -p forge-ui --tests` 排编译错——不拿 gate 当编译器。
2. 走查跑绿（单场景用 `FORGE_VISUAL_ONLY`）。
3. 整跑 gate 前先把秒级单项逐项跑绿：`cargo lint`、`ast-grep scan`、`cargo run -p forge-lints -- comments`、`cargo fmt --all`、定向 clippy——不要每修一个红项就整跑一次 gate 让它逐层揭下一个。
4. `cargo gate --changed` 提交前一次；红后只复跑回执列出的命令。
5. 提交。

- 迭代期只用单场景过滤跑；全量走查只在出证据时跑一次。
- 走查同一形态连红 3 次，不再改一处跑一次：切最小复现（单独一个场景、最少夹具），或先打印状态。
- cargo 编译期间不编辑被编译的源文件：rustc 持有句柄，写入报 `ReplaceFileW EIO`，先改别的文件，等编译结束再回来。EIO 时不要改用 shell 命令整文件重写源码——编码会坏（见 `docs/conventions/windows.md`）。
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
