# Studio 设置页

## Goals

1. G1 设置页
   - AC: 设置页按 ui-design.md 4.20 实现：forge 根路径、库文件位置、MCP 服务开关、主题、快捷键（ui）
   - AC: 设置项「Forge CLI 可执行文件路径」：输入框回显已保存的显式路径，占位「留空则自动探测」；下一行常显「当前生效」= 解析器命中的路径或「未找到」；非绝对路径提示「请填绝对路径」、路径不存在提示「路径不存在」，两者均禁用「保存」且旧值不覆盖；留空保存即清除显式路径、恢复自动探测；保存成功后集成总览、MCP、Hooks 三页按新路径重扫（ui）
   - AC: 设置项「将 Forge CLI 加入 PATH」：macOS 为开关，开启态由 `~/.zshrc` 中带 `# forge-studio` 标记的 `export PATH` 行是否存在决定，开关下方常显该行文本（等宽 + 复制）供手抄，失败以不自动隐藏的错误 toast 报原因并回到实际状态；Windows 常显手抄行 `setx PATH "%PATH%;<forge 根>\bin"`；Linux 常显手抄行 `export PATH="<forge 根>/bin:$PATH"`，不假设 shell；Windows / Linux 不提供开关（ui）
