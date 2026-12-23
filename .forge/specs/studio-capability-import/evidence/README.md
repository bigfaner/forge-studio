# 真机取证归档：studio-capability-import / 3.2

## 环境与被测版本

- 被测可执行：`target/release/forge-studio.exe`（`cargo build --release -p forge-ui`，11m28s 绿）
- 构建基线：HEAD `da7a8fe`（含 1.8 `65745a8` 隐藏属性过滤与 2.1 `c41ac79` 对话框实现，均为 HEAD 祖先）
- 启动方式：独立实例、隔离 `FORGE_HOME=.forge/tmp/evidence-32/forge-home`（预置零字节空库 `db/forge/forge.db`）
- 启动日志首行：stdout/stderr 均为空（`windows_subsystem = "windows"` GUI 子系统无控制台输出，两份日志原样归档于 `dialog/launch-*.log`）
- 探活：进程存活 + 主窗口句柄在场 + 对话框点击像素差分非零（见下）
- dsh 代际锚：仓内不存在 `tests/forge/dsh-deps-pin.test.ts`，本任务 SUT 为 forge-ui 自身、不经 PATH 上的 dsh，该项不适用
- 取证期间 HEAD 漂移至 `ad8b04d`：三个提交均为 docs-only（`.forge` 文档，crates 零改动），SUT 二进制不变，证据仍在同一效度域

## 已取得证据

### local/（AC③ 本地 .md 导专家——引用 2.4 产出，未重复操作）

- `local/import-local-expert-success.png`：2.4 走查场景 `import-dialog-local-direct` 专家导入成功截图（真实窗口 + 真实文件系统）
- `local/2.4-index.md`：该走查运行的场景清单票据

### dialog/（部分证据：导入对话框真机在场与三段切换）

- `01-skills-import-dialog-url-seg.png`：真机点击技能页「导入」后对话框在场（URL 段）
- `02-skills-import-dialog-file-seg.png`：点击「文件」段后切换生效（与 01 做逐像素差分：tabs 行差 4265、pick 按钮行差 3030，证明段切换真实发生）
- `04-pick-no-dialog-state.png`：点击「选择文件…」后系统文件对话框未弹出的状态留痕

## 未完成项（evidence_debt 申报）

1. **AC①（G3-04）系统文件对话框完成导入**：`prompt_for_paths` 点击后未弹出 #32770 对话框（已登 bug `665da42b`，open，待复核）。叠加取证桌面存在并发输入干扰（窗口两次被外部拖大、SetCursorPos 回读漂移 ±20px），坐标点击自动化在本会话不可靠。
2. **AC②（G3-05）隐藏属性跳过真机一例**：夹具已预置（`.forge/tmp/evidence-32/fixtures/dialog-hidden-skill/`：`SKILL.md` + 隐藏 `secret-note.txt` + 隐藏 `hidden_dir/inner.md`），因同一系统对话框路径选取环节未走通而未取得证。

债务复核建议：经 computer-use 插件或人工手点复跑；先核 665da42b 是否复现（对话框确实不弹）再走隐藏属性例。复跑起法同上（隔离 FORGE_HOME、单实例、release 构建）。

## 复跑命令

```
cargo build --release -p forge-ui
$env:FORGE_HOME='Z:\project\dsh\forge-studio\.forge\tmp\evidence-32\forge-home'; Z:\project\dsh\forge-studio\target\release\forge-studio.exe
```
