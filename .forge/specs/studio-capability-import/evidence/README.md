# 真机取证归档：studio-capability-import / 3.2

## 环境与被测版本

- 被测可执行：`target/release/forge-studio.exe`（`cargo build --release -p forge-ui`，11m28s 绿）
- 构建基线：HEAD `da7a8fe`（含 1.8 `65745a8` 隐藏属性过滤与 2.1 `c41ac79` 对话框实现，均为 HEAD 祖先）
- 启动方式：独立实例、隔离 `FORGE_HOME=.forge/tmp/evidence-32/forge-home`（预置零字节空库 `db/forge/forge.db`）
- 启动日志首行：stdout/stderr 均为空（`windows_subsystem = "windows"` GUI 子系统无控制台输出，日志见 `dialog/launch-*.log` 与 drive3 重跑的 `dialog/retry3-steps.log`）
- 探活：进程存活 + 主窗口句柄在场 + 点击像素差分非零（见下）
- dsh 代际锚：仓内不存在 `tests/forge/dsh-deps-pin.test.ts`，本任务 SUT 为 forge-ui 自身、不经 PATH 上的 dsh，该项不适用
- HEAD 漂移记录：取证期间漂移 `da7a8fe → ad8b04d → 482df8e → 9cdf9970`，三次漂移均 docs-only（crates/ 零改动，`git diff` 核空），SUT 二进制不变，证据同效度域

## 已取得证据

### local/（AC① 本地来源 + AC③ 隐藏属性跳过）

- `import-local-dir-success.png` / `import-local-expert-success.png` / `2.4-index.md`：引用 2.4 走查场景 `import-dialog-local-direct`（真实窗口 + 真实文件系统），未重复操作
- `import-hidden-skip.png` + `import-hidden-skip.bounds.json` + `hidden-walkthrough-index.md`：本轮新增走查场景 `import-hidden-windows`（`crates/forge-ui/tests/visual/scenarios/import_hidden_windows.rs`，`FORGE_VISUAL_ONLY=import-hidden-windows` release 单跑，exit 0）
  - 夹具：`SetFileAttributesW`（经 powershell 参数数组，与 forge-agents G1-15 单测同法）预置隐藏 `secret-note.txt` 与隐藏 `hidden_dir/inner.md`，同层级可见对照 `visible_sub/note.txt`
  - 断言（真红）：落盘树递归清单无 `secret-note` / `hidden_dir`，`SKILL.md` 与 `visible_sub/note.txt` 在场；列表含 `hidden-walk-skill` 条目（bounds.json 内 `skill-toggle-hidden-walk-skill` 锚点在证）
  - 复跑：`FORGE_VISUAL_ONLY=import-hidden-windows cargo test -p forge-ui --release --test visual_walkthrough -- --run`

### dialog/（AC② 系统文件对话框——复核后仍复现，未取得证）

- `01/02/04`：首轮证据（对话框在场、三段切换差分、pick 后无对话框留痕）
- `05-retry-dialog-open.png` / `06-retry-file-seg.png` / `07-retry-pick-no-dialog.png` / `retry3-steps.log`：本轮独占桌面复核第三轮（全屏捕获 + 全窗口枚举仪器化）
  - 序列：点「导入」→ 对话框在场 → 点「文件」段（a1↔a2 全屏差分 344418，段切换真实发生）→ 点「选择文件…」→ 10s 逐秒 EnumWindows
  - 结果：进程可见窗口全程仅 `Zed::Window` 主窗口，无 `#32770`；a2↔a3 差分仅 348（光标），pick 点击后界面零变化

### bug 665da42b 复核结论

- 独占桌面（本轮无任何并发窗口/输入任务）下三轮复现：①首轮坐标点击；②复用 drive.ps1 逐帧截图（pick 后对话框状态回退 URL 段、#32770 不在场）；③悬停+按下保持 150ms 重仪器化点击，逐秒窗口枚举 10s 均无新窗口
- 三轮点击均验证命中：段切换差分非零证明坐标系与点击落点正确；pick 按钮几何来自走查 bounds.json 实测（`skill-import-pick-button [339.2,159.2,500.8,19.2]`）
- 判定：非取证环境干扰，产品/上游缺陷成立。上游装配链：`gpui_platform_windows-0.3.0` `platform.rs:813 prompt_for_paths → dialog.rs show_dialog`（专线程 `windows-native-dialog` + STA COM）；点击后专线程既未建窗也未报错回流（对话框状态无错误文案、无 busy 残留）。bug `665da42b` 保持 open，转实现侧修复链（疑点：show_dialog 线程 spawn / COM 装配 / owner hwnd 传递），runner 不改产品代码

## 未完成项（AC② evidence_debt）

- **G3-04 系统文件对话框完成一次导入**：blocked 于上缺陷；待修复后按同法复跑（隔离 FORGE_HOME、单实例、release 构建、pick 行中心逻辑坐标 `(590,169)`、1180x820 基准）

## 复跑命令

```
cargo build --release -p forge-ui
$env:FORGE_HOME='Z:\project\dsh\forge-studio\.forge\tmp\evidence-32\forge-home'; Z:\project\dsh\forge-studio\target\release\forge-studio.exe
```
