# 缺陷清偿（二）：open 台账梳理后的待修项

## Goals

1. G1 能力安装与状态的用户可见缺陷
   - 简报: 对应 bug 423bee8f、f5c81fce，均在 crates/forge-agents 的 install 与 capabilities 模块。install/mod.rs 与 studio-shell-skills-experts（InstallRequest::system）同文件不同函数，无语义冲突。
   - AC: 用户级安装遇到同名文件（含用户手改过的托管文件）时不静默丢失：安装前留档或在安装报告中提示，二者至少其一，有集成测试覆盖
   - AC: status() 在渲染失败时归入「未知」状态分支并保留失败原因，不判为「待更新」，有单元测试覆盖
2. G2 读面与工具契约修正
   - 简报: 对应 bug 893d970c、5ad576fc、02c26452。task_settle_tools.rs 与 structure-dedup-1 同文件不同函数，该任务排在 structure-dedup-1 合并后接手。
   - AC: spec_detail 边列表无重复条目，有集成测试覆盖
   - AC: 过程时间线读面返回操作者字段，概览审计分段第二列显示操作者
   - AC: submit_task 的 key_decisions 与 notes 的契约与实现一致：落库可读、回执回显，或从 schema 与 submit-task 技能一并移除，三者取一并有契约测试覆盖
3. G3 概览页与右栏的读写纪律
   - 简报: 对应 bug ce13f434、f1b22024、67dd8143，改动文件 overview.rs 与 pages/project/config.rs，与在途 spec 无并发编辑面。
   - AC: 概览页各读面装配失败时渲染「读取失败」兜底态，与空态可区分；失败场景经测试侧组合根注入缝构造，走查场景断言兜底态出现
   - AC: 待裁决的拒绝与流转写径在后台 Task 执行，UI 线程不开事务，结果经 toast 回流
   - AC: 右栏专家、技能、MCP、Hook 四类条目的解析均经 forge_agents::views 单源，config.rs 无手写 JSON/TOML 解析；若与 forge-ui-no-kernel-internal-path lint 冲突，先修 lint 或经 overview_data 转出口并记裁决
4. G4 界面小修
   - 简报: 对应 bug 5364b564、751181a0、4bd92344。
   - AC: Agent 集成页安装对话框点「取消」关闭（专家团页、技能页已改走 common 对话框 footer，不在此列）
   - AC: 项目切换弹层首行显示项目名称、次行显示工作目录路径
   - AC: 侧栏待裁决徽标完整可见，不被裁切，含折叠图标栏与两位数形态，走查场景以宽度断言覆盖
5. G5 mermaid 布线修复
   - 简报: 对应 bug 5b1ebe07、0df7d5b4，改动在 vendor/mermaid-rs-renderer 与 forge-ui diagrams；与 studio-markdown-diagram-sizing 无冲突（该 spec 不触 vendor 与布局）。
   - AC: vendor 布线直度单测基线为绿
   - AC: 流程图标签不压线、回边不穿节点、分叉后同层节点基线对齐，以几何断言用例守卫
6. G6 质量门与死代码清理
   - 简报: 对应 bug deb003ed、697be0c7。
   - AC: filter.rs 无调用方的纯函数删除，与读面相悖的断言移除，编译与测试为绿
   - AC: commit-msg 钩子的 owner 判定接受 lints/<owner>/Cargo.toml，测试夹具使用真实目录布局，fail-closed 语义不变
