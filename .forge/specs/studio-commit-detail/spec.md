# Studio 提交详情：证据与台账的 commit hash 可点击查看变更文件

## Goals

1. 提交 pill 与证据行/台账接入
   - 提交哈希沿用既有 `named_pill(Gray)` 等宽形态，不新增图标；共用 pill 下沉 common/，读面类型只经 crate 根 re-export
   - AC: AC 证据行的 commit hash 由既有 named_pill(Gray) 等宽短哈希改造为可点击，文本为完整哈希前 8 位，tooltip 用既有 gpui-kit Tooltip 形态显示完整哈希（ui：走查断言 pill 存在且文本为前 8 位）
   - AC: bug 卡浮层元信息行的「提交哈希」复用同一 pill 组件，点击行为与证据行一致（ui）
   - AC: 无 commit_hash 的结算：走查中 try_find(pill) 无命中，且相邻证据元素在场（ui）
   - AC: 共用 pill 落位满足 forge-ui-page-no-cross-import，读面类型引用满足 forge-ui-no-kernel-internal-path（质量门 lint）
2. 提交读面
   - 实现约束（不入 AC）：读取在后台 Task（cx.background_spawn）执行，UI 线程不起 git 子进程
   - AC: 工作区根解析顺序：台账 worktree 列 → 项目根 git worktree list 命中该提交 → 项目根 fallback；多候选歧义返回 typed 错误（internal-api）
   - AC: 给定工作区根与存在的哈希，返回标题、作者、时间与变更文件清单，每项含路径、状态、增删行数；rename 为旧→新路径对，merge commit 对第一父 diff，根提交按 --root 语义，清单按路径字节序排序（internal-api：临时 git 仓库集成测试；git 不存在时 skip 并输出可识别标记，不静默通过）
   - AC: 请求提交 patch 时返回该提交全部变更文件的 unified diff 文本，二进制文件只保留 Binary files differ 行不含内容，文本设上限并带截断标记（internal-api，夹具含真实二进制文件与超限 patch）
   - AC: 非 UTF-8 路径与内容不 panic，按 lossy 约定呈现（internal-api）
   - AC: 错误按 typed 错误码分支：哈希不存在 / 非 git 目录 / git 不可用 / 非零退出透出 stderr / 超时 / 候选歧义；不吞错、不返回空清单（internal-api）
   - AC: 请求哈希经既有 validate_commit_hash 归一化校验，非法输入 fail-closed（internal-api）
   - AC: git 调用复用 forge-infra CommandRunner（cwd 注入为工作区根、参数数组、CREATE_NO_WINDOW）；参数拼装为独立纯函数输出 Vec<String>（function：单测断言拼装）
3. 提交详情弹窗
   - 实现约束（用户裁决）：Diff 视图尽量采用 gpui-kit `component::diff::Diff` 组件原生能力，Split 模式；文件头、折叠按钮、统计、状态字、二进制提示、截断呈现全部零覆写；仅定制弹窗宽度与容器高度
   - AC: 点击提交 pill 弹出弹窗，显示完整哈希、提交标题、作者与时间（ui）
   - AC: 弹窗内容区为多文件 diff 视图（gpui-kit Diff 组件 Split 模式），文件头采用组件默认渲染：路径（重命名显示 旧 → 新）+ 增删统计 + 组件自带状态字（新增/删除/重命名/复制显示，修改不显示）；文件按路径字节序稳定排序（ui）
   - AC: 文件清单由组件虚拟化滚动，滚动到底部后末尾文件头可见（ui）
   - AC: 无变更文件时内容区显示空态文案「该提交没有变更文件」（ui）
   - AC: 文件头可展开/收起，默认收起，折叠按钮用组件原生 collapse-file（在 ("diff-file", index) 命名空间下可查）；展开后左右两栏显示旧/新两侧，带行号与语法高亮（ui）
   - AC: 二进制文件展开后显示组件默认二进制提示，不显示 diff 行（ui）
   - AC: patch 超限截断时视图显示组件默认截断标记（ui）
   - AC: 工作区根下找不到该提交时显示「当前工作区找不到该提交 <短哈希>」；取证前提：走查场景引用当前工作区外的真实哈希（ui）
   - AC: 其他读取失败显示「读取失败，请重试」，与空态可区分（ui）
   - AC: 等待期显示骨架屏加载态；同一哈希连点复用在途请求，切换哈希时旧结果不回填（ui）
