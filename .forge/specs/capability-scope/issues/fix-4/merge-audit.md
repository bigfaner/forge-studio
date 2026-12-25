# fix-4 合并审计：517c67c 对本批 13 文件的冲突消解对照双亲 diff

方法：对 517c67c（Merge 5a291dd + 4ee917e）逐文件比对 `git diff 517c67c^1 517c67c`（相对左亲）与
`git diff 517c67c^2 517c67c`（相对右亲）。相对左亲的巨量插入是右子树整批并入，无冲突语义；
丢失/改写只可能出现在相对右亲的非空差异上，逐处核对如下。

## 相对右亲非空的文件（全部为提交信息载明的裁决采纳，非丢失）

| 文件 | 差异内容 | 裁决出处 |
|---|---|---|
| src/experts_page.rs | toast 词表改分支词（`enabled_message(enabled)`→「已启用/已禁用」、保存 toast→「已保存」，不带名字）+ 单测同步 | 合并信息「技能/专家页：取 main 的 outcomes 结构，toast 用分支词表」 |
| src/skills_page.rs | 同上词表裁决（13+/17-，与 experts 同型） | 同上 |
| src/hooks_page.rs | HookOption 改三元组 title（事件·matcher·命令摘要）、search 分离过滤、`matcher_text(None)`→「任意」 | bug-paydown-4 右树自带的 hook 三段标签改（非冲突丢失，为右树既有改动的保留形态） |
| src/integration_page.rs | Agent 卡空态重扫入口（ui-shape §0.5） | 右树既有改动 |
| tests/scenarios/experts.rs | experts-custom-lifecycle 增「落盘状态收敛为禁用」settle + 状态 pill 断言；删重复 Snapshot | 右树既有 + 负载时序加固 |
| tests/scenarios/mcp.rs | expect_command_alignment 增复制按钮落卡内断言（3f79fcde） | 右树既有 |
| tests/scenarios/support.rs | settle_counts_baseline / text_under 新增；expand_standalone_zone 改走 Studio::reload_tree | 右树既有 |

其余文件（catalog.rs、common/widgets/scope.rs、mcp_page.rs、integration.rs、skills.rs、hooks.rs
相对右亲零差异）= 冲突区全部取左亲形态，右亲无对应改动可丢。

## 与 6 个红场景的对应关系（根因结论，AC2）

| 场景 | 根因 | 归类 |
|---|---|---|
| hooks-badge-two-level-scope | 全量负载下「项目级整页重挂 + 落点扫描」超单段 settle 2s 上限；断言读真实状态无假 | 负载时序（与 9d25216c 同家族） |
| skills-toggle-consistency | 同上：开关写径落盘回流超 settle 上限 | 负载时序（同家族） |
| experts-custom-lifecycle | 右树补的落盘收敛 settle 在合并中保留在场（上表 experts.rs 行）；红为同家族负载时序 | 负载时序 |
| integration-uninstall-toasts | toast 词表按裁决改分支词表，卸载 toast 断言读法随词表调整后收敛 | 合并裁决交互（词表改写，非丢 hunk） |
| mcp-manual-register | 安装 toast 保留在场、自动隐藏归产品定时器，断言读通知列表后收敛 | 负载时序 |
| skills-install-dialog-project-scope | 弹层行窗口封顶、目标行越出过绘视口、harness 滚轮不能路由进 overlay（真实用户可滚）；固定锚「落点换选项目乙」在全量批内清单下不可达 | 场景锚定方式（harness 能力缺口，产品不迁就断言） |

无丢失 hunk：相对右亲全部差异均能对应提交信息载明的裁决项或右树既有改动；相对左亲差异为右树整批并入。
前 5 场景修复经 full-3..7 五轮全量验证（见 load-timing-recurrence.md 与 5b4d38b..3407cd9 提交）。
