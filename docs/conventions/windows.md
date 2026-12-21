# 本机与平台（Windows / macOS / Linux）

## 跨平台与子进程纪律

- 路径分隔符、大小写、相对路径与符号链接/目录联接须兼容 Windows / macOS / Linux；平台专有命令与大小写归一显式隔离在 `#[cfg(windows)]` / `#[cfg(unix)]`。
- 外部命令一律传参数数组，禁 `cmd /c` 壳包装与字符串拼接。
- Windows 桌面/无控制台父进程下起子进程须 `CREATE_NO_WINDOW` 且退出整树回收。

## PowerShell

- 禁用自动变量与只读变量名作变量名：`$home`（与只读 `$HOME` 同名，大小写不敏感）、`$PID`、`$PSItem` 等——`Remove-Item $home` 会指向用户目录。
- 读写 UTF-8 文件用 `[IO.File]::ReadAllLines/WriteAllLines` + `UTF8Encoding($false)`；`Get-Content` 默认编码会写坏中文。
- 不用 pwsh 整文件重写源码（`Set-Content` / `Out-File` 覆盖 `.rs`）：编码与换行会被改坏。整文件改写用 write 工具，局部改动用 edit 工具。
- 函数名避开别名（如 `r` = Invoke-History）；here-string 内不写 `$(if …)`。
- 跑 `cargo gate` 等长命令不要用 `| Select-Object` 等管道截断输出——管道会吞掉 `$LASTEXITCODE`（绿跑记 exit 1，导致重复整套重跑）。固定写法：

  ```powershell
  $out = cargo gate <args> 2>&1 | Tee-Object -Variable all
  $out | Select-Object -Last 15
  ($all | Select-String 'GATE RESULT').Line      # 只认这行：PASSED / FAILED
  # 红时回执在它上方：从「GATE FAILED」那行读到末行，即「只复跑」「未执行」两张清单
  $ix = ($all | Select-String '^GATE FAILED' | Select-Object -Last 1).LineNumber
  if ($ix) { $all[($ix - 1)..($all.Count - 1)] }
  ```

- 隔离场景下起 `forge mcp`：先看标准错误首行 `forge mcp: FORGE_HOME 生效=…（来源=…）db=…`——`FORGE_HOME` 只在其下 `db/forge/forge.db` 已存在时才被采用，否则回退到 `DSH_HOME` / AppData（可能是宿主真实库）并打印警告；预建空库或删变量后再跑。取证链一律用 `real_stdio_evidence.rs` 的宿主，它替你做这一步核对（见 `quality-gate.md`）。
- 后台 cargo 编译占用源文件时写入报 `ReplaceFileW EIO (Win32 1175)`：不重试同一文件、不睡眠等待（禁 `Start-Sleep` > 30s），先改别的文件，等编译结束再改。首次 EIO 时无 cargo 在跑，锁源可能是 rust-analyzer 或杀毒软件——取证后再定对策（如 `rust-analyzer.exclude` 掉走查输出目录）。

## 开发机环境

Rust 工具链路径、镜像、参照仓库与真实库本机路径见 `AGENTS.local.md`（不入 git）。
