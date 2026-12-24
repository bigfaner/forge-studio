# 真机取证归档：studio-capability-import / 3.1（公网 Git 与压缩包导入）

本目录是 G3-01/02 公网端到端导入真机取证的归档：走查构建（`--profile walkthrough`）opt-in 场景经 harness 窗口捕获截图，不依赖交互桌面。证据索引与申报事项见 `index.md`。

- `01-git-subdir/`：技能页公网 Git 子目录导入（oil-ui/skills/oil-ux），对话框/预览/toast/列表四帧 + bounds。
- `02-git-repo/`：技能页公网 Git 仓库根导入（blader/humanizer），同上四帧 + bounds。
- `03-archive-expert/`：专家页公网压缩包导入（GitLab ruby-function zip），同上四帧 + bounds。
- `imported-tree-listing.md`：导入后 capabilities 落盘树清单（来自用后保留的隔离 FORGE_HOME）。
- `*/run-index.md`：各轮 FORGE_VISUAL_OUT 运行回执。
- 场景源码：`crates/forge-ui/tests/visual/scenarios/import_public.rs`（三场景均 `ignored: true`，仅 FORGE_VISUAL_ONLY 点名执行）。

被测版本：commit `eea3da3`（独立 worktree 取证；包含 1.11 与 2.1 实现）。前轮 release-exe + SendInput 路线因无交互桌面受阻，见 git 历史与本轮替代裁决。
