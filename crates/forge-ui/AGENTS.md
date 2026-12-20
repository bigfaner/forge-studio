# forge-ui

改本 crate 的代码前读本文。走查场景的编写规则另见 `tests/AGENTS.md`；档位、gate 参数与结果读取见 `docs/conventions/quality-gate.md`。

## 交付顺序

1. `cargo check -p forge-ui --tests` 排编译错——不拿 gate 当编译器。
2. 走查跑绿（单场景用 `FORGE_VISUAL_ONLY`）。
3. 走查绿后才跑 `cargo gate --changed`，提交前一次；gate 红后只修并复跑汇总列出的失败项，不整套重跑。
4. 提交。

cargo 编译期间不编辑被编译的源文件：rustc 持有句柄，写入报 `ReplaceFileW EIO`，等编译结束再改。

## 元素可查询

- 自绘 `div` 要在测试里被 `find` / `try_find` 命中，必须加 `.test_support()`；须在 `track_focus` 之前调用，否则焦点绑定观察不到。
- gpui-kit 自带组件已注册，不需要再加。
- 查不到元素时先看已注册路径：gpui-kit `registered_paths(window)`，或对目标元素打印 `try_find` / `visible()` / bounds，再改代码。

## 滚动容器内点击

`Scrollable` 等滚动容器内、折叠线以下的元素收不到点击（走查实测）。场景里先滚动到目标可见再点；产品侧不要把可点元素放在需要滚动才可见的位置而不给可见性线索。
