# forge-ui assets

- `studio-icon.svg` — 品牌图标矢量正本（深曜石锻造 / Obsidian Forge，`1024×1024` 画布）。遵循 Apple HIG macOS 应用图标规范：居中 `824×824` 连续曲率 Squircle（四周 `100px` 安全留白 + 顶部高光描边 + Dock 投影），内嵌银白金属锻砧与三枚暖琥珀星芒。
- `studio-icon.icns` — macOS 应用图标（含 16–512 全部 10 档 1x/`@2x` Retina 尺寸），由原生 `iconutil` 编译，供 `cargo-bundle`（`scripts/bundle-macos.sh`）打包 `.app`。
- `studio-icon.png` — `512×512` 透明 RGBA PNG，供 Linux 打包与 `cargo-bundle` 取用。
- `studio-icon.ico` — Windows 多档位图标（16/24/32/48/64/128/256 七档），裁去多余 macOS Dock 外留白（`68..956`）以对齐 Windows 任务栏与资源管理器视觉尺码，供 `build.rs`（winresource）编入 exe 资源。

## 再生成方式

`studio-icon.svg` 使用了 SVG 2 `feDropShadow` 滤镜，先光栅化为 `1024×1024` 透明背景 RGBA PNG，再缩放导出各平台资产：

1. 用支持 SVG 滤镜的渲染器将 `studio-icon.svg` 渲染为 `1024×1024` 透明 PNG（如 macOS 上 Headless Chrome `--headless=new --default-background-color=00000000 --window-size=1024,1024 --screenshot=icon_1024.png`，或 `resvg`）。
2. 生成 PNG / ICO 与 `.iconset`，再调用 `iconutil` 打包 `.icns`：

```python
import os, subprocess
from PIL import Image

base = Image.open("icon_1024.png").convert("RGBA")
base.resize((512, 512), Image.LANCZOS).save("studio-icon.png", optimize=True)

win = base.crop((68, 68, 956, 956)).resize((256, 256), Image.LANCZOS)
win.save("studio-icon.ico", format="ICO", sizes=[(16,16),(24,24),(32,32),(48,48),(64,64),(128,128),(256,256)])

os.makedirs("studio-icon.iconset", exist_ok=True)
for name, sz in [
    ("icon_16x16.png", 16), ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32), ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128), ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256), ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512), ("icon_512x512@2x.png", 1024),
]:
    (base if sz == 1024 else base.resize((sz, sz), Image.LANCZOS)).save(f"studio-icon.iconset/{name}", optimize=True)
subprocess.run(["iconutil", "-c", "icns", "studio-icon.iconset", "-o", "studio-icon.icns"], check=True)
```

`build.rs` 只消费 `.ico`，`cargo-bundle` 只消费 `.icns`/`.png`，构建过程不调用外部生成工具；本目录资产均入库为正本。
