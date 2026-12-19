# forge-ui assets

`studio-icon.svg` — 品牌图标正本（铁砧 + 四火花，stroke 1.4）。

`studio-icon.ico` — 由 SVG 轮廓经 Pillow 几何绘制生成的多档位图标，含 16/24/32/48/64/128/256 七档，供 `build.rs`（winresource）编入 exe 资源。

## 再生成方式

按 `studio-icon.svg` 的几何在 Pillow 中重绘后导出 ico（不直接光栅化 SVG）：

- 各档位独立绘制：线宽随尺寸缩放，<64px 档位用加粗 stroke（16→2.0、24/32/48→1.7）保小尺寸清晰；≥64 用 1.4。
- 颜色取自 SVG：铁砧主体 `#E8E4DC`，火花 `#F5B841`。
- 绘制完成后 `img.save("studio-icon.ico", sizes=[(16,16),(24,24),(32,32),(48,48),(64,64),(128,128),(256,256)])`。

`build.rs` 只消费 `.ico`，不调用任何生成工具；本目录资产均入库为正本。
