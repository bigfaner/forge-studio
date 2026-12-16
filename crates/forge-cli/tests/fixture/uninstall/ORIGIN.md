# 卸载夹具来源

- 基线提交：`12f8940a9d2046c4c8a2f74f25f669b9a60b6c79`（main，host-descriptions 改动前的基线提交）
- 输入夹具（`claude-hooks.json` / `codex-hooks.json` / `agy-hooks.json`）：按
  `.forge/specs/host-descriptions/design/test-strategy.md` §4 的分组形状设计编写，
  forge 条目的 command 子串与改动前实现写入的标记一致（`hook <入口> --agent <应用>`）。
- 期望夹具（`*-expected.json`）：由上述提交上的真实 release forge（`cargo build -p forge-cli --release`）
  产出——把输入夹具预置到用户级 hooks 落点（claude → `.claude/settings.json`、
  codex → `.codex/hooks.json`、agy → `.gemini/config/hooks.json`）后运行
  `forge uninstall --agent <X>`，把落点文件原样归档为期望夹具。
- 期望夹具承载的行为：forge 条目全摘、事件数组变空时事件键移除（SubagentStop 整键消失）、
  第三方组/事件/顶层键原样保留、Codex 侧 `hooks` 键保留、agy 侧整个 `forge-studio` 顶层键移除。
- 平台：Windows x86_64；卸载产物经 `serde_json` pretty 重排，键序由 BTreeMap 决定，确定性成立。
