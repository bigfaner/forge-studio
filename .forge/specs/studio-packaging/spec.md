# Forge Studio 跨平台打包

对应总规格 [forge-studio/spec.md](../forge-studio/spec.md) 节点 12「Windows 打包」，范围扩为三平台。

## 问题

macOS 上裸跑 `forge-studio` 二进制，LaunchServices 当终端型工具处理：先开 Terminal 再起 GUI，关 Terminal 即杀进程。Windows 侧已正确（`windows_subsystem = "windows"`、`.ico` 编入 exe），但无发布产物约定。Linux 无任何打包。

## 裁决

| 项 | 决定 | 否决项 |
|---|---|---|
| 承载 | cargo-bundle，元数据单源 | 三平台脚本（版本注入三处重复） |
| Windows | release exe 压 zip | MSI（需 WiX；只多快捷方式与卸载项） |
| Linux | 只 deb | + AppImage（需 linuxdeploy，cargo-bundle 不覆盖） |
| 签名 | 本期 ad-hoc（cargo-bundle 默认行为） | 公证 / signtool |

## 形态

```mermaid
flowchart LR
  M["forge-ui/Cargo.toml<br/>[package.metadata.bundle]"] --> C["cargo bundle --release -p forge-ui"]
  C --> mac["macOS<br/>Forge Studio.app + .dmg"]
  C --> lin["Linux<br/>forge-studio_&lt;v&gt;_amd64.deb"]
  W["scripts/bundle-windows.ps1"] --> win["Windows<br/>forge-studio-&lt;v&gt;-windows-x86_64.zip"]
```

- cargo-bundle 不交叉打包，各平台各构建一次。
- 版本经 `cargo metadata` 解析，继承根 `Cargo.toml`；不写死。
- 不做 MSI / rpm / AppImage / 公证；有真实需求再立。
- 不随包发布 `forge` CLI；CLI 仍走 `scripts/install-forge.*`。
