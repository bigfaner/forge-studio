# 事实核查纪律

- **真实共库只读不写**：与运行中 dsh 共享的 `forge.db` 是 WAL 模式，排查或比对时只读打开、绝不写入。
- **引用 dsh-forge 的事实须基于钉住的提交**，带 `文件:行号`；提交号见 `.forge/docs/references.md`。
- **写界面代码前必查 gpui-kit 本地源码的真实签名**，不凭记忆、官网文档或旧版 GPUI 类推。
- **工具结果与文档冲突时以工具为准**：目录（`forge_dirs` / `forge_resolve_path`）、spec 状态与路线图进展均以管线工具返回为唯一事实。
