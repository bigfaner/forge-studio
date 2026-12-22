# forge-ui assets

`studio-icon.svg` — 品牌图标正本（铁砧 + 四火花，stroke 1.4）。

`studio-icon.ico` — 由 SVG 轮廓经 Pillow 几何绘制生成的多档位图标，含 16/24/32/48/64/128/256 七档，供 `build.rs`（winresource）编入 exe 资源。

## 再生成方式

按 `studio-icon.svg` 的几何在 Pillow 中重绘后导出 ico（不直接光栅化 SVG）：

- 各档位独立绘制：线宽随尺寸缩放，<64px 档位用加粗 stroke（16→2.0、24/32/48→1.7）保小尺寸清晰；≥64 用 1.4。
- 颜色取自 SVG：单色 `#111827`（stroke），透明背景。
- 绘制完成后 `img.save("studio-icon.ico", sizes=[(16,16),(24,24),(32,32),(48,48),(64,64),(128,128),(256,256)])`。

`studio-icon.png`（512）、`studio-icon.icns`（16–512 含 @2x）— 由 `studio-icon.svg` 经 resvg 渲染到 1024 后缩放生成，供 cargo-bundle 在 macOS / Linux 打包时取用：

```python
import io, resvg_py  # pip install resvg-py
from PIL import Image
base = Image.open(io.BytesIO(resvg_py.svg_to_bytes(svg_path="studio-icon.svg", width=1024, height=1024))).convert("RGBA")
base.resize((512, 512), Image.LANCZOS).save("studio-icon.png", optimize=True)
base.save("studio-icon.icns")
```

`build.rs` 只消费 `.ico`，不调用任何生成工具；本目录资产均入库为正本。
