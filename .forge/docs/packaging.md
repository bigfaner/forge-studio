# Forge Studio 打包与发布指南

本文面向维护者与发布流程，说明如何本地打包 Forge Studio 桌面端与 `forge` CLI，以及如何通过 GitHub Actions 触发六平台自动发布。终端用户直接前往 GitHub Releases 下载安装包即可，详见 [Quick Start](./quick-start.md)。

---

## 一、三平台本地打包

三平台各有一个一键脚本，缺 `cargo-bundle` 时自动安装；都先编译 `forge-cli`，再把 `forge` 注入 Studio 产物（Windows 同目录、macOS `Contents/MacOS/`、Linux deb 的 `/usr/bin/`），Studio 启动时把同目录的 `forge` 落位到 `<forge_home>/bin/`。产物同在 `target/release/bundle/` 下，版本取根 `Cargo.toml`：

| 平台 | 一键脚本 | 实际执行 | 产物 |
|---|---|---|---|
| macOS | `scripts/bundle-macos.sh` | `cargo bundle --release` + 注入 `forge` | `bundle/osx/Forge Studio.app`、`bundle/dmg/Forge Studio.dmg` |
| Linux | `scripts/bundle-linux.sh` | `cargo bundle --release --format deb` + 注入 `/usr/bin/forge` | `bundle/deb/forge-studio_<v>_<arch>.deb` |
| Windows | `scripts/bundle-windows.ps1` / `.sh` | `cargo bundle --release --format exe` + 拷入 `forge.exe` | `bundle/exe/forge-studio.exe`、`forge.exe` |

脚本都先切到 `crates/forge-ui`（`cargo-bundle` 按当前目录解析图标路径，在仓库根执行会得到无图标产物）再调 `cargo bundle`。手动执行时等价于在 `crates/forge-ui` 下跑上表「实际执行」列。

### 平台签名与分发注意

- **macOS**：`.app` 为 ad-hoc 签名，换机器会触发 Gatekeeper；正式分发需 Developer ID 签名与公证，注入 `forge` 后须重签（脚本检测到签名会告警）。
- **Windows**：为同一目录下的两个 exe（静态链接，无 DLL）：`forge-studio.exe` 与 `forge.exe`。不装快捷方式与卸载项；未签名会有 SmartScreen 提示。
- **Linux**：当前只打 `.deb`（不打 msi / AppImage，需要时再立）。

---

## 二、GitHub Actions 自动发布

- 推送与根 `Cargo.toml` 版本一致的 `v<版本>` tag 触发 `.github/workflows/release-studio.yml`，六个目标（windows / macos / linux 各 amd64 与 arm64）在 GitHub 对应系统的 runner 上各跑上表脚本再上传；Studio 依赖各平台原生 GUI 后端，不能在一台机器上交叉编译。
- Release 资产为 `forge-studio-<v>-<os>-<arch>.{zip,dmg,deb}`、独立 CLI `forge-<v>-<os>-<arch>[.exe]` 与 `checksums.txt`。
- 手动 `Run workflow` 只产出 artifact、不发 Release，`target` 下拉可只跑一个平台（默认 `all`）；tag 推送固定六平台全跑。
- 打 tag 用 `scripts/release-tag.ps1` / `.sh`：读根 `Cargo.toml` 版本，核对在 `main`、无未提交改动、HEAD 已在远端后 `git tag -f` 并强推；同版本重发即把 tag 迁到新 HEAD，Release 与同名资产随之覆盖。`-DryRun` / `--dry-run` 只打印计划。
