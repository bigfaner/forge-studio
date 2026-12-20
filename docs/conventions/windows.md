# 本机与平台（Windows / macOS / Linux）

## 跨平台与子进程纪律

- 路径分隔符、大小写、相对路径与符号链接/目录联接须兼容 Windows / macOS / Linux；平台专有命令与大小写归一显式隔离在 `#[cfg(windows)]` / `#[cfg(unix)]`。
- 外部命令一律传参数数组，禁 `cmd /c` 壳包装与字符串拼接。
- Windows 桌面/无控制台父进程下起子进程须 `CREATE_NO_WINDOW` 且退出整树回收。

## PowerShell

- 禁用自动变量与只读变量名作变量名：`$home`（与只读 `$HOME` 同名，大小写不敏感）、`$PID`、`$PSItem` 等——`Remove-Item $home` 会指向用户目录。
- 读写 UTF-8 文件用 `[IO.File]::ReadAllLines/WriteAllLines` + `UTF8Encoding($false)`；`Get-Content` 默认编码会写坏中文。
- 函数名避开别名（如 `r` = Invoke-History）；here-string 内不写 `$(if …)`。
- 后台 cargo 编译占用源文件时写入报 `ReplaceFileW EIO (Win32 1175)`：不重试同一文件、不睡眠等待（禁 `Start-Sleep` > 30s），先改别的文件，等编译结束再改。首次 EIO 时无 cargo 在跑，锁源可能是 rust-analyzer 或杀毒软件——取证后再定对策（如 `rust-analyzer.exclude` 掉走查输出目录）。

## 开发机环境

Rust 工具链路径、镜像、参照仓库与真实库本机路径见 `AGENTS.local.md`（不入 git）。
